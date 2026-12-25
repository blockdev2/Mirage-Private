//! Publisher and viewer peers over webrtc-rs.
//!
//! Both sides are signaling-agnostic and bind one UDP socket on the address
//! they are given (loopback in tests; the machine's address in real use).
//! Nothing here logs SDP, ICE candidates or addresses.

use crate::feedback::{is_keyframe_request, KeyframeForwarder};
use crate::pacing::SoundFirstPacer;
use crate::runtime::media_runtime;
use crate::signal::Signal;
use anyhow::{anyhow, bail, Context, Result};
use rtc::interceptor::{BandwidthEstimator, EstimatorStats, Gcc, PacketReport, Registry, Slot};
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::interceptor_registry::{
    configure_congestion_control, register_default_interceptors, CongestionFeedback,
};
use rtc::peer_connection::configuration::media_engine::{
    MediaEngine, MIME_TYPE_H264, MIME_TYPE_OPUS,
};
use rtc::peer_connection::configuration::setting_engine::{SettingEngine, SettingEngineBuilder};
use rtc::peer_connection::configuration::{
    RTCConfiguration, RTCConfigurationBuilder, RTCIceServer,
};
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::peer_connection::transport::RTCIceCandidateInit;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use rtc::rtp_transceiver::{PayloadType, RTCRtpTransceiverDirection};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{channel, Receiver, Sender};
use webrtc::media_stream::track_local::static_rtp::TrackLocalStaticRTP;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::{TrackLocal, TrackLocalEvent};
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCPeerConnectionIceEvent,
    RTCPeerConnectionState, RTCStatsReportEntry, StatsSelector,
};

/// Pending signals the caller has not collected yet. A peer that outruns its
/// caller drops candidates instead of growing without bound.
const SIGNAL_QUEUE: usize = 64;
/// Candidates held while the remote description is still missing.
const PENDING_CANDIDATES: usize = 64;
const H264_PAYLOAD_TYPE: PayloadType = 102;
pub(crate) const OPUS_PAYLOAD_TYPE: PayloadType = 111;
const H264_FMTP: &str = "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=640c1f";

fn opus() -> RTCRtpCodecParameters {
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_OPUS.to_owned(),
            clock_rate: 48_000,
            channels: 2,
            sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
            rtcp_feedback: vec![],
        },
        payload_type: OPUS_PAYLOAD_TYPE,
    }
}

fn h264() -> RTCRtpCodecParameters {
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_H264.to_owned(),
            clock_rate: 90_000,
            channels: 0,
            sdp_fmtp_line: H264_FMTP.to_owned(),
            rtcp_feedback: vec![],
        },
        payload_type: H264_PAYLOAD_TYPE,
    }
}

/// webrtc-rs reports an empty `mid`; the reference clients send the media
/// section's own mid (`"0"` for the single video section).
pub fn candidate_mid(mid: Option<String>, m_line: Option<u16>) -> Option<String> {
    mid.filter(|m| !m.is_empty())
        .or_else(|| Some(m_line.unwrap_or(0).to_string()))
}

/// State shared with the connection's event handler.
#[derive(Clone)]
struct Shared {
    signals: Sender<Signal>,
    connected: Arc<AtomicBool>,
    packets: Arc<AtomicU64>,
    sound: Arc<Mutex<SoundArrivals>>,
    vpn: Arc<Mutex<VpnHold>>,
}

/// When the sound packets of a stream arrived.
#[derive(Default)]
struct SoundArrivals {
    packets: u64,
    last: Option<Instant>,
    longest_gap: Duration,
}

