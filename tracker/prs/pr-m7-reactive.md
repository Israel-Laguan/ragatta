# PR plan: m7-reactive (implemented locally)

Make the app reactive instead of polling state after every dispatch: `OperationStatus` map and pure `can_*` gates (`F-025`, folded into the M-006 closeout PR), then have panels/HUD subscribe to `BusEvent`s and project only the `SideEffect`s of each applied `Diff` (`F-026`). This removes the `viewport.rs` shortcut that re-projects the whole scene after every edit.

Branch from main only after M-006 closes. Use the session events shipped in #10.

`tracker/items.json` is the source of truth for item status; edit it only with `tracker/tracker.py`. This plan file and `tracker/prs/README.md` are hand-maintained.

## Implementation update

M-006 and F-025 landed in #28. This branch completes desktop capture and watcher status tracking with the existing operation kinds. F-026 uses a shared bus subscriber, preserves stale drafts on outside edits and applies incremental PBR updates. The equivalence test passed before removing the temporary rebuild switch. See the tracker notes for verification.

## Original context and working assumptions

- Today the app reads `live.state` after each dispatch and `crates/ragatta-app/src/viewport.rs` marks `dirty` so the next frame re-projects the entire scene (`// shortcut: every edit re-projects the whole scene`). `F-026` replaces that with per-`SideEffect` updates (`SyncCamera`, `SyncPlacement`, `DespawnPlacement`, `LoadAsset`, `SyncRenderPass`, `RebuildProjection`).
- `F-025` defines `OperationStatus` with `Idle`, `Pending`, `InProgress { progress }`, `Completed` and `Failed` for scene load, capture, session reload and agent edits. Statuses are keyed by operation id and contain no Bevy handles; `AppState` stays pure and serializable.
- Pure gates live next to `ResourcePolicy::can_accept_diff()` in `ragatta-core` (or a new `core/src/status.rs` re-exported from `lib.rs`): `can_start(scene_state, statuses, op)` and friends. The app's `live.loading` boolean is removed; UI enable/disable comes from status plus policy.
- The bus remains the only mutation pipe. `F-026` adds subscribers, not a second state channel: panels receive `Applied`/`Rejected` and `SavedTo`/`SessionReloaded` and update drafts/views; they still send `Diff`s through `DiffBus`.
- Before deleting the full-rebuild shortcut, a test must show per-`SideEffect` projection produces the same deterministic state/projection as a full rebuild for each `SideEffect` variant. Keep the shortcut behind a flag until that passes.
- Estimates are from the current crate layout, not from a design. Shared files are counted once. Changed lines means additions + deletions, including tests, docs, tracker and lockfiles.

## Items and order

| Order | Item | Goal | Main paths | Est. files | Est. changed lines | Gate | Disk |
|---|---|---|---|---:|---:|---|---|
| 1 | F-025 | OperationStatus map for load/capture/session reload/agent edits; pure `can_*` gates replace `live.loading` | new `core/src/status.rs`, `core/src/{lib,policy,diff}.rs`, `core/tests/core.rs`, new `core/tests/status.rs`, `bus/src/lib.rs`, `api/src/service.rs`, `app/src/{camera,scene,main,shell,photo,viewport}.rs`, `app/tests/panels.rs`, `docs/{architecture,app,ai-api}.md` | ~16–20 | ~400–500 | Status vocabulary and operation keys accepted; no renderer handles in core | Core/bus change relinks Bevy binaries; check `df -h /` |
| 2 | F-026 | Panels/HUD subscribe to bus events; runtime applies SideEffects per placement; remove viewport shortcut | `runtime/src/{lib,studio}.rs`, new `runtime/tests/side_effects.rs`, `app/src/{main,shell,scene,viewport,assets,outliner,inspector_multi,cuts,photo,hud,dock}.rs`, `bus/src/lib.rs`, `app/tests/panels.rs`, `docs/{architecture,app}.md` | ~16–22 | ~450–500 | Per-SideEffect equivalence test passes before the shortcut is deleted | Incremental after first relink; llvmpipe hash test |

`F-025` comes first because `F-026` subscribers need status to decide what is pending/failed and because `F-027` (next PR) consumes the same pure gates. `F-026` then changes the projection path; keep the old rebuild path until equivalence is proven.

## Estimate

| Part | Files | Changed lines |
|---|---:|---:|
| Item-specific code, tests and docs (shared files counted once) | ~24–32 | ~770–900 |
| Mechanical: `items.json`, `BOARD.md`, `prs/README.md`, this plan file | 4 | ~80–100 |
| **Total** | **~28–36** | **~850–1000** |

This PR touches many app files but each change is small. If the total reaches 1000 lines, stop before deleting the viewport shortcut and split the remaining `F-026` cleanup into a follow-up rather than exceeding the cap.

## Gates before build or commit

1. Owner approves the `OperationStatus` variants and operation keys (scene load, capture, session reload, agent edit) before coding; any new variant needs a tracker note.
2. All gates are pure functions over state + statuses + `ResourceSnapshot`; no `Instant`, Bevy handles or filesystem reads in `ragatta-core`.
3. Per-`SideEffect` equivalence is tested against a full rebuild for every `SideEffect` variant, including `RebuildProjection` as the deliberate fallback.
4. Bus subscribers must tolerate missed/duplicate events: a rejected dispatch leaves drafts intact, and a subscription lag can still be recovered from `live.state`.
5. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` before each commit.

## Risks and limits

- Status races: two agent edits and a session reload can overlap. Statuses are advisory for the UI; `DiffBus` + `History` remain authoritative.
- Event storms from rapid edits could flood panels. Tests should dispatch a burst of `Diff`s and assert a bounded number of panel refreshes.
- Panels hold drafts. A bus event must not overwrite an unapplied draft; it should refresh the live view only, or explicitly mark the draft stale with the reason.
- `SideEffect::RebuildProjection` still means full reprojection for structural changes; `F-026` removes the shortcut for every edit, not the legitimate rebuild case.
- Removing `live.loading` touches many app files, including `app/src/camera.rs` (it reads `live.loading`; add it to F-025's paths). Keep the change mechanical and covered by `app/tests/panels.rs` to stay under the line cap.
- `api/src/service.rs` and `app/src/viewport.rs` should follow the owner's 500-line guideline; new code goes into `status.rs`, `runtime/src/{lib,studio}.rs` helpers or new test files.

## Out of scope

- Pressure banner and disabled-action tooltips (`F-027`), recovery menu/watchdog overlay (`F-028`).
- Visual polish (`T-043`), UX/UI spike (`S-008`), renderer optimization (`S-007`), JSON sessions (#10), AI API coverage (`m6-ai-api`) and `T-027`.
- Changing the bus mutation model: no direct state writes from panels, no second event channel for drafts.
- New dependencies or a new crate.

## Definition of done

- `live.loading` is gone; UI uses `OperationStatus` and pure `can_*` gates.
- Panels and HUD react to bus events; per-`SideEffect` projection is covered by equivalence tests and the `viewport.rs` shortcut comment/flag is removed.
- No deterministic capture hash changes for existing scenes.
- `F-025` and `F-026` statuses are updated with `tracker.py`; final diff is within 25–100 files and ≤1000 changed lines.
