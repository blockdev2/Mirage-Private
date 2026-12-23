//! Local audio pipeline for the bridge: microphone (or synthetic tone) into the
//! session, received voice into the speakers, optional push-to-talk gate.
//!
//! Everything hardware-facing lives on its own thread inside `ts6-audio`; this
//! module only wires the pieces together and keeps the counters the UI shows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ts6_core::{AudioData, InAudioBuf};

/// How long a client keeps its "speaking" ring after the last voice packet,
/// for senders that never send the end-of-voice marker.
const SPEAKING_HOLD: Duration = Duration::from_millis(300);
/// How often audio counters reach the UI. Short, so the speaking rings and the
/// input meter follow the voice closely.
const STATS_INTERVAL: Duration = Duration::from_millis(80);
/// Captured frames allowed to wait for the network loop (20 ms each).
const MIC_QUEUE_FRAMES: usize = 4;
/// The voice's Opus bitrate. Fixed: 64 kbit/s is clear speech, and higher
/// bitrates only make the voice packets bigger (a TeamSpeak voice packet holds
/// at most `ts6_audio::VOICE_MAX_PAYLOAD` bytes). Sound quality that is worth
/// choosing belongs to the screen share, whose sound has its own setting.
pub const VOICE_BITRATE: i32 = 64_000;

#[derive(Debug, Clone, PartialEq)]
pub struct AudioConfig {
    pub enabled: bool,
    pub tone: bool,
    pub ptt: Option<String>,
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    /// Without push-to-talk: transmit only while voice is detected (true) or
    /// continuously (false).
    pub voice_activation: bool,
    pub threshold_db: f32,
    pub noise_suppression: ts6_audio::denoise::NoiseSuppression,
    /// Play our own processed microphone back locally.
    pub monitor: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            tone: false,
            ptt: None,
            input_device: None,
            output_device: None,
            voice_activation: true,
            threshold_db: ts6_audio::vad::DEFAULT_THRESHOLD_DB,
            noise_suppression: ts6_audio::denoise::NoiseSuppression::Standard,
            monitor: false,
        }
    }
}