/// Tailscale candidates kept back until the direct paths had their chance.
/// ICE cannot rank them last by itself: a tunnel address is an ordinary host
/// candidate, the best kind, so it would win over the internet.
#[derive(Default)]
struct VpnHold {
    holding: bool,
    /// The person turned Tailscale off: what is held is never released.
    blocked: bool,
    local: Vec<Signal>,
    remote: Vec<RTCIceCandidateInit>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Shared {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        let Ok(init) = event.candidate.to_json() else {
            return;
        };
        // The kind only (host, srflx, relay): whether the router's public
        // address was found tells a blocked STUN apart from a blocked peer.
        let kind = init
            .candidate
            .split(" typ ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or("?");
        tracing::info!(kind, "local ICE candidate");
        let vpn = is_vpn_candidate(&init.candidate);
        let signal = Signal::IceCandidate {
            sdp: init.candidate,
            mid: candidate_mid(init.sdp_mid, init.sdp_mline_index),
            m_line: init.sdp_mline_index,
        };
        let mut hold = self.vpn.lock().unwrap_or_else(|e| e.into_inner());
        if vpn && hold.holding {
            hold.local.push(signal);
        } else {
            let _ = self.signals.try_send(signal);
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        tracing::info!(?state, "stream peer connection state");
        self.connected.store(
            state == RTCPeerConnectionState::Connected,
            Ordering::Release,
        );
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let packets = Arc::clone(&self.packets);
        let sound = Arc::clone(&self.sound);
        let Some(runtime) = media_runtime() else {
            return;
        };
        runtime.spawn(Box::pin(async move {
            while let Some(event) = track.poll().await {
                let TrackRemoteEvent::OnRtpPacket(packet) = event else {
                    continue;
                };
                if packet.header.payload_type != OPUS_PAYLOAD_TYPE {
                    packets.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let now = Instant::now();
                let mut sound = sound.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(last) = sound.last.replace(now) {
                    sound.longest_gap = sound.longest_gap.max(now - last);
                }
                sound.packets += 1;
            }
        }));
    }
}

/// Candidates that arrive before the remote description are held, then applied
/// in order once it is set.
#[derive(Default)]
struct Remote {
    state: Mutex<(bool, Vec<RTCIceCandidateInit>)>,
}

impl Remote {
    /// `Some` when the candidate may be applied now.
    fn offer(&self, candidate: RTCIceCandidateInit) -> Option<RTCIceCandidateInit> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.0 {
            return Some(candidate);
        }
        if state.1.len() < PENDING_CANDIDATES {
            state.1.push(candidate);
        }
        None
    }

    /// Marks the description as set and returns what was waiting.
    fn open(&self) -> Vec<RTCIceCandidateInit> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.0 = true;
        std::mem::take(&mut state.1)
    }
}

fn candidate_init(sdp: String, mid: Option<String>, m_line: Option<u16>) -> RTCIceCandidateInit {
    RTCIceCandidateInit {
        candidate: sdp,
        sdp_mid: mid,
        sdp_mline_index: m_line,
        username_fragment: None,
        url: None,
    }
}

async fn apply_candidate(
    connection: &Arc<dyn PeerConnection>,
    remote: &Remote,
    candidate: RTCIceCandidateInit,
) -> Result<()> {
    if let Some(ready) = remote.offer(candidate) {
        connection
            .add_ice_candidate(ready)
            .await
            .context("ICE candidate rejected")?;
    }
    Ok(())
}

async fn open_remote(connection: &Arc<dyn PeerConnection>, remote: &Remote) -> Result<()> {
    for candidate in remote.open() {
        connection
            .add_ice_candidate(candidate)
            .await
            .context("queued ICE candidate rejected")?;
    }
    Ok(())
}

/// The STUN servers the official TeamSpeak client uses. STUN only reveals the
/// address the router shows to the internet; it never carries media, and the
/// official client configures no TURN relay either.
pub const STUN_SERVERS: [&str; 3] = [
    "stun:turn.teamspeak.com:3478",
    "stun:turn2.teamspeak.com:3478",
    "stun:stun.l.google.com:19302",
];

/// The peer configuration for peers bound to `bind`. A peer bound to loopback
/// talks only to this machine, so it gets no STUN servers (and no network
/// traffic or delay while gathering candidates).
pub fn configuration(bind: IpAddr) -> RTCConfiguration {
    let mut builder = RTCConfigurationBuilder::new();
    if !bind.is_loopback() {
        builder = builder.with_ice_servers(vec![RTCIceServer {
            urls: STUN_SERVERS.map(String::from).to_vec(),
            ..Default::default()
        }]);
    }
    builder.build()
}

/// ICE settings of every stream peer. The library stops trying a path after
/// about 1.6 s (8 checks, 200 ms apart), for good; behind home routers, with
/// the signals relayed by a distant server, the path can open later than that.
/// Checks now go on for as long as a viewer is waited for (20 s).
pub fn ice_settings() -> SettingEngine {
    SettingEngineBuilder::new()
        .with_ice_connection_attempts(None, Some(100))
        .build()
}

static ALLOW_VPN: AtomicBool = AtomicBool::new(false);

pub fn set_allow_vpn(allow: bool) {
    ALLOW_VPN.store(allow, Ordering::Relaxed);
}

pub fn vpn_allowed() -> bool {
    ALLOW_VPN.load(Ordering::Relaxed) || std::env::var_os("MIRAGE_STREAM_VPN").is_some()
}

static BLOCK_VPN: AtomicBool = AtomicBool::new(false);

/// Never use Tailscale, not even when nothing else connects.
pub fn set_block_vpn(block: bool) {
    BLOCK_VPN.store(block, Ordering::Relaxed);
}

/// `MIRAGE_STREAM_VPN` overrides the block, as it does the setting.
pub fn vpn_blocked() -> bool {
    BLOCK_VPN.load(Ordering::Relaxed) && std::env::var_os("MIRAGE_STREAM_VPN").is_none()
}

/// Takes the VPN candidate lines out of a session description, so the ones
/// written inline obey the same rules as the relayed ones. Returns the
/// description without them and the candidates.
pub fn split_vpn_candidates(sdp: &str) -> (String, Vec<String>) {
    let (mut kept, mut taken) = (String::with_capacity(sdp.len()), Vec::new());
    for line in sdp.split_inclusive('\n') {
        match line.trim_end().strip_prefix("a=") {
            Some(c) if c.starts_with("candidate:") && is_vpn_candidate(c) => {
                taken.push(c.to_owned())
            }
            _ => kept.push_str(line),
        }
    }
    (kept, taken)
}

/// The sockets a peer gathers candidates on. A peer bound to every interface
/// gets one socket per usable address, IPv4 and IPv6 alike, instead of the
/// library's own expansion of the wildcard, which takes every interface:
///
/// - IPv6 is included: the official client (libwebrtc) offers IPv6 candidates,
///   and between homes behind carrier-grade NAT it is often the only direct path.
/// - VPN tunnels such as Tailscale are included; a [`Publisher`] uses them only
///   as a fallback (see [`Publisher::use_vpn`]).
/// - Loopback and link-local addresses reach no remote peer.
pub fn udp_addrs(bind: IpAddr) -> Vec<String> {
    if bind != IpAddr::V4(Ipv4Addr::UNSPECIFIED) {
        return vec![SocketAddr::new(bind, 0).to_string()];
    }
    let mut addrs: Vec<String> = rtc::shared::ifaces::ifaces()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|interface| interface.addr.map(|addr| addr.ip()))
        .filter(|ip| usable_host_address(*ip))
        .filter(|ip| !(vpn_blocked() && is_vpn_address(*ip)))
        .map(|ip| SocketAddr::new(ip, 0).to_string())
        .collect();
    addrs.dedup();
    if addrs.is_empty() {
        // Nothing usable found: let the library take every interface.
        addrs.push(SocketAddr::new(bind, 0).to_string());
    }
    addrs
}

