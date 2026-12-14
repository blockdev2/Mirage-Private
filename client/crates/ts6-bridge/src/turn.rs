//! Optional TURN relay, configured by environment variables.
//!
//! The WebRTC stack in use gathers only `turn:` URLs with UDP transport.
//! The loader refuses `turns:`, TCP, extra query parameters, embedded
//! credentials and malformed URLs, so a bad optional setting falls back to the
//! direct path instead of breaking the stream. Credentials are never logged.

use ts6_stream::TurnServer;

/// Reads `MIRAGE_TURN_URL` (comma-separated), `MIRAGE_TURN_USERNAME`,
/// `MIRAGE_TURN_CREDENTIAL` and optional `MIRAGE_TURN_RELAY_ONLY=1`.
pub(crate) fn from_env() -> Option<TurnServer> {
    let raw = std::env::var("MIRAGE_TURN_URL").ok();
    let username = std::env::var("MIRAGE_TURN_USERNAME").unwrap_or_default();
    let credential = std::env::var("MIRAGE_TURN_CREDENTIAL").unwrap_or_default();
    let relay_only = std::env::var("MIRAGE_TURN_RELAY_ONLY").is_ok_and(|value| value == "1");
    let turn = from_values(raw.as_deref(), &username, &credential, relay_only);
    if turn.is_none() && raw.is_some() {
        tracing::warn!("ignoring invalid TURN configuration; streams use the direct path");
    }
    turn
}

/// The pure part of [`from_env`], so the refusal rules are unit-tested.
pub(crate) fn from_values(
    raw: Option<&str>,
    username: &str,
    credential: &str,
    relay_only: bool,
) -> Option<TurnServer> {
    let raw = raw?;
    let urls: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_owned)
        .collect();
    if urls.is_empty() || !urls.iter().all(|url| supported(url)) {
        return None;
    }
    if username.is_empty() || credential.is_empty() {
        return None;
    }
    let turn = TurnServer {
        urls,
        username: username.to_owned(),
        credential: credential.to_owned(),
        relay_only,
    };
    turn.validate().ok()?;
    Some(turn)
}

fn supported(url: &str) -> bool {
    if url.chars().any(char::is_whitespace) || url.contains('@') {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("turn:") {
        return false;
    }
    match lower.split_once('?') {
        None => true,
        Some((_, query)) => query == "transport=udp",
    }
}

#[cfg(test)]
mod tests {
    use super::{from_values, supported};

    #[test]
    fn only_udp_turn_urls_without_extra_parts_are_accepted() {
        assert!(supported("turn:relay.example.com:3478"));
        assert!(supported("turn:relay.example.com:3478?transport=udp"));
        assert!(!supported("turns:relay.example.com:5349"));
        assert!(!supported("turn:relay.example.com:3478?transport=tcp"));
        assert!(!supported("turn:relay.example.com:3478?transport=udp&x=1"));
        assert!(!supported("turn:user:pass@relay.example.com:3478"));
        assert!(!supported(" turn:relay.example.com:3478"));
        assert!(!supported("stun:relay.example.com:3478"));
    }

    #[test]
    fn the_loader_needs_urls_and_both_credentials() {
        assert!(from_values(Some("turn:relay.example.com:3478"), "user", "pass", false).is_some());
        assert!(from_values(None, "user", "pass", false).is_none());
        assert!(from_values(Some(""), "user", "pass", false).is_none());
        assert!(from_values(Some("turn:relay.example.com:3478"), "", "pass", false).is_none());
        assert!(from_values(Some("turn:relay.example.com:3478"), "user", "", false).is_none());
        assert!(from_values(
            Some("turn:relay.example.com:3478,turn:relay2.example.com:3478"),
            "user",
            "pass",
            true
        )
        .is_some_and(|turn| turn.urls.len() == 2 && turn.relay_only));
        assert!(from_values(
            Some("turn:relay.example.com:3478?transport=tcp"),
            "user",
            "pass",
            false
        )
        .is_none());
        assert!(from_values(Some("turn:"), "user", "pass", false).is_none());
        assert!(from_values(Some("turn:relay.example.com:bad"), "user", "pass", false).is_none());
        assert!(from_values(Some("turn:relay.example.com:0"), "user", "pass", false).is_none());
    }
}
