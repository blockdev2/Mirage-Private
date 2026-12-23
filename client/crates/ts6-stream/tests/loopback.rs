//! A publisher and a viewer connect over 127.0.0.1, with every signal passing
//! through the same JSON the TeamSpeak relay would carry.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use tokio::sync::mpsc::Receiver;
use ts6_stream::{shape, Publisher, Signal, Viewer, MAX_LEVEL};

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// Annex-B access unit: SPS, PPS and an IDR slice with dummy payload bytes.
/// Enough for the RTP packetizer; it is not a decodable picture.
fn synthetic_sample() -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f, 0xda, 0x01]);
    data.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]);
    data.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84]);
    data.extend(std::iter::repeat_n(0x5a, 3000));
    data
}

/// Everything waiting in `from`, as the wire JSON the relay would carry.
async fn drain(from: &mut Receiver<Signal>) -> Vec<String> {
    let mut wire = Vec::new();
    while let Ok(Some(signal)) = tokio::time::timeout(Duration::from_millis(10), from.recv()).await
    {
        wire.push(signal.to_json());
    }
    wire
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn viewer_receives_published_video_over_loopback() {
    streams_between_peers_bound_to(LOCALHOST).await;
}

/// The same over IPv6 only: no IPv4 candidate exists, so the picture can only
/// arrive over IPv6 (the path the official client takes behind carrier NAT).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn viewer_receives_published_video_over_ipv6() {
    let v6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
    if std::net::UdpSocket::bind((v6, 0)).is_err() {
        eprintln!("no IPv6 on this machine; skipped");
        return;
    }
    streams_between_peers_bound_to(v6).await;
}

/// The adaptive publisher (send-side congestion control and pacing) still
/// delivers the picture, and reports a rate within its ceiling.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_adaptive_publisher_streams_and_reports_a_bounded_rate() {
    let publisher = Publisher::adaptive(LOCALHOST, 3000)
        .await
        .expect("publisher");
    streams_with(LOCALHOST, publisher, |p| {
        let target = p.target_kbps().expect("an adaptive publisher has a rate");
        assert!((300..=3000).contains(&target), "target {target} kbit/s");
        // The viewer's transport-cc feedback must reach the estimator, or the
        // rate can never follow the path (it would sit at the ceiling forever).
        assert!(
            p.feedback_packets() > 0,
            "the viewer's congestion feedback never arrived"
        );
    })
    .await;
}

async fn streams_between_peers_bound_to(bind: IpAddr) {
    let publisher = Publisher::new(bind).await.expect("publisher");
    streams_with(bind, publisher, |p| assert_eq!(p.target_kbps(), None)).await;
}

async fn streams_with(bind: IpAddr, mut publisher: Publisher, check: impl Fn(&Publisher)) {
    let mut viewer = Viewer::new(bind).await.expect("viewer");

    let offer = publisher.offer().await.expect("offer");
    let answer = viewer.accept_offer(&offer).await.expect("answer");
    let relayed = Signal::parse(&Signal::Answer(answer).to_json()).unwrap();
    publisher.apply(relayed).await.expect("answer applies");

    let sample = synthetic_sample();
    for _ in 0..300 {
        for json in drain(publisher.signals()).await {
            viewer
                .apply(Signal::parse(&json).unwrap())
                .await
                .expect("viewer applies candidate");
        }
        for json in drain(viewer.signals()).await {
            publisher
                .apply(Signal::parse(&json).unwrap())
                .await
                .expect("publisher applies candidate");
        }
        if publisher.is_connected() {
            publisher
                .send_sample(sample.clone(), Duration::from_millis(33))
                .await
                .expect("send sample");
        }
        if viewer.packets() >= 30 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(33)).await;
    }

    assert!(
        viewer.packets() >= 30,
        "viewer saw {} packets",
        viewer.packets()
    );
    check(&publisher);
    // The log's path line: candidate kinds and round trip, never an address.
    let path = publisher.path_summary().await.expect("a nominated pair");
    assert!(path.contains(" host ") && path.contains("rtt"), "{path}");
    publisher.close().await;
    viewer.close().await;
}