/// Tailscale's addresses: 100.64.0.0/10 and fd7a:115c:a1e0::/48.
pub fn is_vpn_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]),
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// Whether an ICE candidate line names a VPN address.
pub fn is_vpn_candidate(sdp: &str) -> bool {
    sdp.split_whitespace()
        .nth(4)
        .and_then(|ip| ip.parse().ok())
        .is_some_and(is_vpn_address)
}

/// Whether a local address can carry a stream to another home.
pub fn usable_host_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !(v4.is_loopback() || v4.is_link_local() || v4.is_unspecified()),
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            let link_local = first & 0xffc0 == 0xfe80;
            !(v6.is_loopback() || v6.is_unspecified() || link_local)
        }
    }
}

/// Google congestion control that publishes its target where the sender can
/// read it: the interceptor chain owns the estimator, so the number is pushed.
struct ReportingEstimator {
    inner: Gcc,
    target_bps: Arc<AtomicU64>,
    /// Packets the viewer has reported on: zero means no feedback arrives.
    reported: Arc<AtomicU64>,
    loss: Arc<Loss>,
}

/// Packets the viewer reported as lost, and when it last did.
#[derive(Default)]
struct Loss {
    packets: AtomicU64,
    last: Mutex<Option<Instant>>,
}

impl Loss {
    fn recent(&self, now: Instant) -> bool {
        self.last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|at| now.saturating_duration_since(at) < LOSSY_FOR)
    }
}

impl ReportingEstimator {
    /// What the picture may use: the estimate itself.
    fn publish(&self) {
        self.target_bps
            .store(self.inner.target_bitrate() as u64, Ordering::Relaxed);
    }
}

