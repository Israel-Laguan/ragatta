# S-013 · Canonical 3D Pose JSON & Rig-Independent Retargeting

Designed for the reference-to-3D workflow: **reference image → pose-extraction model → Canonical Humanoid Pose v1 (VRM 1.0 humanoid rotations) → Ragatta `NamedPose` (`boneOverrides`) → render & iterate**.

## Two-Stage Pipeline & Extractor Choice

1. **Default Extractor: RTMW3D (`rtmlib.Wholebody3d`, Apache-2.0):** Runs lightweight ONNX Runtime (no PyTorch/MMCV required) and outputs **133 3D keypoints** per person (body, feet, face, both hands). Face and hand landmarks provide enough 3D points to solve head orientation and torso facing without needing SMPL weights.
2. **Canonical Format (`Canonical Humanoid Pose v1`):** [pose.example.json](pose.example.json) stores **VRM 1.0 humanoid bone rotations** (`standard: "vrm-1.0-humanoid"`, `eulerOrder: "XYZ"`, `units: "deg"`, `facingDeg`, `bones`) rather than raw 3D keypoints. This lets both RTMW3D (via keypoint→rotation fitting) and optional SMPL/4D-Humans (non-commercial weights, user-supplied) land on the same human/AI-editable format aligned 1:1 with [S-015](015-characters.md).
3. **Retargeter ([retarget.py](../../spikes/s013-pose-retarget/retarget.py)):** Pure Python 3 stdlib; Stage 1 (`--from-rtmw3d`) converts RTMW3D 133-kpt 3D JSON to Canonical Humanoid Pose v1 (default `--min-conf 0.45`, spine hip gate `max(min_conf, 0.65)`, standing-arm fallback for missing shoulder/elbow pairs; the extractor overlay alone uses a `0.3` confidence threshold), and Stage 2 maps Canonical Humanoid Pose v1 onto calibrated glTF rigs ([figure.map.json](figure.map.json), [cesium.map.json](cesium.map.json)).

## Empirical Benchmark: RTMW3D on Matrix Reference Shots

Ran `extract_rtmw3d.py` (`Wholebody3d(mode='balanced', backend='onnxruntime', device='cpu')`) on 4 frames from `renders/matrix-ref/shots/` (608×256):

| Shot | People | CPU Latency | Body / Face / Hand Conf (foreground) | Observed Failure Modes |
|---|---|---|---|---|
| `shot-02.png` (crosswalk crowd) | 24 | 3388.5 ms | body 0.57–0.66, face 0.79–0.88, hands 0.40–0.78 | Background crowd occluded below waist (`feet` 0.09–0.20) |
| `shot-04.png` (Neo MCU + crowd) | 8 | 2243.3 ms | body 0.26–0.33, face 0.67–0.74, hands 0.10–0.31 | Tight close-up crops out torso/arms; low body confidence |
| `shot-08.png` (Smith gun POV) | 9 | 1966.5 ms | body 0.46–0.58, face 0.71–0.88, Rhand 0.47–0.59 | Motion-blurred gun hand lowers wrist/hand confidence |
| `shot-10.png` (three-shot) | 10 | 2123.8 ms | body 0.50–0.57, face 0.79–0.88, Lhand 0.53–0.73 | `x,y` are crop pixels (`+Y` down), `z` is normalized depth (`-Z` toward camera) |

## Visual Render & Numerical Verification

