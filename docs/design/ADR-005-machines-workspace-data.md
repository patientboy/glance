# ADR-005: Machines workspace data: optional fields and two new keys, no migration

Status: proposed (WI-005)
Date: 2026-12-17

## Context

The machines workspace (UX-02) adds favorites, user-made groups, Recent, filters and view
preferences, and shows Tailscale tags. Existing users have `glance.hosts` in localStorage (label,
username, port, per-machine settings, `saved`, `used`). Passwords live in the OS credential store,
keyed by (host, username). Older builds, and other Glance windows that are still open, read and
write the same key.

## Decision

- `glance.hosts` keeps its key and shape. Entries gain the optional fields `pinned` and `groups`
  (group ids). Missing means "not pinned, no groups". Nothing is rewritten on load, so there is
  no migration to run, repeat or fail. Host keys never change, so credentials keep matching.
- Groups live in `glance.groups` (`v: 1`; id, name, colour index, order). View, sort, scope and
  filters live in `glance.workspace` (`v: 1`). Both are validated on read. Bad data falls back to
  defaults and is never used to touch `glance.hosts`.
- Groups and favorites are local to the device. There is no sync.
- Tags come read-only from `list_peers` (`tags`, allowlisted in Rust). They are labels and never
  decide access.
- The model is a pure TypeScript module (`src/machines.ts`) tested with `node --test`. The DOM
  uses keyed elements and `textContent` only.

## Consequences

- Rolling back to v0.6.0 is safe. It ignores the new keys, and its `prefs.set` spread keeps the
  new fields.
- A group id left in a host after a crash between two writes is ignored when read.
- Moving to synced groups later would need a new store and a real migration. That is out of
  scope (`01-requirements.md`).
