//! Playback: received voice packets -> jitter buffer/decoder (owned by this
//! thread) -> mono 48 kHz -> device rate -> speakers.
//!
//! Runs on its own OS thread (a `cpal::Stream` is not `Send` on Windows). The
//! [`Mixer`] is created *inside* that thread and never crosses it, which keeps the
//! Opus decoder single-threaded; the network loop only posts packets through a
//! bounded channel.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::SampleFormat;
use tsproto_packets::packets::InAudioBuf;

use crate::codec::SAMPLE_RATE;
use crate::devices::pick_output;
use crate::mixer::Mixer;
use crate::resample::LinearResampler;

/// Notification sounds waiting to be mixed in, 48 kHz mono.
type Cues = Arc<std::sync::Mutex<std::collections::VecDeque<f32>>>;

/// Per-peer playback volume, shared with the audio callback.
type Volumes = Arc<std::sync::Mutex<std::collections::HashMap<u16, f32>>>;

/// Our own processed microphone, played back locally while enabled
/// ("hear yourself"). Capture pushes into it, playback mixes it in.
#[derive(Clone, Default, Debug)]
pub struct Monitor(Arc<MonitorInner>);

#[derive(Default, Debug)]
struct MonitorInner {
    on: AtomicBool,
    samples: std::sync::Mutex<std::collections::VecDeque<f32>>,
}

/// Older monitor audio is dropped past this (100 ms at 48 kHz). shortcut:
/// mic and speaker clocks drift, so this drops or pads samples now and then
/// instead of resampling; upgrade if the monitor is used for long sessions.
const MONITOR_MAX: usize = (SAMPLE_RATE as usize) / 10;

impl Monitor {
    pub fn set_enabled(&self, on: bool) {
        self.0.on.store(on, Ordering::Relaxed);
        if !on {
            self.0
                .samples
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clear();
        }
    }

    pub(crate) fn push(&self, frame: &[f32]) {
        if !self.0.on.load(Ordering::Relaxed) {
            return;
        }
        let mut samples = self.0.samples.lock().unwrap_or_else(|p| p.into_inner());
        samples.extend(frame);
        let excess = samples.len().saturating_sub(MONITOR_MAX);
        samples.drain(..excess);
    }

    fn mix_into(&self, mono: &mut [f32]) {
        if !self.0.on.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut samples) = self.0.samples.try_lock() {
            let n = mono.len().min(samples.len());
            for (out, own) in mono.iter_mut().zip(samples.drain(..n)) {
                *out += own;
            }
        }
    }
}

/// Our own "do not hear anything" switch. The server stops sending us voices,
/// but a stream being watched comes straight from the other person.
static DEAFENED: AtomicBool = AtomicBool::new(false);

/// Silences the voices and streams played here; notification sounds and the
/// microphone monitor are still heard.
pub fn set_deafened(deafened: bool) {
    DEAFENED.store(deafened, Ordering::Relaxed);
}

/// Highest per-user volume (400%).
pub const MAX_PEER_VOLUME: f32 = 4.0;

pub struct Playback {
    /// The device asked for; `None` follows the system default.
    pub wanted: Option<String>,
    /// The device playing now; `None` while none could be opened.
    device: Arc<std::sync::Mutex<Option<String>>>,
    /// The last attempt found no output that opens.
    failed: Arc<AtomicBool>,
    packets: SyncSender<(u16, InAudioBuf)>,
    volumes: Volumes,
    cues: Cues,
    mixer: Arc<std::sync::Mutex<Mixer>>,
    dropped: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl Playback {
    /// The device playing now, or `None` while none could be opened.
    pub fn device_name(&self) -> Option<String> {
        self.device
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    /// `other_device` while the chosen output refuses and another one plays,
    /// `unavailable` while none opens.
    pub fn problem(&self) -> Option<&'static str> {
        match (self.device_name(), &self.wanted) {
            (Some(name), Some(wanted)) if name != *wanted => Some("other_device"),
            (None, _) if self.failed.load(Ordering::Relaxed) => Some("unavailable"),
            _ => None,
        }
    }

    /// Interleaved frames handed to the device.
    pub fn frames_played(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    /// Voice packets dropped because the playback thread fell behind.
    pub fn packets_dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Set how loud one peer plays: 1.0 is unchanged, 0.0 silent, 4.0 four times as loud.
    pub fn set_volume(&self, peer: u16, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, MAX_PEER_VOLUME)
        } else {
            1.0
        };
        let mut volumes = self
            .volumes
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if (volume - 1.0).abs() < f32::EPSILON {
            volumes.remove(&peer);
        } else {
            volumes.insert(peer, volume);
        }
    }

