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
