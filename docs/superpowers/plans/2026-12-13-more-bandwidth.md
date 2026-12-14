# More Network Capacity Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Mirage use the bandwidth the user selects and reach more stream paths, without changing the bridge's loopback security model or the TS3-compatible session transport.

**Architecture:** The screen-share bitrate is fixed on the bridge side in three places: the `setupstream` announcement (selected quality), the Media Foundation encoder (average plus a peak ceiling), and the live viewer (IPv4/IPv6 wildcard sockets, optional TURN). Voice becomes a small persisted setting carried through the existing `audio` command. A transient audio send during the vendored library's automatic reconnect is dropped instead of ending the session.

**Tech Stack:** Rust 1.99, eframe/egui desktop, tokio, webrtc-rs 0.21.1, Media Foundation (`windows` 0.62), Opus (audiopus), serde JSON bridge.

**Spec:** This plan implements the verified findings in `docs/compatibility-status.md`, `docs/architecture.md`, and `docs/DEVELOPMENT.md`; no separate design doc exists.

## Global Constraints

- Topic branch only; never update `main` directly.
- First-party comments, logs, docs, tests and commit messages in English. The native UI remains Brazilian Portuguese.
- The bridge stays bound to `127.0.0.1`; no remote or authenticated bridge mode.
- No protocol rewrite and no vendored changes. The session remains `!Send` and single-owner.
- TURN credentials come from the process environment and are never logged or serialized.
- The official client is not available in this worktree; cross-NAT, TURN and high-preset interop remain unverified and must be reported as such.
- Do not claim higher bandwidth is delivered just because the encoder was configured; the live viewer/official client test is separate.

## Review Focus

- A share with no viewer: the announcement and encoder still start and stop cleanly.
- A viewer joins during a quality change: the selected bitrate is the one announced at start; live changes do not re-announce.
- A TURN URL has credentials but no username, or a `turns:`/TCP URL: configuration is refused and the direct path still works.
- The host has no IPv6: `[::]:0` fails to bind and IPv4 still carries the stream.
- A microphone frame arrives exactly during the library's reconnect sleep: the session stays alive and later frames resume.

---

### Task 1: Announce the selected share bitrate

**Files:**
- Modify: `client/crates/ts6-bridge/src/share.rs`
- Test: `client/crates/ts6-bridge/src/share.rs` (`share::tests`)

**Interfaces:**
- Consumes: `Quality::apply(CaptureConfig::default()).bitrate_kbps` from `ts6-capture`.
- Produces: `ShareRegistry.quality: Quality`; `setupstream` argument `bitrate` equals the selected preset or custom value.

- [x] Add a failing test looping Light/Standard/High/Max/Source/custom and asserting `setupstream.bitrate`.
- [x] Run `cargo test -p ts6-bridge share::tests::setupstream_announces_the_selected_bitrate`; it failed with `3000` for Light.
- [x] Store `quality` on `ShareRegistry`, set it in `start`, use it in `CaptureReady`, reset it in `clear`.
- [x] Re-run the test and all `share::tests`; all 15 passed.
- [x] Commit `fix: announce the selected share bitrate in setupstream`.

### Task 2: Cap the hardware encoder at the selected rate

**Files:**
- Modify: `client/crates/ts6-capture/src/encoder.rs`
- Test: `client/crates/ts6-capture/src/encoder.rs` (`encoder::gpu_tests`)

**Interfaces:**
- Consumes: the existing `bitrate_kbps` parameter and `ICodecAPI` helpers.
- Produces: `RateControl { mean_bps, max_bps, buffer_bits }`; peak-constrained VBR (`1`) with ceiling `150%`; re-applied after `MF_E_TRANSFORM_STREAM_CHANGE`.

