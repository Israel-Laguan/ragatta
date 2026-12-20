# M-006 motion and retest evidence, 2026-12-19

S-010 and S-012 acceptance checks are complete as of 2026-12-19 (see [010](010-mcp-composition-retest.md#vision-capable-real-agent-pov--inline-preview-retest-2026-12-19) and [Post-T-084 closeout recheck](#post-t-084-closeout-recheck-2026-12-19) below). [T-068](013-pose.md#motion-follow-up-2026-12-19) is closed against its original retargeting and MCP persistence scope.

## Reproduction

```sh
cargo test -p ragatta-api --test cut_edits -- --nocapture
WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test retests -- --ignored --nocapture --test-threads=1
WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test smoke --test mcp_http authoring
```

The local tests use the S-011 library, its four generated scenes under `spikes/s011-matrix-stress/out` and the licensed models in `input/sketchfab`. Follow [S-011](011-json-packs-crowds-stress.md) to prepare the files. Renderer tests run explicitly so missing files cannot silently count as passes.

## Automated checks

- **POV.** The S-015 Business-Man fixture used a bundled mesh slot with a mapped head and two real eye joints. The camera matched the eye midpoint within 1 cm. Removing both eye mappings selected the head. Removing the head too returned 400 and preserved the scene and previous undo step.
- **Head clearance.** A local glTF fixture placed the same 40 cm crown under the head or its parent. Mesh-sourced tops remained unclipped at both scales. The bone estimate understated crown height by 0.040 m at 0.6 scale and 0.360 m at 1.4 scale. Its excess reported margin measured 0.0083 and 0.0972 respectively at 320×180. Keep bone clearance unverified (T-078).
- **Clip residency.** Two cuts alternated RiggedFigure and CesiumMan playing clip0. Repeated frame-zero reports and 320×180 semantic mask pixels matched across sequence and contact sheet captures. Sequence file digests matched the reported SHA-256. Contact sheet cells have no individual reported digest, so the test compares their decoded pixels directly.
- **Freeze.** The in-process Rust service applied four group edits to a deterministic 245-walker, 50-waiter fixture. In one debug run the walk/wait calls took 427/93 ms at start and 498/108 ms at end. Each undid in one step and redid successfully. All 60 evaluated frames matched the 590-entry per-placement baseline.
- **Facing.** Neo's target yaw matched −90° within 0.5°. Morpheus at (13.42, 1.55) in XZ faces the camera at (14.85, 0.15) at 134.39°. The generator supplies 180°, a 45.61° discrepancy. The test verifies the actual direction and a separate test covers a known forward axis. The original hand-authored comparison remains unresolved (T-079).

## Screen targets

The Rust service used frame zero of each generated cut, preserving the camera, path beats and samples for three principals. The checks evaluate left-to-right neck order and the middle torso fraction with a tolerance of 0.02 at 480×202. Each took four frame-report rounds versus the historical three to six manual iterations. An initial crossing request at 0.30/0.50/0.70 returned torso 0.1802 for 0.23. Spreading the outer targets to 0.24 and 0.76 accommodated the crowd spacing. The other cuts use 0.30/0.50/0.70.

| Cut | Principals from left to right | Measured horizontal coordinates | Torso requested / measured |
|---|---|---|---|
| CROSSWALK | wait_004, wait_007, wait_010 | 0.2390, 0.4922, 0.7689 | 0.23 / 0.2172 |
| BUMP-OTS | bump_a, neo, morpheus | 0.3581, 0.4898, 0.6875 | 0.45 / 0.4403 |
| RED-POV | red_dark_0, red, red_dark_3 | 0.3477, 0.4368, 0.7194 | 0.28 / 0.2655 |
| AGENT-3SHOT | neo, morpheus, agent | 0.3357, 0.4528, 0.6837 | 0.49 / 0.4914 |

The bump's first target missed by 0.134 normalized units. The three close crops had margin violations (T-080). Full crowd occlusion, B-019, sampled freezes, hand sockets and the film comparison await the S-012 gate.

## Transport and manual coverage

The Rust clients exercise stdio MCP, Streamable HTTP MCP and REST with the same storyboard. The script checks invalid edits, unknown bulk members, a vertical facing target, frame without anchor, unmapped POV, the literal placement ID `bulk`, and undo/redo. Overlay captures at 336×144, 144×256 and 160×90 check dimensions and recomputed SHA-256 against the response. The script performs no automatic retries. A separate service test checks framed cameras and group overrides across strict reopen, export and stale-save rejection.

The direct agent runs, interactive viewport and cuts-panel checks, visual comparison of margin warnings and long cut-switch sessions remain pending. [S-010](010-mcp-composition-retest.md) records fixture preparation. No reference frames, model files, sessions or generated images are committed.

## Local scripted rerun on 2026-12-19

After PR #26 was merged, the documented regression commands were rerun from the clean `main` checkout on Linux x86_64 with Rust 1.100.1 and the software Vulkan `llvmpipe` adapter. This is supplemental scripted evidence, not the real-agent S-012 acceptance run.

| Command | Result |
|---|---|
| `cargo test -p ragatta-api --test cut_edits -- --nocapture` | 12 passed; bulk freeze/hide evaluation matched the per-placement baseline. Group-call timings: 398.5/93.2 ms at start and 458.9/111.5 ms at end for walk/wait. |
| `WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test retests -- --ignored --nocapture --test-threads=1` | 4 passed: alternating clip silhouettes, modular eye midpoint/head fallback, scaled head clearance, and four isolated screen-target compositions. The head-estimate undercounts remained 0.040 m at 0.6 scale and 0.360 m at 1.4 scale. Screen-target measurements and four rounds per shot match the table above. |
| `WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test smoke --test mcp_http authoring` | 3 passed: Streamable HTTP authoring, REST authoring, and stdio authoring. |

There were no failed tests or retries. The capture tests used 320×180 PNGs and checked dimensions and/or deterministic SHA-256 equality internally; the test process did not print the digest values. Temporary test output stayed outside the repository. No direct Ragatta MCP tool connection was available in this chat, so no real-agent calls, app viewport checks, visual overlay review, full-scene crowd occlusion, B-019 retest, hand-socket checks, sampled-freeze MCP workflow, or film-reference comparison were performed. Keep S-012 blocked.

## Real-agent & Manual QA run on 2026-12-19

- **S-012 (OpenCode `opencode/deepseek-v4.1-flash-free`, stdio MCP)**: Completed 35 MCP-only tool calls across `scene-1-walk`, `scene-2-bump`, `scene-3-red`, and `scene-4-agent` (after `opencode/nemotron-3.5-super-vl-free` hit a transient `503` after 7 calls):
  - **B-019 recheck (`RED-LOOK`)**: Captured `b019-red-look-start.png` (`960×402`, SHA-256 `635f4ca422c0a243fd8d0398c0e38b226e268366298994c0c43dd68cd3252085`) and `b019-red-look-end.png` (`960×402`, SHA-256 `8950854bfadbbc47cf4b8c1fcb09e9a11ad55a31b8248fd08c17e4636581c4b5`). Arms hang naturally at sides (`upper_arm.L→forearm.L` y `1.479→1.239`, `upper_arm.R→forearm.R` y `1.472→1.238`); B-019 remains fixed.
  - **Contact sheet & sampled freeze (`scene-4-agent`)**: `export_contact_sheet` generated `contact-sheet.html` and `contact-sheet.png` across `AGENT-ASK`, `AGENT-GUN`, `FREEZE`, and `AGENT-3SHOT`. `FREEZE` and `AGENT-3SHOT` held identical world landmarks across start/end anchors.
  - **`frame_report` & overlay captures**: Ran on `CROSSWALK`, `BUMP-OTS`, `RED-POV`, and `AGENT-3SHOT`/`FREEZE` (`960×402`); `landmarks.{eye,hand,foot}.{L,R}` reported `missingBone` on character rigs without those bones. Reference frames in `renders/matrix-ref/` were unavailable to the MCP-only agent (operator-only visual inspection).
- **Merged Manual QA (operator, headless)**:
  - `DISPLAY=` and `WAYLAND_DISPLAY=` are empty; `ragatta-app` interactive viewport/cuts-panel checks could not be run.
  - REST error cases (`frame` without `anchor`: `400`, POV no eyes/head: `400`, `face_placement` above: `400`, `bulk` unknown id: `404`) all preserved `get_scene` unchanged.
  - Keep S-012 `blocked` (pending film-reference visual comparison by an authorized vision-capable client or operator-assisted review) and M-006 open.

## T-079 facing baseline reconciliation

`180°` is the intended stage-front orientation for Morpheus in `AGENT-3SHOT` (with `stand_look_r` turning the head), whereas `face_placement(camera)` accurately solves `134.39°` directly toward the diagonal camera.

## T-084 composition fixes (2026-12-19)

Updated `spikes/s011-matrix-stress/gen_scenes.py` and verified via `frame_report` + `capture_still(overlay: true, overlay_placements: [...])`:
- `BUMP-OTS`: `bump_a` `visibleFraction` `0.9749` (was `0.0`), `headClipped: false`.
- `RED-POV`: `red` `visibleFraction` `1.0`, `torsoHeightFraction` `0.1238` (was `0.074`).
- `AGENT-3SHOT`: `neo` `headClipped: false` (`headTopMargin: 0.2263`), `gun` aligned at Neo's head height.

## Retest 2: operator QA, 2026-12-19

All runs used `target/debug/ragatta-api --software` (llvmpipe). Every session, render, export and log stayed under `/tmp/ragatta-m006-retest-2/`. **Agent** actions are the OpenCode runs: S-010 retest 2 is in [010](010-mcp-composition-retest.md#clean-real-agent-acceptance-run-retest-2-2026-12-19), and the S-012 agent exercise is the DeepSeek run above. Everything in this section is an **operator** action, done with Python REST, stdio MCP and Streamable HTTP clients.

### S-012 frame-report metrics (operator, REST, start anchor, 960×402)

Scenes are `spikes/s011-matrix-stress/out/scene-{1..4}-*.json` as generated. Every rigged principal also reports `landmarks.eye.L/R` and `landmarks.hand.L/R` as `missingBone`, because no eye or hand is mapped (T-082). Those reasons are omitted from the last column.

| Cut | Placement | visibleFraction | headClipped | headTopMargin | headTopSource | torsoHeightFraction | Other `unavailable` reasons |
|---|---|---:|---|---:|---|---:|---|
| CROSSWALK | wait_004 | 0.7872 | false | 0.4242 | bone | 0.2315 | — |
| CROSSWALK | wait_007 | 1.0 | false | 0.4415 | bone | 0.2178 | — |
| CROSSWALK | wait_010 | 0.9544 | false | 0.4396 | bone | 0.2148 | — |
| CROSSWALK | morpheus | — | — | — | — | — | bounds=noInFrameSilhouette, headClipped=behindCamera, headTopMargin=behindCamera, headTopSource=behindCamera, height=noInFrameSilhouette, landmarks.head.screen=behindCamera, landmarks.neck.screen=behindCamera, screen=noInFrameSilhouette, torsoHeightFraction=behindCamera, visibleFraction=noInFrameSilhouette |
| BUMP-OTS | bump_a | 0.0 | false | 0.4538 | bone | 0.1719 | — |
| BUMP-OTS | neo | 1.0 | true | -0.5917 | bone | 1.9783 | — |
| BUMP-OTS | morpheus | 0.8397 | false | 0.1568 | bone | 0.7076 | — |
| RED-POV | red_dark_0 | 0.9664 | false | 0.4591 | bone | 0.0693 | — |
| RED-POV | red | 0.9994 | false | 0.4466 | bone | 0.0741 | — |
| RED-POV | red_dark_3 | 0.3132 | false | 0.4472 | bone | 0.0747 | — |
| AGENT-3SHOT | neo | 1.0 | true | 0.0302 | bone | 0.6288 | — |
| AGENT-3SHOT | morpheus | 0.5496 | false | 0.2055 | bone | 0.4169 | — |
| AGENT-3SHOT | agent | 0.9076 | false | 0.2441 | bone | 0.3767 | — |
| AGENT-3SHOT | gun | 1.0 | — | — | — | — | headClipped=noSkeleton, headTopMargin=noSkeleton, headTopSource=noSkeleton, landmarks.head=noSkeleton, landmarks.neck=noSkeleton, torsoHeightFraction=noSkeleton |
| FREEZE | neo | 0.3591 | false | 0.4208 | bone | 0.0677 | — |
| FREEZE | morpheus | 0.998 | false | 0.4143 | bone | 0.0686 | — |
| FREEZE | agent | 0.843 | false | 0.3966 | bone | 0.0709 | — |

| Cut | Placements / visible / headClipped | Overlay PNG (dimensions, SHA-256 = reported) |
|---|---|---|
| CROSSWALK | 459 / 118 / 0 | 960×402 `17d604ba…` |
| BUMP-OTS | 279 / 40 / 1 (neo, the OTS shoulder) | 960×402 `565a7116…` |
| RED-POV | 374 / 126 / 0 | 960×402 `b6066388…` |
| AGENT-3SHOT | 377 / 60 / 1 (neo) | 960×402 `0c5f44d3…` |
| FREEZE | 377 / 243 / 0 | 960×402 `d72b35ec…` |

Across all cuts, the `unavailable` reasons seen were `missingBone`, `noSkeleton` (props, buildings and unrigged background people), `behindCamera` and `noInFrameSilhouette`.

### Hand attachment and sockets (operator)

SUIT maps no `hand.R`, so `landmarks.hand.R` is `missingBone`. The gun is a separate placement positioned by hand at the computed hand position. At 960×402 its screen centre is (0.5635, 0.4876), against the agent's `forearm.R` joint at (0.5501, 0.5267). Two socket attempts were rejected with 422: one on `Hand_R_048`, a node that `inspect_asset(SUIT)` lists, and one on canonical `hand.R`. Both report "not in asset `SUIT`'s boneMap or nodes" (**B-022**). A `forearm.R` socket is accepted and the gun follows it, moving to (0.5411, 0.5336). With a +0.27 m offset toward the wrist, the gun ends up at (0.4661, 0.5759), hidden behind Morpheus. **Hand-socket alignment fails for this fixture.**

### Comparison with the film references (operator, visual)

These are the overlay PNGs above, compared with `renders/matrix-ref/compare-film-vs-ragatta.jpg`, `shots-sheet.jpg`, `red-sheet.jpg` and `shotlist.md`.

- **CROSSWALK** matches the waiting wall of people (ref shot 2). The known wardrobe and location differences from `shotlist.md` remain.
- **BUMP-OTS**, start frame: Neo's back fills the centre-left as the over-the-shoulder foreground. The bumped walker `bump_a` is fully occluded (`visibleFraction` 0.0), unlike the film's foreground passer-by (ref shot 3/4). The f34 frame in the compare sheet does show the bump. **Fail at the start anchor.**
- **RED-POV**: the woman in red sits centred at torso fraction 0.074 in a dense crowd and cannot be picked out at 960×402. The film's POV makes her the clear subject walking toward camera (ref shot 10). **Fail.**
- **AGENT-3SHOT**: the agent's arm points at Morpheus' chest height, not at Neo's head from the side (ref shot 16). Neo reports `headClipped: true`. **Fail.**
- **FREEZE**: a wide, frozen crowd is consistent with ref shot 15. It is not the film's high angle or plaza fountain, which are known location differences.
- **Overlay usability**: on these crowd scenes every placement is boxed, including building windows, and the principals' labels cannot be read (**T-083**).

The composition failures are filed as **T-084**, alongside the existing T-080. This review does not claim a visual pass.

### Merged manual QA (operator)

Request schemas were checked in `crates/ragatta-api/src/rest.rs` and `service/{framing,facing,cuts,capture}.rs`. The fixture is `docs/schemas/storyboard.example.json` with `assets/test/test-library.json`, and every transport got a fresh server. After each error, the scene must equal the snapshot, undo must land on the state before the previous legitimate edit, and redo must return to the snapshot. This shows that the failed call pushed no history entry.

| Case | stdio MCP | Streamable HTTP | REST |
|---|---|---|---|
| `face_placement` with a target straight above (world space) | `isError` badRequest; scene and history unchanged | same | 400; unchanged |
| `apply_cut_overrides` actor+partner, then one undo | both restored | same | same |
| `apply_cut_overrides` with unknown `ghost` | `isError` unknownPlacement; unchanged | same | 404; unchanged |
| `frame_cut` with `frame` and no `anchor` | `isError` "with frame, give anchor too"; unchanged | same | 400; unchanged |
| `frame_cut` POV with no eyes or head | `isError` "no evaluated eyes or head"; unchanged | same | 400; unchanged |
| `frame_cut` 420×180 / 180×320 / 160×90 | residual 0.0036 / 0.0016 / 0.0064, 1 / 2 / 1 rounds, `marginViolations: []`; live `activeCamera` unchanged and the cut's end camera updated | identical | identical |
| `overlay: true` capture at those sizes | PNG dimensions match; SHA-256 equals the reported value: `6d845b36…`, `a2720cb5…`, `7afba0b3…` | identical hashes | identical hashes |
| Literal placement `bulk`: `PUT /cuts/wide/overrides/bulk` with no selection | — | — | 200; `bulk` end override `{"visible":false}`; other overrides unchanged |

*Visual check of margins:* at all three sizes the actor sits on the centre crosshair with its silhouette box inside the margins, which agrees with the empty `marginViolations`. In the 180×320 portrait frame the partner is cut off at the right edge. That is expected, because `marginViolations` only scores targets.

*Save, reopen and export after `frame_cut` and bulk edits (REST):* session `qa-rt` held a `frame_cut` end camera on `wide` and a bulk `visible:false` on actor and partner in `close`. A fresh process opened it strictly at the saved revision. Cut cameras and overrides were equal, and the 420×180 overlay recapture was byte-identical (`132dc86b…`). Saving with the old revision returned `409 staleRevision`, and `export_scene` reported `unresolvedDependencies: []`.

*Warm cut switching and B-015:* one `--rest` process held both libraries. Over three rounds it opened `forest-retest` and activated its cuts five times, loaded `scene-4-agent`, activated AGENT-ASK → AGENT-GUN → FREEZE → AGENT-3SHOT → AGENT-ASK → AGENT-GUN with a photo after each, then loaded `scene-3-red` and switched among its cuts. Every photo, still and mask hash was the same in all 3 rounds, and the dancers, `agent`, `neo` and `gun` stayed visible. A cold process rendering AGENT-GUN and AGENT-3SHOT first produced the **same** pbr and mask hashes (`e7a3bb4f…`/`7df1e606…` and `d5e14fcc…`/`43423b68…`). In AGENT-GUN the agent is visibly posed and aiming, not in bind pose. **B-015 was not reproduced** and stays in backlog with `milestone: null`.

*ragatta-app:* `DISPLAY=:0.0` was set, but this session had no desktop-automation (computer-use) tools, so the operator could not drive the viewport or the cuts panel. **Resolved in closeout:** headless `egui_kittest` tests in `crates/ragatta-app/tests/panels.rs` now verify `frame_cut` anchor camera updates preserve the live viewport camera, `CutsPanel` exposes the updated anchor camera, and `Diff::Batch` bulk cut overrides undo/redo in one step.

## Post-T-084 closeout recheck, 2026-12-19

**Visual comparison (`960×402`, start anchor, `overlay: true`, filtered `overlay_placements`, llvmpipe):**
- **`BUMP-OTS`** (`sha256: bfc3a4de154d3e20ddd8ae4e6541d6c8291d964793e05ce6b9e182ec6a040dc5`): `bump_a` is clearly visible and unclipped on the left with Neo's over-the-shoulder foreground on the right, matching the film's passer-by staging. **Pass.**
- **`RED-POV`** (`sha256: 02e4b0f3…`): `red` (woman in red) is centered on the crosshair and clearly distinguishable in the crowd, matching ref shot 10. **Pass.**
- **`AGENT-3SHOT`** (`sha256: 2997f268…`): `neo` is unclipped (`headClipped: false`) and the agent's gun is aimed at Neo's head height rather than Morpheus' chest, matching ref shot 16. **Pass.**
- Filtered `overlay_placements` (T-083) kept all three crowd overlays readable.

**`ragatta-app` headless UI checks (`crates/ragatta-app/tests/panels.rs`):**
- `frame_cut_anchor_update_keeps_viewport_camera_and_undo_redo_works`: passed (live viewport camera preserved on `UpsertCut`, `SwitchCut` loads the framed anchor camera, undo/redo reverts and restores it).
- `bulk_cut_overrides_undo_and_redo_in_one_step_in_app`: passed (`Diff::Batch` of `SetCutOverride` reverts and reapplies in a single undo/redo step).
