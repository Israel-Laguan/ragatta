# Canonical Humanoid Rig v1 (`T-090`)

## Coordinate & Rest Convention

- **Handedness**: Right-handed.
- **Axes**: `+X` subject-left, `+Y` up, `+Z` forward.
- **T-Pose Rest**: Every canonical bone has identity local and world rotation `[0, 0, 0, 1]` (XYZW).
- **Root Motion**: Pelvis translation is stored in hip-height-normalized units (`rootTranslationHipUnits`), scaled by each rig's `hipHeightM` at evaluation time.

## Bone Set (VRM 1.0 Crosswalk)

### 17 Required Core Bones

| Crosswalk | VRM 1.0 | Parent | Canonical T-Pose Direction |
|---|---|---|---|
| `pelvis` | `hips` | — | `+Y` |
| `spine` | `spine` | `pelvis` | `+Y` |
| `chest` | `chest` | `spine` | `+Y` |
| `neck` | `neck` | `chest` | `+Y` |
| `head` | `head` | `neck` | `+Y` |
| `upper_arm.L` | `leftUpperArm` | `chest` | `+X` |
| `forearm.L` | `leftLowerArm` | `upper_arm.L` | `+X` |
| `hand.L` | `leftHand` | `forearm.L` | `+X` |
| `upper_arm.R` | `rightUpperArm` | `chest` | `-X` |
| `forearm.R` | `rightLowerArm` | `upper_arm.R` | `-X` |
| `hand.R` | `rightHand` | `forearm.R` | `-X` |
| `thigh.L` | `leftUpperLeg` | `pelvis` | `-Y` |
| `shin.L` | `leftLowerLeg` | `thigh.L` | `-Y` |
| `foot.L` | `leftFoot` | `shin.L` | `+Z` |
| `thigh.R` | `rightUpperLeg` | `pelvis` | `-Y` |
| `shin.R` | `rightLowerLeg` | `thigh.R` | `-Y` |
| `foot.R` | `rightFoot` | `shin.R` | `+Z` |

Optional bones: `eye.{L,R}` (`leftEye`, `rightEye`) and 30 VRM 1.0 finger phalanges (`{thumb,index,middle,ring,little}_{proximal,intermediate,distal}.{L,R}`).

## RigProfile Retargeting Formula (`T-091`)

Each asset's `RigProfile` stores `R_bone` (`correctedRestFrame`) and `R_parent` (`correctedParentFrame`, folding any unmapped intermediate glTF nodes between a bone and its canonical parent). A canonical local rotation `q` converts to the raw glTF local rotation via:

```text
q_raw = R_parent^-1 * q * R_bone
```

Original meshes, skins, and `inverseBindMatrices` are never modified.

## S-013 Euler XYZ Import Example

```json
{
  "version": 1,
  "units": "deg",
  "eulerOrder": "XYZ",
  "bones": {
    "leftUpperArm": [35.0, 0.0, 45.0]
  }
}
```

Each `[rx, ry, rz]` triple converts to `Quat::from_euler(EulerRot::XYZ, rx.to_radians(), ry.to_radians(), rz.to_radians()).normalize()`.
