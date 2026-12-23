//! Native WebRTC peers for TeamSpeak 6 streams.
//!
//! The peers never touch the TeamSpeak session: they take and produce SDP
//! strings and [`Signal`] values, and the caller relays those through the
//! `respondjoinstreamrequest` and `streamsignaling` commands. Media enters as
//! already-encoded Annex-B H.264, so the encoder can change without touching
//! the transport.

mod feedback;
mod pacing;
mod peer;
mod runtime;
mod sdp;
mod signal;

pub use peer::{
    candidate_mid, configuration, ice_settings, is_vpn_address, is_vpn_candidate, set_allow_vpn,
    set_block_vpn, split_vpn_candidates, udp_addrs, usable_host_address, vpn_allowed, vpn_blocked,
    Publisher, SoundTrack, Viewer, STUN_SERVERS,
};
pub use runtime::{media_runtime, owned_media_runtime, SOCKET_BUFFER};
pub use sdp::{next_level, shape, MAX_LEVEL};
pub use signal::{Signal, SignalError, MAX_SIGNAL_BYTES};