- **Numerical (`python3 spikes/s013-pose-retarget/retarget.py --verify`):** `TEST-RIGGEDFIGURE` (12 bones) max error **0.0006°**; `TEST-CESIUMMAN` (12 bones) max error **0.0006°**.
- **Camera-aware 2D+3D IK Fitter ([fit_ik.py](../../spikes/s013-pose-retarget/fit_ik.py)):** Runs an 8-angle coarse-to-fine `root_yaw` search followed by damped Gauss-Newton with tight `spine[1]` bounds (`±15°`, so legs and torso rotate together instead of twisting the waist) and canonical VRM standing fallbacks for occluded arms. Tested on `HERO-TPOSE` (clean Y-up Mixamo T-pose male): `finalCost: 0.0517`, `rootYawRad: 1.8021`, `spine: [11.3, -12.4, 3.8]`, `head: [5.2, +40.6, 0.0]`.
- **Closed-loop `--compare ... auto` (`shot-10.png` `person[1]` vs. `repro-smith-matrix.png` `person[0]`):** **mean dist = `0.135 th`**, **`PCK@0.15th = 90.0%`** across 10 high-confidence joints (`hip.R=0.020`, `wrist.R=0.030`, `eye.R=0.039`, `nose=0.043`, `elbow.R=0.062`, `shoulder=0.073`).
- **2D `±yaw` mirror-twin ambiguity:** In 2D projection, `camera_yaw ± θ` produces the same `cos(θ)` shoulder foreshortening (`2.356 ± 0.65 rad`). When monocular RTMW3D shoulder `z` flips sign on dark/occluded clothing, 2D+3D IK can pick the mirror-twin yaw; `T-068` should disambiguate using arm/hand occlusion or an optional SMPL/VLM check.
- **Closed-loop pose-diff requirement (`T-068`):** Extract the same Canonical Pose JSON on both reference and generated render, compute actionable angular deltas (`rootYawDeltaDeg`, `headYawDeltaDeg`, limb deltas) instead of passive 2D point distances alone, disambiguate `±yaw` mirror twins via limb occlusion or an optional SMPL/VLM check, and iterate `apply → render → re-extract → diff` until angular deltas are `< 5°`.
- **Hands-free `f-048.png` (`closed_loop.py`):** On `HERO-TPOSE` with viewport-matched camera framing, `headClipped: false` (`headTopFracRag: 0.193`), `scaleRatio: 0.979`, `screenCenterErr: 0.01`, `sw/th`: `0.492` (ref) vs. `0.508` (Ragatta), `meanDistTh: 0.1538`, `PCK@0.15th: 75.0%`.

## T-068 calibration baseline (2026-12-19, initial run)

The original #23 loop ran entirely through MCP. See the [follow-up measurements](#motion-follow-up-2026-12-19) for the current acceptance checks. [`closed_loop.py`](../../spikes/s013-pose-retarget/closed_loop.py) starts an isolated `ragatta-api --mcp-stdio` (sessions, renders and blobs live under the run directory) through the stdlib client [`mcp_client.py`](../../spikes/s013-pose-retarget/mcp_client.py), then repeats:

1. `upsert_pose` writes the joint rotations as the scene-local named pose `calib`.
2. `update_placement` sets the root facing.
3. `capture_still` renders the frame and `frame_report` reads the framing.
4. RTMW3D runs on the still, followed by the 17-joint diff.

At the end it calls `save_session` and `open_session` and checks that the result persisted.

The calibration library is generated from `assets/test/test-library.json` with the complete profiles (`figure.map.json`, `cesium.map.json`). The fixtures keep their incomplete maps.

Reproduce:

```bash
python3 -m venv .venv-s013 && .venv-s013/bin/pip install -r spikes/s013-pose-retarget/requirements.txt
cargo build --release -p ragatta-api
.venv-s013/bin/python spikes/s013-pose-retarget/closed_loop.py --max-iter 6 [--review]   # renders/s013-calibration/
python3 -m unittest discover -s spikes/s013-pose-retarget -v                             # portable, also in CI
```

Changes from the HERO-TPOSE loop, each forced by a measured failure:

- **Nose and ear offsets are bind-relative.** `fit_ik` used to assume the head bone's local axes face +Z. On CesiumMan that pinned head yaw at +49° with spine yaw on its ±15° bound, at cost 0.11. Bind-relative offsets brought it to −16° head yaw at cost 0.045.
- **Mirrored-yaw candidates.** Both the coarse yaw and its reflection through the image plane are refined with the visibility and depth priors, and the lower cost is kept. The `mirror` field records both.
- **The render's left/right labels may be swapped.** RTMW3D cannot tell front from back on the faceless test rigs. It swapped the render's left and right labels, so facing read 174.5° off and PCK read 0%. `pose_diff(..., allow_swap=True)` also scores the swapped labels and keeps the closer match (`renderLabelsSwapped`).
- **Corrections refit 2D targets.** Adding canonical bone deltas to overrides moved the measured angle by about 0.2° per 6°, because canonical axes are not the rig's A-pose axes. The loop now shifts the fit's 2D targets by the damped reference-minus-render offset and refits, then adds a damped yaw bias. A worse step restarts from the best iteration with half the gain.

Results are the best of 6 iterations. `frame_report` gave `headClipped == false` for every run. Every best pose, facing and capture SHA-256 survived `save_session` and `open_session`.

