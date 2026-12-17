# PR plan: m6-visual (planned)

App visual polish and bounded spike follow-up: depth-tested origin/axes and a ground grid, a real blur behind the loader, a dock/HUD look pass (`T-043`), plus the two related M-006 spikes — further optimization (`S-007`) and UX/UI improvements (`S-008`). This PR is independent of the sessions/API work and can be built in parallel after PR #8, but it must land before `M-006` can close because `S-007` and `S-008` are assigned to `M-006` in `tracker/items.json`.

Branch: off `main` after PR #8 (`m5-scene-groups`) merges. That branch currently carries the pending `docs/spikes/007-further-optimization.md` and `docs/spikes/008-ux-ui-improvements.md`; use them as the starting point. If PR #8 does not include them, add them here.

`tracker/items.json` is the source of truth for item status; edit it only with `tracker/tracker.py`. This plan file and `tracker/prs/README.md` are hand-maintained.

## Context and working assumptions

- `T-043` was requested after M-003: the egui axes/origin draw over geometry, the loader only dims, and the dock/HUD has no consistent look pass. This PR fixes those three things, not a general rendering rewrite.
- Ground grid and depth-tested axes use Bevy gizmos. **Gate:** owner approval to add the `bevy_gizmos` feature to `ragatta-app`'s Bevy dependency. This changes the Bevy feature set and triggers a full rebuild (~5 GB). Check `df -h /` before the first build; at plan time `/` has about 107 GB free and `target/` is about 49 GB.
- Loader blur is a real post-process pass behind the egui overlay, not another dim rectangle. It is app-only: headless capture determinism and the four capture passes (`pbr`, `cel`, `depth`, `mask`) must not change.
- `S-008` is broad. This PR implements only the low-risk items that share `T-043` code: viewport toggles, consistent spacing/colour, keyboard hints and small quality-of-life actions that already have Diffs (for example `Ctrl+D` for the existing Clone action). Transform gizmos, thumbnails, drag-and-drop, templates, layers, HDRI and camera bookmarks become follow-up tracker items after the spike records priorities. **Gate:** no new egui/Bevy dependency (for example `egui_extras` or `transform-gizmo-bevy`) without owner approval.
- `S-007` is scoped to measurements and safe feature trimming from the spike doc: pipeline-compilation profiling and verifying unused Bevy features. A custom wgpu renderer or browser/Three.js integration is **not** implemented here: `T-027` is blocked indefinitely, and the spike may only recommend a timeboxed follow-up.
- Estimates are from the current crate layout, not from a design. Shared files are counted once. Changed lines means additions + deletions, including tests, docs, tracker and lockfiles.

## Items and order

| Order | Item | Goal | Main paths | Est. files | Est. changed lines | Gate | Disk |
|---|---|---|---|---:|---:|---|---|
| 1 | S-008 | Review UX pain points, choose low-risk polish, write prioritized follow-up list | `docs/spikes/008-ux-ui-improvements.md`, `docs/app.md`, `app/tests/panels.rs`, small `app/src/{dock,hud,outliner,inspector_multi}.rs` edits | ~6–8 | ~180–250 | No new egui/Bevy dependency without approval | Incremental |
| 2 | T-043 | Depth-tested axes/grid, real loader blur, dock/HUD look pass | `app/Cargo.toml`, `Cargo.lock`, new `app/src/{viewport_helpers.rs,shaders/loader_blur.wgsl}`, `app/src/{viewport.rs,hud.rs,dock.rs,shell.rs,main.rs}`, `docs/app.md`, `app/tests/panels.rs` | ~12–15 | ~450–550 | Owner approves `bevy_gizmos` feature and post-process shader | Full Bevy rebuild ~5 GB; check `df -h /` |
| 3 | S-007 | Measure pipeline compilation and safe Bevy feature trims; record decision | `docs/spikes/007-further-optimization.md`, `runtime/Cargo.toml`, `app/Cargo.toml`, `Cargo.lock`, `.github/workflows/ci.yml` only if a benchmark job is approved, `docs/architecture.md` | ~5–7 | ~120–180 | No custom renderer prototype; no CI minutes without approval | Rebuild already paid by T-043; measure after it lands |
| 4 | T-067 | Regression case for an unchanged `source_clip` on `upsert_pose` | `crates/ragatta-api/tests/smoke.rs` | ~1 | ~10 | — | Incremental |

