//! System audio of a share: everything the computer plays except Mirage itself
//! for a screen, only the window's program for a window. It is captured through WASAPI process loopback. The share worker encodes
//! it and sends it on the stream's own WebRTC audio track, which is where the
//! official TS6 client sends and expects stream sound (its shares arrive with
//! about 50 Opus packets a second on that track). It never touches the voice.
//!
//! Mirage's own process tree is excluded: otherwise the voices of the call,
//! played by Mirage, would be captured and sent back to the viewers.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Older audio is dropped past this (200 ms of stereo): a stalled sender must
/// not turn into a growing delay behind the picture.
const MAX_QUEUED: usize = 19_200;

/// Interleaved stereo 48 kHz samples captured from the system, waiting for the
/// share worker. One process-wide queue: only one share exists at a time.
#[derive(Default)]
pub struct SystemAudio {
    samples: Mutex<VecDeque<f32>>,
    on: AtomicBool,
    /// Samples dropped because the sender fell behind.
    dropped: AtomicU64,
}

impl SystemAudio {
    /// Whether a capture is feeding the queue.
    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    pub fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            self.clear();
        }
    }

    /// Interleaved stereo.
    pub fn push(&self, interleaved: &[f32]) {
        let mut samples = self.samples.lock().unwrap_or_else(|p| p.into_inner());
        samples.extend(interleaved);
        // Whole frames only, so left and right never swap.
        let excess = samples.len().saturating_sub(MAX_QUEUED) & !1;
        samples.drain(..excess);
        self.dropped.fetch_add(excess as u64, Ordering::Relaxed);
    }

    /// (samples waiting, samples dropped since the last call), for the log.
    pub fn take_stats(&self) -> (usize, u64) {
        let queued = self.samples.lock().unwrap_or_else(|p| p.into_inner()).len();
        (queued, self.dropped.swap(0, Ordering::Relaxed))
    }

    pub fn clear(&self) {
        self.samples
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }

    /// Fills `out` only when that much is queued, so every encoded frame is
    /// real sound; false leaves `out` untouched.
    pub fn take_frame(&self, out: &mut [f32]) -> bool {
        let mut samples = self.samples.lock().unwrap_or_else(|p| p.into_inner());
        let wanted = out.len();
        if samples.len() < wanted {
            return false;
        }
        for (slot, sample) in out.iter_mut().zip(samples.drain(..wanted)) {
            *slot = sample;
        }
        true
    }
}

/// The process-wide queue.
pub fn system_audio() -> &'static SystemAudio {
    static QUEUE: OnceLock<SystemAudio> = OnceLock::new();
    QUEUE.get_or_init(SystemAudio::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_whole_and_the_queue_is_bounded() {
        let queue = SystemAudio::default();
        queue.push(&[0.5, -0.5, 0.25]);
        let mut out = [1.0; 4];
        assert!(!queue.take_frame(&mut out), "not a whole frame yet");
        assert_eq!(out, [1.0; 4]);
        queue.push(&[-0.25]);
        assert!(queue.take_frame(&mut out));
        assert_eq!(out, [0.5, -0.5, 0.25, -0.25]);
        queue.push(&vec![0.1; MAX_QUEUED * 2 + 1]);
        assert!(queue.samples.lock().unwrap().len() <= MAX_QUEUED + 1);
        queue.set_on(false);
        assert!(!queue.take_frame(&mut out));
    }
}