impl BandwidthEstimator for ReportingEstimator {
    fn on_reports(&mut self, now: Instant, reports: &[PacketReport]) {
        self.reported
            .fetch_add(reports.len() as u64, Ordering::Relaxed);
        let lost = reports.iter().filter(|r| !r.arrived).count() as u64;
        if lost > 0 {
            self.loss.packets.fetch_add(lost, Ordering::Relaxed);
            *self.loss.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        self.inner.on_reports(now, reports);
        self.publish();
    }
    /// What the pacer may send: the picture's estimate plus headroom. Kept
    /// out of the estimate itself, so a back-off starts from the real rate.
    fn target_bitrate(&self) -> f64 {
        self.inner.target_bitrate() * PACING_HEADROOM
    }
    fn handle_timeout(&mut self, now: Instant) {
        self.inner.handle_timeout(now);
        self.publish();
    }
    fn poll_timeout(&self) -> Option<Instant> {
        self.inner.poll_timeout()
    }
    fn stats(&self) -> EstimatorStats {
        self.inner.stats()
    }
}

/// A path that lost a packet is treated as lossy for this long.
const LOSSY_FOR: Duration = Duration::from_secs(15);
/// Bounds of the send-rate estimate, in kbit/s.
const MIN_TARGET_KBPS: f64 = 300.0;
/// What the path may carry, over what the picture may use: room for the sound,
/// packet headers and retransmissions, so the pacer's queue always drains.
const PACING_HEADROOM: f64 = 1.5;

async fn connect(
    bind: IpAddr,
    media: MediaEngine,
    shared: Shared,
    estimator: Option<ReportingEstimator>,
    forward_keyframe_requests: bool,
) -> Result<Arc<dyn PeerConnection>> {
    let mut media = media;
    let base = match estimator {
        // Send-side congestion control and pacing: the viewer reports arrivals
        // (transport-cc) and the estimate follows the path, like libwebrtc.
        Some(estimator) => {
            let rate = estimator.target_bitrate();
            configure_congestion_control(
                Registry::new(),
                estimator,
                CongestionFeedback::Twcc,
                &mut media,
            )
            .map_err(|_| anyhow!("cannot register congestion control"))?
            // The library's pacer starts at 1 Mbit/s and follows only changes
            // of the estimate. On a good path the estimate never changes, so
            // the pacer held a 6 Mbit/s share back and the delay kept growing.
            .with(Slot::Pacer, SoundFirstPacer::new(rate))
        }
        None => Registry::new(),
    };
    let mut registry = register_default_interceptors(base, &mut media)
        .map_err(|_| anyhow!("cannot register interceptors"))?;
    if forward_keyframe_requests {
        // Application-most, so every other interceptor has seen the RTCP first.
        registry = registry.with(Slot::from(14_000), KeyframeForwarder::default());
    }
    let runtime = media_runtime().ok_or_else(|| anyhow!("no async runtime available"))?;
    let connection = PeerConnectionBuilder::new()
        .with_configuration(configuration(bind))
        .with_media_engine(media)
        .with_setting_engine(ice_settings())
        .with_interceptor_registry(registry)
        .with_handler(Arc::new(shared))
        .with_runtime(runtime)
        .with_udp_addrs(udp_addrs(bind))
        .build()
        .await
        .context("cannot create the peer connection")?;
    Ok(Arc::new(connection))
}

/// Samples in one 20 ms frame of sound.
const SOUND_FRAME: u32 = 960;
/// Sound that pauses for longer than this moves its clock on with real time.
const SOUND_PAUSE: Duration = Duration::from_millis(200);

/// Numbers the sound packets of one viewer.
struct SoundClock {
    sequence: u16,
    timestamp: u32,
    /// When the last frame went out.
    last: Option<Instant>,
    /// The frame before, sent once more on a path that loses packets.
    previous: Option<rtc::rtp::Packet>,
}

impl SoundClock {
    fn packet(
        &mut self,
        now: Instant,
        ssrc: u32,
        payload_type: PayloadType,
        opus: Vec<u8>,
    ) -> rtc::rtp::Packet {
        // A pause in the sound is a pause in its clock too: without this the
        // sound would seem ever earlier than the picture it belongs to.
        let away = self
            .last
            .replace(now)
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
        let paused = away > SOUND_PAUSE;
        if paused {
            let frames = (away.as_millis() / 20).saturating_sub(1) as u32;
            self.timestamp = self
                .timestamp
                .wrapping_add(frames.wrapping_mul(SOUND_FRAME));
        }
        let packet = rtc::rtp::Packet {
            header: rtc::rtp::Header {
                version: 2,
                // The first packet after silence.
                marker: paused,
                payload_type,
                sequence_number: self.sequence,
                timestamp: self.timestamp,
                ssrc,
                ..Default::default()
            },
            payload: opus.into(),
        };
        self.sequence = self.sequence.wrapping_add(1);
        self.timestamp = self.timestamp.wrapping_add(SOUND_FRAME);
        packet
    }
}

/// The sound of one viewer's stream.
#[derive(Clone)]
pub struct SoundTrack {
    track: Arc<TrackLocalStaticRTP>,
    ssrc: u32,
    /// What the viewer's answer agreed on; `None` until then, or without sound.
    payload_type: Arc<Mutex<Option<PayloadType>>>,
    clock: Arc<Mutex<SoundClock>>,
    loss: Arc<Loss>,
}

impl SoundTrack {
    /// Sends one 20 ms Opus frame. Without a viewer answer, or when the viewer
    /// declined sound, it is dropped.
    ///
    /// Sound has no retransmission: while the viewer reports losses, every
    /// frame goes out a second time with the next one. The copy is the same
    /// packet, which a receiver that has the first one ignores.
    pub async fn send(&self, opus: Vec<u8>) -> Result<()> {
        let payload_type = *self.payload_type.lock().unwrap_or_else(|e| e.into_inner());
        let Some(payload_type) = payload_type else {
            return Ok(());
        };
        let now = Instant::now();
        let (packet, again) = {
            let mut clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
            let packet = clock.packet(now, self.ssrc, payload_type, opus);
            let previous = clock.previous.replace(packet.clone());
            (packet, previous.filter(|_| self.loss.recent(now)))
        };
        let sent = self.track.write_rtp(packet).await;
        if let Some(again) = again {
            let _ = self.track.write_rtp(again).await;
        }
        sent.map_err(|_| anyhow!("cannot send the sound"))
    }
}

/// The picture's place on the 90 kHz clock of its track, from capture times.
#[derive(Default)]
struct PictureClock {
    /// Capture time of the first frame, and the ticks sent since.
    start: Option<(i64, u64)>,
}

impl PictureClock {
    /// Ticks from the previous frame to one captured at `time_100ns`: counted
    /// from the first frame, so rounding never adds up. Always at least one,
    /// as each frame needs a timestamp of its own.
    fn advance(&mut self, time_100ns: i64) -> u64 {
        let Some((first, sent)) = &mut self.start else {
            self.start = Some((time_100ns, 0));
            return 0;
        };
        let since = u64::try_from(time_100ns.saturating_sub(*first)).unwrap_or(0);
        let ticks = (since.saturating_mul(9) / 1_000).max(*sent + 1);
        let step = ticks - *sent;
        *sent = ticks;
        step
    }
}

/// A duration the track turns into exactly `ticks` of its 90 kHz clock.
fn ticks_90khz(ticks: u64) -> Duration {
    // Half a tick more, as the track rounds down.
    Duration::from_nanos((ticks * 2 + 1) * 1_000_000_000 / 180_000)
}

/// Sends one stream, picture and sound, to one viewer. TS6 streams are peer to
/// peer, so a stream with several viewers has one publisher per viewer.
pub struct Publisher {
    connection: Arc<dyn PeerConnection>,
    track: Arc<TrackLocalStaticSample>,
    ssrc: u32,
    picture: tokio::sync::Mutex<PictureClock>,
    /// The stream's sound, Opus stereo. The official client sends a share's
    /// sound on this track and plays it from there.
    sound: SoundTrack,
    /// Set once the viewer's answer is applied; nothing is sent before.
    payload_type: Mutex<Option<PayloadType>>,
    remote: Remote,
    signal_tx: Sender<Signal>,
    signals: Receiver<Signal>,
    connected: Arc<AtomicBool>,
    /// The congestion estimate in bit/s; 0 when this peer does not estimate.
    target_bps: Arc<AtomicU64>,
    /// Packets the viewer's feedback has covered so far.
    reported: Arc<AtomicU64>,
    /// Set when the viewer asked for a keyframe (PLI or FIR).
    keyframe_wanted: Arc<AtomicBool>,
    /// Ends the task that reads the viewer's keyframe requests.
    closed: Arc<AtomicBool>,
    vpn: Arc<Mutex<VpnHold>>,
}

impl Publisher {
    /// A publisher that sends at whatever rate it is given.
    pub async fn new(bind: IpAddr) -> Result<Self> {
        Self::build(bind, None).await
    }

    /// A publisher whose send rate is estimated from the viewer's feedback,
    /// starting at (and never above) `ceiling_kbps`; read it with
    /// [`target_kbps`](Self::target_kbps). Starting at the ceiling means a
    /// viewer that sends no feedback gets the same stream as `new`.
    pub async fn adaptive(bind: IpAddr, ceiling_kbps: u32) -> Result<Self> {
        Self::build(bind, Some(ceiling_kbps)).await
    }