`S-008` first defines the small polish set so `T-043` can implement it in one pass. `T-043` is the main code change. `S-007` follows `T-043`, measuring the feature set after the new gizmo/post-process work is in place. `T-067` is independent and last.

## Estimate

| Part | Files | Changed lines |
|---|---:|---:|
| Item-specific code, tests and docs (shared files counted once, `T-067` included) | ~22–27 | ~760–860 |
| Mechanical: `items.json`, `BOARD.md`, `prs/README.md`, this plan file | 4 | ~80–100 |
| **Total** | **~26–31** | **~840–960** |

`T-067` (one smoke-test case from the PR #9 review: resending an unchanged `source_clip` on `upsert_pose` keeps `sampleTimeSec`) is folded in as a ~1-file, ~10-line item in `crates/ragatta-api/tests/smoke.rs`; it counts toward the lower bound and needs no gate.

The lower bound is deliberately at 25. If the implementation turns out to touch fewer than 25 files, fold in the smallest approved `S-008` follow-up that already has a Diff, rather than opening a small PR. If the look pass expands past 1000 lines, cut the optional polish items first and record them as tracker follow-ups.

## Gates before build or commit

1. Owner approves the `bevy_gizmos` feature and accepts the ~5 GB Bevy rebuild; `df -h /` is checked immediately before building.
2. Owner approves any new post-process shader asset and the loader-blur approach; no change to headless capture passes or deterministic hashes.
3. Owner approves any new UI dependency before it is added; otherwise `S-008` remains a prioritization spike only.
4. Viewport helper toggles (axes, grid, blur) are persisted for the session only; no new preferences file is introduced in this PR.
5. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` before each commit; app panel tests must still run headlessly.

## Risks and limits

- A full Bevy feature change is the largest disk/build risk in the remaining backlog. If the rebuild fails for disk, stop and report rather than deleting `target/` without approval.
- Post-processing can interfere with `egui` overlay ordering or the loader's edit-block semantics. The blur must sit behind the overlay and keep the existing "edits blocked while loading" rule.
- Depth-tested gizmos must not be visible through scene geometry; add a headless assertion for the toggle flags even if pixel-level gizmo output cannot be tested without a GPU.
- `T-043`, `S-007` and `S-008` are subjective. Keep the visual changes small and checkable; put larger UX ideas in `items.json` instead of expanding this PR.
- `S-007` must not become a backdoor for `T-027`. Measurement results that suggest a custom renderer go into the spike doc as a recommendation only.
- Mechanical files count toward both caps. If the shader or lockfile diff is larger than expected, reduce `S-008` polish before exceeding 1000 lines.

## Out of scope

- `T-027` (own renderer) and any custom wgpu/gltf renderer implementation, browser/Three.js integration, or replacing Bevy.
- Any other `m6-stress-fixes` follow-up (it is merged): reordered-glTF clip handles under a warm engine, tag size when a clip animates the joint scale, `root_offset` under an animated `sourceNode`.
- Full `S-008` Phase 2/3 features: transform gizmos, snap/align tools, asset thumbnails, drag-and-drop import, templates, layers, HDRI, saved preferences/themes, multi-viewport splits.
- YAML scenes (`S-009`), sessions (`F-021`/`F-022`), AI API coverage (`F-023`/`F-024`), session-watch E2E (`T-046`) and `B-012`; `S-006` is already complete.
- M-007 work: OperationStatus, `can_*` gates, bus subscribers, per-SideEffect projection, pressure UI, recovery menu, watchdog overlay.

## Definition of done

- Axes/origin are depth-tested, a ground grid is toggleable, and a real blur (not a dim overlay) sits behind the loader while edits stay blocked.
- Dock/HUD look pass and low-risk `S-008` quick actions are documented in `docs/app.md` and covered by headless panel tests where possible.
- `S-007` records measured build/render/pipeline numbers and a keep-Bevy decision; no new renderer prototype is committed.
- `S-008` records prioritized follow-ups; larger ideas are added to `tracker/items.json` with `tracker.py`, not silently implemented.
- `T-043`, `S-007`, `S-008` and `M-006` statuses are updated with `tracker.py`; final diff is within 25–100 files and ≤1000 changed lines.
