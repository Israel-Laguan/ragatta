# PR plan: m3-app-shell (planned)

First M-003 PR (desktop app, F-003), plus housekeeping left over from PR #6.

## Housekeeping (from PR #6)

| Change | Files |
|---|---|
| Close M-004: milestone item -> done | tracker (mechanical) |
| T-027 (own renderer, blocked indefinitely) out of M-004 -> no milestone | tracker (mechanical) |
| `tracker/prs/README.md`: #6 -> merged 2026-11-30 | tracker (mechanical) |
| F-003 title: framework follows `docs/architecture.md` (`bevy_egui` + `egui_dock`), not S-001 (S-001 decided the renderer) | tracker (mechanical) |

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

## Proposed PR split (25-60 files each)

1. **m3-app-shell** (this PR): housekeeping + scaffold + viewport + app shell + Photo-Mode HUD + their tests/docs. A: ~22-28 files; B: ~17-21 (fold in the Asset Studio panels to reach 25).
2. **m3-studio-compositor**: Asset Studio + Scene Compositor panels, the core Diffs they need, tests, docs. ~20-28 files.

At the low end both fit in one PR; at the high end two PRs each land in range.
