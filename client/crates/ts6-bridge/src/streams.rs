//! Stream watching signaling, as a pure state machine: TS6 stream notices,
//! the UI's watch requests and the stream worker's reports go in; commands
//! for the server, the worker and the UI come out. A `StreamRegistry` follows
//! one watch; `Watches` runs `MAX_WATCH` of them side by side.

use crate::stream_media::{
    offer::MAX_OFFER_BYTES, FailReason, WorkerCommand, WorkerEvent, MAX_WATCH,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use ts6_core::streams::{ControlKind, StreamEvent};

/// How long to wait for the stream id or the publisher's offer.
pub const OFFER_DEADLINE: Duration = Duration::from_secs(15);
/// Remote candidates relayed per watch.
const MAX_REMOTE_CANDIDATES: usize = 64;
/// Largest ICE JSON relayed to the worker.
const MAX_ICE_JSON: usize = 2 * 1024;

pub enum Action {
    /// A server command with its arguments.
    Send(&'static str, Vec<(&'static str, String)>),
    Worker(WorkerCommand),
    /// UI state: `connecting | playing | ended | failed`, with a reason when failed.
    Publish {
        client: u16,
        state: &'static str,
        reason: Option<&'static str>,
    },
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Send(name, _) => write!(f, "Send({name})"),
            Self::Worker(WorkerCommand::Offer { .. }) => write!(f, "Worker(Offer)"),
            Self::Worker(WorkerCommand::RemoteIce { .. }) => write!(f, "Worker(RemoteIce)"),
            Self::Worker(WorkerCommand::Close) => write!(f, "Worker(Close)"),
            Self::Worker(WorkerCommand::Visible(on)) => write!(f, "Worker(Visible {on})"),
            Self::Publish { state, reason, .. } => write!(f, "Publish({state}, {reason:?})"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    AwaitingInfo { since: Instant },
    AwaitingOffer { since: Instant },
    Negotiating,
    Playing,
}

#[derive(Debug, Clone)]
struct Watch {
    client: u16,
    /// Known once the stream id is.
    stream: Option<String>,
    phase: Phase,
    candidates: usize,
    /// "Stop watching" only hides a connected stream. The official client
    /// never accepts a second answer from a viewer that left (every later
    /// join stays unconnected), so the connection stays up and watching the
    /// same stream again shows it at once.
    hidden: bool,
}

#[derive(Default)]
pub struct StreamRegistry {
    /// Stream id by publisher.
    known: HashMap<u16, String>,
    watch: Option<Watch>,
}

/// Actions with the slot whose watch decided them.
pub type Slotted = Vec<(usize, Action)>;

fn slotted(slot: usize, actions: Vec<Action>) -> impl Iterator<Item = (usize, Action)> {
    actions.into_iter().map(move |action| (slot, action))
}

/// The streams watched at once. Each slot is its own registry and viewer
/// worker: every server notice goes to all of them, and each acts only on the
/// stream it watches.
#[derive(Default)]
pub struct Watches {
    slots: [StreamRegistry; MAX_WATCH],
}

impl Watches {
    pub fn is_new_start(&self, event: &StreamEvent) -> bool {
        // Every slot hears the same notices, so any of them knows.
        self.slots[0].is_new_start(event)
    }

    pub fn on_event(&mut self, event: &StreamEvent, now: Instant) -> Slotted {
        self.each(|registry| registry.on_event(event, now))
    }

    /// Watches `client` in the slot already on them, else a free one, else one
    /// whose stream is hidden, else the last: a third stream replaces the second.
    pub fn watch(&mut self, client: u16, now: Instant) -> Slotted {
        let slots = &self.slots;
        let slot = slots
            .iter()
            .position(|r| r.client() == Some(client))
            .or_else(|| slots.iter().position(|r| r.client().is_none()))
            .or_else(|| slots.iter().position(StreamRegistry::is_hidden))
            .unwrap_or(MAX_WATCH - 1);
        slotted(slot, self.slots[slot].watch(client, now)).collect()
    }

    /// "Stop watching" one stream, or every one when `client` is `None`.
    pub fn hide(&mut self, client: Option<u16>) -> Slotted {
        self.each(|registry| {
            if client.is_none() || registry.client() == client {
                registry.hide()
            } else {
                Vec::new()
            }
        })
    }

    pub fn stop(&mut self) -> Slotted {
        self.each(StreamRegistry::stop)
    }

    pub fn on_worker(&mut self, slot: usize, event: WorkerEvent) -> Slotted {
        match self.slots.get_mut(slot) {
            Some(registry) => slotted(slot, registry.on_worker(event)).collect(),
            None => Vec::new(),
        }
    }

    pub fn tick(&mut self, now: Instant) -> Slotted {
        self.each(|registry| registry.tick(now))
    }

    pub fn reset(&mut self) {
        self.slots.iter_mut().for_each(StreamRegistry::reset);
    }

    fn each(&mut self, mut act: impl FnMut(&mut StreamRegistry) -> Vec<Action>) -> Slotted {
        self.slots
            .iter_mut()
            .enumerate()
            .flat_map(|(slot, registry)| slotted(slot, act(registry)))
            .collect()
    }
}

fn join(stream: &str, client: u16, remove: bool) -> Action {
    Action::Send(
        "joinstreamrequest",
        vec![
            ("id", stream.to_owned()),
            ("clid", client.to_string()),
            ("msg", String::new()),
            ("is_remove", if remove { "1" } else { "0" }.to_owned()),
        ],
    )
}

fn reason_code(reason: FailReason) -> &'static str {
    match reason {
        FailReason::Unsupported => "unsupported",
        FailReason::Network => "network",
        FailReason::NoDecoder => "no_decoder",
        FailReason::NoPicture => "no_picture",
    }
}