    /// Voice level (RMS, 0..1) of each peer currently talking.
    pub fn peer_levels(&self) -> std::collections::HashMap<u16, f32> {
        // A real lock: the audio callback holds the mixer most of the time, so
        // try_lock usually failed and the levels came back empty. Cloning a
        // few entries keeps the wait in microseconds.
        self.mixer
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .levels()
    }

    /// Play a notification sound over whatever is playing.
    pub fn play_cue(&self, cue: crate::cues::Cue) {
        let samples = crate::cues::render(cue);
        let mut cues = self.cues.lock().unwrap_or_else(|p| p.into_inner());
        // A burst of joins mixes into one sound instead of queuing seconds of them.
        for (i, sample) in samples.into_iter().enumerate() {
            match cues.get_mut(i) {
                Some(existing) => *existing += sample,
                None => cues.push_back(sample),
            }
        }
    }

    /// Queue one received voice packet for playback.
    pub fn enqueue(&self, from: u16, packet: InAudioBuf) {
        match self.packets.try_send((from, packet)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Pulls mono 48 kHz audio from the mixer and converts it to the device format.
struct Renderer {
    mixer: Arc<std::sync::Mutex<Mixer>>,
    volumes: Volumes,
    resampler: LinearResampler,
    resampled: Vec<f32>,
    /// Device-rate samples produced but not yet played. Kept across callbacks:
    /// dropping them, as an earlier version did, cut a few samples of voice on
    /// every callback, audible as small clicks.
    ready: std::collections::VecDeque<f32>,
    frames: Arc<AtomicU64>,
    monitor: Monitor,
    cues: Cues,
}

/// Mixer audio pulled per step: 5 ms, so at most 5 ms of extra latency.
const RENDER_CHUNK: usize = (SAMPLE_RATE as usize) / 200;

impl Renderer {
    fn new(
        target_rate: u32,
        mixer: Arc<std::sync::Mutex<Mixer>>,
        volumes: Volumes,
        frames: Arc<AtomicU64>,
        monitor: Monitor,
        cues: Cues,
    ) -> Self {
        Self {
            mixer,
            volumes,
            resampler: LinearResampler::new(SAMPLE_RATE, target_rate),
            resampled: Vec::new(),
            ready: std::collections::VecDeque::new(),
            frames,
            monitor,
            cues,
        }
    }

    /// Fill `out` (interleaved, `channels` channels) from the mixer.
    fn fill(&mut self, out: &mut [f32], channels: usize) {
        let out_frames = out.len() / channels;
        if out_frames == 0 {
            return;
        }

        // Pull small chunks until enough device-rate audio is ready; whatever is
        // left over waits for the next callback.
        while self.ready.len() < out_frames {
            let mut mono = {
                let mut mixer = self
                    .mixer
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                if let Ok(volumes) = self.volumes.try_lock() {
                    mixer.apply_volumes(&volumes);
                }
                mixer.render_mono(RENDER_CHUNK)
            };
            for sink in crate::stream_audio::stream_sinks() {
                sink.mix_into(&mut mono);
            }
            if DEAFENED.load(Ordering::Relaxed) {
                // Still pulled, so nothing old plays when it is turned off.
                mono.fill(0.0);
            }
            self.monitor.mix_into(&mut mono);
            if let Ok(mut cues) = self.cues.try_lock() {
                let n = mono.len().min(cues.len());
                for (out, cue) in mono.iter_mut().zip(cues.drain(..n)) {
                    *out += cue;
                }
            }
            self.resampled.clear();
            self.resampler.process(&mono, &mut self.resampled);
            if self.resampled.is_empty() {
                // Never spin inside the audio callback.
                break;
            }
            self.ready.extend(self.resampled.iter().copied());
        }

        for frame in 0..out_frames {
            let value = self.ready.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0);
            for channel in 0..channels {
                out[frame * channels + channel] = value;
            }
        }

        self.frames.fetch_add(out_frames as u64, Ordering::Relaxed);
    }
}

/// No callback for this long means the device vanished without an error.
const STALL: Duration = Duration::from_secs(3);
/// Between attempts to return to the chosen device from a fallback.
const BACK: Duration = Duration::from_secs(3);
/// Between attempts to open a device that is not there.
const RETRY: Duration = Duration::from_secs(1);
const TICK: Duration = Duration::from_millis(50);

/// What the output streams share; it outlives any one of them.
#[derive(Clone)]
struct Shared {
    mixer: Arc<std::sync::Mutex<Mixer>>,
    volumes: Volumes,
    frames: Arc<AtomicU64>,
    monitor: Monitor,
    cues: Cues,
}

fn output<T: cpal::SizedSample + Send + 'static>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    shared: &Shared,
    lost: &Arc<AtomicBool>,
    from_f32: fn(f32) -> T,
) -> Result<cpal::Stream> {
    let channels = config.channels() as usize;
    let mut renderer = Renderer::new(
        config.sample_rate(),
        shared.mixer.clone(),
        shared.volumes.clone(),
        shared.frames.clone(),
        shared.monitor.clone(),
        shared.cues.clone(),
    );
    let mut scratch: Vec<f32> = vec![0.0; 8192];
    let lost = lost.clone();
    Ok(device.build_output_stream(
        config.config(),
        move |data: &mut [T], _| {
            if scratch.len() < data.len() {
                scratch.resize(data.len(), 0.0);
            }
            let slice = &mut scratch[..data.len()];
            renderer.fill(slice, channels);
            for (dst, src) in data.iter_mut().zip(slice.iter()) {
                *dst = from_f32(*src);
            }
        },
        move |error: cpal::Error| {
            // The stream survives these; reopening on them would loop.
            use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
            if !matches!(error.kind(), Xrun | DeviceChanged | RealtimeDenied) {
                tracing::warn!(%error, "playback stream lost");
                lost.store(true, Ordering::Relaxed);
            }
        },
        None,
    )?)
}

fn open_stream(
    device: &cpal::Device,
    shared: &Shared,
    lost: &Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    let config = device.default_output_config()?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => output::<f32>(device, &config, shared, lost, |s| s)?,
        SampleFormat::I16 => {
            output::<i16>(device, &config, shared, lost, |s| (s * 32767.0) as i16)?
        }
        SampleFormat::U16 => output::<u16>(device, &config, shared, lost, |s| {
            (s * 32767.0 + 32768.0) as u16
        })?,
        other => return Err(anyhow!("unsupported playback sample format {other:?}")),
    };
    stream.play()?;
    Ok(stream)
}

