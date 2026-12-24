//! The worker's WebRTC side: one webrtc-rs peer per watched stream, H.264
//! only, decoding on a thread of its own so network work never waits on it.

use super::decode::H264Decoder;
use super::frame::frames;
use super::offer::check_offer;
use super::{FailReason, WorkerCommand, WorkerEvent};
use rtc::interceptor::Registry;
use rtc::media::io::sample_builder::SampleBuilder;
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
use rtc::peer_connection::configuration::media_engine::{
    MediaEngine, MIME_TYPE_H264, MIME_TYPE_OPUS,
};
use rtc::peer_connection::event::RTCPeerConnectionIceEvent;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::peer_connection::transport::RTCIceCandidateInit;
use rtc::rtcp::payload_feedbacks::full_intra_request::{FirEntry, FullIntraRequest};
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtp::codec::h264::H264Packet;
use rtc::rtp_transceiver::rtp_sender::{
    RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RtpCodecKind,
};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{Receiver, Sender, UnboundedSender};
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCPeerConnectionState,
};

/// Remote candidates accepted per stream.
pub(super) const MAX_REMOTE_CANDIDATES: usize = 64;
/// How long a closing peer may take before it is abandoned.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// Largest ICE JSON accepted from a publisher.
const MAX_ICE_JSON: usize = 2 * 1024;
/// First picture deadline after the answer is sent.
const FIRST_FRAME: Duration = Duration::from_secs(20);
/// Access units waiting for the decoder; more means the decoder is behind.
const DECODE_QUEUE: usize = 30;

/// What the peer's callbacks and the decoder report back to the loop.
enum Internal {
    Playing(u64),
    Failed(u64, FailReason),
}

/// Where a worker's stream goes, and whether it is on screen. Hidden, its
/// connection stays up (see `StreamRegistry::hide`) but its video is not
/// decoded and its sound is not played.
#[derive(Clone)]
struct Output {
    slot: usize,
    visible: Arc<AtomicBool>,
}

struct Active {
    stream: String,
    generation: u64,
    peer: Arc<dyn PeerConnection>,
    /// Dropped after the peer: ends every task and socket the peer left.
    _own: OwnRuntime,
    remote_candidates: usize,
    first_frame_by: Option<tokio::time::Instant>,
    connected: Arc<AtomicBool>,
}