    async fn build(bind: IpAddr, ceiling_kbps: Option<u32>) -> Result<Self> {
        let target_bps = Arc::new(AtomicU64::new(0));
        let reported = Arc::new(AtomicU64::new(0));
        let loss = Arc::new(Loss::default());
        let estimator = ceiling_kbps.map(|ceiling| {
            let ceiling = f64::from(ceiling.max(300)) * 1000.0;
            target_bps.store(ceiling as u64, Ordering::Relaxed);
            ReportingEstimator {
                inner: Gcc::new(ceiling, MIN_TARGET_KBPS * 1000.0, ceiling),
                target_bps: Arc::clone(&target_bps),
                reported: Arc::clone(&reported),
                loss: Arc::clone(&loss),
            }
        });
        let mut media = MediaEngine::default();
        media
            .register_codec(h264(), RtpCodecKind::Video)
            .map_err(|_| anyhow!("cannot register H.264"))?;
        media
            .register_codec(opus(), RtpCodecKind::Audio)
            .map_err(|_| anyhow!("cannot register Opus"))?;
        let (signal_tx, signals) = channel(SIGNAL_QUEUE);
        let connected = Arc::new(AtomicBool::new(false));
        let vpn = Arc::new(Mutex::new(VpnHold {
            holding: vpn_blocked() || !vpn_allowed(),
            blocked: vpn_blocked(),
            ..VpnHold::default()
        }));
        let shared = Shared {
            signals: signal_tx.clone(),
            connected: Arc::clone(&connected),
            packets: Arc::new(AtomicU64::new(0)),
            sound: Arc::default(),
            vpn: Arc::clone(&vpn),
        };
        let connection = connect(bind, media, shared, estimator, true).await?;
        let ssrc = rand_ssrc();
        let track = Arc::new(
            TrackLocalStaticSample::new(
                Instant::now(),
                MediaStreamTrack::new(
                    "mirage-stream".to_owned(),
                    "mirage-video".to_owned(),
                    "mirage-video".to_owned(),
                    RtpCodecKind::Video,
                    vec![RTCRtpEncodingParameters {
                        rtp_coding_parameters: RTCRtpCodingParameters {
                            ssrc: Some(ssrc),
                            ..Default::default()
                        },
                        codec: h264().rtp_codec,
                        ..Default::default()
                    }],
                ),
            )
            .map_err(|_| anyhow!("cannot create the video track"))?,
        );
        connection
            .add_track(Arc::clone(&track) as Arc<dyn TrackLocal>)
            .await
            .context("cannot add the video track")?;
        // Keyframe requests reach the application through `KeyframeForwarder`.
        // The wait is bounded so that closing never waits on the track's lock.
        let keyframe_wanted = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        {
            let (track, wanted, closed) = (
                Arc::clone(&track),
                Arc::clone(&keyframe_wanted),
                Arc::clone(&closed),
            );
            tokio::spawn(async move {
                while !closed.load(Ordering::Acquire) {
                    match tokio::time::timeout(Duration::from_millis(250), track.poll()).await {
                        Ok(Some(TrackLocalEvent::OnRtcpPacket(packets))) => {
                            if packets.iter().any(|p| is_keyframe_request(p.as_ref())) {
                                wanted.store(true, Ordering::Release);
                            }
                        }
                        // Not bound yet (no answer) or unbound: look again shortly.
                        Ok(_) => tokio::time::sleep(Duration::from_millis(250)).await,
                        Err(_) => {}
                    }
                }
            });
        }
        // Like the official publisher: video then a send-only Opus audio
        // section in the same stream. Nothing goes out on it unless the share
        // sends the computer's sound.
        let audio_ssrc = rand_ssrc();
        let audio = Arc::new(TrackLocalStaticRTP::new(MediaStreamTrack::new(
            "mirage-stream".to_owned(),
            "mirage-audio".to_owned(),
            "mirage-audio".to_owned(),
            RtpCodecKind::Audio,
            vec![RTCRtpEncodingParameters {
                rtp_coding_parameters: RTCRtpCodingParameters {
                    ssrc: Some(audio_ssrc),
                    ..Default::default()
                },
                codec: opus().rtp_codec,
                ..Default::default()
            }],
        )));
        connection
            .add_track(Arc::clone(&audio) as Arc<dyn TrackLocal>)
            .await
            .context("cannot add the audio track")?;
        // The official publisher's sections are send-only, not send-receive.
        for transceiver in connection.get_transceivers().await {
            transceiver
                .set_direction(RTCRtpTransceiverDirection::Sendonly)
                .await
                .context("cannot make a section send-only")?;
        }
        Ok(Self {
            connection,
            track,
            ssrc,
            sound: SoundTrack {
                track: audio,
                ssrc: audio_ssrc,
                payload_type: Arc::default(),
                clock: Arc::new(Mutex::new(SoundClock {
                    // Any start will do, as long as streams differ.
                    sequence: (rand_ssrc() >> 8) as u16,
                    timestamp: rand_ssrc(),
                    last: None,
                    previous: None,
                })),
                loss,
            },
            picture: tokio::sync::Mutex::default(),
            payload_type: Mutex::new(None),
            remote: Remote::default(),
            signal_tx,
            signals,
            connected,
            target_bps,
            reported,
            keyframe_wanted,
            closed,
            vpn,
        })
    }

    /// Packets the viewer's congestion feedback has covered; 0 on a peer
    /// without congestion control, or when the viewer sends no feedback.
    pub fn feedback_packets(&self) -> u64 {
        self.reported.load(Ordering::Relaxed)
    }

    /// Packets the viewer reported as lost so far.
    pub fn lost_packets(&self) -> u64 {
        self.sound.loss.packets.load(Ordering::Relaxed)
    }

