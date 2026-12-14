# Saved Servers Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans.

**Goal:** Persist every joined server's last state, list it in the sidebar offline, keep the connected server live on every screen, and show saved channel chat read-only.

**Architecture:** The desktop protocol snapshot mirrors become serializable. The desktop store owns a capped `SavedServer` list. The app updates that cache from `BridgeEvent::State`, persists on disconnect/exit, and renders cached snapshots through a read-only tree plus a chat-history window.

**Tech Stack:** Rust, eframe/egui 0.37, serde JSON, existing `Store`/`ChatLog`/sidebar helpers.

**Spec:** `docs/superpowers/specs/2026-12-13-saved-servers-design.md`

## Global Constraints

- English code/comments/docs; pt-BR UI text.
- One live session only; no multi-server background connections.
- No change to the red leave-call button; the live session already survives Home.
- Only channel chat is restored offline; private/server messages stay unsaved.
- Bridge remains loopback-only.

## Task 1: Snapshot serialization

**Files:** `client/apps/desktop/src/protocol.rs`

- [x] Add `Serialize`, `Deserialize` and `Default` to `Snapshot`, `ServerInfo`, `ChannelInfo`, `ClientInfo`.
- [x] Add a round-trip test in `store.rs` once the type is used.

## Task 2: Store saved servers

**Files:** `client/apps/desktop/src/store.rs`

**Interfaces:**
- `SavedServer { address, name, last_seen, snapshot }`
- `Data.saved_servers: Vec<SavedServer>`
- `Store::remember_server(address, name, snapshot, last_seen) -> bool`
- `Store::saved_server(address) -> Option<&SavedServer>`
- `Store::remove_saved_server(address) -> bool`

- [x] Add constants `MAX_SAVED_SERVERS = 50` and cap channels/clients on save.
- [x] Normalize/dedupe/update by address, newest first.
- [x] Sanitize on load; drop invalid addresses and malformed entries.
- [x] Tests: save/update/reopen, cap, duplicate addresses, old JSON without the field, round-trip snapshot.

## Task 3: Cache lifecycle in the app

**Files:** `client/apps/desktop/src/app.rs`

- [x] Add `cached_open: Option<String>`, `cached_open_channels: HashMap<u64, bool>`, `cached_chat: Option<CachedChat>`.
- [x] On `BridgeEvent::State`, update the saved cache for `session_address`.
- [x] On disconnect, cache the final snapshot and call `store.save()` before clearing state.
- [x] In `on_exit`, save the store even when not connected.
- [x] Clear cached expansion/chat state when a new session starts or another saved server opens.

## Task 4: Sidebar saved server rows and tree

**Files:** `client/apps/desktop/src/app/home.rs`, `app.rs`, `strings.rs`

- [x] Use `list_row` for each saved server not currently live, with meta "Último acesso …", Connect/Favorite/Remove menu.
- [x] Exclude the live server and saved favorites from the plain favorites list to avoid duplicates.
- [x] Row click expands/collapses one cached server; set `cached_open` and clear `cached_open_channels`.
- [x] Render a read-only cached tree: channels, caret, lock, counts, members and away/mute state.
- [x] Clicking a cached channel loads `store.transcripts_for(address)` for that channel and opens the modal.
- [x] Add strings for the cached history title/empty/hint and connect.

## Task 5: Cached chat window

**Files:** `client/apps/desktop/src/app.rs` (or `app/chat.rs`), `strings.rs`

- [x] Add a window with server/channel title, read-only message list (author/time/text), "Conectar" button and close.
- [x] No composer; explain that connecting is required to send.
- [x] Use existing `SavedMessage` fields; no new message storage.

## Task 6: Verification

- [x] `cargo test -p ts6-core --lib`
- [x] `cargo test -p ts6-desktop`
- [x] `cargo fmt -p ts6-core -p ts6-desktop -- --check`
- [x] `cargo clippy --locked --workspace --all-targets --no-deps -- -D warnings`
- [x] `python scripts/check_repository.py`
- [x] Build and launch the debug app on the new branch for a manual check.