pub(super) async fn run(
    mut commands: Receiver<WorkerCommand>,
    events: Sender<WorkerEvent>,
    slot: usize,
) {
    let output = Output {
        slot,
        visible: Arc::new(AtomicBool::new(true)),
    };
    let (internal_tx, mut internal) = tokio::sync::mpsc::unbounded_channel();
    let mut active: Option<Active> = None;
    loop {
        let deadline = active.as_ref().and_then(|a| a.first_frame_by);
        tokio::select! {
            command = commands.recv() => match command {
                None => break,
                Some(WorkerCommand::Offer { stream, sdp }) => {
                    // The official client renegotiates on the live connection
                    // (an offer moments after the first one). Answering that
                    // with a new peer drops a working picture for one the
                    // publisher never accepts, so answer on the same peer.
                    // Only once it plays: a second offer while still connecting
                    // replaces a start the publisher gave up on, and answering it
                    // on the half-built peer left the watch stuck until timeout.
                    if let Some(current) = active
                        .as_ref()
                        .filter(|a| a.stream == stream && a.first_frame_by.is_none())
                    {
                        if let Some(answer) = renegotiate(&current.peer, &sdp).await {
                            tracing::info!("stream viewer: renegotiated on the same connection");
                            let _ = events.try_send(WorkerEvent::Answer { stream, sdp: answer });
                            continue;
                        }
                    }
                    close(&mut active, slot).await;
                    match start(&stream, &sdp, &events, &internal_tx, &output).await {
                        Ok(started) => active = Some(started),
                        Err(reason) => fail(&events, stream, reason),
                    }
                }
                Some(WorkerCommand::RemoteIce { stream, json }) => {
                    if let Some(current) = active.as_mut().filter(|a| a.stream == stream) {
                        if current.remote_candidates < MAX_REMOTE_CANDIDATES {
                            current.remote_candidates += 1;
                            // Kind and transport only: candidates hold addresses, never logged.
                            let parsed = parse_candidate(&json);
                            let shape = parsed.as_ref().map(|init| candidate_shape(&init.candidate));
                            let applied = match parsed {
                                Some(init) if !allowed_candidate(&init.candidate) => false,
                                Some(init) => current.peer.add_ice_candidate(init).await.is_ok(),
                                None => false,
                            };
                            tracing::info!(
                                applied,
                                count = current.remote_candidates,
                                shape = shape.as_deref().unwrap_or("unparsed"),
                                "stream viewer: remote candidate"
                            );
                        }
                    }
                }
                Some(WorkerCommand::Visible(on)) => output.visible.store(on, Ordering::Relaxed),
                // The next stream of this slot starts on screen. A new offer
                // for a hidden one keeps it hidden.
                Some(WorkerCommand::Close) => {
                    close(&mut active, slot).await;
                    output.visible.store(true, Ordering::Relaxed);
                }
            },
            Some(notice) = internal.recv() => {
                let Some(current) = active.as_mut() else { continue };
                match notice {
                    Internal::Playing(generation) if generation == current.generation => {
                        current.first_frame_by = None;
                        let _ = events.try_send(WorkerEvent::Playing { stream: current.stream.clone() });
                    }
                    Internal::Failed(generation, reason) if generation == current.generation => {
                        let stream = current.stream.clone();
                        close(&mut active, slot).await;
                        fail(&events, stream, reason);
                    }
                    _ => {}
                }
            }
            _ = sleep_until(deadline), if deadline.is_some() => {
                if let Some(current) = active.as_ref() {
                    let stream = current.stream.clone();
                    let reason = if current.connected.load(Ordering::Relaxed) {
                        FailReason::NoPicture
                    } else {
                        FailReason::Network
                    };
                    close(&mut active, slot).await;
                    fail(&events, stream, reason);
                }
            }
        }
    }
    close(&mut active, slot).await;
}

/// Our answer to a new offer on an existing connection, shaped like the first
/// one; `None` when the peer refuses it (then a fresh peer is made).
async fn renegotiate(peer: &Arc<dyn PeerConnection>, sdp: &str) -> Option<String> {
    check_offer(sdp).ok()?;
    peer.set_remote_description(RTCSessionDescription::offer(allowed_sdp(sdp)).ok()?)
        .await
        .ok()?;
    let answer = peer.create_answer(None).await.ok()?;
    peer.set_local_description(answer).await.ok()?;
    let answer = peer.local_description().await?;
    let (level, version) = ts6_stream::next_level();
    Some(ts6_stream::shape(&answer.sdp, level, version))
}

async fn sleep_until(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

fn fail(events: &Sender<WorkerEvent>, stream: String, reason: FailReason) {
    tracing::info!(?reason, "stream viewer failed");
    let _ = events.try_send(WorkerEvent::Failed { stream, reason });
}

async fn close(active: &mut Option<Active>, slot: usize) {
    if let Some(current) = active.take() {
        frames(slot).close();
        ts6_audio::stream_audio::stream_audio(slot).clear();
        // Closing a failed peer could hang forever, which wedged the worker
        // ("queue full") and left the old peer talking to the publisher.
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, current.peer.close()).await;
        drop(current);
    }
}

/// A peer's own tokio runtime; dropping it stops all its work at once.
struct OwnRuntime(Option<tokio::runtime::Runtime>);

