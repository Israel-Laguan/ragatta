# PR plan: m7-recovery (planned)

Close M-007: surface resource pressure in the app (`F-027`) and add the recovery path — Soft restart, Reload session, Restore checkpoint — with the `ragatta-sysmon` watchdog wired to a UI overlay when the app stalls (`F-028`). This PR closes milestone `M-007` when both items land.

Branch: off `main` after `m7-reactive` lands. `F-027` uses the `OperationStatus`/pure `can_*` gates from `F-025`; `F-028` uses the event-driven UI and per-`SideEffect` projection from `F-026`, and the session reload path from `m6-sessions`. PR #8 must be merged first.

`tracker/items.json` is the source of truth for item status; edit it only with `tracker/tracker.py`. This plan file and `tracker/prs/README.md` are hand-maintained.

## Context and working assumptions

- `docs/architecture.md` already specifies the resource ladder (`Normal` → `Soft` → `Hard` → `Emergency`), a 2 Hz `Monitor`, an `AtomicU64` watchdog heartbeat with a ~2.5 s stall timeout, and an atomic checkpoint. `ragatta-core` already has `Diff::RestoreCheckpoint`, `PressureLevel` and `ResourcePolicy::can_accept_diff`. This PR wires those pieces into the app; it does not redesign them.
- `F-027` adds a HUD banner for `PressureLevel` and disables any action that `can_accept_diff` would block, with the `ResourceBlockReason` as the tooltip. The gate result comes from the F-025 pure `can_*` helpers plus the current `ResourceSnapshot`; no panel invents its own policy.
- `F-028` Recovery menu has exactly three actions from the tracker item: **Soft restart** (re-project from `AppState`), **Reload session** (from disk via the F-022 session store), and **Restore checkpoint** (`Diff::RestoreCheckpoint`). A full reset / clean-slate action is out of scope.
- The watchdog overlay appears when the UI stalls. The existing `Watchdog` callback in `ragatta-sysmon` only counts; this PR adds a bounded notification channel/subscriber to the app. **Gate:** owner confirms the 2.5 s timeout and how to avoid false positives during legitimate llvmpipe captures (pause or extend the heartbeat around capture work).
- Estimates are from the current crate layout, not from a design. Shared files are counted once. Changed lines means additions + deletions, including tests, docs, tracker and lockfiles.

## Items and order

| Order | Item | Goal | Main paths | Est. files | Est. changed lines | Gate | Disk |
|---|---|---|---|---:|---:|---|---|
| 1 | F-027 | HUD pressure banner; block/disable actions with reason tooltips | `app/src/{hud,shell,scene,outliner,inspector_multi,assets,cuts,photo,dock,main}.rs`, `core/src/policy.rs` only for shared reason text, `app/tests/panels.rs`, new `app/tests/pressure.rs`, `docs/{app,architecture}.md` | ~14–18 | ~300–420 | F-025 pure gates are merged; tooltip text comes from `ResourceBlockReason` | Incremental |
| 2 | F-028 | Recovery menu (Soft restart, Reload session, Restore checkpoint) + watchdog overlay | new `app/src/recovery.rs`, `app/src/{main,shell,scene,viewport,hud}.rs`, `sysmon/src/{watchdog,lib}.rs`, `core/src/{history,diff}.rs` only if needed, `sysmon/tests/watchdog.rs`, `app/tests/panels.rs`, `docs/{app,architecture}.md` | ~16–20 | ~400–530 | Watchdog timeout and capture-stall handling accepted; session reload path exists | Incremental; sysmon/app relink Bevy binaries |

`F-027` first because it only consumes the gates from the previous PR and gives a small, testable UI change. `F-028` follows because it needs the reactive UI and per-`SideEffect` projection for Soft restart, and the session store for Reload session.

## Estimate

| Part | Files | Changed lines |
|---|---:|---:|
| Item-specific code, tests and docs (shared files counted once) | ~21–28 | ~620–850 |
| Mechanical: `items.json`, `BOARD.md`, `prs/README.md`, this plan file | 4 | ~80–100 |
| **Total** | **~25–32** | **~700–950** |

This PR has the most headroom under 1000 lines. If it lands below 25 files, fold in one small F-027 polish item (for example pressure reasons in the Photo tab) rather than opening a small PR; do not start visual/UX work from earlier PRs to reach the minimum.

## Gates before build or commit

1. Owner confirms the watchdog timeout and capture-stall handling before wiring the overlay.
2. Disabled actions use the same pure `can_*`/`can_accept_diff` result that dispatch will use; the UI must not be more permissive than the bus.
3. Reload session uses the F-022 store and goes through the bus as one `LoadScene` `Diff` — policy, log and undo still apply.
4. Restore checkpoint uses the existing `Diff::RestoreCheckpoint`; no new checkpoint format or serialization version in this PR.
5. Watchdog tests use short timeouts and never leave a background thread or process behind.
6. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` before each commit.

## Risks and limits

- Watchdog false positives: llvmpipe captures and Bevy pipeline compilation can legitimately take seconds. The heartbeat must be paused/extended around known blocking work, or the overlay will fire during normal use.
- A stale overlay can hide real UI. It needs a dismiss action and must not block recovery commands.
- Restore checkpoint can diverge from the current session file. The menu must state that no disk write occurs until a normal autosave/save runs.
- Pressure levels can change between the UI check and dispatch. The bus still rejects blocked Diffs; the tooltip is advisory, not a security boundary.
- `app/src/hud.rs` (125 lines) and `app/src/shell.rs` (97 lines) stay small; new code goes into `app/src/recovery.rs` and tests. The 500-line-per-file guideline is the owner's working rule, not a CI rule.
- `sysmon/src/watchdog.rs` (122 lines) already has thread tests; new tests must not slow `cargo test --workspace`.

## Out of scope

- OperationStatus definitions and bus subscribers (`m7-reactive`); visual polish/UX/renderer spikes (`m6-visual`); sessions/YAML (`m6-sessions`); AI API coverage (`m6-ai-api`); `T-027`.
- A Full Reset / clean-slate recovery tier, even though `docs/architecture.md` mentions one in the degradation ladder.
- New checkpoint formats, automatic checkpoint restore without user action, or automatic reloading of a session file after a failed restore.

## Definition of done

- HUD shows the current `PressureLevel`; actions that policy would block are visibly disabled with the concrete `ResourceBlockReason` tooltip.
- Recovery menu offers Soft restart, Reload session and Restore checkpoint; each is one undoable bus action where applicable.
- Checkpoint on stall (`docs/architecture.md`) is deferred: this PR only shows the overlay and recovers. Add the checkpoint write to F-028 if it should land here.
- Watchdog stall fires a dismissable overlay and is covered by a short-timeout test; no false overlay during a normal llvmpipe capture test.
- `F-027`, `F-028` and `M-007` statuses are updated with `tracker.py`; final diff is within 25–100 files and ≤1000 changed lines.
