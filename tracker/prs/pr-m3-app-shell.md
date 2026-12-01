# PR plan: m3-app-shell (ready)

All of M-003 (desktop app, F-003 = F-011..F-016) in one PR, plus housekeeping left over from PR #6.

**Decided 2026-11-30 (owner):** option A, windowed Bevy + `bevy_egui` 0.43 + `egui_dock` 0.21 (both on egui 0.36; `egui_dock` 0.22 needs egui 0.37); one PR of up to ~52 files.

## Housekeeping (from PR #6)

| Change | Files |
|---|---|
| Close M-004: milestone item -> done | tracker (mechanical) |
| T-027 (own renderer, blocked indefinitely) out of M-004 -> no milestone | tracker (mechanical) |
| `tracker/prs/README.md`: #6 -> merged 2026-11-30 | tracker (mechanical) |
| F-003 retitled (done): framework per `docs/architecture.md`, split into F-011..F-016 | tracker (mechanical) |

## M-003 estimate (all of F-003)

The runtime today is a headless, offscreen `CaptureEngine`; there is no live window. That is the main cost driver, so the estimate is given for both ways of getting a viewport. **Decision needed before this PR starts.**

| Area | A: windowed Bevy + `bevy_egui` + `egui_dock` (architecture doc) | B: egui shell, viewport = frames from the headless `CaptureEngine` |
|---|---|---|
| Workspace scaffold: `crates/ragatta-app/{Cargo.toml,main.rs}`, root `Cargo.toml`, CI job | 4 | 4 |
| Runtime: live viewport (window target, per-frame projection instead of per-capture), orbit/fly camera input | 5-7 | 1-2 |
| App shell: dock layout, Diff dispatch through `ragatta-bus`, undo/redo via `History` | 3-4 | 3-4 |
| Asset Studio: library list, import (file dialog), clip/pose inspector, material slots, bone tags | 5-7 | 5-7 |
| Scene Compositor: outliner, transform inspector/gizmo, pose/clip picker, lights, cuts + beats timeline | 6-8 | 6-8 |
| Photo-Mode HUD: optics, render pass, capture, contact sheet / sequence export | 3-4 | 2-3 |
| Core: Diffs the UI needs that the API lacks (e.g. clone placement, add cut, edit light/beat) + tests | 3-5 | 3-5 |
| Tests: app tests (headless egui/Bevy), cucumber features | 4-6 | 4-6 |
| Docs: README, architecture, `docs/app.md` | 3 | 3 |
| **Code/doc/CI total** | **36-48** | **31-42** |
| Mechanical: `Cargo.lock`, tracker files (`items.json`, `BOARD.md`, PR plan) | 4 | 4 |
| **Total** | **40-52** | **35-46** |

These are estimates from the current crate layout and the architecture doc, not from a design; the gizmo and file dialog may each add a dependency.

## Items and order (option A)

| Item | Est. files |
|---|---|
| F-011 app scaffold, window + dock, CI | 4-5 |
| F-012 live viewport (reusable projection) + orbit/fly camera | 5-7 |
| F-013 app shell: bus dispatch, undo/redo, load/save | 3-4 |
| F-014 Asset Studio panels | 5-7 |
| F-015 Scene Compositor panels + core Diffs | 9-13 |
| F-016 Photo-Mode HUD, capture/export, docs | 6-7 |
| **Total (shared files counted once, + mechanical)** | **~40-52** |

If the count passes 60 during the build, split at F-014 into a second PR.

## Actual (2026-11-30)

34 files against `main`: 30 code/doc/CI files + 4 tracker files (`items.json`, `BOARD.md`, `prs/README.md`, this file), below the ~40-52 estimate (several planned files were shared or not needed: no new CI job, no gizmo/file-dialog dependencies).
All six items done; housekeeping applied (M-004 done, T-027 out of M-004, #6 merged, F-003 retitled). Follow-up outside this PR: T-043 (visual polish).

