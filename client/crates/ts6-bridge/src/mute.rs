//! The microphone and speaker switches: what was last asked for, what the server
//! accepted, and telling it without tripping its flood protection. Clicking
//! quickly therefore sends the final state, not every step in between.

use std::time::{Duration, Instant};

/// Least time between two switch updates sent to the server.
const SPACING: Duration = Duration::from_millis(500);
/// A refused update is repeated this many times, waiting twice as long each.
const RETRIES: u32 = 5;

/// Each pair is (microphone muted, sound muted).
#[derive(Default)]
pub(crate) struct MuteSync {
    wanted: (bool, bool),
    accepted: (bool, bool),
    sent_at: Option<Instant>,
    refusals: u32,
}

impl MuteSync {
    pub fn wanted(&self) -> (bool, bool) {
        self.wanted
    }

    pub fn want(&mut self, input: bool, output: bool) {
        self.wanted = (input, output);
        self.refusals = 0;
    }

    /// The microphone stays closed until both what we want and what the server
    /// accepted say it is open.
    pub fn mic_closed(&self) -> bool {
        self.wanted.0 || self.accepted.0
    }

    /// A new connection starts with both switches open on the server.
    pub fn new_session(&mut self) {
        self.accepted = (false, false);
        self.sent_at = None;
        self.refusals = 0;
    }

    /// The switches to send now, when an update is due.
    pub fn due(&self, now: Instant) -> Option<(bool, bool)> {
        if self.wanted == self.accepted || self.refusals > RETRIES {
            return None;
        }
        let wait = SPACING * 2u32.pow(self.refusals);
        if self
            .sent_at
            .is_some_and(|at| now.saturating_duration_since(at) < wait)
        {
            return None;
        }
        Some(self.wanted)
    }

    pub fn accept(&mut self, switches: (bool, bool), now: Instant) {
        self.accepted = switches;
        self.sent_at = Some(now);
        self.refusals = 0;
    }

    /// Notes a refused update. When it was the last try, returns what the
    /// switches settle on, for the frontend to show.
    pub fn refuse(&mut self, now: Instant) -> Option<(bool, bool)> {
        self.refusals += 1;
        self.sent_at = Some(now);
        if self.refusals <= RETRIES {
            return None;
        }
        // The quieter of the two: never open a microphone the user closed.
        self.wanted = (
            self.wanted.0 || self.accepted.0,
            self.wanted.1 || self.accepted.1,
        );
        Some(self.wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_clicks_send_only_the_final_state() {
        let start = Instant::now();
        let mut sync = MuteSync::default();
        sync.want(true, false);
        assert_eq!(sync.due(start), Some((true, false)));
        sync.accept((true, false), start);

        sync.want(false, false);
        sync.want(true, false);
        sync.want(false, false);
        assert_eq!(sync.due(start + SPACING / 2), None, "too soon");
        assert!(sync.mic_closed(), "the server still has it muted");
        assert_eq!(sync.due(start + SPACING), Some((false, false)));
        sync.accept((false, false), start + SPACING);
        assert!(!sync.mic_closed());

        // Back where the server already is: nothing to send.
        sync.want(true, false);
        sync.want(false, false);
        assert_eq!(sync.due(start + SPACING * 4), None);
    }

    #[test]
    fn muting_closes_the_microphone_before_the_server_answers() {
        let mut sync = MuteSync::default();
        sync.want(true, false);
        assert!(sync.mic_closed());
    }

    #[test]
    fn refusals_back_off_and_never_open_a_closed_microphone() {
        let mut now = Instant::now();
        let mut sync = MuteSync::default();
        sync.want(true, false);
        let mut settled = None;
        for attempt in 0..=RETRIES {
            now += SPACING * 2u32.pow(attempt);
            assert_eq!(sync.due(now), Some((true, false)), "attempt {attempt}");
            settled = sync.refuse(now);
        }
        assert_eq!(settled, Some((true, false)));
        assert!(sync.mic_closed());
        assert_eq!(sync.due(now + SPACING * 1000), None);
    }

    #[test]
    fn a_refused_unmute_settles_as_muted() {
        let mut now = Instant::now();
        let mut sync = MuteSync::default();
        sync.want(true, false);
        sync.accept((true, false), now);
        sync.want(false, false);
        let mut settled = None;
        for attempt in 0..=RETRIES {
            now += SPACING * 2u32.pow(attempt);
            settled = sync.refuse(now);
        }
        assert_eq!(settled, Some((true, false)));
        assert!(sync.mic_closed());
    }

    #[test]
    fn a_new_connection_is_told_again() {
        let now = Instant::now();
        let mut sync = MuteSync::default();
        sync.want(true, true);
        sync.accept((true, true), now);
        sync.new_session();
        assert_eq!(sync.due(now), Some((true, true)));
    }
}