| Rig | Reference | Measured joints | PCK@0.15th | Mean distance (th) | sw/th (ref / ragatta) | Facing residual | Max bone residual | Converged |
|---|---|---|---|---|---|---|---|---|
| `TEST-CESIUMMAN` | `shot-10.png` | 6 | 100.0% | 0.084 | 0.580 / 0.509 | 2.6° | 7.4° | no |
| `TEST-CESIUMMAN` | `f-048.png` | 16 | 68.8% (75.0% at iteration 4) | 0.196 | 0.492 / 0.408 | 12.1° | 22.9° | no |
| `TEST-RIGGEDFIGURE` | `shot-10.png` | 0 | not measured | – | 0.580 / 0.367 | – | – | no: detector failure |
| `TEST-RIGGEDFIGURE` | `f-048.png` | 7 | 42.9% | 0.393 | 0.492 / 0.987 | 9.0° | 75.2° | no: detector failure |

Unresolved:

- **RiggedFigure is not measurable.** RTMW3D finds no confident body joints on the untextured block figure, places a face on its chest, and its joint count changes between identical renders.
- **CesiumMan stalls above the 5° target.** On `shot-10` the worst bone stays at 7.4° (left forearm) while measured joints drop from 8 to 4 as the arms move. On `f-048`, the officer writing a ticket, facing oscillates by ±12° and the limb residuals stay at 23–42°.
- **The metrics overstate the match.** A human review (2026-12-19) of the `TEST-CESIUMMAN` × `shot-10` review strips found no visible match. The rendered figure is much smaller than the reference and the torso and limbs are posed differently. Its 100% PCK rests on only 6 measured joints, so PCK on a few joints is not acceptance evidence.

**The initial T-068 gate was superseded for task closure.** The task now closes against canonical retargeting and MCP persistence. The proposed 5° image-reproduction threshold remains unproven. Candidates are textured humanoid rigs or a render-side FK comparison. The HERO-TPOSE figures (90% and 75% PCK) remain reference benchmarks only.

## Motion follow-up, 2026-12-19

**T-068 detector-angle gate, superseded for T-068 closure.** Historical detector-based calibration runs reproduced their named pose, facing, camera, framing and still hash after strict reopen. Both `shot-10` runs met the body-angle threshold. Neither rig matched the reference torso scale after clearing its oversized head, and both `f-048` runs failed the angular gate. S-012 remains blocked.

```sh
cargo build -p ragatta-api
.venv-s013/bin/python spikes/s013-pose-retarget/closed_loop.py --software --run-dir renders/m6-followup
```

The Python stdio MCP client used local ONNX models, llvmpipe and a separate server store per pair. The command exits 1 on these fixtures. Each pair had six iterations, with no MCP retries. Each iteration and reload captured a 960×404 PNG. All 28 files matched the dimensions and SHA-256 returned by the server. The script stores per-iteration `fit`, `mirror`, camera, `framing`, `body`, `detector` and hash in `iterations.jsonl`. Each summary retains the winning row. Image bytes, extractor source, runtime versions, mode, backend, device and both model files identify cached detections and overlays.

### Officer writing a ticket, f-048

Frames `f-048` through `f-050` show the officer facing screen-left and looking down. He stands on his left leg with his right foot propped on a car bumper. His raised right thigh is roughly horizontal, and the shin drops toward the bottom of the frame. His left hand supports the pad above the thigh while his right hand writes. The owner identified the support surfaces. The crop cuts off the feet, so visual review can check the stance and hand placement but cannot verify bumper or ground contact.

Rechecking all three frames with `extract_rtmw3d.py` exposed two issues.

- The detector puts both knees on the raised leg in all three overlays. In `f-048` the right knee scores 0.76, the left 0.36 and the right ankle 0.42. Only the right thigh contributes to the angular score at 0.45. The left leg stays in its bind pose. Both adjacent frames lack confident hips. They provide visual context only.
- The estimated shoulder yaw in `f-048` is +8.98°, almost frontal despite the visible turn toward screen-left. The fitter has no sitting preset. It follows estimated directions and individual joint positions without a shared pad target. The body score misses how far apart the hands land.