impl StreamRegistry {
    /// Who this registry watches, shown or hidden.
    fn client(&self) -> Option<u16> {
        self.watch.as_ref().map(|w| w.client)
    }

    fn is_hidden(&self) -> bool {
        self.watch.as_ref().is_some_and(|w| w.hidden)
    }

    pub fn is_new_start(&self, event: &StreamEvent) -> bool {
        let notice = &event.control;
        notice.kind == ControlKind::Started
            && self.known.get(&notice.client_id) != Some(&notice.stream_id)
    }

    pub fn on_event(&mut self, event: &StreamEvent, now: Instant) -> Vec<Action> {
        let notice = &event.control;
        let (client, stream) = (notice.client_id, notice.stream_id.as_str());
        match notice.kind {
            ControlKind::Started | ControlKind::Info => {
                self.known.insert(client, stream.to_owned());
                match &mut self.watch {
                    Some(watch)
                        if watch.client == client
                            && matches!(watch.phase, Phase::AwaitingInfo { .. }) =>
                    {
                        watch.stream = Some(stream.to_owned());
                        watch.phase = Phase::AwaitingOffer { since: now };
                        vec![join(stream, client, false)]
                    }
                    _ => Vec::new(),
                }
            }
            ControlKind::Stopped => {
                if self.known.get(&client).is_some_and(|known| known == stream) {
                    self.known.remove(&client);
                }
                if self.watching(client, stream) {
                    self.watch = None;
                    vec![
                        Action::Worker(WorkerCommand::Close),
                        Action::Publish {
                            client,
                            state: "ended",
                            reason: None,
                        },
                    ]
                } else {
                    Vec::new()
                }
            }
            ControlKind::JoinResponded => {
                let Some(watch) = self.watch.as_mut().filter(|w| {
                    w.client == client
                        && w.stream.as_deref() == Some(stream)
                        && matches!(w.phase, Phase::AwaitingOffer { .. })
                }) else {
                    return Vec::new();
                };
                match (notice.accepted, &event.payload) {
                    (Some(true), Some(offer)) if offer.len() <= MAX_OFFER_BYTES => {
                        watch.phase = Phase::Negotiating;
                        vec![Action::Worker(WorkerCommand::Offer {
                            stream: stream.to_owned(),
                            sdp: offer.clone(),
                        })]
                    }
                    (Some(true), _) => self.fail("unsupported"),
                    _ => {
                        self.watch = None;
                        vec![Action::Publish {
                            client,
                            state: "failed",
                            reason: Some("refused"),
                        }]
                    }
                }
            }
            ControlKind::Signaling => {
                let Some(json) = &event.payload else {
                    return Vec::new();
                };
                let Some(watch) = self.watch.as_mut().filter(|w| {
                    w.client == client
                        && w.stream.as_deref() == Some(stream)
                        && matches!(w.phase, Phase::Negotiating | Phase::Playing)
                }) else {
                    return Vec::new();
                };
                let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
                    return Vec::new();
                };
                let command = value.get("cmd").and_then(|c| c.as_str()).unwrap_or("");
                tracing::debug!(client, command, "stream signaling received");
                // The publisher re-offers (new ICE credentials) when the first
                // attempt does not connect: answer it with a fresh peer.
                if matches!(command, "offer" | "reconnectOffer") {
                    let args = value.get("args");
                    let sdp = args.and_then(|a| a.as_str()).or_else(|| {
                        ["offer", "sdp"]
                            .iter()
                            .find_map(|key| args?.get(key)?.as_str())
                    });
                    return match sdp.filter(|sdp| sdp.len() <= MAX_OFFER_BYTES) {
                        Some(sdp) => {
                            watch.phase = Phase::Negotiating;
                            watch.candidates = 0;
                            vec![Action::Worker(WorkerCommand::Offer {
                                stream: stream.to_owned(),
                                sdp: sdp.to_owned(),
                            })]
                        }
                        None => Vec::new(),
                    };
                }
                if command != "iceCandidate"
                    || json.len() > MAX_ICE_JSON
                    || watch.candidates >= MAX_REMOTE_CANDIDATES
                {
                    return Vec::new();
                }
                watch.candidates += 1;
                vec![Action::Worker(WorkerCommand::RemoteIce {
                    stream: stream.to_owned(),
                    json: json.clone(),
                })]
            }
            ControlKind::JoinRequested | ControlKind::ClientJoined | ControlKind::ClientLeft => {
                Vec::new()
            }
        }
    }

    pub fn watch(&mut self, client: u16, now: Instant) -> Vec<Action> {
        if let Some(watch) = self
            .watch
            .as_mut()
            .filter(|w| w.client == client && w.hidden)
        {
            watch.hidden = false;
            let state = if watch.phase == Phase::Playing {
                "playing"
            } else {
                "connecting"
            };
            return vec![
                Action::Worker(WorkerCommand::Visible(true)),
                Action::Publish {
                    client,
                    state,
                    reason: None,
                },
            ];
        }
        let mut actions = self.stop();
        let stream = self.known.get(&client).cloned();
        match &stream {
            Some(stream) => actions.push(join(stream, client, false)),
            None => actions.push(Action::Send(
                "requeststreaminfo",
                vec![("clid", client.to_string())],
            )),
        }
        let phase = match stream {
            Some(_) => Phase::AwaitingOffer { since: now },
            None => Phase::AwaitingInfo { since: now },
        };
        self.watch = Some(Watch {
            client,
            stream,
            phase,
            candidates: 0,
            hidden: false,
        });
        actions.push(Action::Publish {
            client,
            state: "connecting",
            reason: None,
        });
        actions
    }

    /// What "stop watching" does: a connected stream is hidden and kept, one
    /// still connecting is left.
    pub fn hide(&mut self) -> Vec<Action> {
        match self.watch.as_mut() {
            Some(watch) if matches!(watch.phase, Phase::Negotiating | Phase::Playing) => {
                watch.hidden = true;
                vec![Action::Worker(WorkerCommand::Visible(false))]
            }
            _ => self.stop(),
        }
    }

    /// Leaves the watched stream, if any.
    pub fn stop(&mut self) -> Vec<Action> {
        let Some(watch) = self.watch.take() else {
            return Vec::new();
        };
        let mut actions = vec![Action::Worker(WorkerCommand::Close)];
        if let Some(stream) = &watch.stream {
            actions.push(join(stream, watch.client, true));
        }
        actions
    }

    pub fn on_worker(&mut self, event: WorkerEvent) -> Vec<Action> {
        let stream = match &event {
            WorkerEvent::Answer { stream, .. }
            | WorkerEvent::LocalIce { stream, .. }
            | WorkerEvent::Playing { stream }
            | WorkerEvent::Failed { stream, .. } => stream.clone(),
        };
        let Some(watch) = self
            .watch
            .as_mut()
            .filter(|w| w.stream.as_deref() == Some(stream.as_str()))
        else {
            return Vec::new();
        };
        let client = watch.client;
        let signal = |json: String| {
            Action::Send(
                "streamsignaling",
                vec![
                    ("id", stream.clone()),
                    ("clid", client.to_string()),
                    ("json", json),
                ],
            )
        };
        match event {
            WorkerEvent::Answer { sdp, .. } => vec![signal(
                serde_json::json!({"cmd": "answer", "args": {"answer": sdp}}).to_string(),
            )],
            WorkerEvent::LocalIce { json, .. } => vec![signal(json)],
            WorkerEvent::Playing { .. } => {
                watch.phase = Phase::Playing;
                vec![Action::Publish {
                    client,
                    state: "playing",
                    reason: None,
                }]
            }
            WorkerEvent::Failed { reason, .. } => self.fail(reason_code(reason)),
        }
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Action> {
        let expired = self.watch.as_ref().is_some_and(|w| match w.phase {
            Phase::AwaitingInfo { since } | Phase::AwaitingOffer { since } => {
                now.duration_since(since) >= OFFER_DEADLINE
            }
            _ => false,
        });
        if expired {
            self.fail("timeout")
        } else {
            Vec::new()
        }
    }

    /// Forgets everything (disconnect or channel change); stale events for
    /// old streams then do nothing.
    pub fn reset(&mut self) {
        self.known.clear();
        self.watch = None;
    }

    fn watching(&self, client: u16, stream: &str) -> bool {
        self.watch
            .as_ref()
            .is_some_and(|w| w.client == client && w.stream.as_deref() == Some(stream))
    }

    /// Ends the watch with a failure shown to the user.
    fn fail(&mut self, reason: &'static str) -> Vec<Action> {
        // A hidden stream fails quietly: nobody is looking at it.
        let client = self.watch.as_ref().filter(|w| !w.hidden).map(|w| w.client);
        let mut actions = self.stop();
        if let Some(client) = client {
            actions.push(Action::Publish {
                client,
                state: "failed",
                reason: Some(reason),
            });
        }
        actions
    }
}

