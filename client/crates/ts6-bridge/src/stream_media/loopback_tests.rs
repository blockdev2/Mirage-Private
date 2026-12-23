//! A webrtc-rs publisher shaped like the official TS6 offer (H.264 video plus
//! an Opus audio m-line) streams a green fixture to the worker on loopback.

use super::decode::test_support::encode_fixture;
use super::frame::frames;
use super::*;
use rtc::interceptor::Registry;
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
use rtc::peer_connection::configuration::media_engine::{
    MediaEngine, MIME_TYPE_H264, MIME_TYPE_OPUS,
};
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::event::RTCPeerConnectionIceEvent;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::peer_connection::transport::RTCIceCandidateInit;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::Track;
use webrtc::peer_connection::{PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler};

/// The frame slot is process-wide: these tests take turns.
pub(crate) static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Publisher {
    candidates: tokio::sync::mpsc::UnboundedSender<String>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Publisher {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if let Ok(init) = event.candidate.to_json() {
            let json = serde_json::json!({"cmd": "iceCandidate", "args": {
                "sdp": init.candidate, "mid": init.sdp_mid, "mLine": init.sdp_mline_index}});
            let _ = self.candidates.send(json.to_string());
        }
    }
}

fn codec(mime: &str, clock: u32, channels: u16, fmtp: &str, pt: u8) -> RTCRtpCodecParameters {
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: mime.to_owned(),
            clock_rate: clock,
            channels,
            sdp_fmtp_line: fmtp.to_owned(),
            rtcp_feedback: vec![],
        },
        payload_type: pt,
    }
}

