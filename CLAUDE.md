# Claude Code orientation

Read and follow [AGENTS.md](AGENTS.md), the shared policy for all coding agents.
Do not duplicate or override its rules in tool-specific files.

## Purpose and status

Independent experimental TeamSpeak 6 client: Rust network/audio core, native eframe/egui desktop frontend, and React browser frontend.
First-party license: MIT. First-party prose is English; native desktop end-user UI text is Brazilian Portuguese.
Previous interoperability experiments used server beta13.1; they are not fresh tests.
See [README](README.md) and [current audit](docs/AUDIT.md) for limits and blockers.

## Navigate

- `client/Cargo.toml`: eight-package workspace and lockfile.
- `ts6-core`: `Session`, `ClientConfig`, `Snapshot`, identity persistence, event polling.
- `ts6-audio`: Opus, mono 48 kHz processing, capture/playback on dedicated threads.
- `ts6-input`: Windows global PTT and bounded transmit gate.
- `ts6-cli`: manual measurement commands; no-argument invocation prints usage.
- `ts6-bridge`: one loopback HTTP/WebSocket service, one session, audio orchestration.
- `ts6-stream`: native WebRTC publisher/viewer for TS6 streams; signaling-agnostic; the bridge's screen share and stream viewer use it.
- `ts6-capture`: Windows monitor capture (WGC) -> GPU NV12 -> hardware H.264 (Media Foundation) -> Annex-B units; used by the bridge's screen share.
- `client/apps/desktop`: native eframe/egui desktop frontend; embeds a bridge without static-file serving.
- `installer/`, `scripts/pack_installer.ps1`, `.github/workflows/release.yml`: Velopack installer and releases; read [releasing](docs/RELEASING.md) first (public feed, `velopack` crate = `vpk` version, no tokens in the client).
- `client/apps/ui`: React 19 + TypeScript 7 + Vite 8; wire types in `src/types.ts`.
- `client/vendor/tsclientlib`: third-party workspace; read `client/UPSTREAM.md` before changes.
- `recon/probe-ts6`: independent early probe, outside the main workspace.

## Build and verify

See [development](docs/DEVELOPMENT.md) for PowerShell commands and configuration.
Tested local toolchain: Windows/MSVC, Rust 1.99.0, Node 22.23.2, CMake 4.4.4.

```powershell
python scripts/check_repository.py
cd client
./scripts/build.ps1 build --locked --workspace
./scripts/build.ps1 test --locked --workspace
cargo fmt -p ts6-core -p ts6-audio -p ts6-input -p ts6-cli -p ts6-bridge -p ts6-stream -p ts6-capture -p ts6-desktop -- --check
cargo clippy --locked --workspace --all-targets --no-deps -- -D warnings
cd apps/ui
npm ci --ignore-scripts
npm run build
npm audit
```

Run the native client with `cargo run --locked -p ts6-desktop` from `client`.
For the browser frontend, build `apps/ui/dist` before running
`cargo run --locked -p ts6-bridge`. The default bridge URL is http://127.0.0.1:8787.
Private-server tests require an explicit
`ALLOW_PRIVATE_TARGETS=1` process environment setting; no `.env` loader exists.

## Critical pitfalls

Read [architecture](docs/architecture.md) before changing polling or audio threading.
The connection is `!Send` and requires continuous polling. Short receive timeouts,
competing polls, unbounded drains, and idle PTT joins have caused failures.
Do not log command fields or persist credentials in examples. Never weaken browser
access validation or turn a failed PTT binding into continuous transmission.
Keep identity files private and intact. Never assume a successful command response
means chat delivery, a server bug is proven, or hardware capture quality was tested.

Before reporting completion, review the diff, execute relevant checks, and report
failures and unverified areas. Follow [CONTRIBUTING](CONTRIBUTING.md) and the shared
agent verification protocol. Do not publish or rewrite history without authorization.
