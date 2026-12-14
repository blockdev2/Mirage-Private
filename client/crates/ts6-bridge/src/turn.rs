//! Optional TURN relay, configured by environment variables.
//!
//! The WebRTC stack in use gathers only `turn:` URLs with UDP transport;
//! `turns:` and `?transport=tcp` are accepted by validation but silently
//! skipped while gathering. Credentials are never logged.

use ts6_stream::TurnServer;

/// Reads `MIRAGE_TURN_URL` (comma-separated), `MIRAGE_TURN_USERNAME`,
/// `MIRAGE_TURN_CREDENTIAL` and optional `MIRAGE_TURN_RELAY_ONLY=1`.
pub(crate) fn from_env() -> Option<TurnServer> {
    let raw = std::env::var("MIRAGE_TURN_URL").ok()?;
    let urls: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_owned)
        .collect();
    if urls.is_empty() || !urls.iter().all(|url| supported(url)) {
        tracing::warn!("ignoring MIRAGE_TURN_URL: only turn: UDP URLs are supported");
        return None;
    }
    let username = std::env::var("MIRAGE_TURN_USERNAME").unwrap_or_default();
    let credential = std::env::var("MIRAGE_TURN_CREDENTIAL").unwrap_or_default();
    if username.is_empty() || credential.is_empty() {
        tracing::warn!(
            "ignoring TURN: MIRAGE_TURN_USERNAME and MIRAGE_TURN_CREDENTIAL are required"
        );
        return None;
    }
    let relay_only = std::env::var("MIRAGE_TURN_RELAY_ONLY").is_ok_and(|value| value == "1");
    Some(TurnServer {
        urls,
        username,
        credential,
        relay_only,
    })
}

fn supported(url: &str) -> bool {
    url.starts_with("turn:") && !url.to_ascii_lowercase().contains("transport=tcp")
}

#[cfg(test)]
mod tests {
    use super::supported;

    #[test]
    fn only_udp_turn_urls_are_gathered() {
        assert!(supported("turn:relay.example.com:3478"));
        assert!(supported("turn:relay.example.com:3478?transport=udp"));
        assert!(!supported("turns:relay.example.com:5349"));
        assert!(!supported("turn:relay.example.com:3478?transport=tcp"));
        assert!(!supported("stun:relay.example.com:3478"));
    }
}
