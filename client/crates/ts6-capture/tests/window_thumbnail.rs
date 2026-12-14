//! A thumbnail of a real window, for the share picker and live preview.
//! Needs a desktop with a visible window, so it is ignored by default:
//! `cargo test -p ts6-capture --test window_thumbnail -- --ignored`

#![cfg(windows)]

use ts6_capture::{list_windows, thumbnail, CaptureSource};

#[test]
#[ignore = "needs a desktop with a visible window"]
fn the_largest_window_has_a_thumbnail() {
    let windows = list_windows();
    assert!(
        !windows.is_empty(),
        "no shareable window on this desktop"
    );
    let target = windows
        .iter()
        .max_by_key(|w| u64::from(w.width) * u64::from(w.height))
        .expect("a window");
    let picture =
        thumbnail(CaptureSource::Window(target.id), 320, 180).expect("a window thumbnail");
    assert!(picture.width > 0 && picture.height > 0);
    assert_eq!(
        picture.rgba.len(),
        (picture.width * picture.height * 4) as usize
    );
}