- [x] Add pure tests for the rate arithmetic (including the 50 Mbit/s overflow case), the mode constant, and the debug-only helper.
- [x] Run the tests; the 50 Mbit/s case exposed a `u32` overflow, fixed by computing the ceiling in `u64`.
- [x] Apply `AVEncCommonRateControlMode`, `AVEncCommonMeanBitRate`, `AVEncCommonMaxBitRate` and `AVEncCommonBufferSize` before `SetOutputType`. The H.264 HRD buffer is in bytes: one second at the mean (`mean_bps / 8`), not bits.
- [x] Re-apply the rate and `MF_MT_AVG_BITRATE` in `renegotiate`.
- [x] Re-run `cargo test -p ts6-capture --lib`; all 21 passed.
- [x] Commit `feat: cap H.264 share bitrate with peak-constrained VBR`.

### Task 3: Voice bitrate setting

**Files:**
- Modify: `client/crates/ts6-audio/src/codec.rs`
- Modify: `client/crates/ts6-bridge/src/audio.rs`, `probe.rs`, `protocol.rs`, `lib.rs`
- Modify: `client/apps/desktop/src/store.rs`, `protocol.rs`, `app.rs`, `app/settings.rs`, `strings.rs`
- Test: codec, bridge audio/protocol, desktop protocol/store

**Interfaces:**
- Produces: `VOICE_BITRATES_KBPS = [64, 96, 128, 160]`; bridge `voice_bitrate_kbps(u32) -> u32` clamp and `voice_bitrate_bps(u32) -> i32`; persisted `AudioSettings.bitrate_kbps`; `Command::Audio.bitrate_kbps`.

- [x] Add the codec test that every offered bitrate keeps frames at or below `VOICE_MAX_PAYLOAD`.
- [x] Add bridge clamping tests: `0 -> 64`, `320 -> 160`; add protocol parse tests for `Some(96)` and absent `None`.
- [x] Add desktop serialization, persistence, legacy-default and nearest-choice tests.
- [x] Add the Ajustes → Áudio segmented choice and pt-BR strings.
- [x] Run `cargo test -p ts6-bridge -p ts6-audio -p ts6-desktop --lib` (desktop via `cargo test -p ts6-desktop`); 36 audio, 77 bridge and 93 desktop tests passed.
- [x] Commit `feat: let the voice bitrate be chosen up to 160 kbit/s`.

### Task 4: Optional TURN relay

**Files:**
- Modify: `client/crates/ts6-stream/src/peer.rs`, `lib.rs`
- Create: `client/crates/ts6-bridge/src/turn.rs`
- Modify: `client/crates/ts6-bridge/src/lib.rs`, `share_media.rs`, `stream_media/peer.rs`
- Test: `ts6-stream` configuration tests, `ts6-bridge::turn` tests

**Interfaces:**
- Produces: `TurnServer { urls, username, credential, relay_only }` with redacted `Debug`; `configuration_with_turn(bind, Option<&TurnServer>)`; `Publisher::with_turn` and `Viewer::with_turn`; bridge environment loader.

- [x] Add configuration tests for STUN+TURN, credentials, relay-only policy, loopback exclusion, and redacted debug output.
- [x] Add the bridge `from_env` loader with `turn:` UDP validation, credential-presence checks, and a pure `from_values` helper for tests.
- [x] Validate every URL with the ICE parser (`TurnServer::validate`); a malformed optional relay is dropped and the direct path remains.
- [x] Wire the publisher and the bridge viewer through the loader.
- [x] Run `cargo test -p ts6-stream --lib` and `cargo test -p ts6-bridge --lib`; all passed.
- [x] Commit with the IPv6 change.

### Task 5: IPv6 viewer candidates

**Files:**
- Modify: `client/crates/ts6-bridge/src/stream_media/peer.rs`
- Test: existing `stream_media::loopback_tests` plus `ts6-stream/tests/loopback.rs`

**Interfaces:**
- Consumes: `PeerConnectionBuilder::with_udp_addrs` wildcard expansion.
- Produces: viewer binds `["0.0.0.0:0", "[::]:0"]`; IPv4-only hosts still work when `[::]` fails to bind.

- [x] Replace the single IPv4 wildcard with both wildcards and document why this differs from the earlier per-interface list.
- [x] Run the bridge loopback viewer tests; `watches_h264_from_a_webrtc_rs_publisher` and the share/sound tests passed.
- [x] Commit with the TURN change.

### Task 6: Keep the session alive during reconnect