impl Drop for OwnRuntime {
    fn drop(&mut self) {
        // Never blocks, so it is safe inside the worker's async loop.
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// The publisher's description, without its Tailscale candidates when the
/// person turned Tailscale off.
fn allowed_sdp(sdp: &str) -> String {
    if ts6_stream::vpn_blocked() {
        ts6_stream::split_vpn_candidates(sdp).0
    } else {
        sdp.to_owned()
    }
}

/// Whether a candidate may be used or relayed under that same choice.
fn allowed_candidate(candidate: &str) -> bool {
    !(ts6_stream::vpn_blocked() && ts6_stream::is_vpn_candidate(candidate))
}

/// `{"cmd":"iceCandidate","args":{"sdp","mid","mLine"}}` as relayed by TS6.
fn parse_candidate(json: &str) -> Option<RTCIceCandidateInit> {
    if json.len() > MAX_ICE_JSON {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    if value.get("cmd")?.as_str()? != "iceCandidate" {
        return None;
    }
    let args = value.get("args")?;
    Some(RTCIceCandidateInit {
        candidate: args.get("sdp")?.as_str()?.to_owned(),
        sdp_mid: args.get("mid").and_then(|m| m.as_str()).map(str::to_owned),
        sdp_mline_index: args
            .get("mLine")
            .and_then(|i| i.as_u64())
            .and_then(|i| u16::try_from(i).ok()),
        ..Default::default()
    })
}

/// "udp host ipv4", "udp srflx ipv6", "udp host mdns": what a candidate is,
/// without its address, for the log.
fn candidate_shape(candidate: &str) -> String {
    let fields: Vec<&str> = candidate.split_whitespace().collect();
    let protocol = fields.get(2).copied().unwrap_or("?").to_ascii_lowercase();
    let address = fields.get(4).copied().unwrap_or("");
    let family = if address.ends_with(".local") {
        "mdns"
    } else if address.contains(':') {
        "ipv6"
    } else if address.parse::<std::net::Ipv4Addr>().is_ok() {
        "ipv4"
    } else {
        "other"
    };
    let kind = candidate
        .split(" typ ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or("?");
    format!("{protocol} {kind} {family}")
}

fn local_candidate_json(init: &RTCIceCandidateInit) -> String {
    let mid = ts6_stream::candidate_mid(init.sdp_mid.clone(), init.sdp_mline_index);
    serde_json::json!({"cmd": "iceCandidate", "args": {
        "sdp": init.candidate, "mid": mid, "mLine": init.sdp_mline_index}})
    .to_string()
}

fn h264(profile: &str, payload_type: u8) -> RTCRtpCodecParameters {
    let feedback = |typ: &str, parameter: &str| RTCPFeedback {
        typ: typ.into(),
        parameter: parameter.into(),
    };
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_H264.to_owned(),
            clock_rate: 90_000,
            channels: 0,
            sdp_fmtp_line: format!(
                "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id={profile}"
            ),
            rtcp_feedback: vec![
                feedback("goog-remb", ""),
                feedback("transport-cc", ""),
                feedback("ccm", "fir"),
                feedback("nack", ""),
                feedback("nack", "pli"),
            ],
        },
        payload_type,
    }
}

async fn start(
    stream: &str,
    sdp: &str,
    events: &Sender<WorkerEvent>,
    internal: &UnboundedSender<Internal>,
    output: &Output,
) -> Result<Active, FailReason> {
    check_offer(sdp).map_err(|_| FailReason::Unsupported)?;
    let (runtime, own) = ts6_stream::owned_media_runtime().ok_or(FailReason::Network)?;
    let own = OwnRuntime(Some(own));
    let mut engine = MediaEngine::default();
    // High (what the official client offers) and constrained baseline.
    for (profile, payload_type) in [("640c1f", 102), ("42e01f", 125)] {
        engine
            .register_codec(h264(profile, payload_type), RtpCodecKind::Video)
            .map_err(|_| FailReason::Unsupported)?;
    }
    // Stream audio is accepted like a browser would (the official client
    // discards an answer that refuses its audio section) and played mixed in
    // with voice. shortcut: no separate volume or mute for it yet.
    let opus = RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_OPUS.to_owned(),
            clock_rate: 48_000,
            channels: 2,
            sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
            rtcp_feedback: vec![],
        },
        payload_type: 111,
    };
    engine
        .register_codec(opus, RtpCodecKind::Audio)
        .map_err(|_| FailReason::Unsupported)?;
    let registry = register_default_interceptors(Registry::new(), &mut engine)
        .map_err(|_| FailReason::Network)?;

