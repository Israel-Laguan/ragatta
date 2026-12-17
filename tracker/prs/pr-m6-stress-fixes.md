# PR plan: m6-stress-fixes (merged as PR #9 from `s-009-yaml-scenes`)

Fix what the S-011 "woman in red" stress test found (`docs/spikes/011-json-packs-crowds-stress.md`), so JSON scenes with asset packs,
crowds, poses and props work without the generator's workarounds, and so the whole edit loop can be done through MCP. When both parts are
merged, `S-012` re-runs the stress test and fixes `B-019` through MCP only.

Two PRs, split at an item boundary, because together they exceed the 1000-line cap: **part A** (runtime and data model) and **part B**
(MCP authoring tools and bone tags). Before them, the spike branch carries the S-009/S-011 results.

`tracker/items.json` is the source of truth for item status; edit it only with `tracker/tracker.py`. This plan file and
`tracker/prs/README.md` are hand-maintained.

## Context and working assumptions

- S-009 is closed as **JSON-only** (no YAML). The reuse work happens in JSON-level features: `T-049` pivot, `T-050` multiple libraries,
  `T-048` strict keys. The YAML prototype was reverted; a local copy is in `renders/s009-yaml-prototype.patch` (not tracked).
- The repro for every item is `spikes/s011-matrix-stress/` (library, lineup, `gen_scenes.py`). Generated `scene-*.json` files are gitignored (~80k lines).
- `B-017` and `T-051` share one mechanism: a `NamedPose` with `sourceClip` either samples the clip at `sampleTimeSec` (frozen, B-017) or,
  without `sampleTimeSec`, keeps it playing with the bone overrides layered on top (T-051).
- Estimates are from the current crate layout and the S-011 diagnosis, not from a design. Shared files are counted once. Changed lines
  means additions + deletions, including tests, docs, tracker and lockfiles.

## Before part A: spike results (branch `s-009-yaml-scenes`)

`S-009` decision doc, `S-011` doc, `spikes/s011-matrix-stress/{library.json,lineup.json,gen_scenes.py}`, `.gitignore`, tracker. About 12 files.
**Decision:** option (b). `library.json` is gitignored and written by `gen_scenes.py` (shared pose table, ~30 lines of source instead of 867 lines of JSON). Per the owner, all items below are implemented on this one branch (`s-009-yaml-scenes`), one commit per item, so it can be split into the two PRs later.

## Part A: runtime and data model (`m6-stress-fixes`)

| Order | Item | Goal | Main paths | Est. files | Est. changed lines | Gate |
|---|---|---|---|---:|---:|---|
| 1 | B-016 | `cuts`/`photo` render through `state_at` (beats, clip time), so contact sheets match `sequence` | `cli/src/main.rs`, `api/src/service.rs` (capture), `cli/tests` | ~4 | ~80–110 | — |
| 2 | B-014 | Clips resolve by glTF animation name, not by position in `clips`; mismatch is an import error | `runtime/src/studio.rs`, `capture/src/ingest.rs`, `core/src/model.rs` doc, `runtime/tests/particles.rs` or new test | ~4 | ~80–120 | — |
| 3 | B-017 + T-051 | `NamedPose.sourceClip`: sampled (frozen) or playing with overrides layered | `runtime/src/studio/{gltf_apply,clip}.rs`, `core/src/{model,sequence}.rs`, new `runtime/tests/pose_clip.rs`, `docs/schemas` | ~6 | ~160–220 | Owner confirms the "no `sampleTimeSec` = keep playing" rule |
| 4 | B-015 | A placement hidden in an earlier cut gets its pose/clip when it reappears | `runtime/src/studio/gltf_apply.rs` or residency, `runtime/tests` | ~3 | ~60–100 | Root cause found first (warm `cuts`, hidden → visible) |
| 5 | T-049 | Asset-level `pivot` `[x, y, z]` added under `sourceNode` (baked vertex offsets, authored height) | `core/src/model.rs`, `runtime/src/studio/gltf_apply.rs`, `capture/src/ingest.rs`, `spikes/s011-matrix-stress/{library.json,gen_scenes.py}` (drop `GROUND_Y`/`TILE`/`BG_Y`) | ~6 | ~100–150 | — |
| 6 | T-050 | Repeatable `--library` in CLI, app and API; duplicate ids across libraries are an error | `cli/src/main.rs`, `app/src/main.rs`, `api/src/{main,service}.rs`, tests | ~6 | ~100–140 | — |
| 7 | T-048 | `deny_unknown_fields` on `SceneDoc`/`AssetDef` (and nested), keeping `$comment` | `core/src/model.rs`, `core/src/beat.rs` (unknown beats stay raw), fixtures, `docs/schemas` | ~6 | ~60–110 | Every committed manifest still loads (scan `assets/`, `docs/schemas/`, tests) |
| 8 | T-054 | `builtin:box` takes a colour from `materialOverrides` | `runtime/src/studio.rs`, test | ~2 | ~30–50 | — |