    /// The path media takes, for the log: candidate kinds, address families,
    /// whether either end is a VPN/carrier-NAT address (100.64.0.0/10), and the
    /// round trip. Never an address.
    pub async fn path_summary(&self) -> Option<String> {
        let report = self
            .connection
            .get_stats(Instant::now(), StatsSelector::None)
            .await;
        let (mut pair, mut locals, mut remotes) = (None, Vec::new(), Vec::new());
        for entry in report.iter() {
            match entry {
                RTCStatsReportEntry::IceCandidatePair(p) if p.nominated => pair = Some(p),
                RTCStatsReportEntry::LocalCandidate(c) => locals.push(c),
                RTCStatsReportEntry::RemoteCandidate(c) => remotes.push(c),
                _ => {}
            }
        }
        let pair = pair?;
        let describe = |list: &[&rtc::statistics::stats::ice_candidate::RTCIceCandidateStats],
                        id: &str| {
            let c = list.iter().find(|c| c.stats.id.ends_with(id))?;
            let ip = c.address.as_deref().and_then(|a| a.parse::<IpAddr>().ok());
            let family = match ip {
                Some(IpAddr::V6(_)) => "ipv6",
                Some(IpAddr::V4(_)) => "ipv4",
                None => "other",
            };
            let shared_range = matches!(ip, Some(IpAddr::V4(v4)) if v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]));
            Some(format!(
                "{} {} {}{}",
                c.protocol,
                c.candidate_type,
                family,
                if shared_range { " (100.64/10)" } else { "" }
            ))
        };
        Some(format!(
            "local {}, remote {}, rtt {:.0} ms",
            describe(&locals, &pair.local_candidate_id)?,
            describe(&remotes, &pair.remote_candidate_id)?,
            pair.current_round_trip_time * 1000.0
        ))
    }

    /// Whether the viewer asked for a keyframe since the last call.
    pub fn take_keyframe_request(&self) -> bool {
        self.keyframe_wanted.swap(false, Ordering::AcqRel)
    }

    /// The rate the picture may use, in kbit/s; `None` for a publisher
    /// without congestion control.
    pub fn target_kbps(&self) -> Option<u32> {
        match self.target_bps.load(Ordering::Relaxed) {
            0 => None,
            bps => Some(u32::try_from(bps / 1000).unwrap_or(u32::MAX)),
        }
    }

    /// The SDP offer for `respondjoinstreamrequest`, in the next SDP layout of
    /// the experiment (see `sdp`).
    pub async fn offer(&self) -> Result<String> {
        let (level, version) = crate::sdp::next_level();
        self.offer_with(level, version).await
    }

    /// The offer written at a given SDP level (see `sdp`).
    pub async fn offer_with(&self, level: u8, version: u32) -> Result<String> {
        let offer = self
            .connection
            .create_offer(None)
            .await
            .context("cannot create the offer")?;
        let text = offer.sdp.clone();
        self.connection
            .set_local_description(offer)
            .await
            .context("cannot set the local description")?;
        Ok(crate::sdp::shape(&text, level, version))
    }

    /// Applies a signal relayed from the viewer.
    pub async fn apply(&self, signal: Signal) -> Result<()> {
        match signal {
            Signal::Answer(sdp) => {
                let sdp = {
                    let mut hold = self.vpn.lock().unwrap_or_else(|e| e.into_inner());
                    if hold.holding {
                        let (sdp, inline) = split_vpn_candidates(&sdp);
                        for candidate in inline.into_iter().take(PENDING_CANDIDATES) {
                            let init = candidate_init(candidate, None, Some(0));
                            hold.remote.push(init);
                        }
                        sdp
                    } else {
                        sdp
                    }
                };
                let answer =
                    RTCSessionDescription::answer(sdp).map_err(|_| anyhow!("malformed answer"))?;
                self.connection
                    .set_remote_description(answer)
                    .await
                    .context("answer rejected")?;
                // Each sender's negotiated codec, told apart by its kind.
                let (mut video, mut audio) = (None, None);
                for sender in self.connection.get_senders().await {
                    let parameters = sender
                        .get_parameters()
                        .await
                        .context("cannot read the negotiated codec")?;
                    if let Some(codec) = parameters.rtp_parameters.codecs.first() {
                        if codec
                            .rtp_codec
                            .mime_type
                            .eq_ignore_ascii_case(MIME_TYPE_OPUS)
                        {
                            audio = Some(codec.payload_type);
                        } else {
                            video = Some(codec.payload_type);
                        }
                    }
                }
                let video = video.ok_or_else(|| anyhow!("the viewer accepted no video codec"))?;
                *self.payload_type.lock().unwrap_or_else(|e| e.into_inner()) = Some(video);
                // A viewer that declines sound still gets the picture.
                *self
                    .sound
                    .payload_type
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = audio;
                open_remote(&self.connection, &self.remote).await
            }
            Signal::IceCandidate { sdp, mid, m_line } => {
                let vpn = is_vpn_candidate(&sdp);
                let candidate = candidate_init(sdp, mid, m_line);
                if vpn {
                    let mut hold = self.vpn.lock().unwrap_or_else(|e| e.into_inner());
                    if hold.holding {
                        if hold.remote.len() < PENDING_CANDIDATES {
                            hold.remote.push(candidate);
                        }
                        return Ok(());
                    }
                }
                apply_candidate(&self.connection, &self.remote, candidate).await
            }
        }
    }

    /// Lets the connection use Tailscale from now on: the tunnel's candidates
    /// of both ends, held so far, are relayed and tried. Called when no direct
    /// path connected; calling it again does nothing.
    ///
    /// The tunnel is not offered from the start because ICE would choose it
    /// (a friend's 0.2.7 log: "host (100.64/10)" at both ends) and Tailscale's
    /// rate-limited relays made the picture unwatchable. Never using it left
    /// friends whose routers allow no direct path with no picture at all.
    pub async fn use_vpn(&self) {
        let held = {
            let mut hold = self.vpn.lock().unwrap_or_else(|e| e.into_inner());
            if !hold.holding || hold.blocked {
                return;
            }
            std::mem::take(&mut *hold)
        };
        tracing::info!(
            local = held.local.len(),
            remote = held.remote.len(),
            "no direct path yet; trying the VPN"
        );
        for signal in held.local {
            let _ = self.signal_tx.try_send(signal);
        }
        for candidate in held.remote {
            // A bad candidate is harmless.
            let _ = apply_candidate(&self.connection, &self.remote, candidate).await;
        }
    }

    /// Local ICE candidates to relay to the viewer.
    pub fn signals(&mut self) -> &mut Receiver<Signal> {
        &mut self.signals
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    /// Sends one encoded access unit (Annex-B H.264) captured at `time_100ns`,
    /// on any clock that only moves forward.
    ///
    /// The viewer lines the picture up with the sound by these times. The
    /// track counts a sample's length after its own timestamp, but how long a
    /// picture stays is only known when the next one comes; so the clock is
    /// moved first, with an empty sample that sends nothing.
    pub async fn send_frame(&self, annex_b: Vec<u8>, time_100ns: i64) -> Result<()> {
        let mut clock = self.picture.lock().await;
        self.negotiated()?;
        let step = clock.advance(time_100ns);
        if step > 0 {
            self.send_sample(Vec::new(), ticks_90khz(step)).await?;
        }
        self.send_sample(annex_b, Duration::ZERO).await
    }

    fn negotiated(&self) -> Result<PayloadType> {
        self.payload_type
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ok_or_else(|| anyhow!("the viewer has not answered yet"))
    }

    /// Sends one encoded access unit (Annex-B H.264) that lasts `duration`.
    pub async fn send_sample(&self, annex_b: Vec<u8>, duration: Duration) -> Result<()> {
        let payload_type = self.negotiated()?;
        self.track
            .sample_writer(self.ssrc, payload_type)
            .write_sample(&Sample {
                data: annex_b.into(),
                duration,
                ..Sample::new(Instant::now())
            })
            .await
            .map_err(|_| anyhow!("cannot send the sample"))
    }

    /// The stream's sound, to be sent from anywhere: it must not wait for
    /// whoever is busy with the picture.
    pub fn sound(&self) -> SoundTrack {
        self.sound.clone()
    }

    pub async fn close(&self) {
        self.closed.store(true, Ordering::Release);
        let _ = self.connection.close().await;
    }
}