/// Keeps the speakers alive: a device that disappears is reopened, or replaced
/// by the system default until the chosen one returns. Runs until `stop`.
fn supervise(
    wanted: &Option<String>,
    shared: &Shared,
    playing: &std::sync::Mutex<Option<String>>,
    live: &AtomicBool,
    failed: &AtomicBool,
    stop: &AtomicBool,
) {
    let set_playing = |name: Option<String>| {
        live.store(name.is_some(), Ordering::Relaxed);
        *playing.lock().unwrap_or_else(|p| p.into_inner()) = name;
    };
    let lost = Arc::new(AtomicBool::new(false));
    let mut open: Option<(cpal::Stream, String)> = None;
    let mut seen = 0;
    let mut seen_at = Instant::now();
    let mut checked_at = Instant::now();
    let mut retry_at = Instant::now();
    // One warning per outage, not one per attempt.
    let mut warned = false;
    let mut ticks: u32 = 0;
    let (mut logged_at, mut logged_frames) = (Instant::now(), 0);
    while !stop.load(Ordering::Relaxed) {
        if logged_at.elapsed() >= Duration::from_secs(10) {
            let now = shared.frames.load(Ordering::Relaxed);
            tracing::info!(
                frames = now.wrapping_sub(logged_frames),
                open = open.is_some(),
                "playback, last 10 s"
            );
            (logged_at, logged_frames) = (Instant::now(), now);
        }
        if let Some((_, name)) = &open {
            let now = shared.frames.load(Ordering::Relaxed);
            if now != seen {
                (seen, seen_at) = (now, Instant::now());
            }
            // On a fallback device, switch back once the chosen one opens. It
            // may be there and still refuse, so the fallback plays until then.
            let back = wanted
                .as_ref()
                .filter(|wanted| *wanted != name && checked_at.elapsed() > BACK)
                .and_then(|wanted| {
                    checked_at = Instant::now();
                    let device = pick_output(Some(wanted.clone()))
                        .filter(|d| crate::devices::device_name(d) == *wanted)?;
                    let stream = open_stream(&device, shared, &lost).ok()?;
                    Some((stream, wanted.clone()))
                });
            if let Some((stream, name)) = back {
                tracing::info!(device = %name, "back on the chosen output");
                set_playing(Some(name.clone()));
                (seen, seen_at) = (shared.frames.load(Ordering::Relaxed), Instant::now());
                ticks = 0;
                open = Some((stream, name));
            } else if lost.load(Ordering::Relaxed) || seen_at.elapsed() > STALL {
                tracing::warn!("playback interrupted, reopening");
                open = None;
                set_playing(None);
                ticks = 0;
            }
        }
        if open.is_none() && Instant::now() >= retry_at {
            retry_at = Instant::now() + RETRY;
            lost.store(false, Ordering::Relaxed);
            // Voice from before the interruption is stale.
            *shared.mixer.lock().unwrap_or_else(|p| p.into_inner()) = Mixer::new();
            let try_open = |device: Option<String>| {
                let device = pick_output(device).ok_or_else(|| anyhow!("no output device"))?;
                let stream = open_stream(&device, shared, &lost)?;
                Ok::<_, anyhow::Error>((stream, crate::devices::device_name(&device)))
            };
            // Another program may hold the chosen output for itself.
            let result = try_open(wanted.clone()).or_else(|error| {
                wanted.as_ref().ok_or(error)?;
                try_open(None)
            });
            checked_at = Instant::now();
            failed.store(result.is_err(), Ordering::Relaxed);
            match result {
                Ok((stream, name)) => {
                    tracing::info!(device = %name, "playback started");
                    set_playing(Some(name.clone()));
                    (seen, seen_at) = (shared.frames.load(Ordering::Relaxed), Instant::now());
                    warned = false;
                    open = Some((stream, name));
                }
                Err(error) if !warned => {
                    warned = true;
                    tracing::warn!(%error, "cannot open the playback stream, retrying");
                }
                Err(_) => {}
            }
        }
        // Shortly after the start, then every two seconds: the session shows
        // up with the first buffer and moves with the device.
        #[cfg(windows)]
        if open.is_some() && ticks % 40 == 4 {
            crate::session_name::name_own_sessions();
        }
        ticks = ticks.wrapping_add(1);
        std::thread::sleep(TICK);
    }
    set_playing(None);
}