/// A busy 1080p60 share: a keyframe every two seconds is many times a normal
/// frame. The sound must not wait for it to leave, or listeners hear a cut at
/// every keyframe.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sound_keeps_its_pace_while_keyframes_leave() {
    let mut publisher = Publisher::adaptive(LOCALHOST, 6000)
        .await
        .expect("publisher");
    let mut viewer = Viewer::new(LOCALHOST).await.expect("viewer");
    let offer = publisher.offer().await.expect("offer");
    let answer = viewer.accept_offer(&offer).await.expect("answer");
    publisher.apply(Signal::Answer(answer)).await.unwrap();
    for _ in 0..300 {
        for json in drain(publisher.signals()).await {
            viewer.apply(Signal::parse(&json).unwrap()).await.unwrap();
        }
        for json in drain(viewer.signals()).await {
            publisher
                .apply(Signal::parse(&json).unwrap())
                .await
                .unwrap();
        }
        if publisher.is_connected() {
            break;
        }
    }
    assert!(publisher.is_connected());

    let picture = |bytes: usize| {
        let mut data = synthetic_sample();
        data.extend(std::iter::repeat_n(0x5a, bytes));
        data
    };
    // 6 Mbit/s on average: 300 kB keyframes, 9 kB frames between them.
    let (key, delta) = (picture(300_000), picture(7_000));
    let frame = Duration::from_micros(16_667);
    let start = tokio::time::Instant::now();
    let video = async {
        for n in 0..300u32 {
            tokio::time::sleep_until(start + frame * n).await;
            let data = if n % 120 == 0 { &key } else { &delta };
            publisher.send_sample(data.clone(), frame).await.unwrap();
        }
    };
    let track = publisher.sound();
    let sound = async {
        for n in 0..250u32 {
            tokio::time::sleep_until(start + Duration::from_millis(20) * n).await;
            track.send(vec![0x5a; 320]).await.unwrap();
        }
    };
    tokio::join!(video, sound);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (packets, gap) = viewer.sound();
    eprintln!(
        "sound packets {packets}, longest gap {gap:?}, picture packets {}",
        viewer.packets()
    );
    assert!(
        packets >= 245,
        "only {packets} of 250 sound packets arrived"
    );
    assert!(
        gap < Duration::from_millis(80),
        "the sound stopped for {gap:?}"
    );
    publisher.close().await;
    viewer.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_sent_before_the_viewer_answers() {
    let publisher = Publisher::new(LOCALHOST).await.expect("publisher");
    publisher.offer().await.expect("offer");
    let refused = publisher
        .send_sample(synthetic_sample(), Duration::from_millis(33))
        .await;
    assert!(refused.is_err());
    publisher.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_candidate_that_beats_the_answer_is_held_not_lost() {
    let publisher = Publisher::new(LOCALHOST).await.expect("publisher");
    let mut viewer = Viewer::new(LOCALHOST).await.expect("viewer");
    let offer = publisher.offer().await.expect("offer");
    let answer = viewer.accept_offer(&offer).await.expect("answer");

    // The viewer's candidates reach the publisher before its answer does.
    let early = drain(viewer.signals()).await;
    assert!(!early.is_empty(), "the viewer gathered no candidate");
    for json in &early {
        publisher
            .apply(Signal::parse(json).unwrap())
            .await
            .expect("an early candidate is accepted");
    }
    publisher
        .apply(Signal::Answer(answer))
        .await
        .expect("the queued candidates apply with the answer");
    publisher.close().await;
    viewer.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_the_publisher_stops_the_flow_without_hanging() {
    let mut publisher = Publisher::new(LOCALHOST).await.expect("publisher");
    let mut viewer = Viewer::new(LOCALHOST).await.expect("viewer");
    let offer = publisher.offer().await.expect("offer");
    let answer = viewer.accept_offer(&offer).await.expect("answer");
    publisher.apply(Signal::Answer(answer)).await.unwrap();
    for _ in 0..300 {
        for json in drain(publisher.signals()).await {
            viewer.apply(Signal::parse(&json).unwrap()).await.unwrap();
        }
        for json in drain(viewer.signals()).await {
            publisher
                .apply(Signal::parse(&json).unwrap())
                .await
                .unwrap();
        }
        if publisher.is_connected() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(33)).await;
    }
    assert!(publisher.is_connected());
    for _ in 0..20 {
        publisher
            .send_sample(synthetic_sample(), Duration::from_millis(33))
            .await
            .expect("send sample");
        tokio::time::sleep(Duration::from_millis(33)).await;
    }
    assert!(viewer.packets() > 0, "no traffic before the close");

    tokio::time::timeout(Duration::from_secs(10), publisher.close())
        .await
        .expect("close returns");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let settled = viewer.packets();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        viewer.packets(),
        settled,
        "packets kept arriving after close"
    );
    tokio::time::timeout(Duration::from_secs(10), viewer.close())
        .await
        .expect("viewer close returns");
}