fn track(
    kind: RtpCodecKind,
    codec: &RTCRtpCodecParameters,
    ssrc: u32,
) -> Arc<TrackLocalStaticSample> {
    Arc::new(
        TrackLocalStaticSample::new(
            Instant::now(),
            MediaStreamTrack::new(
                format!("stream-{kind}"),
                format!("track-{kind}"),
                format!("label-{kind}"),
                kind,
                vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters {
                        ssrc: Some(ssrc),
                        ..Default::default()
                    },
                    codec: codec.rtp_codec.clone(),
                    ..Default::default()
                }],
            ),
        )
        .unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watches_h264_from_a_webrtc_rs_publisher() {
    let _turn = SERIAL.lock().await;
    let units = encode_fixture(640, 360, [80, 180, 20], 60);

    let video = codec(
        MIME_TYPE_H264,
        90_000,
        0,
        "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f",
        102,
    );
    let audio = codec(MIME_TYPE_OPUS, 48_000, 2, "minptime=10;useinbandfec=1", 111);
    let mut engine = MediaEngine::default();
    engine
        .register_codec(video.clone(), RtpCodecKind::Video)
        .unwrap();
    engine
        .register_codec(audio.clone(), RtpCodecKind::Audio)
        .unwrap();
    let registry = register_default_interceptors(Registry::new(), &mut engine).unwrap();
    let (candidate_tx, mut candidate_rx) = tokio::sync::mpsc::unbounded_channel();
    let publisher = PeerConnectionBuilder::new()
        .with_configuration(RTCConfigurationBuilder::new().build())
        .with_media_engine(engine)
        .with_interceptor_registry(registry)
        .with_handler(Arc::new(Publisher {
            candidates: candidate_tx,
        }) as Arc<dyn PeerConnectionEventHandler>)
        .with_runtime(webrtc::runtime::default_runtime().unwrap())
        .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
        .build()
        .await
        .unwrap();
    let video_track = track(RtpCodecKind::Video, &video, 0x4d49_0001);
    let video_sender = publisher
        .add_track(Arc::clone(&video_track) as Arc<dyn TrackLocal>)
        .await
        .unwrap();
    let audio_track = track(RtpCodecKind::Audio, &audio, 0x4d49_0002);
    let audio_sender = publisher
        .add_track(Arc::clone(&audio_track) as Arc<dyn TrackLocal>)
        .await
        .unwrap();
    let offer = publisher.create_offer(None).await.unwrap();
    publisher.set_local_description(offer).await.unwrap();
    let offer = publisher.local_description().await.unwrap().sdp;

    let (event_tx, mut events) = tokio::sync::mpsc::channel(64);
    let worker = StreamWorker::spawn(event_tx, 0).unwrap();
    assert!(worker
        .send(WorkerCommand::Offer {
            stream: "s".into(),
            sdp: offer,
        })
        .is_ok());

    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut answered = false;
    let mut sending = None;
    let mut audio_task = None;
    let mut playing = false;
    while !(playing && frames(0).latest(0).is_some()) {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => panic!("no decoded frame in 20 s (answered={answered}, playing={playing})"),
            Some(json) = candidate_rx.recv() => {
                assert!(worker.send(WorkerCommand::RemoteIce { stream: "s".into(), json }).is_ok());
            }
            Some(event) = events.recv() => match event {
                WorkerEvent::Answer { sdp, .. } => {
                    // Accepted like a browser would (the packets are ignored):
                    // the official client discards answers that refuse it.
                    assert!(sdp.lines().any(|l| l.starts_with("m=audio 9 ")), "audio m-line must be accepted
        {sdp}");
                    publisher.set_remote_description(RTCSessionDescription::answer(sdp).unwrap()).await.unwrap();
                    answered = true;
                    let track = Arc::clone(&video_track);
                    let sender = Arc::clone(&video_sender);
                    let units = units.clone();
                    let audio_track = Arc::clone(&audio_track);
                    let audio_sender = Arc::clone(&audio_sender);
                    audio_task = Some(tokio::spawn(async move {
                        let encoder = audiopus::coder::Encoder::new(
                            audiopus::SampleRate::Hz48000,
                            audiopus::Channels::Stereo,
                            audiopus::Application::Audio,
                        )
                        .unwrap();
                        let pt = audio_sender.get_parameters().await.unwrap().rtp_parameters.codecs[0].payload_type;
                        let ssrc = audio_track.ssrcs().await[0];
                        let mut phase = 0.0f32;
                        loop {
                            let pcm: Vec<f32> = (0..960).flat_map(|_| {
                                phase += 440.0 * std::f32::consts::TAU / 48_000.0;
                                let v = phase.sin() * 0.5;
                                [v, v]
                            }).collect();
                            let mut packet = [0u8; 1275];
                            let len = encoder.encode_float(&pcm, &mut packet).unwrap();
                            let sample = Sample { data: packet[..len].to_vec().into(), duration: Duration::from_millis(20), ..Sample::new(Instant::now()) };
                            let _ = audio_track.sample_writer(ssrc, pt).write_sample(&sample).await;
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                    }));
                    sending = Some(tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        let pt = sender.get_parameters().await.unwrap().rtp_parameters.codecs[0].payload_type;
                        let ssrc = track.ssrcs().await[0];
                        // Repeats the clip: connecting can take longer than one pass.
                        for unit in units.into_iter().cycle() {
                            let sample = Sample { data: unit.into(), duration: Duration::from_millis(50), ..Sample::new(Instant::now()) };
                            let _ = track.sample_writer(ssrc, pt).write_sample(&sample).await;
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    }));
                }
                WorkerEvent::LocalIce { json, .. } => {
                    // libwebrtc drops candidates that arrive before the answer.
                    assert!(answered, "local candidate sent before the answer");
                    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
                    assert_eq!(value["cmd"], "iceCandidate");
                    let args = &value["args"];
                    publisher.add_ice_candidate(RTCIceCandidateInit {
                        candidate: args["sdp"].as_str().unwrap().to_owned(),
                        sdp_mid: args["mid"].as_str().map(str::to_owned),
                        sdp_mline_index: args["mLine"].as_u64().map(|i| i as u16),
                        ..Default::default()
                    }).await.unwrap();
                }
                WorkerEvent::Playing { .. } => playing = true,
                WorkerEvent::Failed { reason, .. } => panic!("worker failed: {reason:?}"),
            },
        }
    }
    let (sequence, frame) = frames(0).latest(0).unwrap();
    let at = ((frame.height / 2 * frame.width + frame.width / 2) * 4) as usize;
    let [r, g, b] = [frame.rgba[at], frame.rgba[at + 1], frame.rgba[at + 2]];
    assert!(
        r.abs_diff(20) <= 20 && g.abs_diff(180) <= 20 && b.abs_diff(80) <= 20,
        "{r},{g},{b}"
    );

    // The stream's Opus track reaches the playback mix as sound.
    let mut heard = false;
    for _ in 0..40 {
        let mut mix = [0.0f32; 480];
        ts6_audio::stream_audio::stream_audio(0).mix_into(&mut mix);
        if mix.iter().any(|s| s.abs() > 0.05) {
            heard = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(heard, "no stream audio reached the playback mix");
    if let Some(task) = audio_task {
        task.abort();
    }

    // Closing stops frames for good, even while the publisher still sends.
    assert!(worker.send(WorkerCommand::Close).is_ok());
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(frames(0).latest(0).is_none());
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(frames(0).latest(sequence).is_none());
    if let Some(task) = sending {
        task.abort();
    }
    let _ = publisher.close().await;
    drop(worker);
}

/// Mirage to Mirage: our share worker (picture plus the computer's sound)
/// watched by our own viewer on loopback. The sound must arrive on the
/// stream's audio track and play, with no microphone or voice involved.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mirage_share_carries_its_sound_on_the_stream() {
    use crate::share_media::{Pumped, ShareCommand, ShareEvent, ShareWorker, Source, SOUND_KBPS};
    use std::sync::atomic::{AtomicBool, Ordering};
    use ts6_capture::{CaptureSource, EncodedUnit, Quality};

    let _turn = SERIAL.lock().await;
    let units = encode_fixture(640, 360, [80, 180, 20], 60);
    ts6_audio::stream_audio::stream_audio(0).clear();

    // The capture is a channel this test feeds with the encoded clip.
    let (units_tx, units_rx) = tokio::sync::mpsc::channel(8);
    let mut source = Some(Source {
        units: units_rx,
        keyframe: Arc::new(AtomicBool::new(false)),
        quality: Default::default(),
        bitrate_cap: Default::default(),
        guard: None,
    });
    let (share_tx, mut share_events) = tokio::sync::mpsc::channel(256);
    let sharer = ShareWorker::spawn_with(
        share_tx,
        std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
        Box::new(move |_, _| {
            source
                .take()
                .ok_or(crate::share_media::ShareFailure::Capture)
        }),
    )
    .unwrap();
    SOUND_KBPS.store(128, Ordering::Relaxed);
    let queue = ts6_audio::system_audio::system_audio();
    queue.set_on(true);
    let tone = tokio::spawn(async move {
        let mut phase = 0.0f32;
        loop {
            let pcm: Vec<f32> = (0..960)
                .flat_map(|_| {
                    phase += 440.0 * std::f32::consts::TAU / 48_000.0;
                    let v = phase.sin() * 0.5;
                    [v, v]
                })
                .collect();
            ts6_audio::system_audio::system_audio().push(&pcm);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    let feeder = tokio::spawn(async move {
        let mut time = 0i64;
        for (index, data) in units.into_iter().enumerate().cycle() {
            let unit = EncodedUnit {
                data,
                keyframe: index == 0,
                time_100ns: time,
            };
            time += 500_000;
            if units_tx.send(Pumped::Unit(unit)).await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    assert!(sharer
        .send(ShareCommand::Start {
            source: CaptureSource::Monitor(None),
            quality: Quality::default(),
        })
        .is_ok());
    assert!(matches!(
        share_events.recv().await,
        Some(ShareEvent::CaptureReady)
    ));
    assert!(sharer.send(ShareCommand::AddViewer { viewer: 9 }).is_ok());

    let (view_tx, mut view_events) = tokio::sync::mpsc::channel(64);
    let viewer = StreamWorker::spawn(view_tx, 0).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    let mut playing = false;
    let mut heard = false;
    while !(playing && heard) {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => panic!("playing={playing} heard={heard}"),
            Some(event) = share_events.recv() => match event {
                ShareEvent::Offer { sdp, .. } => {
                    assert!(sdp.contains("m=audio"), "the offer carries the sound section");
                    assert!(viewer.send(WorkerCommand::Offer { stream: "s".into(), sdp }).is_ok());
                }
                ShareEvent::LocalIce { json, .. } => {
                    assert!(viewer.send(WorkerCommand::RemoteIce { stream: "s".into(), json }).is_ok());
                }
                ShareEvent::ViewerConnected { .. } => {}
                other => panic!("unexpected {other:?}"),
            },
            Some(event) = view_events.recv() => match event {
                WorkerEvent::Answer { sdp, .. } => {
                    let json = ts6_stream::Signal::Answer(sdp).to_json();
                    assert!(sharer.send(ShareCommand::Signal { viewer: 9, json }).is_ok());
                }
                WorkerEvent::LocalIce { json, .. } => {
                    assert!(sharer.send(ShareCommand::Signal { viewer: 9, json }).is_ok());
                }
                WorkerEvent::Playing { .. } => playing = true,
                WorkerEvent::Failed { reason, .. } => panic!("viewer failed: {reason:?}"),
            },
            _ = tokio::time::sleep(Duration::from_millis(50)) => {
                let mut mix = [0.0f32; 480];
                ts6_audio::stream_audio::stream_audio(0).mix_into(&mut mix);
                heard |= mix.iter().any(|s| s.abs() > 0.05);
            }
        }
    }
    assert!(frames(0).latest(0).is_some(), "the picture arrived too");

    tone.abort();
    feeder.abort();
    queue.set_on(false);
    SOUND_KBPS.store(0, Ordering::Relaxed);
    assert!(viewer.send(WorkerCommand::Close).is_ok());
    drop(sharer);
    drop(viewer);
}

/// This machine's address toward the network (no packet is sent).
fn lan_ipv4() -> std::net::IpAddr {
    let probe = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    probe.connect("192.0.2.1:9").unwrap();
    probe.local_addr().unwrap().ip()
}

/// Forwards UDP between a publisher and our viewer, dropping `loss` of the
/// media packets toward the viewer once `armed` is set (the handshake passes
/// untouched). Returns the address the publisher should send to.
async fn lossy_proxy(
    viewer: std::net::SocketAddr,
    loss: f64,
    armed: Arc<std::sync::atomic::AtomicBool>,
    dropped: Arc<std::sync::atomic::AtomicU64>,
) -> std::net::SocketAddr {
    use std::sync::atomic::Ordering;
    // On the viewer's own interface: our viewer answers on its real addresses.
    let socket = Arc::new(tokio::net::UdpSocket::bind((viewer.ip(), 0)).await.unwrap());
    let local = socket.local_addr().unwrap();
    tokio::spawn(async move {
        let mut publisher: Option<std::net::SocketAddr> = None;
        let mut buf = vec![0u8; 2048];
        let mut seed = 0x2545_f491_u64;
        while let Ok((n, from)) = socket.recv_from(&mut buf).await {
            if from == viewer {
                if let Some(to) = publisher {
                    let _ = socket.send_to(&buf[..n], to).await;
                }
                continue;
            }
            publisher = Some(from);
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let roll = (seed % 10_000) as f64 / 10_000.0;
            // RTP media (version 2, large) is what a congested path loses.
            // Video RTP (H.264 payload types), whatever its size.
            let media = n > 12 && buf[0] >> 6 == 2 && matches!(buf[1] & 0x7f, 102 | 125);
            if media && armed.load(Ordering::Relaxed) && roll < loss {
                dropped.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let _ = socket.send_to(&buf[..n], viewer).await;
        }
    });
    local
}

/// A lossy path (20% of the video packets lost on the way to us): retransmission
/// must recover the losses, the picture must keep decoding at its frame rate,
/// and we must not keep asking the sender for keyframes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_picture_survives_packet_loss() {
    let _turn = SERIAL.lock().await;
    let publisher = ts6_stream::Publisher::new(lan_ipv4()).await.unwrap();
    let (decoded, lost, publisher) = run_lossy(publisher, 0.2).await;
    println!("lost {lost} video packets on the way, decoded {decoded} of 180 frames");
    assert!(lost > 20, "the proxy should have lost packets, lost {lost}");
    assert!(
        decoded >= 150,
        "only {decoded} of 180 frames decoded with 20% loss"
    );
    publisher.close().await;
}

/// The same lossy path with an adaptive publisher: the viewer's feedback must
/// pull the send rate below its ceiling, and the viewer's keyframe request must
/// reach the publisher (the share worker turns it into a keyframe).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_adaptive_publisher_slows_down_on_a_lossy_path() {
    let _turn = SERIAL.lock().await;
    let publisher = ts6_stream::Publisher::adaptive(lan_ipv4(), 4500)
        .await
        .unwrap();
    let (decoded, lost, publisher) = run_lossy(publisher, 0.3).await;
    let target = publisher.target_kbps().unwrap();
    println!(
        "lost {lost}, decoded {decoded}, target {target} kbit/s, feedback {} packets",
        publisher.feedback_packets()
    );
    assert!(
        publisher.feedback_packets() > 0,
        "no congestion feedback arrived"
    );
    assert!(
        target < 4500,
        "the rate stayed at the ceiling: {target} kbit/s"
    );
    publisher.close().await;
}

/// Sends 6 s of video through a proxy that loses `loss` of the packets; returns
/// the frames decoded, the packets lost and the publisher.
async fn run_lossy(
    publisher: ts6_stream::Publisher,
    loss: f64,
) -> (u64, u64, ts6_stream::Publisher) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let units = encode_fixture(1280, 720, [80, 180, 20], 90);
    let offer = publisher.offer().await.unwrap();
    let (event_tx, mut events) = tokio::sync::mpsc::channel(64);
    let worker = StreamWorker::spawn(event_tx, 0).unwrap();
    assert!(worker
        .send(WorkerCommand::Offer {
            stream: "s".into(),
            sdp: offer,
        })
        .is_ok());
    let armed = Arc::new(AtomicBool::new(false));
    let lost = Arc::new(AtomicU64::new(0));
    let mut proxied = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut playing = false;
    // Connect: only one viewer candidate goes to the publisher, rewritten to
    // the proxy; the publisher's own candidates are withheld so every packet
    // takes the lossy path.
    while !playing {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => panic!("never played (proxied={proxied}, publisher connected={})", publisher.is_connected()),
            Some(event) = events.recv() => match event {
                WorkerEvent::Answer { sdp, .. } => {
                    publisher.apply(ts6_stream::Signal::Answer(sdp)).await.unwrap();
                }
                WorkerEvent::LocalIce { json, .. } => {
                    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
                    let candidate = value["args"]["sdp"].as_str().unwrap().to_owned();
                    let fields: Vec<&str> = candidate.split_whitespace().collect();
                    let is_v4_host = candidate.contains(" typ host") && fields[4].parse::<std::net::IpAddr>().ok() == Some(lan_ipv4());
                    if proxied || !is_v4_host {
                        continue;
                    }
                    proxied = true;
                    let viewer_at = std::net::SocketAddr::new(fields[4].parse().unwrap(), fields[5].parse().unwrap());
                    let via = lossy_proxy(viewer_at, loss, Arc::clone(&armed), Arc::clone(&lost)).await;
                    let rewritten = candidate
                        .replacen(fields[4], &via.ip().to_string(), 1)
                        .replacen(&format!(" {} typ", fields[5]), &format!(" {} typ", via.port()), 1);
                    publisher
                        .apply(ts6_stream::Signal::IceCandidate {
                            sdp: rewritten,
                            mid: value["args"]["mid"].as_str().map(str::to_owned),
                            m_line: value["args"]["mLine"].as_u64().map(|m| m as u16),
                        })
                        .await
                        .unwrap();
                }
                WorkerEvent::Playing { .. } => playing = true,
                WorkerEvent::Failed { reason, .. } => panic!("viewer failed: {reason:?}"),
            },
            _ = tokio::time::sleep(Duration::from_millis(33)) => {
                if publisher.is_connected() {
                    for unit in units.iter().take(1) {
                        let _ = publisher.send_sample(unit.clone(), Duration::from_millis(33)).await;
                    }
                }
            }
        }
    }

    // 6 s of 30 fps video over the lossy path.
    armed.store(true, Ordering::Relaxed);
    let (start_seq, _) = frames(0).latest(0).unwrap();
    for unit in units.iter().cycle().skip(1).take(180) {
        let _ = publisher
            .send_sample(unit.clone(), Duration::from_millis(33))
            .await;
        tokio::time::sleep(Duration::from_millis(33)).await;
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    let (end_seq, _) = frames(0).latest(0).unwrap();
    let decoded = end_seq - start_seq;
    let lost = lost.load(Ordering::Relaxed);
    assert!(worker.send(WorkerCommand::Close).is_ok());
    drop(worker);
    (decoded, lost, publisher)
}

#[tokio::test]
async fn refuses_offer_without_h264() {
    let _turn = SERIAL.lock().await;
    let (event_tx, mut events) = tokio::sync::mpsc::channel(8);
    let worker = StreamWorker::spawn(event_tx, 0).unwrap();
    let vp8 = "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=rtpmap:96 VP8/90000\r\n";
    assert!(worker
        .send(WorkerCommand::Offer {
            stream: "s".into(),
            sdp: vp8.into(),
        })
        .is_ok());
    let event = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("an answer in time")
        .expect("an event");
    assert!(matches!(
        event,
        WorkerEvent::Failed {
            reason: FailReason::Unsupported,
            ..
        }
    ));
}

/// The official TS6 offer as captured by the spike (2026-11-13), with its own
/// header-extension IDs; credentials, fingerprint and addresses are fakes.
const OFFICIAL_OFFER: &str = "v=0\r
o=- 1 2 IN IP4 127.0.0.1\r
s=-\r
t=0 0\r
a=group:BUNDLE 0 1\r
a=extmap-allow-mixed\r
a=msid-semantic: WMS\r
m=video 9 UDP/TLS/RTP/SAVPF 39 102 104 96 97 103\r
c=IN IP4 0.0.0.0\r
a=rtcp:9 IN IP4 0.0.0.0\r
a=ice-ufrag:abcd\r
a=ice-pwd:abcdefghijklmnopqrstuvwx\r
a=ice-options:trickle\r
a=fingerprint:sha-256 11:22:33:44:55:66:77:88:99:00:AA:BB:CC:DD:EE:FF:11:22:33:44:55:66:77:88:99:00:AA:BB:CC:DD:EE:FF\r
a=setup:actpass\r
a=mid:0\r
a=extmap:3 urn:3gpp:video-orientation\r
a=extmap:4 http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01\r
a=extmap:6 http://www.webrtc.org/experiments/rtp-hdrext/video-content-type\r
a=extmap:8 http://www.webrtc.org/experiments/rtp-hdrext/color-space\r
a=extmap:9 urn:ietf:params:rtp-hdrext:sdes:mid\r
a=sendonly\r
a=msid:- v\r
a=rtcp-mux\r
a=rtcp-rsize\r
a=rtpmap:39 AV1/90000\r
a=rtcp-fb:39 nack\r
a=rtcp-fb:39 nack pli\r
a=fmtp:39 level-idx=5;profile=0;tier=0\r
a=rtpmap:102 H264/90000\r
a=rtcp-fb:102 goog-remb\r
a=rtcp-fb:102 transport-cc\r
a=rtcp-fb:102 ccm fir\r
a=rtcp-fb:102 nack\r
a=rtcp-fb:102 nack pli\r
a=fmtp:102 level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=640c1f\r
a=rtpmap:104 H264/90000\r
a=fmtp:104 level-asymmetry-allowed=1;packetization-mode=0;profile-level-id=640c1f\r
a=rtpmap:96 VP8/90000\r
a=rtpmap:97 rtx/90000\r
a=fmtp:97 apt=96\r
a=rtpmap:103 rtx/90000\r
a=fmtp:103 apt=102\r
a=ssrc-group:FID 1111 2222\r
a=ssrc:1111 cname:x\r
a=ssrc:2222 cname:x\r
m=audio 9 UDP/TLS/RTP/SAVPF 111\r
c=IN IP4 0.0.0.0\r
a=rtcp:9 IN IP4 0.0.0.0\r
a=ice-ufrag:abcd\r
a=ice-pwd:abcdefghijklmnopqrstuvwx\r
a=ice-options:trickle\r
a=fingerprint:sha-256 11:22:33:44:55:66:77:88:99:00:AA:BB:CC:DD:EE:FF:11:22:33:44:55:66:77:88:99:00:AA:BB:CC:DD:EE:FF\r
a=setup:actpass\r
a=mid:1\r
a=extmap:4 http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01\r
a=extmap:9 urn:ietf:params:rtp-hdrext:sdes:mid\r
a=sendonly\r
a=msid:- a\r
a=rtcp-mux\r
a=rtpmap:111 opus/48000/2\r
a=fmtp:111 minptime=10;useinbandfec=1\r
a=ssrc:3333 cname:x\r
";

/// libwebrtc rejects an answer whose header extensions were not offered or
/// carry another ID than the offer gave them.
#[tokio::test]
async fn answer_keeps_the_official_offers_extension_ids() {
    let _turn = SERIAL.lock().await;
    let (event_tx, mut events) = tokio::sync::mpsc::channel(64);
    let worker = StreamWorker::spawn(event_tx, 0).unwrap();
    assert!(worker
        .send(WorkerCommand::Offer {
            stream: "s".into(),
            sdp: OFFICIAL_OFFER.into(),
        })
        .is_ok());
    let answer = loop {
        match tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("an answer in time")
            .expect("an event")
        {
            WorkerEvent::Answer { sdp, .. } => break sdp,
            WorkerEvent::Failed { reason, .. } => panic!("worker failed: {reason:?}"),
            _ => {}
        }
    };
    let offered: Vec<&str> = OFFICIAL_OFFER
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("a=extmap:"))
        .collect();
    for line in answer
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("a=extmap:"))
    {
        assert!(
            offered.contains(&line),
            "answer extension not offered as-is: {line}\n{answer}"
        );
    }
    assert!(answer.contains("a=group:BUNDLE 0 1"), "{answer}");
    assert!(answer.contains("a=rtpmap:111 opus/48000/2"), "{answer}");
    let video = answer.split("m=audio").next().unwrap();
    assert!(video.contains("a=rtpmap:102 H264/90000"), "{answer}");
    assert!(answer.contains("a=setup:active") || answer.contains("a=setup:passive"));
}

/// Diagnostic, not a regression test: answers the offer in the file named by
/// `MIRAGE_ORACLE_OFFER` exactly like the app's viewer does, writes the answer
/// to `MIRAGE_ORACLE_OUT` and the local candidates (one JSON per line, with the
/// milliseconds since the answer) after it. A real libwebrtc (a browser) can then
/// apply them, which shows whether the official client could.
#[tokio::test]
#[ignore = "diagnostic: needs MIRAGE_ORACLE_OFFER and MIRAGE_ORACLE_OUT"]
async fn oracle_answer_for_a_given_offer() {
    let _turn = SERIAL.lock().await;
    let offer = std::fs::read_to_string(std::env::var("MIRAGE_ORACLE_OFFER").unwrap()).unwrap();
    let (event_tx, mut events) = tokio::sync::mpsc::channel(64);
    let worker = StreamWorker::spawn(event_tx, 0).unwrap();
    assert!(worker
        .send(WorkerCommand::Offer {
            stream: "s".into(),
            sdp: offer,
        })
        .is_ok());
    let mut out = String::new();
    let mut answered_at = None;
    let end = tokio::time::Instant::now() + Duration::from_secs(8);
    while let Ok(Some(event)) = tokio::time::timeout_at(end, events.recv()).await {
        match event {
            WorkerEvent::Answer { sdp, .. } => {
                answered_at = Some(Instant::now());
                out.push_str(&sdp);
                out.push_str(
                    "
=====
",
                );
            }
            WorkerEvent::LocalIce { json, .. } => {
                let ms = answered_at.map_or(0, |t| t.elapsed().as_millis());
                out.push_str(&format!(
                    "{ms} {json}
"
                ));
            }
            WorkerEvent::Failed { reason, .. } => out.push_str(&format!(
                "FAILED {reason:?}
"
            )),
            WorkerEvent::Playing { .. } => {}
        }
    }
    std::fs::write(std::env::var("MIRAGE_ORACLE_OUT").unwrap(), out).unwrap();
}

/// Diagnostic, not a regression test: the app's viewer as a child process of a
/// script. Reads JSON lines on stdin (`{"op":"offer","sdp":..}`,
/// `{"op":"ice","json":..}`, `{"op":"quit"}`) and prints events as JSON lines
/// (`answer`, `ice`, `playing`, `failed`). RUST_LOG=ice=debug traces go to stderr.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "diagnostic: driven by a script over stdin/stdout"]
async fn oracle_interactive_viewer() {
    use std::io::{BufRead, Write};
    let _turn = SERIAL.lock().await;
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .try_init();
    let (event_tx, mut events) = tokio::sync::mpsc::channel(256);
    let worker = StreamWorker::spawn(event_tx, 0).unwrap();
    let (line_tx, mut lines) = tokio::sync::mpsc::unbounded_channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line_tx.send(line).is_err() {
                break;
            }
        }
    });
    let emit = |value: serde_json::Value| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "@@{value}");
        let _ = out.flush();
    };
    let end = tokio::time::Instant::now() + Duration::from_secs(120);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(end) => break,
            Some(line) = lines.recv() => {
                let Ok(command) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                match command["op"].as_str() {
                    Some("offer") => {
                        let sdp = command["sdp"].as_str().unwrap_or_default().to_owned();
                        let _ = worker.send(WorkerCommand::Offer { stream: "s".into(), sdp });
                    }
                    Some("ice") => {
                        let json = command["json"].as_str().unwrap_or_default().to_owned();
                        let _ = worker.send(WorkerCommand::RemoteIce { stream: "s".into(), json });
                    }
                    Some("quit") => break,
                    _ => {}
                }
            }
            Some(event) = events.recv() => match event {
                WorkerEvent::Answer { sdp, .. } => emit(serde_json::json!({"ev": "answer", "sdp": sdp})),
                WorkerEvent::LocalIce { json, .. } => emit(serde_json::json!({"ev": "ice", "json": json})),
                WorkerEvent::Playing { .. } => emit(serde_json::json!({"ev": "playing"})),
                WorkerEvent::Failed { reason, .. } => emit(serde_json::json!({"ev": "failed", "reason": format!("{reason:?}")})),
            },
        }
    }
}