/// Open the speakers and keep them open. Received voice packets must be posted
/// with [`Playback::enqueue`]. A machine without an output device is not an
/// error: the thread keeps looking for one.
pub fn start_playback(device: Option<String>, monitor: Monitor) -> Result<Playback> {
    let stop = Arc::new(AtomicBool::new(false));
    let (packets, packet_rx) = sync_channel::<(u16, InAudioBuf)>(128);
    let shared = Shared {
        mixer: Arc::new(std::sync::Mutex::new(Mixer::new())),
        volumes: Default::default(),
        frames: Default::default(),
        monitor,
        cues: Default::default(),
    };
    let playing: Arc<std::sync::Mutex<Option<String>>> = Default::default();

    let (thread_shared, thread_stop) = (shared.clone(), stop.clone());
    let (thread_playing, wanted) = (playing.clone(), device.clone());
    let failed = Arc::new(AtomicBool::new(false));
    let thread_failed = failed.clone();
    let thread = std::thread::Builder::new()
        .name("ts6-playback".into())
        .spawn(move || {
            // Pump: move queued packets into the jitter buffer. Without a
            // device nothing drains that buffer, so they are discarded.
            let live = Arc::new(AtomicBool::new(false));
            let (pump_live, pump_stop) = (live.clone(), thread_stop.clone());
            let pump_mixer = thread_shared.mixer.clone();
            let pump = std::thread::Builder::new()
                .name("ts6-playback-pump".into())
                .spawn(move || {
                    while !pump_stop.load(Ordering::Relaxed) {
                        match packet_rx.recv_timeout(TICK) {
                            Ok(_) if !pump_live.load(Ordering::Relaxed) => {}
                            Ok((from, packet)) => {
                                let mut mixer = pump_mixer
                                    .lock()
                                    .unwrap_or_else(|poison| poison.into_inner());
                                if let Err(error) = mixer.push(from, packet) {
                                    tracing::debug!(%error, from, "jitter buffer rejected a packet");
                                }
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                });
            supervise(&wanted, &thread_shared, &thread_playing, &live, &thread_failed, &thread_stop);
            if let Ok(pump) = pump {
                let _ = pump.join();
            }
        })?;

    Ok(Playback {
        wanted: device,
        device: playing,
        failed,
        packets,
        volumes: shared.volumes,
        cues: shared.cues,
        mixer: shared.mixer,
        dropped: Default::default(),
        stop,
        frames: shared.frames,
        thread: Some(thread),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_is_silent_when_off_and_bounded_when_on() {
        let monitor = Monitor::default();
        monitor.push(&[0.5; 10]);
        let mut out = [0.0; 4];
        monitor.mix_into(&mut out);
        assert_eq!(out, [0.0; 4]);

        monitor.set_enabled(true);
        monitor.push(&vec![0.25; MONITOR_MAX * 2]);
        assert_eq!(monitor.0.samples.lock().unwrap().len(), MONITOR_MAX);
        monitor.mix_into(&mut out);
        assert_eq!(out, [0.25; 4]);
    }
}