**Files:**
- Modify: `client/crates/ts6-core/src/session.rs`
- Test: `client/crates/ts6-core/src/session.rs` (`session::chat_tests`)

**Interfaces:**
- Produces: `audio_send_is_transient(&tsclientlib::Error) -> bool`, true only for `NotConnected`.

- [x] Add the helper and a test for `NotConnected`/`ConnectionGone`.
- [x] Drop a transient captured frame at debug level instead of setting `end_reason` and returning `None`.
- [x] Run `cargo test -p ts6-core --lib`; 48 passed.
- [x] Commit `fix: keep the session alive when audio arrives during reconnect`.

### Task 7: Documentation and verification

**Files:**
- Modify: `CHANGELOG.md`, `docs/DEVELOPMENT.md`, `docs/architecture.md`, `docs/compatibility-status.md`
- Verification only: formatting, clippy, workspace tests, repository policy, UI build

- [x] Record the user-visible changes and the environment variables.
- [x] Mark TURN/IPv6/high-preset official-client behavior as unverified.
- [x] Run `cargo fmt -p ts6-core -p ts6-audio -p ts6-input -p ts6-cli -p ts6-bridge -p ts6-desktop -p ts6-capture -p ts6-stream -- --check` (passed).
- [x] Run `cargo clippy --locked --workspace --all-targets --no-deps -- -D warnings` (passed; upstream vendor warnings are outside `-D warnings` for `--no-deps`).
- [x] Run `./scripts/build.ps1 test --locked --workspace` (passed; 36 audio, 82 bridge, 21 capture, 48 core, 93 desktop, 15 stream, plus ignored hardware/network tests).
- [x] Run `python scripts/check_repository.py` (0 findings).
- [x] Run `npm ci --ignore-scripts`, `npm run build`, `npm audit` in `client/apps/ui` (passed, 0 vulnerabilities).
- [x] Run `python scripts/smoke_bridge.py --binary client/target/debug/ts6-bridge.exe` (passed: assets, six Host/Origin cases, native refresh, oversized input).
- [x] Run the ignored hardware smoke `PRESET=max SECS=3` (passed: 1920x1080@60, 41.2 units/s, 2322 kbit/s measured on a mostly still screen; it proves the MFT accepts the rate-control configuration, not that the target rate is reached).
- [x] Commit the documentation.

## Deferred (not in this branch)

- **Adaptive send-side congestion control (GCC/TWCC + pacer):** the default webrtc-rs chain has no estimator or pacer; enabling it without a dynamic encoder bitrate and a per-viewer policy would queue or drop a fixed-rate stream. Needs a separate measured experiment.
- **PLI/FIR handling on the publisher:** requires a custom RTCP interceptor and `TrackLocal` polling; keyframe recovery is a separate quality change, not a bandwidth ceiling.
- **Per-server LAN/private-target opt-in:** changes an SSRF boundary; needs a design and tests beyond the global `ALLOW_PRIVATE_TARGETS` switch.
- **HTTP/SOCKS proxy and Windows system proxy:** a proxy cannot carry the TeamSpeak UDP session or raw file-transfer TCP; only the HTTP paths can use it.
- **Media transfer idle timeout and progress:** current 20 s total timeout caps a 5 MB attachment at about 2 Mbit/s; changing it requires streaming to/from disk.
- **`ts3server://` deep-link parsing:** the UI generates these links today but does not parse them; unrelated to stream bandwidth.
- **SFU / simulcast / more than four viewers:** needs a different topology and server support; the current P2P uplink is viewers × bitrate.

## Residual limitations after review

- The bridge viewer's `[::]` wildcard is exercised only by the existing IPv4-publisher loopback test; `ts6-stream` has a separate IPv6 loopback test. A bridge-level IPv6 publisher test was not added.
- The reconnect behavior is covered by a predicate test, not a fake poll-loop test with a disconnected session.
- The hardware smoke used a still screen (41 units/s, 2.3 Mbit/s for Max; 43 units/s, 7.0 Mbit/s for Source). It proves the MFT accepts the rate-control configuration, not that the target average/peak is reached under motion.
- Live TURN, cross-NAT, and official-client high-preset behavior remain unverified.
