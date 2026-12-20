# Spike 010: Real-Agent MCP Composition Retest

Status: real-agent acceptance passed 2026-12-19 (Claude Code vision+POV retest + retest-2 persistence); follow-ups T-081, T-082 | Tracker: S-010 | Milestone: M-006

## Gate

Keep this spike blocked until **F-021, F-022, F-023, F-024, F-029, F-030, F-031, F-032, F-033, F-034, T-046, T-070, B-012, and B-013** are done. Check each ticket before moving S-010 out of Blocked; the tracker does not unblock it automatically. See [S-006](006-ai-integration-testing.md#interactive-composition-exercise) for the baseline and workarounds this retest should eliminate.

## Setup

- Use an isolated session and output directory, a documented local renderer, and two licensed character assets with visibly distinct animation samples plus individually selectable trees. Prefer reproducible fixtures; if reusing Sketchfab assets, stage them locally and record asset IDs, versions or hashes, and attribution. No live asset search or credentials should be needed during the run.
- Start with Claude Code as the S-006 comparison. Try Codex and another client or loopback HTTP where available and authorized. Record client, model, transport, renderer, prompt, and status per run. A scripted MCP run can verify behavior but does not count as real-agent coverage. Report unavailable clients or unsupported image content separately.

## Acceptance Run

1. Ask the agent to make two characters dance facing one another in a tree clearing, then create a closer shot with different poses for both, then a first-person shot of the female dancer from the male dancer's viewpoint. Do not prescribe the tool-call sequence.
2. Verify the agent can inspect the asset nodes and clip durations, verify a target-height-based unitScale recommendation, ground and arrange individual trees, and batch a multi-placement edit. Exercise an invalid node or placement ID and verify the failed edit reports an actionable error without partially applying the batch.
3. Verify all three cuts share the same two dancer placements. The second cut changes both pose samples and positions without affecting the first or the base scene. The third uses an evaluated eye/head transform when available and keeps the female framed without the male obstructing the lens. An estimated viewpoint or a cropped dancer is a limitation to record, not a pass for the corresponding check.
4. Capture each shot directly by cut ID and anchor or frame without changing the active cut. Verify the agent receives and uses inline previews to inspect framing, including raised hands. Independently check the three PNGs, dimensions, and reported hashes. Exercise a timestamp-only update and check the still-capture pass schema against the implementation.
5. Save the named session, restart the server, reopen it, and recapture. Verify cuts, pose samples, asset references, and selected cut are preserved, or that the documented fallback applies. Check that a stale explicit save is rejected, a strict open with a missing glTF dependency leaves the current session intact, and a portable export either opens from a clean location or reports its remaining external dependencies explicitly. Use T-046 for independent cross-process sync evidence.

The agent portion must work without shell/file access, manual manifest round-trips, or duplicate dancers. An operator may prepare fixtures, start and restart the server, and independently verify results. Record tool calls, payload sizes, corrective attempts, discrepancies, and any remaining workarounds. Compare render hashes only for equivalent state and renderer, not across arbitrary agent decisions or machines.


## Preflight on 2026-12-19

All 14 gate items are done with T-070. The current Codex session has no direct Ragatta MCP connection. The authorized client must be able to perform the exercise with only the Ragatta tools. No other client or paid run was used. The three-shot acceptance exercise, inline visual corrections, restart and friction comparison remain pending.

The scripted Python stdio MCP client used an isolated temporary session and the local dancing-forest library. Three `inspect_asset` calls succeeded without retries. The same explicit 1.75 m test height was used for arithmetic on each asset, including the forest pack. Each source height times its recommended scale reproduced 1.75 m within 0.00001 m. No height was inferred, no assets were modified and this check produced no PNGs.

| ID | Source height | Recommended unit scale | Selectable nodes | Clip duration | Local scene.gltf SHA-256 |
|---|---:|---:|---:|---|---|
| DANCER | 188.833801 | 0.00926741 | 100 | Take 001, 44.667 s | `51d5ea1d97a3ada4d18d912cb194c53d68adc0226ef1557f8c306a1afb98993c` |
| DANCER_FEMALE | 0.284656 | 6.147765 | 69 | TheFirst_upload, 2 s | `6d0e288ff4224da08aa0fb43e724318cc9f81176f49ce3081401f0565a135e9f` |
| FOREST | 33.754551 | 0.051845 | 63 | None | `474e5559611289a8caabed950ef1bbd49b807c01b765cc6e18bf447e0bd2d999` |

The three local Sketchfab downloads carry their own attribution and licence files. See [automated retest evidence](012-motion-retests.md) for transport coverage and the T-078 head-clearance limitation.

The independent T-046 watcher check passed with two cold editor/watcher pairs. Each pair reproduced the same 160×96 llvmpipe mask after cross-process reload. The SHA-256 was `34d6e73af1629757cfe1e76283ffd3b5b9cac672ce2c1b009b92f7f937a516f9`. Reproduce with `WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test smoke mcp_session_watcher_cold_runs -- --ignored --nocapture`.

## Real-agent acceptance run on 2026-12-19

- **Cline (`nvidia/nemotron-3.5-lightning-free`, stdio MCP)**: Passed connectivity probe (`list_assets`), but timed out after 180s on the full S-010 prompt with only 1 tool call (`ragatta__new_session`).
- **OpenCode v2.3.0 (`opencode/nemotron-3.5-super-vl-free`, stdio MCP)**: Executed 41 tool calls in `/tmp/ragatta-m006-retest/s010/` without shell/filesystem access, creating `forest-retest` with 3 cuts (`cut-1`, `cut-2`, `cut-3`) and rendering 7 PNGs (`1280×720`) before hitting a transient upstream `503` in Phase 6/7.
- **Operator verification**:
  - All 7 PNGs verified at `1280×720` (`cut1-start-overlay.png` SHA-256 `ce84bf5d231653dc468073b4d7baabeb8f6d49b090db2dd89c3a0791dd81478d`; `cut2-start-overlay.png` SHA-256 `f4c587de4db26cfc40b04270b9b065600c78f956a31221bf8fab8b2cad5b081f`; `cut3-start-overlay.png` SHA-256 `528897d67e1ebd3ce452e4a643b4d762f5bc67a0f0d1658cb6ef8589f1e3b4de`).
  - Visual inspection of overlays: `cut1-start-overlay.png` shows `DANCER_FEMALE` ~6× taller than `DANCER` (agent did not apply `unitScale` normalization); `cut2-start-overlay.png` crops `DANCER_FEMALE`'s head at the top; `cut3-start-overlay.png` frames `DANCER_FEMALE` cleanly from the male viewpoint without lens obstruction.
  - Restart/reopen in a fresh `ragatta-api --mcp-stdio` process preserved all 3 cuts, `selectedCutId: "cut-1"`, and reproduced `cut-1` with identical SHA-256 (`ce84bf5d231653dc468073b4d7baabeb8f6d49b090db2dd89c3a0791dd81478d`). Strict open with an invalid session failed and left the active session intact.
  - **Status**: Partial real-agent coverage; S-010 remains `blocked` pending clean completion of `save_session` / `export_session` without upstream 503 and `unitScale` / head-crop fixes.

## T-082 bone mapping for untracked forest fixtures

For `renders/dancing-forest/library.json` (untracked):
- `DANCER`: `head` = `rp_manuel_animated_001_dancing_head_07`, `eye.L` = `rp_manuel_animated_001_dancing_eye_l_011`, `eye.R` = `rp_manuel_animated_001_dancing_eye_r_013`, `hand.L` = `rp_manuel_animated_001_dancing_hand_l_026`, `hand.R` = `rp_manuel_animated_001_dancing_hand_r_051`.
- `DANCER_FEMALE`: `head` = `head_048`, `hand.L` = `hand_l_08`, `hand.R` = `hand_r_029`.

## Clean real-agent acceptance run (retest 2), 2026-12-19

**Client.** OpenCode v2.3.0 `--standalone`, `opencode/deepseek-v4.1-flash-free`, stdio MCP (`ragatta-api --mcp-stdio --software`, llvmpipe), library `renders/dancing-forest/library.json`. Shell, file, web and task tools were disabled; the agent reached Ragatta only through OpenCode's code-mode `execute` wrapper over `tools.ragatta.*`. The goal-only prompt set requirements (1.75 m dancers, no head clipping, one placement per dancer, male-eye POV) without prescribing calls. All temporary files were under `/tmp/ragatta-m006-retest-2/s010/`.

**Run.** 52 `execute` blocks with 161 Ragatta call sites, completed in one session with no `503` and no retries. The first attempt never connected: OpenCode's background service reused an orphaned 2.3 GB server from the earlier run, and the RAM-headroom guard refused a new one (`resourceBlocked`, projected 0.856 > 0.85). After stopping the orphans and using `--standalone`, the run went through.

**Gap fixes from the earlier run.**
- *Scale.* The agent called `inspect_asset(target_height_m: 1.75)` on both dancers. The recommendation could not be applied as given. DANCER's `0.009267` is an asset `unitScale`, so the agent divided it by the asset's `0.01` and got placement scale `0.92674`. DANCER_FEMALE's `6.148` comes from the lying bind-pose bounds (0.285 m) and produced a ~10.8 m dancer. The agent measured the animated pose and used `0.9915`. The final frame heights were 0.304 for the female and 0.303 for the male, about 1.74 m each. The operator saw them as proportional in `cut-1-start-overlay.png`. Filed as **T-081**.
- *cut-2 head crop.* Fixed. Frame-report silhouette tops were 0.125 and 0.156 for the female and 0.185 and 0.237 for the male, at start and end. The operator checked both overlays: no head is clipped and the female's raised hands are in frame.
- *cut-3 POV.* The female stays framed with both raised hands, top 0.156 to 0.167 and `visibleFraction` 1.0. `frame_cut` with `pov_placement_id` and `landmark: "head"` was rejected because the fixture dancers have no bone map. The agent therefore placed the camera by hand at the estimated male eye height (1.63 m) and hid the male in cut-3 so he cannot block the lens. This is an **estimated viewpoint**, recorded as a limitation (**T-082**) and not as an evaluated-eye pass.

**Checks.**

| Check | Who | Result |
|---|---|---|
| Invalid batch (`update_placements` with `ghost-dancer-999`) | agent | `rejected` / `unknownPlacement`. The full `get_scene` diff showed 0 changes. Undo reverted the previous legitimate edit and redo restored it, so the failed call added no history entry. |
| Timestamp-only update (`set_cut_override` cut-2 start `anim_time_sec` 0.8→0.9) | agent | Scene diff showed exactly one path, `cuts[1].start.placements.dancer-f.animTimeSec`. |
| One placement per dancer, shared by all cuts | agent + operator | `dancer-m` and `dancer-f` only. cut-2 and cut-3 differ only through anchor overrides. |
| Captures by cut and anchor, active cut unchanged | agent + operator | 6 overlays plus passes `pbr`, `cel`, `depth` (no overlay, since depth does not support one) and `mask`, all 1280×720. All 10 recomputed SHA-256 values match the server responses. |
| Inline previews | agent | Returned as `image/png` file parts (17). The agent's corrections cite frame-report bounds. It is not proven that this text-first model read the images. |
| Explicit `save_session("forest-retest")` | agent | Revision `47b45309…6214ed3`, no 503. |
| Restart and reopen (fresh `--rest` process, strict open) | operator | 3 cuts, `selectedCutId: cut-1`, same scales, clips and overrides. All 10 recaptures are **byte-identical**, for example cut-1 start `dfbba215…`, cut-2 start `efbdd08a…` and cut-3 start `63fba621…`. |
| Stale `revision` | operator | On a duplicate session, saving with the old revision returned `409 staleRevision`, and the session file was unchanged. |
| `strict` open with a missing glTF | operator | Removing DANCER's `scene.gltf` from an exported copy gave `409 unresolvedDependencies` (`missingModelFile`). The current session `keeper` and its scene were unchanged. A lenient open reports the same dependency. |
| Portable `export_scene` | operator | 81 MB bundle with relative `assets/asset-N/scene.gltf` paths and `unresolvedDependencies: []`. Copied to a clean directory and loaded from a new process, cut-1 and cut-3 rendered the same hashes as the original. |

**Friction vs S-006.** The S-006 workarounds were not needed: there were no manifest round-trips, no shell or file access and no duplicate dancers. Captures by cut and anchor, frame reports, invalid-batch atomicity and the history checks all worked from MCP alone. The remaining friction was asset metadata. Scale recommendations had to be reinterpreted (T-081). With no bone maps, `frame_cut` targets, POV and `headClipped` were unavailable (T-082), so framing went back to `set_camera` and silhouette bounds, much like S-006.

**`frame_report` / `overlay`.** `bounds`, `visibleFraction` and silhouette height were enough to catch a foot clipped at the bottom of cut-2 and lowered hands at the end of cut-3. The agent fixed both. Head-specific fields were `missingBone` on these rigs. `overlay: true` was readable for this 2–12 placement scene. Its boxes matched the frame-report bounds the operator checked.

**Status.** The real-agent run completed, but S-010 acceptance is partial. The estimated male-eye viewpoint does not pass the evaluated POV check, and the run does not establish that the agent inspected the inline image previews. Keep S-010 blocked until those two checks pass with mapped eye/head landmarks and a client that can verify preview use. The remaining run checks and operator verifications are recorded above; limitations are filed as T-081 and T-082. B-015 was not reproduced (see [012](012-motion-retests.md#retest-2-operator-qa-2026-12-19)).

## Vision-capable real-agent POV & inline preview retest, 2026-12-19

**Client & transport.** `Claude Code 2.1.332` (`claude-sonnet-5-5`), stdio MCP (`ragatta-api --mcp-stdio --software`, llvmpipe), built-in tools disabled (`--tools ""`, `--allowedTools "mcp__ragatta__*"`), isolated fixture under `/tmp/ragatta-m006-closeout/s010/` with T-082 `boneMap` entries (`head`, `eye.L`, `eye.R`, `hand.L`, `hand.R` on `DANCER`; `head`, `hand.L`, `hand.R` on `DANCER_FEMALE`).

**Run.** 35 Ragatta MCP calls, creating and saving session `forest-pov-retest` with `cut1`, `cut2`, and `cut3` sharing the same two dancer placements (`male` and `female`).

**Evaluated POV check (`cut3`).**
- `frame_cut` with `pov_placement_id: "male"` returned `eyeSource: "eyes"`.
- Saved `cut3` start `camera.pos`: `[-0.7325065, 1.5558369, 0.023037102]`.
- Independent `frame_report` evaluated `(eye.L + eye.R) / 2` midpoint: `[-0.73255, 1.55585, 0.02305]`.
- Euclidean distance: **`0.000047 m` (`0.0047 cm`)** (well within the `1 cm` requirement).

**Inline preview inspection & visual correction.**
- `cut1_a.png` → `cut1_b.png`: Agent observed a large grey cube (`GROUND` at default 1 m) between the dancers, scaled `ground` to `[60, 0.1, 60]`, and re-rendered to verify it was gone.
- `cut3_a.png` → `cut3_d.png`: Agent observed the female dancer's arms hanging and hands cropped in the initial POV render, authored a `hands_up` pose on `upperarm_l_06` / `upperarm_r_027`, fixed asymmetric arm rotation, and adjusted her position to `x=1.6` so both raised hands are clearly visible above her head.
- All 8 captured `768×432` PNGs (`cut1_a/b/c`, `cut2_a`, `cut3_a/b/c/d`) matched their server-reported SHA-256 digests (`c4155df8…`, `7ff0a0f7…`, `b7707874…`, `637f2455…`, `7c687fb0…`, `5f0f73f4…`, `f4fda9f9…`).

**Status.** Passed. Combined with the preserved retest-2 save/reopen, strict-open, stale-revision 409, portable export, and capture-hash evidence above, S-010 is complete.
