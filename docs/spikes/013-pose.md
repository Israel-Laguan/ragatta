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
