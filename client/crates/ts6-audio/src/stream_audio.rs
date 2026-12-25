//! Audio of a screen share being watched: Opus (stereo, 48 kHz) from the
//! stream's WebRTC audio track -> mono -> mixed into the playback callback next
//! to voice. Each stream watched at once has a process-wide sink of its own, with
//! its own volume and mute.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result};
use audiopus::coder::Decoder;
use audiopus::{Channels, SampleRate};

/// Playback starts once this much is queued (100 ms): what a packet may be late
/// without being heard. It grows on a path that proves worse than that.
const TARGET_MIN: usize = 4_800;
const TARGET_MAX: usize = 12_000;
/// Added to the target each time playback runs dry (40 ms), and taken back a
/// little at a time while it does not.
const TARGET_STEP: usize = 1_920;
/// Playback without a gap after which the target shrinks again (20 s).
const STEADY: usize = 960_000;
/// Past the target by this much (200 ms), the oldest sound is dropped at once.
const OVERFLOW: usize = 9_600;
/// Past the target by this much (60 ms), playback runs 0.4% faster until the
/// delay is back; the two sound cards' clocks differ, and bursts add up.
const SURPLUS: usize = 2_880;
/// Length of the fade when playback starts (5 ms), so it does not click.
const FADE: usize = 240;
/// Below this (40 ms) a missing packet is not waited for any longer.
const URGENT: usize = 1_920;
/// Packets held while an earlier one is missing (200 ms of sound).
const MAX_HELD: usize = 10;
/// Missing packets made up for by the decoder; a longer gap is skipped.
const MAX_CONCEALED: u16 = 5;

struct State {
    samples: VecDeque<f32>,
    playing: bool,
    /// How much is queued before playback starts.
    target: usize,
    /// Samples played since the last gap or change of the target.
    steady: usize,
    /// The least that was left queued in that time: what could be given up.
    spare: usize,
    /// Samples played since playback started, up to `FADE`.
    faded: usize,
    /// The last sample played, faded out when the queue runs dry.
    last: f32,
    /// For the log: times it ran dry, and samples dropped as too old.
    underruns: u32,
    dropped: usize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            samples: VecDeque::new(),
            playing: false,
            target: TARGET_MIN,
            steady: 0,
            spare: usize::MAX,
            faded: 0,
            last: 0.0,
            underruns: 0,
            dropped: 0,
        }
    }
}

/// Highest stream volume (200%).
pub const MAX_STREAM_VOLUME: f32 = 2.0;

/// Shared between the stream viewer (producer), the playback callback and the
/// window (volume and mute).
pub struct StreamAudio {
    state: Mutex<State>,
    /// `f32` bits: the callback must not lock to read the gain.
    volume: AtomicU32,
    muted: AtomicBool,
}

impl Default for StreamAudio {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            volume: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(false),
        }
    }
}