For the five saved winners, compare the projected wrist offsets from `frame_report` (`hand.L`, `hand.R`) with reference keypoints 9 and 10. Convert each coordinate to pixels and divide by that image's projected torso height. The pen hand should be above the supporting hand with little horizontal separation. These are review diagnostics only. The original scores and thresholds are unchanged.

| f-048 | Horizontal separation | Height of right wrist above left |
|---|---:|---:|
| Reference | 0.044 | 0.219 |
| RiggedFigure | 0.365 | 0.060 |
| CesiumMan | 0.350 | 0.060 |
| Mixamo | 0.566 | 0.002 |
| SUIT | 0.659 | 0.064 |
| Rocketbox | 0.730 | 0.112 |

### What was measured

- The reference is the same automatic foreground selection as #23, person 3 on shot-10 and person 0 on f-048. Shoulders and hips must all score at least 0.45. Limbs require both endpoints and the parent segment for a lower limb. At least two upper segments are required. Unmeasured facing is null in the diff. Neutral fallback rotations remain usable for authoring and never contribute to angular evidence.
- Before fitting, the loop checks bind-pose forward kinematics against 12 world-space joints from `frame_report` with `include_body_landmarks`. It repeats the check after posing. The maximum discrepancy on each winning pose was below 0.1 mm against a 1 mm limit. This checks transform agreement only.
- The separate reference comparison uses horizontal shoulder facing, shoulder-to-hip direction and every confident arm and leg direction in the aligned camera coordinates, using the canonical extractor's depth scale. The body max below excludes facing. These are segment angles, independent of image detection on the render. They cannot verify axial twist or head orientation. Image-based canonical deltas and PCK are kept separately under `detector`; a missing detection cannot supply zero residuals.
- The camera follows the shoulder midpoint and torso fraction to within 0.02 of each reference target. In the first trial the bone-only head estimate missed visible clipping on both rigs. The loop now also requires a 0.04 silhouette top margin on this isolated upright actor. When necessary it moves the aim and widens the crop. The shoulder errors were all below 0.018. Torso targets were 0.4892 and 0.4482 respectively.
- Refinement increases the weight of reference directions against the 2D fit while retaining rig limits, depth priors and mirrored candidates. Each measurement comes from the rendered skeleton. A valid frame with verified FK takes priority over a lower angular error. The automatic numerical check requires all angles below 5° and verified persistence. Visual approval remains separate.

| Rig and reference | Best | Detector joints | Facing | Body max | Torso | Silhouette top | Visual review |
|---|---:|---:|---:|---:|---:|---:|---|
| RiggedFigure shot-10 | 6 | 0 | 0.01° | 0.04° | 0.4403 | 0.0594 | Fail. Narrower shoulders and a large tilted head. The detector placed facial marks on the neck. |
| RiggedFigure f-048 | 3 | 0 | 13.41° | 13.12° | 0.3642 | 0.0520 | Fail. The raised right thigh slopes down and the hands spread sideways. The vertical supporting leg is appropriate. |
| CesiumMan shot-10 | 6 | 4 | <0.01° | 0.04° | 0.4271 | 0.0470 | Fail. The head dominates the crop and the shoulders and arms occupy too little width. |
| CesiumMan f-048 | 3 | 15 | 1.10° | 19.10° | 0.3642 | 0.0495 | Fail. The raised leg extends diagonally and the head lacks the reference's downward tilt. |

Each winning still has `headClipped: false` with `headTopSource: bone`. Review images live beside the logs as `iter-<best>-review.png`. T-078 tracks the clearance estimate. The uncertain depth of the raised right thigh and the rigs' head-to-torso proportions remain limitations for T-068.

### Human proportions on two local rigs

Business Man (`SUIT`) is the stronger candidate for further pose work. Both local rigs matched the reference torso fractions without clipping. Only SUIT met the numerical gate on both shots. The officer writing on the pad still fails visual review. This reproduction work is tracked separately in S-017.

The optional profiles use Mike Alger's Mixamo character from `assets/library.json` and Business Man from the local S-011 library generated by `spikes/s011-matrix-stress/gen_scenes.py`. Both require their local Sketchfab downloads. The default run still uses the two bundled fixtures.

```sh
.venv-s013/bin/python spikes/s013-pose-retarget/closed_loop.py --software \
  --rig CHAR-SKETCHFAB-B --rig SUIT --run-dir renders/m6-proportions
```

