# S-013 · From a reference to a reusable pose

Choose sparse joint observations as the interchange format. Convert offline
to calibrated NamedPose edits. Keep extraction optional so scripts can write
the same data directly. This is a design review, with no inference benchmark.

| Candidate | Use and limitation |
|---|---|
| [MMPose](https://github.com/open-mmlab/mmpose/blob/main/docs/en/user_guides/inference.md) | Framework for inference and dataset-specific layouts. Pin checkpoint, joint names and person selection before conversion |
| [RTMPose](https://arxiv.org/abs/2303.07399) | Fast 2D landmark baseline for matching silhouettes. Depth requires another view, lifting or manual constraints |
| [RTMW and RTMW3D](https://arxiv.org/abs/2407.08634) | Whole-body extension covering hands, feet and face. Prefer 3D for initial blocking, retaining confidence for occlusions |
| [RTMPose3D](https://github.com/open-mmlab/mmpose/tree/main/projects/rtmpose3d) | Project hosting RTMW3D. Evaluate direct 3D keypoints per crop. Confirm checkpoint layout and depth normalization before combining people |
| [SMPL](https://smpl.is.tue.mpg.de/) with [4D-Humans](https://github.com/shubham-goel/4D-Humans) | Body mesh, shape and articulated rotations help with temporal tracking and twist. Requires model-specific conversion and separate model rights. Avoid requiring weights in Ragatta |

## Proposed observation v1

[Arm example](pose.example.json) uses anatomical sides, pelvis origin,
right-handed axes (+X subject left, +Y up, +Z forward), metres and
confidence in [0,1]. Each tuple is x, y, z, confidence. Omit unknown joints.
Keep world position and facing in the placement. Unproject with known camera
and depth or fit scale to a measured segment before exporting metres.
Record guessed depth as uncertain. Never treat pixel coordinates as metres.

1. Select one subject, undo crop and mirror transforms and translate source
   labels to semantic names. Center at the hip midpoint and align torso axes.
   Require manual alignment when the hips or torso are hidden.
2. Fit shoulder-to-elbow and elbow-to-wrist directions using target bone
   lengths. Convert desired world rotations into the parent frame and compute
   the local delta as inverse(base) × desired. Use the runtime local rotation immediately
   before the override. Start from the imported node transform, apply any
   enabled resetToBindPose reconstruction, then account for clip sampling
   at the reference time. Read the resulting rotation even for joints without
   animation channels (see [runtime](../../crates/ragatta-runtime/src/studio/gltf_apply.rs)).
   A fixed delta follows a playing clip and only hits the target at that sample. Preserve existing twist where points cannot determine it.
   Skip uncertain segments and coincident endpoints. Clamp unreachable goals.
3. Encode local XYZ degrees for boneOverrides, accounting for boneMap axis
   permutations and signs exactly once. Placement rotations use radians.
   Preserve sourceClip and optional sampleTimeSec to layer over moving or
   frozen animation. Review a pose sheet before publishing the preset.

## Evidence and limits

Inspected both skin joint lists and child links in the [fixtures](../../assets/test/ATTRIBUTION.md).
The examples map shoulder, elbow and wrist to successive right-arm nodes.

- [RiggedFigure](figure.map.json) uses the [fixture library](../../assets/test/test-library.json) to map upper_arm.R and forearm.R
  with inverted X. Use these aliases for edits and the wrist as an endpoint.
- [CesiumMan](cesium.map.json) has an empty boneMap. The node chain exists,
  but local axes remain uncalibrated. Do not copy the first rig's Euler values.

[S-011](011-json-packs-crowds-stress.md) also found mirrored arms and a
different leg swing axis. Matching node names cannot resolve those differences.
T-059 supplies calibration evidence. T-068 must show the same bend direction
on both rigs and preserve the underlying clip for omitted joints.