    let generation = frames(output.slot).open();
    let keyframe = Arc::new(AtomicBool::new(false));
    let decode = spawn_decoder(
        output.slot,
        generation,
        internal.clone(),
        Arc::clone(&keyframe),
    )
    .map_err(|_| FailReason::NoDecoder)?;
    let connected = Arc::new(AtomicBool::new(false));
    let handler = Arc::new(Viewer {
        connected: Arc::clone(&connected),
        stream: stream.to_owned(),
        generation,
        events: events.clone(),
        internal: internal.clone(),
        decode,
        keyframe,
        runtime: Arc::clone(&runtime),
        output: output.clone(),
    });
    let mut addresses = vec!["0.0.0.0:0".to_string()];
    if ts6_stream::vpn_allowed() && std::net::UdpSocket::bind("[::]:0").is_ok() {
        addresses.push("[::]:0".into());
    }
    let peer = PeerConnectionBuilder::new()
        .with_configuration(ts6_stream::configuration(IpAddr::V4(Ipv4Addr::UNSPECIFIED)))
        .with_media_engine(engine)
        .with_setting_engine(ts6_stream::ice_settings())
        .with_interceptor_registry(registry)
        .with_handler(handler as Arc<dyn PeerConnectionEventHandler>)
        .with_runtime(runtime)
        // Same as 0.2.2: the per-interface list broke watching official clients.
        .with_udp_addrs(addresses)
        .build()
        .await
        .map_err(|_| FailReason::Network)?;
    let peer: Arc<dyn PeerConnection> = Arc::new(peer);
    let negotiated = async {
        peer.set_remote_description(RTCSessionDescription::offer(allowed_sdp(sdp))?)
            .await?;
        let answer = peer.create_answer(None).await?;
        peer.set_local_description(answer).await?;
        webrtc::error::Result::Ok(())
    }
    .await;
    let answer = match (negotiated, peer.local_description().await) {
        (Ok(()), Some(answer)) => {
            // A new peer's first answer is session version 2, as in a fresh
            // process; a higher one (left over from an earlier watch) made
            // the official client reject the answer and offer again.
            let (level, _) = ts6_stream::next_level();
            ts6_stream::shape(&answer.sdp, level, 2)
        }
        _ => {
            frames(output.slot).close();
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, peer.close()).await;
            return Err(FailReason::Unsupported);
        }
    };
    // Inline candidates in the offer, by kind; trickled ones are logged as they come.
    let inline: Vec<String> = sdp
        .lines()
        .filter_map(|line| line.strip_prefix("a="))
        .filter(|line| line.starts_with("candidate:"))
        .map(candidate_shape)
        .collect();
    tracing::info!(inline = ?inline, "stream viewer: offer accepted, answer sent");
    let _ = events.try_send(WorkerEvent::Answer {
        stream: stream.to_owned(),
        sdp: answer,
    });
    Ok(Active {
        stream: stream.to_owned(),
        generation,
        peer,
        _own: own,
        remote_candidates: 0,
        first_frame_by: Some(tokio::time::Instant::now() + FIRST_FRAME),
        connected,
    })
}