The combined command exits 1 because the Mixamo fit on `f-048` missed 5°. Each best pose came from iteration 2 and reproduced after reload. All 16 PNGs matched the server hashes and 960×404 dimensions. The new `framing.topToShoulderOverTorso` diagnostic divides the distance from the silhouette top to the shoulder midpoint by the projected torso height. In these poses the crown is highest. The measure includes hair and neck and can be distorted by raised arms. CesiumMan measured 1.013 on `shot-10` and 0.950 on `f-048` on the saved poses.

| Rig and reference | Detector joints | Facing | Body max | Torso | Top to shoulders / torso | Visual review |
|---|---:|---:|---:|---:|---:|---|
| Mixamo shot-10 | 12 | 0.38° | 3.99° | 0.4892 | 0.729 | Pass for the standing body and crop. The arms hang naturally. The chin tips up slightly. |
| Mixamo f-048 | 16 | 6.89° | 12.90° | 0.4482 | 0.689 | Fail. The leg extends straight out and the face turns away from the hands. |
| SUIT shot-10 | 12 | 0.28° | 4.13° | 0.4892 | 0.688 | Pass for the standing body and crop. The head fits comfortably and the arms angle a little wide. |
| SUIT f-048 | 16 | 1.85° | 4.44° | 0.4482 | 0.656 | Fail. The raised thigh and bent knee read well, but the chest faces the camera, one hand reaches sideways and the gaze misses the writing position. |

The SUIT result on `f-048` shows why the visual check matters. The measured directions include only one thigh and omit the head. They cannot establish that the actor looks down at hands held together over the knee.

### Microsoft Rocketbox follow-up