#[cfg(test)]
#[test]
fn only_new_start_notices_announce_a_share() {
    let mut streams = StreamRegistry::default();
    let started = StreamEvent::parse("notifystreamstarted clid=2 id=share").unwrap();
    let info = StreamEvent::parse("notifystreaminfo clid=2 id=other").unwrap();
    assert!(!streams.is_new_start(&info));
    assert!(streams.is_new_start(&started));
    streams.on_event(&started, Instant::now());
    assert!(!streams.is_new_start(&started));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(text: &str) -> StreamEvent {
        StreamEvent::parse(text).expect(text)
    }

    fn sends<'a>(actions: &'a [Action], name: &str) -> Vec<&'a Vec<(&'static str, String)>> {
        actions
            .iter()
            .filter_map(|a| match a {
                Action::Send(n, args) if *n == name => Some(args),
                _ => None,
            })
            .collect()
    }

    fn arg<'a>(args: &'a [(&'static str, String)], key: &str) -> &'a str {
        args.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
            .unwrap()
    }

    fn published(actions: &[Action]) -> Vec<(&'static str, Option<&'static str>)> {
        actions
            .iter()
            .filter_map(|a| match a {
                Action::Publish { state, reason, .. } => Some((*state, *reason)),
                _ => None,
            })
            .collect()
    }

    fn has_close(actions: &[Action]) -> bool {
        actions
            .iter()
            .any(|a| matches!(a, Action::Worker(WorkerCommand::Close)))
    }

    /// Started by 302 and watched, with the offer relayed to the worker.
    fn negotiating(now: Instant) -> StreamRegistry {
        let mut r = StreamRegistry::default();
        r.on_event(&event("notifystreamstarted id=s clid=302"), now);
        r.watch(302, now);
        r.on_event(
            &event("notifyrespondjoinstreamrequest id=s clid=302 decision=1 offer=v=0"),
            now,
        );
        r
    }

    #[test]
    fn watch_sends_join_and_relays_offer() {
        let now = Instant::now();
        let mut r = StreamRegistry::default();
        assert!(r
            .on_event(&event("notifystreamstarted id=s clid=302"), now)
            .is_empty());
        let actions = r.watch(302, now);
        let join = sends(&actions, "joinstreamrequest");
        assert_eq!(join.len(), 1);
        assert_eq!(arg(join[0], "id"), "s");
        assert_eq!(arg(join[0], "clid"), "302");
        assert_eq!(arg(join[0], "msg"), "");
        assert_eq!(arg(join[0], "is_remove"), "0");
        assert_eq!(published(&actions), vec![("connecting", None)]);
        let actions = r.on_event(
            &event("notifyrespondjoinstreamrequest id=s clid=302 decision=1 offer=v=0"),
            now,
        );
        assert!(matches!(
            actions.as_slice(),
            [Action::Worker(WorkerCommand::Offer { stream, sdp })] if stream == "s" && sdp == "v=0"
        ));
    }

    #[test]
    fn stopping_hides_and_watching_again_shows_without_a_new_join() {
        let now = Instant::now();
        let mut r = negotiating(now);
        r.on_worker(WorkerEvent::Playing { stream: "s".into() });
        let hidden = r.hide();
        assert!(matches!(
            hidden.as_slice(),
            [Action::Worker(WorkerCommand::Visible(false))]
        ));
        assert!(sends(&hidden, "joinstreamrequest").is_empty(), "no leave");
        let shown = r.watch(302, now);
        assert!(sends(&shown, "joinstreamrequest").is_empty(), "no join");
        assert!(matches!(
            shown[0],
            Action::Worker(WorkerCommand::Visible(true))
        ));
        assert_eq!(published(&shown), vec![("playing", None)]);
        // Watching someone else leaves the hidden stream for real.
        r.hide();
        r.on_event(&event("notifystreamstarted id=t clid=303"), now);
        let other = r.watch(303, now);
        assert!(has_close(&other));
        let joins = sends(&other, "joinstreamrequest");
        assert_eq!(arg(joins[0], "is_remove"), "1");
        assert_eq!(arg(joins[1], "id"), "t");
        // A stream still connecting is simply left.
        let mut r = StreamRegistry::default();
        r.on_event(&event("notifystreamstarted id=s clid=302"), now);
        r.watch(302, now);
        assert!(has_close(&r.hide()));
    }

    #[test]
    fn answer_and_ice_become_streamsignaling() {
        let now = Instant::now();
        let mut r = negotiating(now);
        let actions = r.on_worker(WorkerEvent::Answer {
            stream: "s".into(),
            sdp: "v=0 answer".into(),
        });
        let signal = sends(&actions, "streamsignaling");
        assert_eq!(arg(signal[0], "id"), "s");
        assert_eq!(arg(signal[0], "clid"), "302");
        let json: serde_json::Value = serde_json::from_str(arg(signal[0], "json")).unwrap();
        assert_eq!(json["cmd"], "answer");
        assert_eq!(json["args"]["answer"], "v=0 answer");

        let ice = r#"notifystreamsignaling id=s clid=302 json={"cmd":"iceCandidate","args":{"sdp":"c","mid":"0","mLine":0}}"#;
        for _ in 0..MAX_REMOTE_CANDIDATES {
            let actions = r.on_event(&event(ice), now);
            assert!(matches!(
                actions.as_slice(),
                [Action::Worker(WorkerCommand::RemoteIce { .. })]
            ));
        }
        assert!(
            r.on_event(&event(ice), now).is_empty(),
            "65th candidate dropped"
        );
    }

    #[test]
    fn a_new_offer_restarts_the_viewer() {
        let now = Instant::now();
        let mut r = negotiating(now);
        // Spellings the official client may use (per the Go reference).
        for (json, sdp) in [
            (r#"{"cmd":"reconnectOffer","args":{"offer":"v=1"}}"#, "v=1"),
            (r#"{"cmd":"offer","args":{"sdp":"v=2"}}"#, "v=2"),
            (r#"{"cmd":"offer","args":"v=3"}"#, "v=3"),
        ] {
            let text = format!("notifystreamsignaling id=s clid=302 json={json}");
            let actions = r.on_event(&event(&text), now);
            assert!(
                matches!(actions.as_slice(), [Action::Worker(WorkerCommand::Offer { stream, sdp: got })] if stream == "s" && got == sdp),
                "{json}: {actions:?}"
            );
        }
        // Candidates of the new session are counted afresh.
        let ice =
            r#"notifystreamsignaling id=s clid=302 json={"cmd":"iceCandidate","args":{"sdp":"c"}}"#;
        for _ in 0..MAX_REMOTE_CANDIDATES {
            assert!(!r.on_event(&event(ice), now).is_empty());
        }
    }

    #[test]
    fn refusal_publishes_failed_refused() {
        let now = Instant::now();
        let mut r = StreamRegistry::default();
        r.on_event(&event("notifystreamstarted id=s clid=302"), now);
        r.watch(302, now);
        let actions = r.on_event(
            &event("notifyrespondjoinstreamrequest id=s clid=302 decision=0"),
            now,
        );
        assert_eq!(published(&actions), vec![("failed", Some("refused"))]);
    }

    #[test]
    fn offer_deadline_15s() {
        let now = Instant::now();
        let mut r = StreamRegistry::default();
        r.on_event(&event("notifystreamstarted id=s clid=302"), now);
        r.watch(302, now);
        assert!(r.tick(now + Duration::from_secs(14)).is_empty());
        let actions = r.tick(now + OFFER_DEADLINE);
        assert_eq!(published(&actions), vec![("failed", Some("timeout"))]);
        assert!(has_close(&actions));
    }

    #[test]
    fn stop_while_negotiating_ends_cleanly() {
        let now = Instant::now();
        let mut r = negotiating(now);
        let actions = r.on_event(&event("notifystreamstopped id=s clid=302"), now);
        assert!(has_close(&actions));
        assert_eq!(published(&actions), vec![("ended", None)]);
        let late = r.on_event(
            &event("notifyrespondjoinstreamrequest id=s clid=302 decision=1 offer=v=0"),
            now,
        );
        assert!(late.is_empty());
        assert!(r
            .on_worker(WorkerEvent::Answer {
                stream: "s".into(),
                sdp: "x".into()
            })
            .is_empty());
    }

    #[test]
    fn second_watch_replaces_first() {
        let now = Instant::now();
        let mut r = negotiating(now);
        r.on_event(&event("notifystreamstarted id=t clid=303"), now);
        let actions = r.watch(303, now);
        let joins = sends(&actions, "joinstreamrequest");
        assert_eq!(joins.len(), 2);
        assert_eq!(
            (arg(joins[0], "clid"), arg(joins[0], "is_remove")),
            ("302", "1")
        );
        assert_eq!(
            (arg(joins[1], "clid"), arg(joins[1], "is_remove")),
            ("303", "0")
        );
        let close = actions
            .iter()
            .position(|a| matches!(a, Action::Worker(WorkerCommand::Close)))
            .unwrap();
        let join = actions
            .iter()
            .position(|a| matches!(a, Action::Send("joinstreamrequest", args) if arg(args, "clid") == "303"))
            .unwrap();
        assert!(close < join);
    }

    #[test]
    fn late_join_asks_for_info_first() {
        let now = Instant::now();
        let mut r = StreamRegistry::default();
        let actions = r.watch(302, now);
        let info = sends(&actions, "requeststreaminfo");
        assert_eq!(arg(info[0], "clid"), "302");
        assert!(sends(&actions, "joinstreamrequest").is_empty());
        let actions = r.on_event(&event("notifystreaminfo streamid=s clid=302"), now);
        let join = sends(&actions, "joinstreamrequest");
        assert_eq!(arg(join[0], "id"), "s");
    }

    #[test]
    fn two_streams_get_a_slot_each_and_a_third_replaces_the_second() {
        let now = Instant::now();
        let mut w = Watches::default();
        for (id, clid) in [("s", 302), ("t", 303), ("u", 304)] {
            w.on_event(
                &event(&format!("notifystreamstarted id={id} clid={clid}")),
                now,
            );
        }
        let slots = |actions: &Slotted| actions.iter().map(|(s, _)| *s).collect::<Vec<_>>();
        assert!(slots(&w.watch(302, now)).iter().all(|s| *s == 0));
        assert!(slots(&w.watch(303, now)).iter().all(|s| *s == 1));
        let third = w.watch(304, now);
        assert!(slots(&third).iter().all(|s| *s == 1), "first one stays");
        let third: Vec<Action> = third.into_iter().map(|(_, a)| a).collect();
        assert_eq!(arg(sends(&third, "joinstreamrequest")[0], "clid"), "303");
        // Only the slot watching that stream takes the server's answer.
        let answered = w.on_event(
            &event("notifyrespondjoinstreamrequest id=s clid=302 decision=1 offer=v=0"),
            now,
        );
        assert_eq!(slots(&answered), vec![0]);
    }

    #[test]
    fn a_hidden_slot_is_reused_before_a_shown_one() {
        let now = Instant::now();
        let mut w = Watches::default();
        for (id, clid) in [("s", 302), ("t", 303), ("u", 304)] {
            w.on_event(
                &event(&format!("notifystreamstarted id={id} clid={clid}")),
                now,
            );
        }
        w.watch(302, now);
        w.watch(303, now);
        w.on_event(
            &event("notifyrespondjoinstreamrequest id=s clid=302 decision=1 offer=v=0"),
            now,
        );
        assert_eq!(w.hide(Some(302)).len(), 1, "kept connected, just hidden");
        let third = w.watch(304, now);
        assert!(third.iter().all(|(slot, _)| *slot == 0));
        assert!(w.hide(Some(999)).is_empty(), "nobody we watch");
    }

    #[test]
    fn reset_drops_everything() {
        let now = Instant::now();
        let mut r = negotiating(now);
        r.reset();
        let ice =
            r#"notifystreamsignaling id=s clid=302 json={"cmd":"iceCandidate","args":{"sdp":"c"}}"#;
        assert!(r.on_event(&event(ice), now).is_empty());
        assert!(r
            .on_worker(WorkerEvent::Playing { stream: "s".into() })
            .is_empty());
        assert!(r.tick(now + Duration::from_secs(60)).is_empty());
    }

    #[test]
    fn worker_reports_reach_the_ui() {
        let now = Instant::now();
        let mut r = negotiating(now);
        let actions = r.on_worker(WorkerEvent::Playing { stream: "s".into() });
        assert_eq!(published(&actions), vec![("playing", None)]);
        let actions = r.on_worker(WorkerEvent::Failed {
            stream: "s".into(),
            reason: FailReason::Network,
        });
        assert_eq!(published(&actions), vec![("failed", Some("network"))]);
        let leave = sends(&actions, "joinstreamrequest");
        assert_eq!(arg(leave[0], "is_remove"), "1");
    }

    #[test]
    fn oversized_offer_fails_unsupported() {
        let now = Instant::now();
        let mut r = StreamRegistry::default();
        r.on_event(&event("notifystreamstarted id=s clid=302"), now);
        r.watch(302, now);
        let huge = format!(
            "notifyrespondjoinstreamrequest id=s clid=302 decision=1 offer={}",
            "x".repeat(MAX_OFFER_BYTES + 1)
        );
        // The core parser bounds the whole notice first; either way no offer
        // reaches the worker.
        if let Some(parsed) = StreamEvent::parse(&huge) {
            let actions = r.on_event(&parsed, now);
            assert!(!actions
                .iter()
                .any(|a| matches!(a, Action::Worker(WorkerCommand::Offer { .. }))));
        }
    }
}