impl StreamAudio {
    /// Stream loudness, 1.0 unchanged; out-of-range and non-finite values are clamped.
    pub fn set_volume(&self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, MAX_STREAM_VOLUME)
        } else {
            1.0
        };
        self.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Queue decoded mono 48 kHz samples.
    pub fn push(&self, mono: &[f32]) {
        let mut state = self.state();
        state.samples.extend(mono);
        if state.samples.len() > state.target + OVERFLOW {
            let excess = state.samples.len() - state.target;
            state.samples.drain(..excess);
            state.dropped += excess;
        }
        if !state.playing && state.samples.len() >= state.target {
            state.playing = true;
            state.faded = 0;
        }
    }

    /// Forget everything queued (the stream ended or changed).
    pub fn clear(&self) {
        let mut state = self.state();
        state.samples.clear();
        state.playing = false;
        state.target = TARGET_MIN;
        state.steady = 0;
        state.spare = usize::MAX;
    }

    /// Whether what is queued will soon run out while playing.
    fn urgent(&self) -> bool {
        let state = self.state();
        state.playing && state.samples.len() <= URGENT
    }

    /// (times it ran dry, samples dropped, samples waiting, samples wanted)
    /// since the last call.
    pub fn take_stats(&self) -> (u32, usize, usize, usize) {
        let mut state = self.state();
        (
            std::mem::take(&mut state.underruns),
            std::mem::take(&mut state.dropped),
            state.samples.len(),
            state.target,
        )
    }

    /// Add queued audio to `mono`. Called from the audio callback; the lock is
    /// held for a copy of a few hundred samples at most, on either side.
    pub fn mix_into(&self, mono: &mut [f32]) {
        // Muted audio is still consumed, so unmuting does not replay old sound.
        let gain = if self.muted() { 0.0 } else { self.volume() };
        let mut state = self.state();
        let state = &mut *state;
        let mut filled = 0;
        if state.playing {
            let n = mono.len();
            let queued = state.samples.len();
            // One sample more or less per step, spread over it: too little to
            // hear, enough to follow the other clock.
            let take = if n >= 100 && queued > state.target + SURPLUS {
                n + 1
            } else if n >= 100 && queued < state.target / 2 {
                n - 1
            } else {
                n
            };
            if queued > take {
                for (i, out) in mono.iter_mut().enumerate() {
                    let at = i * take;
                    let (index, rest) = (at / n, (at % n) as f32 / n as f32);
                    let (a, b) = (state.samples[index], state.samples[index + 1]);
                    let fade = state.faded as f32 / FADE as f32;
                    state.faded = (state.faded + 1).min(FADE);
                    state.last = (a + (b - a) * rest) * fade;
                    *out += state.last * gain;
                }
                state.samples.drain(..take);
                state.steady += n;
                state.spare = state.spare.min(state.samples.len());
                if state.steady >= STEADY {
                    // Only what was never needed: a path that still stutters
                    // would run dry again every time.
                    if state.spare > TARGET_STEP {
                        state.target = (state.target - TARGET_STEP / 2).max(TARGET_MIN);
                    }
                    state.steady = 0;
                    state.spare = usize::MAX;
                }
                return;
            }
            // Dry: play the rest, wait for more, and ask for more than before.
            for (out, sample) in mono.iter_mut().zip(state.samples.drain(..)) {
                state.last = sample;
                *out += sample * gain;
                filled += 1;
            }
            state.playing = false;
            state.underruns += 1;
            state.steady = 0;
            state.spare = usize::MAX;
            state.target = (state.target + TARGET_STEP).min(TARGET_MAX);
        }
        for out in &mut mono[filled..] {
            if state.last.abs() < 1e-4 {
                state.last = 0.0;
                break;
            }
            state.last *= 0.97;
            *out += state.last * gain;
        }
    }
}

/// Puts a stream's sound packets back in order and decodes them into a sink.
/// A missing packet is waited for while there is sound left to play, as it may
/// only be late, and made up for by the decoder when there is not.
pub struct StreamReceiver {
    decoder: StreamDecoder,
    /// The next sequence number to play.
    next: Option<u16>,
    /// Packets that arrived ahead of `next`.
    held: Vec<(u16, Vec<u8>)>,
    /// For the log: packets made up for, that came too late (or twice), and
    /// that came out of order in time.
    pub concealed: u32,
    pub late: u32,
    pub reordered: u32,
}

impl StreamReceiver {
    pub fn new() -> Result<Self> {
        Ok(Self {
            decoder: StreamDecoder::new()?,
            next: None,
            held: Vec::new(),
            concealed: 0,
            late: 0,
            reordered: 0,
        })
    }

    /// Starts over at whatever packet comes next.
    pub fn reset(&mut self) {
        self.next = None;
        self.held.clear();
    }

    pub fn receive(&mut self, sequence: u16, payload: &[u8], sink: &StreamAudio) {
        let next = *self.next.get_or_insert(sequence);
        let ahead = sequence.wrapping_sub(next);
        let behind = next.wrapping_sub(sequence);
        if ahead != 0 && behind < 1_000 {
            self.late += 1;
            return;
        }
        if ahead >= 1_000 {
            // Not a gap: the sender started over.
            self.held.clear();
            self.next = Some(sequence);
        } else if self.held.iter().any(|(held, _)| *held == sequence) {
            self.late += 1;
            return;
        } else if ahead == 0 && !self.held.is_empty() {
            self.reordered += 1;
        }
        self.held.push((sequence, payload.to_vec()));
        self.release(sink);
    }

    /// Plays what is due. Also called when nothing arrived for a while, so a
    /// gap does not keep back what came after it.
    pub fn release(&mut self, sink: &StreamAudio) {
        while let Some(next) = self.next {
            if let Some(at) = self.held.iter().position(|(held, _)| *held == next) {
                let (_, payload) = self.held.swap_remove(at);
                if let Ok(pcm) = self.decoder.decode(Some(&payload)) {
                    sink.push(pcm);
                }
                self.next = Some(next.wrapping_add(1));
                continue;
            }
            let Some(missing) = self.held.iter().map(|(h, _)| h.wrapping_sub(next)).min() else {
                return;
            };
            if self.held.len() < MAX_HELD && !sink.urgent() {
                return;
            }
            if missing > MAX_CONCEALED {
                self.next = Some(next.wrapping_add(missing));
                continue;
            }
            if let Ok(pcm) = self.decoder.decode(None) {
                sink.push(pcm);
                self.concealed += 1;
            }
            self.next = Some(next.wrapping_add(1));
        }
    }
}