impl AudioConfig {
    pub fn update_ptt(&mut self, binding: Option<String>, required: bool) {
        if required {
            // Some, even when blank, selects the fail-closed PTT path.
            self.ptt = Some(binding.unwrap_or_default());
        } else if let Some(binding) = binding {
            self.ptt = Some(binding).filter(|key| !key.trim().is_empty());
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn muted_microphone_withholds_capture_and_discards_frames_before_resume() {
    let mut engine = AudioEngine::new();
    engine.mic_tx.try_send(vec![1]).unwrap();
    engine.set_mic_muted(true);
    assert!(engine.transmitting_mic().is_none());
    engine.mic_tx.try_send(vec![2]).unwrap();
    assert!(engine.transmitting_mic().is_none());
    engine.set_mic_muted(false);
    assert!(engine.transmitting_mic().unwrap().try_recv().is_err());
    engine.mic_tx.try_send(vec![3]).unwrap();
    assert_eq!(
        engine.transmitting_mic().unwrap().try_recv().unwrap(),
        vec![3]
    );
}

#[cfg(test)]
#[tokio::test]
async fn muting_while_talking_sends_the_end_marker_and_nothing_else() {
    let mut engine = AudioEngine::new();
    engine.tone = true; // counts as talking
    engine.mic_tx.try_send(vec![1]).unwrap();
    engine.set_mic_muted(true);
    engine.mic_tx.try_send(vec![2]).unwrap();
    let mic = engine.transmitting_mic().expect("the end marker");
    assert!(mic.try_recv().unwrap().is_empty());
    assert!(engine.transmitting_mic().is_none());
}

#[cfg(test)]
#[test]
fn required_ptt_keeps_an_unbound_key_from_selecting_continuous_capture() {
    for binding in [None, Some(String::new()), Some("  ".into())] {
        let mut config = AudioConfig::default();
        config.update_ptt(binding, true);
        assert!(config.ptt.is_some());
    }
}

pub struct AudioEngine {
    playback: Option<ts6_audio::Playback>,
    capture: Option<ts6_audio::Capture>,
    gate: Option<ts6_input::Gate>,
    ptt: Option<ts6_input::PttMonitor>,
    mic_tx: tokio::sync::mpsc::Sender<Vec<u8>>,
    mic_rx: tokio::sync::mpsc::Receiver<Vec<u8>>,
    mic_muted: bool,
    /// Carries only the empty packet that ends our voice when we mute while
    /// talking. A queue of its own, so no captured frame can follow it out.
    end_tx: tokio::sync::mpsc::Sender<Vec<u8>>,
    end_rx: tokio::sync::mpsc::Receiver<Vec<u8>>,
    /// The mute switches as asked for and as the server has them.
    pub(crate) mute: crate::mute::MuteSync,
    /// Microphone and sound switches as last applied, to tell which one moved.
    switches: (bool, bool),
    tone_stop: Option<Arc<AtomicBool>>,
    tone_thread: Option<std::thread::JoinHandle<()>>,
    pub tone: bool,
    pub ptt_binding: Option<String>,
    rx_packets: u64,
    speaking: std::collections::HashMap<u16, Instant>,
    last_publish: Instant,
    /// The configuration currently applied, to tell threshold-only changes apart.
    applied: Option<AudioConfig>,
    /// Per-client playback volume, reapplied when playback restarts.
    volumes: std::collections::HashMap<u16, f32>,
    monitor: ts6_audio::Monitor,
    /// A cue asked for before playback started (our own join: the UI turns
    /// audio on a moment after the session connects).
    pending_cue: Option<ts6_audio::cues::Cue>,
}

impl AudioEngine {
    pub fn new() -> Self {
        // At most a few frames may wait for the network loop. A larger queue
        // turned any brief stall into permanent latency: the backlog went out in
        // a burst and then sat in the listener's jitter buffer.
        let (mic_tx, mic_rx) = tokio::sync::mpsc::channel(MIC_QUEUE_FRAMES);
        let (end_tx, end_rx) = tokio::sync::mpsc::channel(1);
        Self {
            playback: None,
            capture: None,
            gate: None,
            ptt: None,
            mic_tx,
            mic_rx,
            mic_muted: false,
            end_tx,
            end_rx,
            mute: Default::default(),
            switches: (false, false),
            tone_stop: None,
            tone_thread: None,
            tone: false,
            ptt_binding: None,
            rx_packets: 0,
            speaking: Default::default(),
            last_publish: Instant::now(),
            applied: None,
            volumes: Default::default(),
            monitor: Default::default(),
            pending_cue: None,
        }
    }

    /// The session polls this for microphone frames.
    pub fn set_mic_muted(&mut self, muted: bool) {
        if muted != self.mic_muted {
            let was_transmitting = self.transmitting();
            self.mic_muted = muted;
            while self.mic_rx.try_recv().is_ok() {}
            while self.end_rx.try_recv().is_ok() {}
            // Listeners stop showing us as talking right away.
            if muted && was_transmitting {
                let _ = self.end_tx.try_send(Vec::new());
            }
        }
    }

    pub fn transmitting_mic(&mut self) -> Option<&mut tokio::sync::mpsc::Receiver<Vec<u8>>> {
        if self.mic_muted {
            return (!self.end_rx.is_empty()).then_some(&mut self.end_rx);
        }
        Some(&mut self.mic_rx)
    }

    /// A received voice packet: note who is speaking and queue it for playback.
    pub fn on_audio(&mut self, packet: InAudioBuf) {
        let from = match packet.data().data() {
            AudioData::S2C { from, .. } => Some(*from),
            AudioData::S2CWhisper { from, .. } => Some(*from),
            _ => None,
        };
        let ended = match packet.data().data() {
            AudioData::S2C { data, .. } | AudioData::S2CWhisper { data, .. } => data.is_empty(),
            _ => false,
        };
        if let Some(from) = from {
            self.rx_packets += 1;
            // The empty end-of-voice packet clears the ring at once.
            if ended {
                self.speaking.remove(&from);
            } else {
                self.speaking.insert(from, Instant::now());
            }
            if let Some(playback) = &self.playback {
                playback.enqueue(from, packet);
            }
        }
    }

    pub fn configure(&mut self, config: &AudioConfig) {
        // Moving the voice activation slider must not restart the microphone.
        if let (Some(applied), Some(capture)) = (&self.applied, &self.capture) {
            let same = AudioConfig {
                threshold_db: config.threshold_db,
                noise_suppression: config.noise_suppression,
                monitor: config.monitor,
                ..applied.clone()
            };
            if &same == config {
                capture.set_threshold_db(config.threshold_db);
                capture.set_noise_suppression(config.noise_suppression);
                self.monitor.set_enabled(config.monitor);
                self.applied = Some(config.clone());
                return;
            }
        }
        self.teardown_input();
        self.applied = Some(config.clone());
        self.monitor.set_enabled(config.enabled && config.monitor);

        if !config.enabled {
            if let Some(playback) = self.playback.take() {
                playback.stop();
            }
            self.tone = false;
            self.ptt_binding = None;
            return;
        }

        // Playback (receiving voice). Another chosen device needs a new stream.
        if self
            .playback
            .as_ref()
            .is_some_and(|playback| playback.wanted != config.output_device)
        {
            if let Some(playback) = self.playback.take() {
                playback.stop();
            }
        }
        if self.playback.is_none() {
            match ts6_audio::start_playback(config.output_device.clone(), self.monitor.clone()) {
                Ok(playback) => {
                    for (client, volume) in &self.volumes {
                        playback.set_volume(*client, *volume);
                    }
                    if let Some(cue) = self.pending_cue.take() {
                        playback.play_cue(cue);
                    }
                    self.playback = Some(playback);
                }
                Err(error) => tracing::warn!(%error, "playback unavailable"),
            }
        }

        // A binding failure blocks capture independently of playback.
        let binding = config.ptt.clone();
        let target = if let Some(key) = &binding {
            match ts6_input::bind_ptt(key) {
                Ok(monitor) => {
                    let (source_tx, source_rx) =
                        tokio::sync::mpsc::channel::<Vec<u8>>(MIC_QUEUE_FRAMES);
                    self.gate = Some(ts6_input::Gate::start(
                        source_rx,
                        self.mic_tx.clone(),
                        monitor.pressed(),
                    ));
                    self.ptt = Some(monitor);
                    source_tx
                }
                Err(error) => {
                    tracing::warn!(%error, "PTT unavailable; transmission disabled");
                    return;
                }
            }
        } else {
            self.mic_tx.clone()
        };
        self.ptt_binding = binding;

        // Source: synthetic tone when asked, otherwise the real microphone.
        // An unavailable microphone is reported, never silently replaced by a tone.
        if config.tone {
            if let Some((stop, thread)) = spawn_tone(target) {
                self.tone_stop = stop;
                self.tone_thread = Some(thread);
                self.tone = true;
            }
        } else {
            match ts6_audio::start_capture(
                ts6_audio::CaptureConfig {
                    device: config.input_device.clone(),
                    bitrate: VOICE_BITRATE,
                    // Push-to-talk gates downstream; otherwise voice activation
                    // decides, unless continuous transmission was chosen.
                    voice_activation: self.ptt.is_none() && config.voice_activation,
                    threshold_db: config.threshold_db,
                    noise_suppression: config.noise_suppression,
                    monitor: self.monitor.clone(),
                },
                target,
            ) {
                Ok(capture) => self.capture = Some(capture),
                Err(error) => tracing::warn!(%error, "capture unavailable"),
            }
        }
    }

    fn teardown_input(&mut self) {
        let was_transmitting = self.transmitting();
        if let Some(gate) = self.gate.take() {
            gate.stop();
        }
        if let Some(ptt) = self.ptt.take() {
            ptt.stop();
        }
        if let Some(capture) = self.capture.take() {
            capture.stop();
        }
        if let Some(stop) = self.tone_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(thread) = self.tone_thread.take() {
            let _ = thread.join();
        }
        self.tone = false;
        self.ptt_binding = None;
        // Producers are stopped; stale frames must not survive reconfiguration.
        while self.mic_rx.try_recv().is_ok() {}
        // Stopping mid-sentence still ends the voice session for listeners.
        if was_transmitting {
            let _ = self.mic_tx.try_send(Vec::new());
        }
        self.applied = None;
    }

    /// Play a join or leave sound, when the speakers are open.
    pub fn play_cue(&mut self, cue: ts6_audio::cues::Cue) {
        match &self.playback {
            Some(playback) => playback.play_cue(cue),
            None => self.pending_cue = Some(cue),
        }
    }

    /// The sound for a change of our own microphone and sound switches.
    pub fn switch_cue(&mut self, input: bool, output: bool) -> Option<ts6_audio::cues::Cue> {
        use ts6_audio::cues::Cue;
        let (was_input, was_output) = std::mem::replace(&mut self.switches, (input, output));
        match (was_input != input, was_output != output) {
            (_, true) if output => Some(Cue::Deafened),
            (_, true) => Some(Cue::Undeafened),
            (true, false) if input => Some(Cue::Muted),
            (true, false) => Some(Cue::Unmuted),
            (false, false) => None,
        }
    }

    /// How loud one client plays for us (1.0 = unchanged).
    pub fn set_volume(&mut self, client: u16, volume: f32) {
        self.volumes.insert(client, volume);
        if let Some(playback) = &self.playback {
            playback.set_volume(client, volume);
        }
    }

    /// Whether our own voice is going out right now.
    pub fn transmitting(&self) -> bool {
        if self.mic_muted {
            return false;
        }
        if self.tone {
            return self
                .ptt
                .as_ref()
                .is_none_or(|m| m.pressed().load(Ordering::Relaxed));
        }
        let Some(capture) = &self.capture else {
            return false;
        };
        match &self.ptt {
            Some(monitor) => monitor.pressed().load(Ordering::Relaxed),
            None => capture.transmitting(),
        }
    }

    /// Reset the per-session counters when a new session starts, so the UI never
    /// shows counters accumulated across connections.
    pub fn reset_counters(&mut self) {
        self.rx_packets = 0;
        self.speaking.clear();
        self.last_publish = Instant::now();
    }
    pub fn stop(&mut self) {
        self.teardown_input();
        if let Some(playback) = self.playback.take() {
            playback.stop();
        }
        self.speaking.clear();
        self.pending_cue = None;
        self.switches = (false, false);
    }

    /// Snapshot of the counters for the UI, refreshed at most every 400 ms.
    pub fn stats_due(&mut self) -> bool {
        self.last_publish.elapsed() >= STATS_INTERVAL
    }

    pub fn mark_published(&mut self) {
        self.last_publish = Instant::now();
    }

    pub fn counters(&mut self) -> Counters {
        let now = Instant::now();
        self.speaking
            .retain(|_, at| now.duration_since(*at) < SPEAKING_HOLD);
        let mut speaking: Vec<u16> = self.speaking.keys().copied().collect();
        speaking.sort_unstable();
        Counters {
            rx_packets: self.rx_packets,
            ptt_down: self
                .ptt
                .as_ref()
                .map(|monitor| monitor.pressed().load(Ordering::Relaxed))
                .unwrap_or(false),
            speaking,
            transmitting: self.transmitting(),
            input_level_db: self.capture.as_ref().map(|c| c.level_db()),
            capture: self.capture.as_ref().map(|c| c.device_name.clone()),
            playback: self.playback.as_ref().and_then(|p| p.device_name()),
            playback_problem: self.playback.as_ref().and_then(|p| p.problem()),
            tone: self.tone,
            ptt_binding: self.ptt_binding.clone(),
            levels: self
                .playback
                .as_ref()
                .map(|p| p.peer_levels())
                .unwrap_or_default(),
        }
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Counters {
    pub rx_packets: u64,
    pub ptt_down: bool,
    pub speaking: Vec<u16>,
    pub transmitting: bool,
    pub input_level_db: Option<f32>,
    pub capture: Option<String>,
    pub playback: Option<String>,
    pub playback_problem: Option<&'static str>,
    pub tone: bool,
    pub ptt_binding: Option<String>,
    /// Voice level (RMS, 0..1) of each peer talking right now.
    pub levels: std::collections::HashMap<u16, f32>,
}

/// Spawn the synthetic tone generator; returns its stop flag and thread handle.
pub(crate) fn spawn_tone(
    sink: tokio::sync::mpsc::Sender<Vec<u8>>,
) -> Option<(Option<Arc<AtomicBool>>, std::thread::JoinHandle<()>)> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    let thread = std::thread::Builder::new()
        .name("ts6-bridge-tone".into())
        .spawn(move || {
            let mut encoder = match ts6_audio::VoiceEncoder::new(64_000) {
                Ok(encoder) => encoder,
                Err(error) => {
                    tracing::error!(%error, "cannot create the tone encoder");
                    return;
                }
            };
            let mut tone = ts6_audio::ToneSource::new(440.0, 0.1);
            // An absolute cadence reduces cumulative scheduling drift. Historical
            // measurements showed unexplained excess packets; this scheduling
            // choice alone does not establish their cause or resolution.
            let frame_duration = Duration::from_millis(20);
            let mut next_frame_at = std::time::Instant::now();
            while !stop_thread.load(Ordering::Relaxed) {
                let frame = tone.next_frame();
                if let Ok(encoded) = encoder.encode(&frame) {
                    if sink.try_send(encoded.to_vec()).is_err() {
                        // Session is not draining; skip this frame.
                    }
                }
                next_frame_at += frame_duration;
                let now = std::time::Instant::now();
                if next_frame_at > now {
                    std::thread::sleep(next_frame_at - now);
                } else {
                    // Fell behind (or the system clock jumped): resynchronise.
                    next_frame_at = now;
                }
            }
        })
        .ok()?;
    Some((Some(stop), thread))
}

/// Refresh the device lists.
pub fn device_lists() -> crate::protocol::DeviceLists {
    crate::protocol::DeviceLists {
        inputs: ts6_audio::devices::inputs()
            .into_iter()
            .map(Into::into)
            .collect(),
        outputs: ts6_audio::devices::outputs()
            .into_iter()
            .map(Into::into)
            .collect(),
    }
}

#[cfg(test)]
mod safety_tests {
    use super::*;

    #[test]
    fn our_own_switches_sound_once_per_change() {
        use ts6_audio::cues::Cue;
        let mut engine = AudioEngine::new();
        assert_eq!(engine.switch_cue(false, false), None);
        assert_eq!(engine.switch_cue(true, false), Some(Cue::Muted));
        assert_eq!(engine.switch_cue(true, true), Some(Cue::Deafened));
        assert_eq!(engine.switch_cue(true, false), Some(Cue::Undeafened));
        assert_eq!(engine.switch_cue(false, false), Some(Cue::Unmuted));
    }

    #[test]
    fn a_cue_before_playback_waits_for_it() {
        let mut engine = AudioEngine::new();
        engine.play_cue(ts6_audio::cues::Cue::Join);
        assert_eq!(engine.pending_cue, Some(ts6_audio::cues::Cue::Join));
        // Leaving the call drops a cue that never played.
        engine.stop();
        assert_eq!(engine.pending_cue, None);
    }

    fn playback_until(
        engine: &mut AudioEngine,
        output: Option<&str>,
        done: impl Fn(&Counters) -> bool,
    ) -> bool {
        // Invalid PTT keeps the microphone closed; only the output matters.
        engine.configure(&AudioConfig {
            enabled: true,
            ptt: Some("not-a-key".into()),
            output_device: output.map(Into::into),
            ..AudioConfig::default()
        });
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if done(&engine.counters()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn an_output_that_does_not_open_is_reported() {
        let mut engine = AudioEngine::new();
        // Without any output (a build machine) nothing opens either.
        assert!(playback_until(&mut engine, Some("no such output"), |c| {
            c.playback_problem
                == Some(match c.playback {
                    Some(_) => "other_device",
                    None => "unavailable",
                })
        }));
        if engine.counters().playback.is_some() {
            assert!(playback_until(&mut engine, None, |c| {
                c.playback.is_some() && c.playback_problem.is_none()
            }));
        }
        engine.stop();
    }

    /// Set `MIRAGE_BUSY_OUTPUT` to an output another program holds exclusively.
    #[test]
    #[ignore = "needs an output held by another program"]
    fn a_busy_output_falls_back_and_keeps_playing() {
        let busy = std::env::var("MIRAGE_BUSY_OUTPUT").unwrap();
        let mut engine = AudioEngine::new();
        assert!(playback_until(&mut engine, Some(&busy), |c| {
            c.playback_problem == Some("other_device")
        }));
        println!("playing on {:?}", engine.counters().playback);
        // Trying the busy output again must not interrupt the fallback.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            assert!(engine.counters().playback.is_some());
            std::thread::sleep(Duration::from_millis(20));
        }
        let played = engine.playback.as_ref().unwrap().frames_played();
        println!("frames played {played}");
        assert!(played > 300_000);
        engine.stop();
    }

    #[test]
    fn invalid_ptt_never_starts_a_transmitting_source() {
        let mut engine = AudioEngine::new();
        engine.mic_tx.try_send(vec![1, 2, 3]).unwrap();
        engine.configure(&AudioConfig {
            enabled: true,
            tone: true,
            ptt: Some("not-a-key".into()),
            ..AudioConfig::default()
        });
        let transmitting = engine.tone || engine.capture.is_some();
        let queued = engine.mic_rx.try_recv().is_ok();
        engine.stop();
        assert!(!transmitting, "invalid PTT must fail closed");
        assert!(!queued, "queued audio leaked after disabling PTT");
    }
}
