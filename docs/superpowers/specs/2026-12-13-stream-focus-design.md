# Stream Focus Mode Design

**Date:** 2026-12-13

**Status:** Approved by the owner.

## Intent

Let the watched stream preview grow without leaving the main window. The
participant cards are hidden, the stream may use the full width of the main
area, and the chat and call controls stay visible where they are. The reason is
space: in a tall window the 16:9 stage is capped by the content width and the
participant strip, leaving unused room below.

## Goals

- One visible control to enter and leave the mode while watching a stream.
- Hide the participant cards and give their height to the stage.
- Let the stage use the main area's full width instead of `CONTENT_MAX_WIDTH`.
- Keep the chat and call controls unchanged, in place and usable.
- Return to the normal layout when the stream ends.

## Non-goals

- Changing the existing fullscreen or pop-out modes.
- Hiding the chat or call controls.
- A new keyboard shortcut.
- Persisting the mode across stream sessions.
- Changing the participant grid when no stream is being watched.

## Approaches Considered

1. **Hide only the cards.** Minimal, but the 16:9 picture is close to being
   width-limited, so the visible growth is only a few percent. Rejected: it
   does not meet the request to use the leftover space.
2. **Add the toggle to the call controls.** Always visible, but treats a view
   state as a call action and adds a sixth control to a row that already has
   five. Rejected.
3. **Add the toggle to the stream's bottom-right video controls.** The
   familiar place for fullscreen/theater toggles; keeps the call controls
   unchanged and puts the action next to the existing fullscreen button.
   Chosen.

## Design

- `Watching` gains `focus: bool`, default `false`.
- A new icon button sits in the stream overlay's bottom-right bar, between the
  volume slider and the fullscreen button. It is a screen outline with an
  upward chevron; when focus is active the chevron points down and the icon
  uses the accent color. Tooltips: "Expandir transmissão" and "Mostrar
  participantes". The button follows the same overlay fade as the other stream
  controls.
- In focus mode:
  - `watching_area` gives the stage the strip's height (no participant strip)
    and skips `participants_content`. The block above the controls keeps the
    same total height, so the chat does not move even when the room is short.
  - On windows wider than the normal `CONTENT_MAX_WIDTH` cap, the stage's
    containing area uses the full main-area width. The area is still centered
    and keeps the existing horizontal margins. On narrower windows the visible
    gain is the strip's height.
  - The chat section, divider and call controls keep their current positions
    and sizes.
- The button is hidden in fullscreen and in the popped-out stream window,
  where the participant cards and chat are already absent. Entering either
  mode clears `focus`; leaving fullscreen returns to the normal layout.
- `focus` resets with `Watching`, so ending or switching a stream restores the
  normal layout automatically.

## What Is Left to the Builder

The exact width inset in focus mode (use the existing main-area margins), the
custom icon geometry (match the 36 px fullscreen button), and the unit tests
for the stage-height arithmetic.