[Microsoft](https://github.com/microsoft/Microsoft-Rocketbox) describes the library as fully rigged and highlights the quality of its joint setup. The [Male Adult 01 GLB](https://models.codelove.in/models/male-adult-01/) contains an 80-joint Biped skin and Microsoft's MIT license. Keep the embedded notice. The original download, converted copy and renders stay outside Git.

Reproduce from the repository root with Node 22 and glTF Transform CLI 4.2.1. Decode Meshopt, expand quantized attributes and convert all five WebP textures to PNG. The CLI conversion matched the tested copy's joint hierarchy, accessor data, decoded pixels and license text.

```sh
mkdir -p input/codelove
(
  set -e
  cd input/codelove
  curl -fsSLO https://models.codelove.in/models/male-adult-01.glb
  echo '95f84f6a655b341fee28975daf55563d2c5c47699330ecfad5c719bbbd1eb712  male-adult-01.glb' | sha256sum -c -
  gltf-transform dequantize male-adult-01.glb dequantized.glb
  gltf-transform png dequantized.glb rocketbox.glb --formats webp
) && .venv-s013/bin/python spikes/s013-pose-retarget/closed_loop.py --software \
  --rig ROCKETBOX --run-dir renders/m6-rocketbox
```

The [optional profile](../../spikes/s013-pose-retarget/rocketbox.json) maps the torso to Spine1 because both thighs descend from Spine. The calf hinges use local Z. The independent check agreed with all 12 renderer joints to within 0.08 mm on both winning poses. Both crops passed, both saved poses reproduced after reload and all ten 960×404 still hashes matched.

| Reference | Best | Detector joints | Facing | Body max | Torso | Top to shoulders / torso | Visual review |
|---|---:|---:|---:|---:|---:|---:|---|
| shot-10 | 2 | 12 | 0.03° | 4.79° | 0.4892 | 0.749 | Pass for body and crop. The shoulders and head fit the frame, though the chin tips up and the hair shows dark patches. |
| f-048 | 3 | 16 | 7.41° | 8.48° | 0.4482 | 0.750 | Fail. The right thigh misses the angle target. The chest faces the camera, one arm reaches sideways and the gaze stays above the hands. |

The command exits 1 on f-048. The officer’s pose shows the same errors across rigs. SUIT still has the lowest body error on this shot. Check the estimated torso rotation, head direction and hand placement before trying more rigs.

### Action guided retry for the officer

The detector suggests an almost front-facing torso and assigns both knees to the raised leg. I added an opt-in action mode, `--writing-on-knee`, to use the visible action and the correction above. It keeps the left leg under the hips, raises and bends the right leg, turns the chest to show one shoulder nearer, aims the face at the pad, fits wrists close together, and adds finger poses. A small box prop shows a pad and pen. The prop is only on the review still. The static pad does not track the hand during edits.

This guided fit uses the same confidence weighted limb and 2D image fit while applying explicit action priors. It does not change the original detector based acceptance score. The large facing and forearm angle residuals are expected because the detector direction measurements disagree with the visible action. All three saved poses had complete forward-kinematics parity, valid framing and matching images after reload. None pass T-068's unchanged 5° angular gate.

Reproduce the three local human rigs with:

```sh
.venv-s013/bin/python spikes/s013-pose-retarget/closed_loop.py --writing-on-knee \
  --ref renders/matrix-ref/every-0.5s/f-048.png --software --max-iter 6 \
  --rig ROCKETBOX --rig SUIT --rig CHAR-SKETCHFAB-B --run-dir renders/m6-write-final
```

| Rig | Best | Facing residual | Maximum body residual | Framing | Reload | Visual review |
|---|---:|---:|---:|---|---|---|
| Rocketbox | 3 | 70.03° | 46.11° | Pass | Pass | The right leg is raised, pad is at the thigh and the face looks down. The forward arm is too straight and reaches past the pad. |
| SUIT | 3 | 79.15° | 50.62° | Pass | Pass | The head and raised leg look right. Both hands cluster over the pad. The pen and wrist still overlap. |
| Mixamo | 3 | 77.15° | 51.79° | Pass | Pass | The head points down and the right leg is raised. The writing hand is too low and the bent left wrist looks awkward. |

The detector joints still score the undesired direction. Treat these captures as authoring experiments. The guided mode does not infer a rig independent pad contact and does not yet produce convincing writing motion. The detector and acceptance metric need a reviewed reference representation that reflects the officer's depth and occlusion before this experiment can satisfy T-068.

### T-068 detector audit (2026-12-19)

Audited RTMW3D, flip TTA, bounding-box sensitivity, foreshortening facing, and three alternative 2D detectors (`rtmw-dw-x-l`, `rtmpose-x-halpe26`, `rtmo-l`) on `f-048.png`–`f-050.png` without altering baselines or the gate.

```sh
.venv-s013/bin/python spikes/s013-pose-retarget/t068_audit.py rtmw3d
.venv-s013/bin/python spikes/s013-pose-retarget/t068_audit.py flip
.venv-s013/bin/python spikes/s013-pose-retarget/t068_audit.py bbox
.venv-s013/bin/python spikes/s013-pose-retarget/t068_audit.py facing
.venv-s013/bin/python spikes/s013-pose-retarget/t068_audit.py regate
```

- **Determinism & crop truncation:** RTMW3D reproduced `renders/m6-officer-review/` with `0.0` max diff. `knL` (`0.36` on `f-048`) is out of frame below the 256 px crop; flip TTA (`anL` jumps `148.2 px`), bbox padding, and all three 2D detectors still misassign or drop `knL` across `f-048`–`f-050`.
- **Facing bias:** `scale_xy = 0.38 / sh_px` with `z * 0.5` yields `+8.98°` on `f-048`, whereas scale-free foreshortening (`sw/th = 0.4916`) implies `|yaw| = 41.8°–51.4°` across the three local rigs. Offline `regate` reproduced all six saved winners within `0.023°` and showed guided `m6-write-final` facing residuals drop from `70°–79°` to `12°–21°` under foreshortening yaw.
- **Attribution:** Wrists are accurate in 2D (`wrL`/`wrR` agree across all detectors), so wide wrist separation is a fitting/retargeting gap; `knL` and shoulder depth sign are detection failures; frontal facing bias, missing head/gaze checks, and partial-coverage passes are conversion/gate gaps.

## S-017 decision: keypoint pose/camera math vs. native MCP blocking (2026-12-19)

### 1. Error breakdown on `f-048`–`f-050`

- **Detector errors (RTMW3D & 2D alternatives):**
  - `knL` and both ankles/feet are cropped out below the 256 px bottom edge (`f-048`–`f-050`), yet RTMW3D collapses `knL` onto the raised right leg in all three frames (`f-048`: `knL=(306.1, 209.6, 0.36)` vs `knR=(300.1, 201.0, 0.76)`; `f-049`: `knL` `0.64` vs `knR` `0.50`; `f-050`: `knL` `0.51` vs `knR` `0.65`). Flip TTA (`anL` jumps `148.2 px`, `anR` `68.4 px`), bbox padding, and `rtmw-dw-x-l`, `rtmpose-x-halpe26`, and `rtmo-l` all still misassign or drop `knL` (`rtmo-l` drops all keypoints on `f-049`).
  - Monocular shoulder depth sign is inverted/unstable: visually the left shoulder is nearer (`earL` `0.747` > `earR` `0.516`), yet RTMW3D predicts `shR` nearer (`-0.646`) than `shL` (`-0.527`) on `f-048` (and similarly on `f-049`/`f-050`), and flip TTA reverses the ordering (`L=-0.697`, `R=-0.521`).
  - Render-side detection fails on stylized/untextured fixtures (`0`–`4` joints on `TEST-RIGGEDFIGURE`/`TEST-CESIUMMAN`, L/R swaps).
  - By contrast, 2D wrists (`wrL`/`wrR`) are accurate across all detectors (`0.044 th` horizontal gap, right wrist `0.219 th` above left).
- **Solver / IK & retargeting errors (`fit_ik.py`, `retarget.py`):**
  - `scale_xy = 0.38 / sh_px` with `z * 0.5` compresses facing to `+8.98°` (nearly frontal) on `f-048`, whereas scale-free foreshortening (`sw/th = 0.4916`) implies `|yaw| = 41.8°–51.4°` across the three local human rigs (`SUIT` `49.96°`, `ROCKETBOX` `51.44°`, `CHAR-SKETCHFAB-B` `41.76°`).
  - Without a relational contact constraint, unguided IK spreads the wrists `0.350–0.730 th` apart (`RiggedFigure 0.365`, `CesiumMan 0.350`, `Mixamo 0.566`, `SUIT 0.659`, `Rocketbox 0.730`) despite accurate 2D wrist detections.
  - Opt-in action priors (`--writing-on-knee` in `writing.py`) fix visual silhouette (`SUIT` `sw/th = 0.489` vs ref `0.492`, `PCK@0.15th = 87.5%`) but encode brittle shot-specific heuristics.
- **Rig / bone-map errors:**
  - FK transform parity between Python `fit_ik` and `ragatta-runtime` `frame_report` is **not** at fault (`< 0.1 mm`, max `0.078 mm` across all 12 body joints on `SUIT`, `ROCKETBOX`, `CHAR-SKETCHFAB-B`).
  - Actual rig limitations are non-human proportions on bundled fixtures (`TEST-CESIUMMAN` `topToShoulderOverTorso = 0.95–1.01` vs human `0.66–0.75`) and heterogeneous local bone axes/unmapped hand bones across third-party rigs (causing uneven transfer of wrist/finger poses).
- **Acceptance-gate errors (`landmarks.py`, `closed_loop.py`):**
  - Scoring against `landmarks.reference_directions` treats flawed detector depth/facing (`+8.98°`) as ground truth, producing **false positives** (unguided `m6-proportions` `SUIT` passes `< 5°` at `facing 1.85°`, `body max 4.44°` while failing visual review with `sw/th = 0.69` and wide hands) and **false negatives** (visually better `--writing-on-knee` poses fail at `facing 70.03°–79.15°` and `body max 46.11°–51.79°` on `rightLowerArm`/`leftLowerArm`).
  - Offline `regate` confirms replacing detector facing with foreshortening yaw (`49°`) drops guided facing residuals from `70°–79°` to `12°–21°` and exposes unguided runs as `50°–65°` off.
  - Partial-coverage gating omits cropped/low-confidence limbs (`leftUpperLeg`, `leftLowerLeg`, `rightLowerLeg`), head/gaze, and inter-hand contact.

### 2. Option (a) vs. Option (b)

| Criterion | (a) Alternative keypoint/mesh detectors (SMPL / HMR 2.0 / 4D-Humans) | (b) Semantic pose libraries + native MCP blocking + VLM self-critique |
|---|---|---|
| **Pose under occlusion** | Better monocular torso/limb priors than 2D keypoints, but still guesses cropped legs/feet (`f-048`) and struggles on stylized/untextured renders. | Explicit semantic `NamedPose` presets + `sockets` + `lookAt`/`aimAt` never hallucinate occluded limbs. |
| **Camera & relative distance math** | Recovers weak-perspective camera only per single crop; does not solve multi-actor framing, margins, or scene-space distances. | Ragatta already solves this natively: `frame_cut` (screen targets, torso fractions, margins, POV — `0.0016–0.0064` residual in 1–2 rounds), `face_placement`, and `frame_report`. |
| **Multi-rig compatibility** | Requires SMPL-to-glTF retargeting per rig family (still hits heterogeneous local bone axes and unmapped hands). | `NamedPose` + calibrated `boneMap` + `lookAt`/`aimAt` + `sockets` work directly on each rig. |
| **Runtime & licensing** | Heavy PyTorch/GPU stack; SMPL/4D-Humans weights carry non-commercial restrictions. | Zero extra ML runtime; Apache-2.0/MIT native `ragatta-api` MCP tools + `capture_still(overlay: true, overlay_placements: [...])`. |
| **Contact & director intent** | No relational contact (e.g., pen-to-pad) or gaze/story intent without custom priors. | Directable via `sockets`, `lookAt`/`aimAt`, `face_placement`, and VLM visual self-critique over MCP. |

### 3. Recommendation & S-017 closure criteria

- **NO-GO** on OpenPose / 2D–3D keypoint JSON (and on adding SMPL/4D-Humans) for camera placement, relative distance/direction math, closed-loop pose fitting, or automated acceptance gating.
- **GO** on Option (b): semantic pose libraries (reusing Canonical Humanoid Pose v1 / `NamedPose` on calibrated rigs) + `face_placement` + `lookAt`/`aimAt` + `sockets` + `frame_cut`/`frame_report` + VLM visual self-critique over MCP (`capture_still(overlay: true)`).
- Retain `spikes/s013-pose-retarget/` (`retarget.py`, canonical schema, unit tests) only as an optional offline authoring/retargeting utility; do not invest further in detector-in-the-loop `closed_loop.py` or SMPL integration.
- **S-017 closure criteria (all satisfied):**
  1. Error breakdown separating detector, solver, rig, and acceptance-gate errors on `f-048`–`f-050` documented with reproducible audit numbers.
  2. Option (a) vs. Option (b) comparison and explicit Go/No-Go decision recorded in `docs/spikes/013-pose.md`.
  3. Forward blocking/pose workflow defined (semantic `NamedPose` + `sockets` + `face_placement` + `lookAt`/`aimAt` + `frame_cut`/`frame_report` + visual/VLM review; no detector-angle gate).
  4. Tracker item `S-017` updated and closed via `tracker/tracker.py`, with all temporary renders/outputs kept outside git.

## Rig axis test sheets (T-059)

`pose_test_sheet` (MCP, `POST /api/v1/capture/pose-test-sheet`) rotates each canonical bone by ±45° about local X, Y and Z through the asset's `boneMap` and renders one probe per sign. Sheets for the S-011 rigs were rendered on 2026-12-18 with `--library spikes/s011-matrix-stress/library.json`. They are in `renders/m6-poses/pose-test-<asset>/`, which is not committed.

| Rig | Family | Knee (`shin.L`) flexion | `boneMap` legs | Parent hierarchy |
|---|---|---|---|---|
| `CITIZEN-M` | Mixamo (`mixamorig:*`) | **−X** bends the knee (foot goes behind). +X hyperextends it. | plain node names | `Armature`: −90° about X, scale 100 |
| `CITIZEN-F` | Mixamo (`mixamorig:*`) | **−X** bends the knee. +X hyperextends it. | plain node names | `Armature`: −90° about X, scale 100 |
| `SUIT` | Blender `Rig` export | **+X** bends the knee (foot goes behind). −X hyperextends it. | `axes: [2, 1, 0]` (canonical X is node Z) | **Flagged:** `Rig`: −90° about X, scale 100; `Lower_Leg_*` carries a ~91° local Y turn and `Upper_Leg_*` a ~173° turn |

- Both families sit under a −90° X, ×100 parent (FBX Z-up to glTF Y-up). That parent alone does not change the sign. The SUIT leg joints' own local frames do: they are why its legs need the axis permutation and why its flexion sign is the opposite of the Mixamo rigs.
- Hip (`thigh.L`) at −X swings the leg forward on all three rigs.
- **Consequence for S-011 crowd poses:** `crowd_wait_poses` in [gen_scenes.py](../../spikes/s011-matrix-stress/gen_scenes.py) gives citizens `shin` X in `0..18` (slight hyperextension) and suits `0..12` (slight flexion). Use the signed `poseVariation` or a negative citizen knee value instead.
