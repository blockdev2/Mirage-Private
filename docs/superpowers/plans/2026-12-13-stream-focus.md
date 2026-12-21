# Stream Focus Mode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Add a stream-overlay button that hides the participant cards and lets the watched stream use the main area's full width, while the chat and call controls stay in place.

**Architecture:** `Watching` carries a `focus` flag. The channel layout uses the normal 1040 px content cap unless a stream is focused; the stage helper gives the participant-strip height to the stage and skips the cards. A custom 36 px icon button in the existing bottom-right stream bar toggles the flag.

**Tech Stack:** Rust, eframe/egui 0.37 native desktop, existing `theme`/`Strings` helpers.

**Spec:** `docs/superpowers/specs/2026-12-13-stream-focus-design.md`

## Global Constraints

- First-party comments, docs and tests in English; UI text in Brazilian Portuguese.
- Do not change fullscreen, pop-out, chat or call-control behavior.
- No new dependency.
- The focus button is hidden in fullscreen and in the popped-out stream window.
- The mode resets when the stream ends or changes.

## Task 1: State, strings and pure layout helpers

**Files:**
- Modify: `client/apps/desktop/src/app/stream.rs`
- Modify: `client/apps/desktop/src/strings.rs`
- Test: `client/apps/desktop/src/app/stream.rs` (`tests`)

**Interfaces:**
- `Watching` gains `pub focus: bool`.
- `stage_height(room: f32, focus: bool) -> f32` in `stream.rs`.
- `content_width(available: f32, focus: bool) -> f32` in `app.rs`.
- `Strings` gains `stream_focus_enter` and `stream_focus_exit`.

- [x] Add `focus: false` to both `Watching` constructors.
- [x] Add the two strings: "Expandir transmissão" / "Mostrar participantes".
- [x] Add `stage_height` and tests for normal, focused and minimum-room cases.
- [x] Add `content_width` and a test that focus bypasses `CONTENT_MAX_WIDTH`.
- [x] Run `cargo test -p ts6-desktop focus_` (3 passed).

## Task 2: Toggle button

**Files:**
- Modify: `client/apps/desktop/src/app/stream.rs`

**Interfaces:**
- `focus_button(ui, active, label) -> egui::Response`, matching `fullscreen_button`.
- The bottom-right bar grows to 260 px only when the focus button is shown.

- [x] Draw a 36 px screen outline with an up chevron when inactive and a down chevron when active; accent when active.
- [x] Place it between the volume slider and the fullscreen button.
- [x] Show it only when `!popped && !fullscreen`.
- [x] Clicking toggles `watching.focus`.
- [x] Tooltip uses the matching string.
- [x] Clear `focus` when entering fullscreen or pop-out.

## Task 3: Layout

**Files:**
- Modify: `client/apps/desktop/src/app.rs`
- Modify: `client/apps/desktop/src/app/stream.rs`

**Interfaces:**
- `session_view` uses `content_width(available, focus)` for the participant/stage area.
- `watching_area` uses `stage_height(room, focus)` and skips `participants_content` when focused.

- [x] Read `focus` from `self.watching` in `session_view`.
- [x] In `watching_area`, give the strip's height to the stage when focused.
- [x] Keep the block above the controls at the same total height as normal, including rooms shorter than the strip plus a minimum stage.
- [x] Skip the participant strip and its gap when focused.
- [x] Keep the chat, divider and call controls in their existing scopes.
- [x] Add a conservation test for room values below, at and above the strip-plus-stage threshold.
- [x] Review fix: keep the normal block height in short rooms; add the conservation test and repaint on toggle.

## Task 4: Verification and notes

- [x] Run `cargo fmt -p ts6-desktop -- --check` (passed).
- [x] Run `cargo clippy --locked --workspace --all-targets --no-deps -- -D warnings` (passed).
- [x] Run `cargo test -p ts6-desktop` (94 passed; includes the four focus/layout tests).
- [x] Run `python scripts/check_repository.py` (0 findings).
- [x] Add an Unreleased changelog entry.
- [x] Commit the design, plan and implementation.