fn rand_ssrc() -> u32 {
    // Not a secret: the SSRC only has to differ between streams.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos());
    nanos | 1
}

/// Receives one stream and counts its packets: the far end in tests (the
/// client's own viewer lives in the bridge).
pub struct Viewer {
    connection: Arc<dyn PeerConnection>,
    remote: Remote,
    signals: Receiver<Signal>,
    packets: Arc<AtomicU64>,
    sound: Arc<Mutex<SoundArrivals>>,
}

impl Viewer {
    pub async fn new(bind: IpAddr) -> Result<Self> {
        let mut media = MediaEngine::default();
        media
            .register_codec(h264(), RtpCodecKind::Video)
            .map_err(|_| anyhow!("cannot register H.264"))?;
        media
            .register_codec(opus(), RtpCodecKind::Audio)
            .map_err(|_| anyhow!("cannot register Opus"))?;
        let (signal_tx, signals) = channel(SIGNAL_QUEUE);
        let sound = Arc::new(Mutex::new(SoundArrivals::default()));
        let packets = Arc::new(AtomicU64::new(0));
        let shared = Shared {
            signals: signal_tx,
            connected: Arc::new(AtomicBool::new(false)),
            packets: Arc::clone(&packets),
            sound: Arc::clone(&sound),
            vpn: Arc::default(),
        };
        Ok(Self {
            connection: connect(bind, media, shared, None, false).await?,
            remote: Remote::default(),
            signals,
            packets,
            sound,
        })
    }

    /// Takes the publisher's offer and returns the answer to relay back.
    pub async fn accept_offer(&self, sdp: &str) -> Result<String> {
        let offer =
            RTCSessionDescription::offer(sdp.to_owned()).map_err(|_| anyhow!("malformed offer"))?;
        self.connection
            .set_remote_description(offer)
            .await
            .context("offer rejected")?;
        open_remote(&self.connection, &self.remote).await?;
        let answer = self
            .connection
            .create_answer(None)
            .await
            .context("cannot create the answer")?;
        let text = answer.sdp.clone();
        self.connection
            .set_local_description(answer)
            .await
            .context("cannot set the local description")?;
        Ok(text)
    }

    pub async fn apply(&self, signal: Signal) -> Result<()> {
        match signal {
            Signal::Answer(_) => bail!("a viewer does not take an answer"),
            Signal::IceCandidate { sdp, mid, m_line } => {
                apply_candidate(
                    &self.connection,
                    &self.remote,
                    candidate_init(sdp, mid, m_line),
                )
                .await
            }
        }
    }

    /// Local ICE candidates to relay to the publisher.
    pub fn signals(&mut self) -> &mut Receiver<Signal> {
        &mut self.signals
    }

    /// Sound packets received so far and the longest wait between two of them.
    pub fn sound(&self) -> (u64, Duration) {
        let sound = self.sound.lock().unwrap_or_else(|e| e.into_inner());
        (sound.packets, sound.longest_gap)
    }

    /// Picture packets received so far.
    pub fn packets(&self) -> u64 {
        self.packets.load(Ordering::Relaxed)
    }

