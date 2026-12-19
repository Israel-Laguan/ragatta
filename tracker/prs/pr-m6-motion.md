# PR plan for m6-motion

Planned after m6-cuts, #18. Estimated 18–27 files and 600–900 changed lines including tests, docs and tracker updates. **Bundle before opening.** Measured split (2026-12-19): `m6-motion` carries T-055 and T-061 (28 files, 851 changed lines); `m6-motion-poses` carries T-068 (11 files, 1,089 changed lines), opened on its own under an owner waiver for the 89-line overage and the file floor. T-068 stays open until its calibration converges. See [sizing and completion rules](README.md#sizing-and-completion).

Extend core beat and camera evaluation plus MCP authoring after the static composition work. T-068 (canonical-pose calibration) moved here from m6-characters: it needs a human-run closed loop and must finish before the stress retest.

## Implementation order

1. **T-055** Follow a placement over a cut with camera offset and look target evaluated at the requested frame.

2. **T-061** Share action beats across coverage cuts while preserving cut-local cameras and timing.

3. **T-068** Convert [canonical VRM 1.0 poses](../../docs/spikes/013-pose.md) through calibrated rig profiles for `TEST-RIGGEDFIGURE` and `TEST-CESIUMMAN` (`fit_ik.py` pattern: coarse-to-fine `root_yaw`, `±15°` `spine[1]` bound, auto-detected knee-bend sign, `resetToBindPose` handling, `±yaw` occlusion/VLM disambiguation). Drive the closed loop through the existing MCP tools and record the 17-joint `--diff` (`PCK@0.15th`, `sw/th`, `headClipped == false`, read from `frame_report`: `headClipped`, `headTopMargin`, `torsoHeightFraction`). Cover missing joints (`missingBone`), knee signs, twist limits, bind-pose reset, moving/frozen clip layering and persistence after reload. Canonical nodes must resolve through `boneMap`. The loop needs rtmlib/ONNX models, `cv2` and the `renders/matrix-ref` shots, none of which are committed. Optional spike first: [`character-retargeting`](https://crates.io/crates/character-retargeting) 0.1.0 (license `(MIT OR Apache-2.0) AND Apache-2.0`, brand new), adopted only if its PCK on both rigs matches the Python baseline (90.0% / 75.0%).

## Acceptance and limits

Compare two cameras on the same action at start, midpoint and end, including a curved path. Verify deterministic random access, missing references and compatibility with inline beats. Exclude unrelated timeline editing.

Reference one shared beat from both cuts. Edit it once and verify both change after reload while each camera and local timing remain independent.
