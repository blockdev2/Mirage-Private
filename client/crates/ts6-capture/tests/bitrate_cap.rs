//! The bitrate cap lowers a running capture's bitrate without a restart and
//! lifting it restores the rate. Needs a desktop session, a hardware encoder
//! and motion on screen: `cargo test -p ts6-capture --test bitrate_cap -- --ignored --nocapture`

#![cfg(windows)]

use std::time::{Duration, Instant};
use ts6_capture::{CaptureConfig, Quality, ScreenCapture};

fn kbps(capture: &ScreenCapture, seconds: u64) -> f64 {
    let mut bytes = 0usize;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(seconds) {
        if let Ok(unit) = capture.units().recv_timeout(Duration::from_millis(200)) {
            bytes += unit.data.len();
        }
    }
    bytes as f64 * 8.0 / 1000.0 / started.elapsed().as_secs_f64()
}

#[test]
#[ignore = "needs a desktop session, a hardware encoder and screen motion"]
fn a_cap_lowers_the_bitrate_and_lifting_it_restores_it() {
    let capture = ScreenCapture::start(Quality::Standard.apply(CaptureConfig::default()))
        .expect("capture starts");
    let _warmup = kbps(&capture, 2);
    let open = kbps(&capture, 4);
    capture.set_bitrate_cap(500);
    let _settle = kbps(&capture, 2);
    let capped = kbps(&capture, 4);
    capture.set_bitrate_cap(0);
    let _settle = kbps(&capture, 2);
    let lifted = kbps(&capture, 4);
    println!("open {open:.0}, capped {capped:.0}, lifted {lifted:.0} kbit/s");
    assert!(capped < open * 0.5, "cap had no effect: {open} -> {capped}");
    assert!(lifted > capped * 2.0, "lifting did not restore: {lifted}");
    capture.stop().expect("clean stop");
}