/// Streams that can be watched, and heard, at once.
pub const STREAM_SINKS: usize = 2;

/// Every stream sink, for the playback callback to mix.
pub fn stream_sinks() -> &'static [StreamAudio; STREAM_SINKS] {
    static SINKS: OnceLock<[StreamAudio; STREAM_SINKS]> = OnceLock::new();
    SINKS.get_or_init(Default::default)
}

/// The sink of the stream in `slot` (below `STREAM_SINKS`).
pub fn stream_audio(slot: usize) -> &'static StreamAudio {
    &stream_sinks()[slot]
}

/// Decodes the stream's stereo Opus to mono.
pub struct StreamDecoder {
    decoder: Decoder,
    pcm: Vec<f32>,
    mono: Vec<f32>,
}

impl StreamDecoder {
    pub fn new() -> Result<Self> {
        Ok(Self {
            decoder: Decoder::new(SampleRate::Hz48000, Channels::Stereo)
                .context("creating the stream opus decoder")?,
            // 120 ms of stereo, the longest Opus packet.
            pcm: vec![0.0; 5_760 * 2],
            mono: Vec::new(),
        })
    }

    /// Decode one RTP payload; `None` conceals one lost 20 ms packet.
    pub fn decode(&mut self, payload: Option<&[u8]>) -> Result<&[f32]> {
        let input = match payload {
            Some(bytes) => {
                Some(audiopus::packet::Packet::try_from(bytes).context("wrapping an opus packet")?)
            }
            None => None,
        };
        let request = if payload.is_none() {
            960 * 2
        } else {
            self.pcm.len()
        };
        let output = audiopus::MutSignals::try_from(&mut self.pcm[..request])
            .context("wrapping the pcm output buffer")?;
        let frames = self
            .decoder
            .decode_float(input, output, false)
            .context("decoding stream audio")?;
        self.mono.clear();
        self.mono.extend(
            self.pcm[..frames * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| (pair[0] + pair[1]) * 0.5),
        );
        Ok(&self.mono)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Past the fade at the start.
    fn started(level: f32) -> StreamAudio {
        let sink = StreamAudio::default();
        sink.push(&vec![level; TARGET_MIN + 960]);
        sink.mix_into(&mut [0.0; FADE]);
        sink
    }

    #[test]
    fn plays_once_the_target_is_queued() {
        let sink = StreamAudio::default();
        let mut out = [0.0; 480];
        sink.push(&[0.5; TARGET_MIN - 1]);
        sink.mix_into(&mut out);
        assert_eq!(out, [0.0; 480], "still filling");
        sink.push(&[0.5; 10]);
        sink.mix_into(&mut out);
        assert!(out[0].abs() < 0.01, "fades in");
        assert_eq!(out[479], 0.5);

        sink.clear();
        let mut after = [0.0; 480];
        sink.mix_into(&mut after);
        assert!(after[479].abs() < 1e-3, "a cleared sink fades to nothing");
    }

    /// 60 ms late every second: it runs dry once, then rides it out.
    #[test]
    fn a_path_that_stutters_is_heard_without_gaps() {
        let sink = StreamAudio::default();
        let (mut due, mut gaps) = (0u32, Vec::new());
        for ms in (0..30_000u32).step_by(5) {
            // A frame each 20 ms; for 180 ms of every second none get through.
            if ms % 1_000 >= 180 {
                while due * 20 <= ms {
                    sink.push(&[0.5; 960]);
                    due += 1;
                }
            }
            sink.mix_into(&mut [0.0; 240]);
            let (dry, ..) = sink.take_stats();
            if dry > 0 {
                gaps.push(ms);
            }
        }
        assert!(gaps.len() <= 4, "{gaps:?}");
        assert!(gaps.last().is_none_or(|at| *at < 6_000), "{gaps:?}");
    }

    #[test]
    fn a_surplus_is_played_off_without_dropping() {
        let sink = StreamAudio::default();
        sink.push(&vec![0.5; TARGET_MIN + SURPLUS + 2_000]);
        // 60 s of a steady stream: what came too early is gone at the end.
        for _ in 0..3_000 {
            sink.push(&[0.5; 960]);
            for _ in 0..4 {
                let mut out = [0.0; 240];
                sink.mix_into(&mut out);
                assert!(out[239] > 0.0);
            }
        }
        let (dry, dropped, queued, target) = sink.take_stats();
        assert_eq!((dry, dropped), (0, 0));
        assert!(queued <= target + SURPLUS, "{queued}");
    }

    #[test]
    fn volume_and_mute_scale_the_stream() {
        let sink = started(0.25);
        let mut out = [0.0; 2];
        sink.set_volume(2.0);
        sink.mix_into(&mut out);
        assert_eq!(out, [0.5; 2]);
        sink.set_muted(true);
        let mut muted = [0.0; 2];
        sink.mix_into(&mut muted);
        assert_eq!(muted, [0.0; 2]);
        sink.set_muted(false);
        sink.set_volume(f32::NAN);
        assert_eq!(sink.volume(), 1.0);
        sink.set_volume(9.0);
        assert_eq!(sink.volume(), MAX_STREAM_VOLUME);
        let mut back = [0.0; 2];
        sink.mix_into(&mut back);
        assert_eq!(back, [0.5; 2], "unmuting plays the current audio");
    }

    #[test]
    fn queue_is_bounded() {
        let sink = StreamAudio::default();
        for _ in 0..100 {
            sink.push(&[0.1; 960]);
            assert!(sink.state().samples.len() <= TARGET_MIN + OVERFLOW);
        }
    }

    /// One 20 ms packet of a tone, as a sender would make it.
    fn packets(count: usize) -> Vec<Vec<u8>> {
        let mut encoder = crate::SoundEncoder::new(128_000).unwrap();
        let pcm: Vec<f32> = (0..960)
            .flat_map(|i| {
                let v = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
                [v, v]
            })
            .collect();
        (0..count)
            .map(|_| encoder.encode(&pcm).unwrap().to_vec())
            .collect()
    }

    #[test]
    fn swapped_and_repeated_packets_lose_nothing() {
        let (sink, packets) = (StreamAudio::default(), packets(8));
        let mut receiver = StreamReceiver::new().unwrap();
        // Across the wrap of the sequence number.
        for i in [0u16, 1, 3, 2, 2, 4, 6, 5, 7] {
            let sequence = 65_533u16.wrapping_add(i);
            receiver.receive(sequence, &packets[usize::from(i)], &sink);
        }
        assert_eq!(sink.state().samples.len(), 8 * 960);
        assert_eq!(
            (receiver.concealed, receiver.late, receiver.reordered),
            (0, 1, 2)
        );
    }

    #[test]
    fn a_lost_packet_is_made_up_for_once_sound_runs_short() {
        let (sink, packets) = (StreamAudio::default(), packets(12));
        let mut receiver = StreamReceiver::new().unwrap();
        for i in (0u16..8).filter(|i| *i != 6) {
            receiver.receive(i, &packets[usize::from(i)], &sink);
        }
        assert_eq!(sink.state().samples.len(), 6 * 960, "waiting for number 6");
        while !sink.urgent() {
            sink.mix_into(&mut [0.0; 240]);
        }
        receiver.release(&sink);
        assert_eq!(receiver.concealed, 1);
        assert!(!sink.urgent(), "what was held is queued");
        receiver.receive(6, &packets[6], &sink);
        assert_eq!(receiver.late, 1);
    }

    #[test]
    fn stereo_opus_comes_out_mono() {
        let encoder = audiopus::coder::Encoder::new(
            SampleRate::Hz48000,
            Channels::Stereo,
            audiopus::Application::Audio,
        )
        .unwrap();
        // 20 ms of a 440 Hz tone, identical on both channels.
        let pcm: Vec<f32> = (0..960)
            .flat_map(|i| {
                let v = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
                [v, v]
            })
            .collect();
        let mut packet = [0u8; 1275];
        let mut decoder = StreamDecoder::new().unwrap();
        let mut peak = 0.0f32;
        for _ in 0..5 {
            let len = encoder.encode_float(&pcm, &mut packet).unwrap();
            peak = peak.max(
                decoder
                    .decode(Some(&packet[..len]))
                    .unwrap()
                    .iter()
                    .fold(0.0, |m, s| m.max(s.abs())),
            );
        }
        assert!(peak > 0.3, "decoded tone peak {peak}");
        assert_eq!(decoder.decode(None).unwrap().len(), 960);
    }
}