    pub async fn close(&self) {
        let _ = self.connection.close().await;
    }
}

#[cfg(test)]
mod rate_tests {
    use super::*;

    #[test]
    fn headroom_goes_to_the_pacer_not_to_the_picture() {
        let target_bps = Arc::new(AtomicU64::new(0));
        let estimator = ReportingEstimator {
            inner: Gcc::new(6_000_000.0, 300_000.0, 6_000_000.0),
            target_bps: Arc::clone(&target_bps),
            reported: Arc::default(),
            loss: Arc::default(),
        };
        estimator.publish();
        assert_eq!(estimator.target_bitrate(), 9_000_000.0);
        assert_eq!(target_bps.load(Ordering::Relaxed), 6_000_000);
    }

    #[test]
    fn inline_vpn_candidates_are_taken_out_of_a_description() {
        let lan = "a=candidate:1 1 udp 2130706431 192.168.1.2 5000 typ host\r\n";
        let vpn = "a=candidate:2 1 udp 2130706431 100.64.0.7 5000 typ host\r\n";
        let sdp = format!("v=0\r\n{lan}{vpn}a=end-of-candidates\r\n");
        let (kept, taken) = split_vpn_candidates(&sdp);
        assert_eq!(kept, format!("v=0\r\n{lan}a=end-of-candidates\r\n"));
        assert_eq!(taken.len(), 1);
        assert!(taken[0].starts_with("candidate:2 "));
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[test]
    fn the_picture_clock_follows_the_capture_without_drifting() {
        let mut clock = PictureClock::default();
        assert_eq!(clock.advance(5_000), 0);
        // 60 fps for an hour, then a still screen for a minute.
        let mut total = 0;
        for frame in 1..=216_000i64 {
            total += clock.advance(5_000 + frame * 10_000_000 / 60);
        }
        assert_eq!(total, 3_600 * 90_000);
        assert_eq!(clock.advance(5_000 + 3_660 * 10_000_000), 60 * 90_000);
        // The same or an earlier time still gives a new timestamp.
        assert_eq!(clock.advance(0), 1);
        for ticks in [1u64, 1_500, 3_003, 90_000 * 60] {
            let samples = (ticks_90khz(ticks).as_secs_f64() * 90_000.0) as u32;
            assert_eq!(u64::from(samples), ticks);
        }
    }

    #[test]
    fn a_pause_in_the_sound_moves_its_clock() {
        let mut clock = SoundClock {
            sequence: u16::MAX,
            timestamp: 0,
            last: None,
            previous: None,
        };
        let start = Instant::now();
        let mut at = |ms: u64| {
            let packet = clock.packet(start + Duration::from_millis(ms), 1, 111, vec![0]);
            (
                packet.header.sequence_number,
                packet.header.timestamp,
                packet.header.marker,
            )
        };
        assert_eq!(at(0), (u16::MAX, 0, false));
        assert_eq!(at(35), (0, 960, false), "a late turn is not a pause");
        assert_eq!(at(1_035), (1, 960 * 51, true));
        assert_eq!(at(1_055), (2, 960 * 52, false));
    }
}

#[cfg(test)]
mod configuration_tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn loopback_peers_use_no_stun_servers() {
        for bind in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ] {
            assert!(configuration(bind).ice_servers().is_empty());
        }
    }

    #[test]
    fn network_peers_use_the_three_official_stun_servers() {
        let config = configuration(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let servers = config.ice_servers();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].urls, STUN_SERVERS.map(String::from).to_vec());
        // A TURN URL would fail here for lack of credentials; STUN needs none.
        assert!(servers[0].urls().is_ok());
        assert!(servers[0].urls.iter().all(|url| url.starts_with("stun:")));
    }
}

#[cfg(test)]
mod addr_tests {
    use super::*;

    #[test]
    fn vpn_candidates_are_told_apart_by_address() {
        let ip = |t: &str| t.parse::<IpAddr>().unwrap();
        for (address, vpn) in [
            ("100.64.15.101", true),
            ("fd7a:115c:a1e0::1", true),
            ("192.168.8.8", false),
            ("2804::1", false),
        ] {
            let line = format!("candidate:1 1 udp 2130706431 {address} 5000 typ host");
            assert_eq!(is_vpn_candidate(&line), vpn, "{address}");
        }
        assert!(!is_vpn_candidate("garbage"));
        assert!(!is_vpn_address(ip("100.128.0.1")));
        assert!(!is_vpn_address(ip("fd00::1")));
    }

    #[test]
    fn loopback_and_link_local_addresses_are_left_out() {
        let ok = |text: &str| usable_host_address(text.parse().unwrap());
        assert!(ok("192.168.1.20"));
        assert!(ok("10.0.0.5"));
        assert!(ok("203.0.113.9"));
        assert!(ok("2804:14c::1"));
        assert!(ok("100.104.239.60"), "Tailscale: may be the only path");
        assert!(ok("fd7a:115c:a1e0::1"), "Tailscale IPv6 (ULA)");
        assert!(!ok("127.0.0.1"));
        assert!(!ok("::1"));
        assert!(!ok("169.254.3.4"));
        assert!(!ok("fe80::1"));
    }

    #[test]
    fn every_interface_means_each_usable_address() {
        let addrs = udp_addrs(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        assert!(!addrs.is_empty());
        for addr in &addrs {
            let ip = addr.parse::<SocketAddr>().unwrap().ip();
            assert!(
                ip.is_unspecified() || usable_host_address(ip),
                "{ip} should be left out"
            );
        }
        // A peer pinned to one address stays on it.
        assert_eq!(udp_addrs(IpAddr::V4(Ipv4Addr::LOCALHOST)), ["127.0.0.1:0"]);
    }
}
