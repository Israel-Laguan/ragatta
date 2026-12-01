# PR plan: m5-scene-groups (planned)

All of M-005: scene groups, multi-select and batch edits in the app, with the same Diffs exposed to REST/MCP, plus headless panel tests.

**Decided 2026-11-30 (owner):**
- Groups are one level deep: a group holds placements, not other groups. A later `parent: Option<GroupId>` would be an optional field, so nesting can be added without breaking files.
- Cut-anchor placement overrides stay local to the placement's group: moving the group moves the cut poses with it. Groups have no per-cut overrides.
- Deleting a group asks whether to delete it with its contents or to ungroup (the members keep their world transform).
- Multi-edit sets a field to the same value on every selected item; "Move by" applies a relative offset.
- `egui_kittest` is approved as a dev-dependency of `ragatta-app`.
- Branch: this plan was written on `m3-app-shell` (PR #7 still in review). The PR branches off `main` after #7 merges.

## Items and order

| Item | Goal | Main paths | Est. files | Gate | Disk |
|---|---|---|---|---|---|
| T-044 | `Diff::Batch`: all or nothing, one undo step; replaces the `service.rs:298` shortcut | `core/src/diff.rs`, `core/tests/core.rs`, `api/src/service.rs`, `api/tests/service.rs`, `docs/ai-api.md` | ~6 | none | incremental |
| F-017 | Groups in core: model, `world_transform()`, three Diffs, load validation, `state_at` composes | new `core/src/group.rs`, `model.rs`, `diff.rs`, `sequence.rs`, `lib.rs`, `core/tests/compositor.rs`, `docs/schemas/scene-manifest.example.json` | ~8 | none | incremental |
| F-018 | Groups in runtime + REST/MCP tools; remove several placements in one Batch | `runtime/src/studio.rs`, a runtime test, new `api/src/service/groups.rs`, `mcp.rs`, `rest.rs`, `api/tests/{service,smoke}.rs`, `docs/ai-api.md` | ~9 | none | incremental |
| T-045 | Headless egui panel tests (Outliner, Inspector, Cuts, Photo) | `app/Cargo.toml`, `Cargo.lock`, new `app/tests/panels.rs`, small refactors so panels run without a window | ~6 | new dev-dependency (approved) | egui/bevy_egui/egui_dock rebuild, not Bevy; measure |
| F-019 | Outliner: multi-select, group tree, Group/Ungroup, Delete (one or many, one undo step) | `scene.rs` split into new `outliner.rs`, `dock.rs`, `main.rs`, `docs/app.md` | ~5 | none | incremental |
| F-020 | Inspector multi-edit (shared/"mixed" fields, set on all, Move by), group transform editing | new `app/src/inspector_multi.rs`, `scene.rs`, `app/tests/panels.rs` | ~4 | none | incremental |

T-044 comes first because F-017..F-020 rely on Batch. T-045 comes before the UI items so they get tests from the start.

## Estimate

| Part | Files |
|---|---|
| Code, tests, docs (shared files counted once) | ~34-38 |
| Mechanical: `Cargo.lock`, `items.json`, `BOARD.md`, `prs/README.md`, this file | 5 |
| **Total** | **~39-43** |

Estimated from the current crate layout, not from a design. If the total passes 60, split after F-018 (core + API) and put the app work (T-045, F-019, F-020) in a second PR.

## Risks and limits

- File size: `model.rs` (458 lines), `service.rs` (448), `diff.rs` (409) and `scene.rs` (343) are near 500 lines, so new code goes into new files. (500 lines per file is the owner's working guideline for agents, not a repo or CI rule.)
- Disk: a change to core relinks every Bevy binary (app, CLI, API, runtime tests); with ~2.6 GB free, check `df -h /` before each build and build one package at a time if needed.
- Check before building: how `RemovePlacement` treats cut overrides that point at the removed placement, and which `egui_kittest` version matches egui 0.36.

## Out of scope

- T-043 (visual polish): its ~5 GB Bevy rebuild does not fit on the disk.
- Picking in the viewport: needs `bevy_picking`, which is a full Bevy rebuild.
- Editing per-cut overrides in the UI, a live viewport pass (the viewport stays PBR), and the two `viewport.rs` shortcuts (per-SideEffect sync only if measured group drags are slow).
