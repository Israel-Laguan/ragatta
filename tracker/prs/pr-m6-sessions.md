# PR plan: m6-sessions (ready, no PR yet)

Sessions for both frontends: a scene manifest stored as a named session under `.ragatta/sessions/` (or `--sessions-dir`), chosen by the app (`File > Sessions`) and by `ragatta-api` (`--session <name>` plus MCP/REST tools). Autosave and outside-change reload follow the same `Diff` bus as any human or AI edit.

**2026-12-16, built:** `F-021` and `F-022` are implemented on `m6-sessions`, one commit per item. The store is the new `ragatta-session` crate (owner-approved, no external dependencies). Re-estimated against the current crates, both items together came to about 1350-1450 changed lines, so the owner **explicitly waived the 1000-line cap for this PR** (the README says to split at an item boundary otherwise). Actual size against `main`: see the table below. Gates 2-4 hold and are covered by tests; semantics decided with the owner: names `[A-Za-z0-9_-]{1,64}`, no auto-opened session without `--session`, `--session` and `--scene` together is an error, `new`/`duplicate` never replace, `save_session` replaces. Added during the build: loading a scene by path (`load_scene`, the app's path Open) detaches the session so it is never autosaved over; the app gets a new `File` menu.

| Commit | Item | Files | Changed lines |
|---|---|---:|---:|
| `69437bf` | F-021 | 20 | 737 |
| `0ec1368` | F-022 | 16 | 771 |
| mechanical (tracker sync for #9 `2d4cbf7` cherry-picked from `m6-tracker-sync`, F-021/F-022 done, README, this file) | | 7 | ~190 |
| **Total against `main`** (shared files counted once, incl. the review fixes) | | **30** | **2103** |

**2026-12-15:** `S-009` was closed as JSON-only (see `docs/spikes/009-yaml-scene-definitions.md`) and removed from this PR, along with its YAML dependency gate. Sessions are JSON manifests. The estimates below still include the removed item; re-estimate before building.

Branch: off `main` after PR #8 (`m5-scene-groups`) merges. This plan was written on `m5-scene-groups`; PR #8 currently carries pending spike docs for `S-007..S-009`, while the current working tree marks `S-006` done and adds `B-012` from its findings. If PR #8 merges with those docs, `S-007`/`S-008`/`S-009` start there; if not, the `S-009` doc moves into this PR. `S-006` is already complete and is handled in `m6-ai-api` through `B-012`.

`tracker/items.json` stays the source of truth for item status; edit it only with `tracker/tracker.py`. The PR plan files and this README are maintained by hand.

## Context and working assumptions

- `F-021` defines the session store and the app/API entry points: **new**, **open**, **duplicate**, **list**, **save**. A session is a scene manifest (JSON) in a directory, not a new authoritative state type. `AppState` remains the only in-memory truth.
- `F-022` adds the sync behaviour: debounce autosave about 1 s after an applied `Diff` with `write_atomic`; poll mtime about 2 Hz with `std::fs` (no new watcher dependency); reload an outside change as **one** `LoadScene` `Diff` through `DiffBus`, so resource policy, structured log and undo all still apply. Last writer wins, and the overwritten file is preserved as `<name>.conflict-<time>.json`.
- Two new `BusEvent` variants belong to `F-022`: `SessionReloaded` (outside change applied) and `SavedTo` (autosave or explicit save committed). Keep `Applied`/`Rejected` unchanged so existing subscribers do not need rewrites.
- `ragatta-app` does not depend on `ragatta-api`, so shared session store/watch code needs a home both crates can use. Working assumption: a small GPU-free workspace crate `ragatta-session` (serde only). **Gate:** owner must approve the new crate; if rejected, keep the code in `ragatta-api` and give the app a thin local adapter, then re-check the 25-file minimum before starting.
- Estimates are from the current crate layout, not from a design. Shared files are counted once in totals. Changed lines means additions + deletions, including tests, docs, tracker and lockfiles.

## Items and order

| Order | Item | Goal | Main paths | Est. files | Est. changed lines | Gate | Disk |
|---|---|---|---|---:|---:|---|---|
| 2 | F-021 | Sessions folder + CLI flag; app `File > Sessions`; API/MCP/REST list/open/new/save/duplicate | new `session/Cargo.toml`, `session/src/{lib,store}.rs`, root/API/app `Cargo.toml`, `Cargo.lock`, `api/src/{service.rs,mcp.rs,rest.rs,main.rs}`, `app/src/{sessions.rs,main.rs,scene.rs,dock.rs}`, new `api/tests/sessions.rs`, `app/tests/panels.rs`, `docs/{app,ai-api}.md` | ~18 | ~420 | New `ragatta-session` crate owner-approved (or fall back and re-count) | Incremental |
| 3 | F-022 | Debounced autosave, 2 Hz mtime watch, conflict copies, one `LoadScene` reload through the bus, new bus events | `session/src/{lib.rs,watch.rs}`, `bus/src/lib.rs`, `api/src/{service.rs,main.rs}`, `app/src/{sessions.rs,main.rs,viewport.rs}`, `api/tests/session_sync.rs`, `app/tests/panels.rs`, `docs/{app,ai-api,architecture}.md` | ~12 | ~310 | Last-writer-wins semantics and conflict filename are accepted as written | Incremental; bus change relinks Bevy binaries |

`F-021` establishes the store and entry points; `F-022` builds on them and on the bus. `T-046` (E2E) waits for the next PR so it can use the finished API tools.

## Estimate

| Part | Files | Changed lines |
|---|---:|---:|
| Item-specific code, tests and docs (shared files counted once) | ~26–30 | ~800–900 |
| Mechanical: `items.json`, `BOARD.md`, `prs/README.md`, this plan file | 4 | ~80–100 |
| **Total** | **~28–34** | **~900–1000** |

**Waived for this PR by the owner on 2026-12-16** (see the top of this file for the actual size). The 1000-line budget is otherwise a hard stop. If the implementation reaches it before all three items are done, stop at an item boundary, report the exact size, and repartition; do not fold more work into this PR to satisfy the file minimum.

## Gates before build or commit

1. Owner approves the `ragatta-session` crate or the fallback layout.
2. Confirm `write_atomic` writes beside the target file and renames on the same filesystem; no temp file left in the sessions directory.
3. Confirm the watcher reload is one `Diff::LoadScene` and does **not** bypass `ResourcePolicy::can_accept_diff`, `History`, or `RingLog`.
4. Confirm a watcher-triggered reload cannot immediately autosave itself back to disk (suppress the save for the event it just consumed).
5. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` before each commit.

## Risks and limits

- `api/src/service.rs` (459 lines) and `app/src/scene.rs` (383 lines) are near the owner's 500-line working guideline; new code goes into `session/src/*` or new `api/src/service/sessions.rs` / `app/src/sessions.rs` rather than growing them further.
- Two processes can both save the same session. The plan implements last-writer-wins with a conflict copy; it does not implement file locks or CRDT-style merging.
- mtime polling at 2 Hz is intentionally cheap but can miss two writes inside one tick with the same mtime; the atomic-rename save pattern makes that unlikely, not impossible. Document the limit in `docs/app.md`.
- The session watcher runs in the API binary and the app; `ragatta-api --mcp-stdio` must keep stdout reserved for MCP (no watcher logs there).
- Mechanical files count toward both caps.

## Out of scope

- `T-027` (own renderer) and any custom wgpu renderer work from `S-007`.
- Visual polish (`T-043`), UX overhaul (`S-008`), pressure UI, recovery menu, watchdog overlay (M-007 PRs).
- Full MCP Diff coverage (`F-023`), MCP image content (`F-024`), session-watch E2E (`T-046`) and the completed-spike follow-up (`B-012`) — `m6-ai-api`; `S-006` is already done.
- Session formats other than JSON (S-009 closed), or a database-backed session store.

## Definition of done

- `F-021` and `F-022` notes/statuses are moved with `tracker.py`; `M-006` remains backlog until its later children land.
- App `File > Sessions` and API/MCP/REST round-trip a session; `--sessions-dir` and `--session` are documented and tested.
- An outside edit reloads as one undoable bused `LoadScene`; a conflict copy is written; `SavedTo` and `SessionReloaded` are observed by a subscriber test.
- Final `git diff --stat` against `main` is within 25–100 files and ≤1000 changed lines. **Line cap waived by the owner for this PR** (2026-12-16); files are within range.
