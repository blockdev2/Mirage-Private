# Saved Servers and Cached State Design

**Date:** 2026-12-13

**Status:** Approved by the owner's instruction to proceed.

## Intent

Every server the user has joined should remain in the sidebar's server list. While
the Mirage session stays connected, that server's channels, calls, people and
channel chat update live even when the user is on Home or otherwise not in the
voice/call screen. After disconnecting, the last known snapshot is shown with a
stale marker; messages and people cannot update without a connection.

## Goals

- Save every server that produced a state snapshot, across restarts.
- Show saved servers in the sidebar even when not connected.
- Keep the connected server live on every screen; no need to be in the call view.
- Expand a saved server offline and see its last channels, channel occupancy and
  people.
- Open the saved channel chat history read-only while offline.
- Provide Connect and Remove actions per saved server.

## Non-goals

- Keeping several servers connected at once. One server is live; the others show
  their last known state.
- Appearing invisible while connected. A live server sees the client online.
- Saving private or server-wide messages; only the existing channel transcripts
  are available offline.
- Changing the current red "leave call" behavior. Navigating Home already keeps
  the session alive; the red button still disconnects.

## Design

- The desktop protocol mirror (`protocol::Snapshot` and its nested DTOs) gains
  `Serialize`, `Deserialize` and `Default`, so a received snapshot can be kept in
  the store and written as JSON.
- The desktop store gains `saved_servers: Vec<SavedServer>` with
  `address` (normalized), `name`, `last_seen` (Unix seconds) and `snapshot`.
  The list is capped at 50, deduplicated by address, and sanitized on load.
- The app caches the current snapshot on every state event in memory, and writes
  the store on disconnect and on exit. A successful connection is already in the
  server list when it first produces a state.
- The sidebar shows the connected server through the existing live row. Below
  it, saved servers that are not currently live use a compact row: name,
  "Último acesso: …", server icon fallback, and a menu with Connect, Favorite and
  Remove. Favorites that are saved do not get a second plain row.
- Only one saved server is expanded at a time. Its cached channel tree is
  read-only: caret to expand, channel name/count/lock, member names and states.
  Clicking a channel opens a read-only history window for that channel.
- Offline chat uses the existing `transcripts_for(address)` data. The modal
  shows author, time and text; no composer. A "Conectar" action starts the
  normal connection flow.
- Removing a saved server removes its cache, history entry and transcripts,
  matching the existing Remove-history behavior.

## What Is Left to the Builder

The exact compact-row styling, the cached-tree indentation, and tests for the
store cap/dedup/sanitize plus the cache lifecycle.