/// Decodes on its own thread (Media Foundation is per-thread). The thread
/// ends when the last sender of its queue is dropped.
fn spawn_decoder(
    slot: usize,
    generation: u64,
    internal: UnboundedSender<Internal>,
    keyframe: Arc<AtomicBool>,
) -> std::io::Result<SyncSender<Vec<u8>>> {
    let (units, queue) = sync_channel::<Vec<u8>>(DECODE_QUEUE);
    std::thread::Builder::new()
        .name("stream-decoder".into())
        .spawn(move || {
            #[cfg(windows)]
            {
                let mut decoder = match H264Decoder::new() {
                    Ok(decoder) => decoder,
                    Err(_) => {
                        let _ = internal.send(Internal::Failed(generation, FailReason::NoDecoder));
                        return;
                    }
                };
                let mut first = true;
                let (mut shown, mut busy, mut since) = (0u32, Duration::ZERO, Instant::now());
                while let Ok(unit) = queue.recv() {
                    let started = Instant::now();
                    let result = decoder.decode(&unit);
                    busy += started.elapsed();
                    if since.elapsed() >= Duration::from_secs(5) {
                        tracing::info!(
                            frames = shown,
                            busy_ms = busy.as_millis() as u64,
                            "stream decoder, last 5 s"
                        );
                        (shown, busy, since) = (0, Duration::ZERO, Instant::now());
                    }
                    match result {
                        Ok(Some(frame)) => {
                            shown += 1;
                            frames(slot).publish(generation, frame);
                            if std::mem::take(&mut first) {
                                let _ = internal.send(Internal::Playing(generation));
                            }
                        }
                        Ok(None) => {}
                        Err(_) => keyframe.store(true, Ordering::Relaxed),
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (queue, keyframe, slot);
                let _ = internal.send(Internal::Failed(generation, FailReason::NoDecoder));
            }
        })?;
    Ok(units)
}

/// Reassembles RTP packets into access units. A 1080p keyframe spans well over
/// a hundred packets, so the window must be far larger than the 64 the first
/// version used: that size dropped every keyframe, and with no keyframe the
/// picture froze until the sender happened to produce another one.
fn new_sample_builder() -> SampleBuilder<H264Packet> {
    SampleBuilder::new(BUILDER_WINDOW, H264Packet::default(), 90_000)
        .with_max_time_delay(Duration::from_millis(500))
}

const BUILDER_WINDOW: u16 = 4096;

/// Whether an Annex B access unit holds an IDR slice (NAL type 5).
fn is_keyframe(unit: &[u8]) -> bool {
    unit.windows(4)
        .any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
}

struct Viewer {
    connected: Arc<AtomicBool>,
    stream: String,
    generation: u64,
    events: Sender<WorkerEvent>,
    internal: UnboundedSender<Internal>,
    decode: SyncSender<Vec<u8>>,
    /// Set when frames were dropped or failed: skip to the next keyframe.
    keyframe: Arc<AtomicBool>,
    runtime: Arc<dyn webrtc::runtime::Runtime>,
    output: Output,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Viewer {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        let candidate = event.candidate.to_json().ok();
        if let Some(init) = candidate.filter(|c| allowed_candidate(&c.candidate)) {
            // The kind only; no addresses are logged.
            let kind = init
                .candidate
                .split(" typ ")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .unwrap_or("?");
            tracing::info!(kind, "viewer local ICE candidate");
            let _ = self.events.try_send(WorkerEvent::LocalIce {
                stream: self.stream.clone(),
                json: local_candidate_json(&init),
            });
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        tracing::info!(?state, "stream viewer connection state");
        if state == RTCPeerConnectionState::Connected {
            self.connected.store(true, Ordering::Relaxed);
        }
        if state == RTCPeerConnectionState::Failed {
            let _ = self
                .internal
                .send(Internal::Failed(self.generation, FailReason::Network));
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        match track.kind().await {
            RtpCodecKind::Audio => {
                self.runtime
                    .spawn(Box::pin(play_audio(track, self.output.clone())));
                return;
            }
            RtpCodecKind::Video => {}
            _ => return,
        }
        let Some(media_ssrc) = track.ssrcs().await.first().copied() else {
            return;
        };
        let decode = self.decode.clone();
        let keyframe = Arc::clone(&self.keyframe);
        let on_screen = Arc::clone(&self.output.visible);
        self.runtime.spawn(Box::pin(async move {
            let mut builder = new_sample_builder();
            let mut waiting_key = true;
            // Frames were lost: a keyframe is wanted, but frames keep flowing.
            let mut repair = false;
            let mut last_pli: Option<Instant> = None;
            let mut fir_sequence = 0u8;
            // Counters for the 5 s log line: where a freeze happens.
            let (mut packets, mut samples, mut dropped, mut skipped, mut full, mut keys, mut asked) =
                (0u32, 0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
            let mut since = Instant::now();
            while let Some(event) = track.poll().await {
                let packet = match event {
                    TrackRemoteEvent::OnRtpPacket(packet) => packet,
                    TrackRemoteEvent::OnEnded => break,
                    _ => continue,
                };
                let now = Instant::now();
                packets += 1;
                if since.elapsed() >= Duration::from_secs(5) {
                    tracing::info!(
                        packets,
                        samples,
                        dropped,
                        skipped,
                        full,
                        keys,
                        asked,
                        waiting_key,
                        "stream track, last 5 s"
                    );
                    (packets, samples, dropped, skipped, full, keys, asked) = (0, 0, 0, 0, 0, 0, 0);
                    since = now;
                }
                builder.push(now, packet);
                let visible = on_screen.load(Ordering::Relaxed);
                while let Some(sample) = builder.pop(now) {
                    samples += 1;
                    if !visible {
                        // Shown again later: start on a fresh keyframe.
                        waiting_key = true;
                        continue;
                    }
                    dropped += u32::from(sample.prev_dropped_packets);
                    if keyframe.swap(false, Ordering::Relaxed) {
                        waiting_key = true;
                    }
                    // A loss that retransmission did not recover: keep decoding
                    // (the decoder conceals the damage for a moment, as browsers
                    // do) and ask for a keyframe. Holding every frame until the
                    // next keyframe froze busy streams most of the time.
                    if sample.prev_dropped_packets > 0 {
                        repair = true;
                    }
                    if waiting_key && !is_keyframe(&sample.data) {
                        skipped += 1;
                        continue;
                    }
                    let key = is_keyframe(&sample.data);
                    keys += u32::from(key);
                    waiting_key = false;
                    repair &= !key;
                    match decode.try_send(sample.data.to_vec()) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => {
                            full += 1;
                            waiting_key = true;
                        }
                        Err(TrySendError::Disconnected(_)) => return,
                    }
                }
                if visible
                    && (waiting_key || repair)
                    && last_pli.is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
                {
                    last_pli = Some(now);
                    let pli = PictureLossIndication {
                        sender_ssrc: 0,
                        media_ssrc,
                    };
                    fir_sequence = fir_sequence.wrapping_add(1);
                    let fir = FullIntraRequest {
                        sender_ssrc: 0,
                        media_ssrc,
                        fir: vec![FirEntry {
                            ssrc: media_ssrc,
                            sequence_number: fir_sequence,
                        }],
                    };
                    asked += 1;
                    // Both are negotiated (`nack pli`, `ccm fir`); either may be honored.
                    let _ = track.write_rtcp(vec![Box::new(pli), Box::new(fir)]).await;
                }
            }
        }));
    }
}

/// Decodes the stream's Opus track and hands it to playback.
async fn play_audio(track: Arc<dyn TrackRemote>, output: Output) {
    use ts6_audio::stream_audio::{stream_audio, StreamDecoder};
    let Ok(mut decoder) = StreamDecoder::new() else {
        return;
    };
    let sink = stream_audio(output.slot);
    let mut last: Option<u16> = None;
    let (mut packets, mut concealed, mut since) = (0u32, 0u32, Instant::now());
    let (mut late, mut max_gap, mut arrived) = (0u32, std::time::Duration::ZERO, Instant::now());
    while let Some(event) = track.poll().await {
        let packet = match event {
            TrackRemoteEvent::OnRtpPacket(packet) => packet,
            TrackRemoteEvent::OnEnded => break,
            _ => continue,
        };
        max_gap = max_gap.max(arrived.elapsed());
        arrived = Instant::now();
        if !output.visible.load(Ordering::Relaxed) {
            // Hidden: silent, and no concealment for the gap when shown again.
            last = None;
            continue;
        }
        let seq = packet.header.sequence_number;
        // Skip late or duplicate packets; conceal a short gap (up to 3 packets).
        if let Some(previous) = last {
            let step = seq.wrapping_sub(previous);
            if step == 0 || step > 0x8000 {
                late += 1;
                continue;
            }
            for _ in 1..step.min(4) {
                if let Ok(pcm) = decoder.decode(None) {
                    sink.push(pcm);
                    concealed += 1;
                }
            }
        }
        last = Some(seq);
        packets += 1;
        if let Ok(pcm) = decoder.decode(Some(&packet.payload)) {
            sink.push(pcm);
        }
        if since.elapsed() >= Duration::from_secs(5) {
            let (underruns, dropped, queued) = sink.take_stats();
            tracing::info!(
                packets,
                concealed,
                late,
                max_gap_ms = max_gap.as_millis() as u64,
                underruns,
                dropped,
                queued,
                "stream audio, last 5 s"
            );
            (packets, concealed, since) = (0, 0, Instant::now());
            (late, max_gap) = (0, std::time::Duration::ZERO);
        }
    }
    sink.clear();
}

#[cfg(test)]
mod shape_tests {
    use super::candidate_shape;

    #[test]
    fn shapes_name_the_kind_never_the_address() {
        let host =
            candidate_shape("candidate:1 1 udp 2122260223 192.0.2.7 50000 typ host generation 0");
        assert_eq!(host, "udp host ipv4");
        assert!(!host.contains("192.0.2.7"));
        assert_eq!(
            candidate_shape("candidate:2 1 UDP 1 a1b2c3.local 50000 typ host"),
            "udp host mdns"
        );
        assert_eq!(
            candidate_shape("candidate:3 1 udp 1 2001:db8::1 50000 typ srflx raddr :: rport 0"),
            "udp srflx ipv6"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_round_trip_through_the_ts6_json() {
        let init = RTCIceCandidateInit {
            candidate: "candidate:1 1 udp 1 192.0.2.1 5000 typ host".into(),
            sdp_mid: Some("0".into()),
            sdp_mline_index: Some(0),
            ..Default::default()
        };
        let parsed = parse_candidate(&local_candidate_json(&init)).unwrap();
        assert_eq!(parsed.candidate, init.candidate);
        assert_eq!(parsed.sdp_mid.as_deref(), Some("0"));
        assert_eq!(parsed.sdp_mline_index, Some(0));
        assert!(parse_candidate(r#"{"cmd":"answer","args":{}}"#).is_none());
        assert!(parse_candidate(&"x".repeat(MAX_ICE_JSON + 1)).is_none());
    }

    #[test]
    fn a_keyframe_of_hundreds_of_packets_is_rebuilt_whole() {
        use rtc::rtp::codec::h264::H264Payloader;
        use rtc::rtp::packetizer::Payloader;
        // About 250 KB of IDR slice: roughly 210 packets at a 1200-byte MTU.
        let mut unit = vec![0, 0, 0, 1, 0x65];
        unit.extend((0..250_000u32).map(|i| (i % 251) as u8 | 1));
        let payloads = H264Payloader::default()
            .payload(1200, &unit.into())
            .unwrap();
        assert!(payloads.len() > 64, "{} packets", payloads.len());
        let mut builder = new_sample_builder();
        let now = Instant::now();
        let last = payloads.len() - 1;
        for (i, payload) in payloads.into_iter().enumerate() {
            let mut packet = rtc::rtp::packet::Packet::default();
            packet.header.sequence_number = 100 + i as u16;
            packet.header.timestamp = 9000;
            packet.header.marker = i == last;
            packet.payload = payload;
            builder.push(now, packet);
        }
        // The next frame's first packet releases the previous one.
        let mut next = rtc::rtp::packet::Packet::default();
        next.header.sequence_number = 100 + last as u16 + 1;
        next.header.timestamp = 12000;
        next.header.marker = true;
        next.payload = vec![0x41, 9].into();
        builder.push(now, next);
        let sample = builder.pop(now).expect("the keyframe is complete");
        assert_eq!(sample.prev_dropped_packets, 0);
        assert!(is_keyframe(&sample.data));
        assert_eq!(sample.data.len(), 250_000 + 5);
    }

    #[test]
    fn finds_idr_slices() {
        assert!(is_keyframe(&[0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x65, 9]));
        assert!(!is_keyframe(&[0, 0, 0, 1, 0x41, 9]));
    }
}