/// The official client wants Chrome's SDP layout; our own stack must still
/// accept every layout, as an offer and as an answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_sdp_layout_still_negotiates() {
    for level in 0..=MAX_LEVEL {
        let publisher = Publisher::new(LOCALHOST).await.expect("publisher");
        let viewer = Viewer::new(LOCALHOST).await.expect("viewer");
        let offer = publisher.offer_with(level, 2).await.expect("offer");
        assert_eq!(
            offer
                .matches(
                    "
m="
                )
                .count(),
            2,
            "video and audio, level {level}"
        );
        let answer = viewer.accept_offer(&offer).await.expect("offer accepted");
        let shaped = shape(&answer, level, 2);
        publisher
            .apply(Signal::Answer(shaped))
            .await
            .unwrap_or_else(|e| panic!("answer at level {level}: {e:#}"));
        publisher.close().await;
        viewer.close().await;
    }
}

/// Diagnostic: writes the publisher's offer at every level to the folder named
/// by `MIRAGE_ORACLE_DIR` (offer-<level>.sdp) so a real libwebrtc can judge them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "diagnostic: needs MIRAGE_ORACLE_DIR"]
async fn write_offers_for_a_browser() {
    let dir = std::path::PathBuf::from(std::env::var("MIRAGE_ORACLE_DIR").unwrap());
    for level in 0..=MAX_LEVEL {
        let publisher = Publisher::new(LOCALHOST).await.expect("publisher");
        let offer = publisher.offer_with(level, 2).await.expect("offer");
        std::fs::write(dir.join(format!("offer-{level}.sdp")), offer).unwrap();
        publisher.close().await;
    }
}

/// Timing probe: when does a peer bound to all interfaces (with the STUN
/// servers) hand out its candidates? Run with `--ignored --nocapture`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs internet access; timing probe"]
async fn candidate_timing_with_stun() {
    let any = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    let publisher = Publisher::new(LOCALHOST).await.expect("publisher");
    let mut viewer = Viewer::new(any).await.expect("viewer");
    let offer = publisher.offer().await.expect("offer");
    let start = std::time::Instant::now();
    let _ = viewer.accept_offer(&offer).await.expect("answer");
    println!("answer after {:?}", start.elapsed());
    while let Ok(Some(signal)) =
        tokio::time::timeout(Duration::from_secs(15), viewer.signals().recv()).await
    {
        let json = signal.to_json();
        let kind = json.split("typ ").nth(1).and_then(|s| s.split(' ').next());
        println!("{:?} {:?}", start.elapsed(), kind);
    }
}

/// A direct path that only starts carrying packets after four seconds (a router
/// that opens late, a slow relayed answer) must still connect: the ICE
/// library's default gives a path up after about 1.6 s, for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_path_that_opens_late_still_connects() {
    let publisher = Publisher::new(LOCALHOST).await.expect("publisher");
    let mut viewer = Viewer::new(LOCALHOST).await.expect("viewer");
    let offer = publisher.offer().await.expect("offer");
    let answer = viewer.accept_offer(&offer).await.expect("answer");
    publisher.apply(Signal::Answer(answer)).await.unwrap();

    let candidate = match timeout(viewer.signals().recv()).await {
        Some(Signal::IceCandidate { sdp, .. }) => sdp,
        other => panic!("expected a candidate, got {other:?}"),
    };
    let fields: Vec<&str> = candidate.split(' ').collect();
    let target: std::net::SocketAddr = format!("{}:{}", fields[4], fields[5]).parse().unwrap();

    // The path: publisher <-> front | back <-> viewer, dropping at first. The
    // viewer never learns the publisher's candidates, so only the publisher's
    // own checks can find it.
    let front = tokio::net::UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    let back = tokio::net::UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    let port = front.local_addr().unwrap().port();
    let path = tokio::spawn(async move {
        let opens = std::time::Instant::now() + Duration::from_secs(4);
        let (mut from_publisher, mut from_viewer) = ([0u8; 2048], [0u8; 2048]);
        let mut source = None;
        loop {
            tokio::select! {
                Ok((n, from)) = front.recv_from(&mut from_publisher) => {
                    source = Some(from);
                    if std::time::Instant::now() >= opens {
                        let _ = back.send_to(&from_publisher[..n], target).await;
                    }
                }
                Ok((n, _)) = back.recv_from(&mut from_viewer) => {
                    if let Some(source) = source {
                        let _ = front.send_to(&from_viewer[..n], source).await;
                    }
                }
            }
        }
    });
    let mut relayed: Vec<String> = fields.iter().map(|f| f.to_string()).collect();
    relayed[5] = port.to_string();
    publisher
        .apply(Signal::IceCandidate {
            sdp: relayed.join(" "),
            mid: Some("0".into()),
            m_line: Some(0),
        })
        .await
        .unwrap();
    let connected = connects_within(&publisher, 12).await;
    path.abort();
    publisher.close().await;
    viewer.close().await;
    assert!(connected, "the publisher gave the path up too early");
}