| Part A estimate | Files | Changed lines |
|---|---:|---:|
| Item code, tests and docs (shared files counted once) | ~25–30 | ~670–900 |
| Mechanical: `items.json`, `BOARD.md`, `prs/README.md`, this plan | 4 | ~60–80 |
| **Total** | **~29–34** | **~730–980** |

## Part B: MCP authoring and bone tags (`m6-mcp-authoring`)

| Order | Item | Goal | Main paths | Est. files | Est. changed lines | Gate |
|---|---|---|---|---:|---:|---|
| 1 | T-053 | MCP/REST `set_cut_override`: set or clear a placement's per-cut override (visible, transform, poseOrAnim); new undoable `Diff` | `core/src/diff.rs`, `api/src/{mcp,rest,service}.rs`, `api/tests/smoke.rs`, `docs/mcp.md` | ~7 | ~200–260 | — |
| 2 | T-052 | MCP/REST `upsert_pose`: create or edit an asset's named pose (bone overrides, root offset, sourceClip) | `core/src/diff.rs` (asset edit `Diff`, `validate_rigging`), `api/src/{mcp,rest,service}.rs`, tests, docs | ~6 | ~180–240 | Owner decides how library edits persist (save to the library file vs. session only) |
| 3 | B-018 | Bone tags render, attached to their bone and shown when the placement's `activeTags` lists them | `runtime/src/studio/{gltf_apply,util}.rs`, `runtime/tests`, `docs/app.md` | ~4 | ~140–200 | — |
| 4 | B-019 | Woman in red's arms: tune the female rig's arm values **through `upsert_pose`** | `spikes/s011-matrix-stress/gen_scenes.py` (`FEMALE_POSES`; `library.json` is generated) | ~1 | ~10–20 | T-052 merged |

| Part B estimate | Files | Changed lines |
|---|---:|---:|
| Item code, tests and docs | ~16–20 | ~530–720 |
| Mechanical | 4 | ~50–70 |
| **Total** | **~20–24** | **~580–790** |

Part B is below the 25-file floor. If it stays there, fold in the next small M-006 item rather than opening a smaller PR.

## Outcome (all on `s-009-yaml-scenes`, one commit per item)

- **B-015 not reproduced.** Hidden -> visible on a warm engine renders identically to a fresh one (fixtures, and the real `scene-4-agent` through `cuts` and `sequence`; the pre-fix commit also matched). No runtime change; `runtime/tests/warm_reveal.rs` guards it and the generator now hides the agent. The item stays in the backlog with a note.
- **T-049 `pivot`** is the model point (metres, placement scale 1) that lands on the placement position, applied when the root is spawned (`studio.rs`), not a node-local offset: the packs' nodes carry baked matrices.
- **B-014** is a capture error (`RuntimeError::Asset`) when a clip name is missing from the glTF, plus lookup by name; `ragatta-capture` gained `read_animation_names`.
- **T-051/B-017**: `state_at` advances a pose-on-clip without `sampleTimeSec`; overrides go on two updates after the clip is sought, then the player is removed (`LayerPose`). `validate_rigging` rejects a `sourceClip` outside `clips`.
- **T-048** also allows `$comment` on `AssetDef` and writes it back on save.
- **T-052** is session-only (no library writer exists). B-019's values live in `gen_scenes.py` (`FEMALE_POSES`), found with `upsert_pose` + `set_cut_override` + `render_sequence` over `--mcp-stdio`.
- **B-018** needs `activeTags` in the scene JSON; no API tool edits it yet.
- Items are `done` (PR #9 merged). Open follow-ups: `T-067` (in `pr-m6-visual.md`) and `B-015` (needs a repro).

## Gates before build or commit

1. The owner decides how the spike branch's `library.json` lands (see above).
2. B-015's root cause is found before it is fixed. It may share a cause with the residency path, not visibility.
3. T-048 is merged only after every committed manifest loads with strict keys.
4. T-052's persistence decision is made before the tool is wired.

## Verification

- `cargo test --workspace` green after each item. Every bug gets a regression test that fails before its fix.
- Part A: `python3 -I spikes/s011-matrix-stress/gen_scenes.py` with the workarounds removed, then `ragatta-cli cuts --sheet` on all four scenes. The sheets
  must match the `sequence` first/last frames (B-016), with the freeze from a sampled walk clip (B-017) and no T-pose after a reveal (B-015).
- Part B: drive `ragatta-api --mcp-stdio` from a script: load `scene-3-red`, `upsert_pose` the female arms, `set_cut_override` RED-LOOK,
  `render_sequence`, then compare the frames. This is the core of `S-012`.

## Out of scope

- YAML anything (S-009 closed). Shared "sets" referenced by several scenes, a seeded `scatter`/crowd block, and scene-level beats shared by
  cuts are S-011 recommendations for a later spec, not this PR.
- Collision or avoidance between characters; a bone-axis preview in the app.
