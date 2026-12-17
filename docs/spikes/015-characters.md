# S-015 · Modular Shared-Skeleton glTF Characters

Start with one MPFB2 Game Engine armature (`mpfb-game-engine-v1`) exported from Blender with separate skinned mesh slots and separate material slots. Use VRM 1.0 humanoid names as the canonical crosswalk aligned 1:1 with [S-013](013-pose.md).

## Empirical Findings from Local Packs

Inspecting three Sketchfab character glTFs in `input/sketchfab/` confirmed why ad-hoc packs fail modular reuse:

- `Business-Man` (3 meshes, 72 joints): **1 single material** (`business_suit_man`), so recoloring the suit tints the face and skin.
- `Low-Poly-Female` (11 meshes, 71 joints): **9 separate materials** (`hair`, `eyes`, `pupil`, `clothing`, `skin`, ...), which supports material swaps, but uses a custom 71-joint rig incompatible with other packs.
- `Background-People` (8 meshes, 7 skins × 28 joints): baked atlas materials and 7 separate skins; no shared skeleton or material separation.

## Candidate Pipelines & Licenses

| Pipeline | License Boundary | Fit for Ragatta |
|---|---|---|
| [MPFB2 / MakeHuman](https://static.makehumancommunity.org/about/license.html) | Core base meshes and rigs are **CC0-1.0**; check community garments individually | Best first prototype: full control over Game Engine armature, separate body/clothing meshes, and material slots |
| [VRM 1.0](https://vrm.dev/en/vrm/how_to_make_vrm/convert_from_humanoid_model/) | Per-avatar permissions; verify modification & redistribution | Good humanoid bone crosswalk; bind poses still vary across authors |
| [Quaternius Universal Base](https://quaternius.com/packs/universalbasecharacters) | **CC0-1.0** | Clean low-poly alternative if refitted to one shared skeleton |
| [KayKit Adventurers](https://kaylousberg.itch.io/kaykit-adventurers) | **CC0-1.0** | Rapid stylized cast/props; treat as whole characters unless separated |

## Bevy 0.20 Architecture Decision

[modular_skinning.rs](../../crates/ragatta-runtime/tests/modular_skinning.rs) is a synthetic ECS check (constructs skeleton entities in code without loading GLBs) that verifies both options in headless Bevy 0.20:

1. **Option A (`single_gltf_slots`):** Export one `.glb` containing the base skeleton and all outfit/hair mesh primitives, toggling `Visibility::Hidden` / `Visibility::Inherited` per slot. Zero runtime re-binding risk; ideal for a small initial cast.
2. **Option B (`rebind_skinned_gltf`):** Load separate garment `.glb`s and rebind `SkinnedMesh.joints` onto the base skeleton's live joint `Entity`s after validating joint names and `SkinnedMeshInverseBindposes` within tolerance (rejecting mismatches before mutating the world, and despawning the garment's redundant skeleton).

**Decision for `T-069`:** Implement Option B (`rebind_skinned_gltf`) with IBM validation as the primary modular assembly path (supporting Option A as a fast-path for bundled casts), and delegate rigid head/hand attachments (`hair-short`, `glasses`, `baton` in [costume.example.json](costume.example.json)) to `T-057` sockets.

## Canonical Bone Crosswalk (S-013 ↔ VRM 1.0)

`pelvis` (`hips`), `spine` (`spine`), `chest` (`chest`), `neck` (`neck`), `head` (`head`), `upper_arm.{L,R}` (`{left,right}UpperArm`), `forearm.{L,R}` (`{left,right}LowerArm`), `hand.{L,R}` (`{left,right}Hand`), `thigh.{L,R}` (`{left,right}UpperLeg`), `shin.{L,R}` (`{left,right}LowerLeg`), `foot.{L,R}` (`{left,right}Foot`).

## Real CC0 Asset Check (Quaternius, `CC0-1.0`)

Inspected and rendered real CC0-1.0 Quaternius GLBs from `codepawl/quaternius-glb` (`Animated-Human.glb`, `Cleric.glb`, `Monk.glb`, `renders/s015-quaternius/quaternius-check.png`):

- **Skeleton & IBM compatibility:** Offline Python inspection of `Cleric.glb` (4 meshes) and `Monk.glb` (2 meshes) confirmed **32/32 identical joint names** with **`0.000000` max `inverseBindMatrices` difference**; full GLB loading validation in `ragatta-runtime` remains under `T-069`. Both load and pose cleanly in `ragatta-cli photo` with `resetToBindPose: true` (local gitignored render).
- **Material separation:** All three Quaternius GLBs use **1 single material** (`Cleric_Texture`, `Monk_Texture`, `Texture`), so `materialOverrides` tints skin and clothing together. This confirms that `T-069` must require separate `skin`, `hair`, `top`, and `bottom` material slots (e.g. via MPFB2 Blender export).