/// With no direct path, the share falls back to Tailscale; until then the
/// tunnel's addresses are neither offered nor tried. Needs Tailscale running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_vpn_is_the_fallback_when_nothing_else_connects() {
    let every = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    let is_vpn = |signal: &Signal| matches!(signal, Signal::IceCandidate { sdp, .. } if ts6_stream::is_vpn_candidate(sdp));
    if !ts6_stream::udp_addrs(every)
        .iter()
        .any(|a| ts6_stream::is_vpn_address(a.parse::<std::net::SocketAddr>().unwrap().ip()))
    {
        eprintln!("no Tailscale on this machine; skipped");
        return;
    }
    let mut publisher = Publisher::new(every).await.expect("publisher");
    let mut viewer = Viewer::new(every).await.expect("viewer");
    let offer = publisher.offer().await.expect("offer");
    let answer = viewer.accept_offer(&offer).await.expect("answer");
    publisher.apply(Signal::Answer(answer)).await.unwrap();

    // Every direct candidate is lost on the way; the tunnel's are relayed.
    tokio::time::sleep(Duration::from_secs(2)).await;
    for json in drain(viewer.signals()).await {
        let signal = Signal::parse(&json).unwrap();
        if is_vpn(&signal) {
            publisher.apply(signal).await.unwrap();
        }
    }
    let early = drain(publisher.signals()).await;
    assert!(!early.is_empty(), "direct candidates go out at once");
    assert!(!early.iter().any(|j| is_vpn(&Signal::parse(j).unwrap())));
    assert!(!connects_within(&publisher, 2).await, "the tunnel was used");

    publisher.use_vpn().await;
    for json in drain(publisher.signals()).await {
        let signal = Signal::parse(&json).unwrap();
        assert!(is_vpn(&signal));
        viewer.apply(signal).await.unwrap();
    }
    let connected = connects_within(&publisher, 10).await;
    publisher.close().await;
    viewer.close().await;
    assert!(connected, "the tunnel did not connect");
}

async fn timeout<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("in time")
}

async fn connects_within(publisher: &Publisher, seconds: u64) -> bool {
    for _ in 0..seconds * 20 {
        if publisher.is_connected() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

/// On a good path a busy share's packets must leave as fast as they are made.
/// The pacer once stayed at the library's 1 Mbit/s: a sixth got out in time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_adaptive_publisher_keeps_up_with_a_busy_share() {
    let mut publisher = Publisher::adaptive(LOCALHOST, 8500).await.unwrap();
    let mut viewer = Viewer::new(LOCALHOST).await.unwrap();
    let offer = publisher.offer().await.unwrap();
    let answer = viewer.accept_offer(&offer).await.unwrap();
    publisher.apply(Signal::Answer(answer)).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !publisher.is_connected() {
        assert!(
            std::time::Instant::now() < deadline,
            "the peers did not connect"
        );
        for json in drain(publisher.signals()).await {
            viewer.apply(Signal::parse(&json).unwrap()).await.unwrap();
        }
        for json in drain(viewer.signals()).await {
            publisher
                .apply(Signal::parse(&json).unwrap())
                .await
                .unwrap();
        }
    }
    // 25 kB thirty times a second: 6 Mbit/s, over 20 packets a frame.
    let mut sample = synthetic_sample();
    sample.resize(25_000, 0x5a);
    let interval = Duration::from_micros(33_333);
    let mut tick = tokio::time::interval(interval);
    for _ in 0..90 {
        tick.tick().await;
        publisher
            .send_sample(sample.clone(), interval)
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let packets = viewer.packets();
    publisher.close().await;
    viewer.close().await;
    assert!(packets >= 90 * 20, "only {packets} packets arrived in time");
}
