# S-018 · One Skeleton, Any Body (Canonical Humanoid Rig v1)

## 1. Goal

Prove a single canonical humanoid skeleton contract inside Ragatta where poses, clips, proportion changes, skinned garments, rigid sockets, and contact constraints all compose cleanly—before migrating Ragatta's character model (`M-009`) or seeding the `il_teatrino` repository.

## 2. Decisions (defaults, overridable)

- **Where the spike runs:** Inside `ragatta` (`spikes/s018-canonical-rig/` + `docs/spikes/018-canonical-rig.md`), reusing `CaptureEngine` rather than prototyping in a blind fork.
- **Rebake compiler:** Deterministic Rust (`gltf` in → content-addressed `.glb` out in `BlobStore`), testable in CI. Blender is used only for authoring base assets.
- **Bone set & proportion range:** Required VRM 1.0 humanoid core (with fingers and eyes optional), tested across both doll/puppet (`×0.6` child) and adult (`×1.2`) proportion ranges.

## 3. Design

- **Canonical skeleton v1 (`T-090`):** VRM 1.0 humanoid bone set (`pelvis`, `spine`, `chest`, `neck`, `head`, `upper_arm.{L,R}`, `forearm.{L,R}`, `hand.{L,R}`, `thigh.{L,R}`, `shin.{L,R}`, `foot.{L,R}`, plus optional fingers/eyes). Every bone has an **identity rest rotation** in a world-aligned frame (`+Y` up, `+Z` forward, T-pose). A canonical pose stores local rotations relative to that rest plus hip-height-normalized root motion.
- **Rig profiles (`T-091`):** Each imported asset stores its rest world rotations `R_bone` once from its glTF rest pose + VRM bone map. A canonical rotation `q` converts to the raw rig via:
  ```text
  q_raw = R_parent^-1 * q * R_bone
  ```
  The mesh, skin, and `inverseBindMatrices` of third-party rigs are never touched. Replaces `BoneTarget::Mapped` sign/axis hacks.
- **Proportion rebake (`T-093`):** For owned parametric characters:
  1. Move rest joint translations (bone **lengths** only, never inherited scale—avoiding shear).
  2. Skin the original rest mesh with `M_j = newRest_j * oldRest_j^-1`.
  3. Write `IBM_j = newRest_j^-1`.
  Runs offline as a deterministic Rust compiler, cached by content hash.
- **Slots (`T-093`, `T-094`):** Skinned garments on the canonical skeleton go through the same `M_j` bake and share the placement's `morphWeights` (`T-089`). Rigid sockets (`T-094`) express offsets in canonical space scaled by parent bone length / head size. Body-region masking (`F-037`) lands in `M-009`.
- **Contacts (`F-036`):** Post-pose 2-bone limb IK and floor-grounding pass in `studio/rig.rs` (after pose, before sockets) so sitting/standing contacts survive changed limb lengths without hardcoded `rootOffset`.

### Scope boundary: Humanoids vs. other assets

- **Humanoids (`CharacterDef`):** use the 5-layer parametric blend (canonical skeleton v1, `RigProfile`, canonical clips, proportion rebake, `morphWeights`, skinned/rigid slots, and 2-bone IK + grounding).
- **Other assets (`Environment`, `Prop`, `Vehicle`, non-humanoid meshes, built-ins):** stay as standard `AssetDef` glTF imports in `BlobStore`, placed as ordinary `Placement`s with `transform`, `material_overrides`, `clips`, and `pivot`/`unit_scale`—no `RigProfile`, rebake, or `CharacterDef` required. Rigid props attach to humanoid scaled sockets (`T-094`) without special rigging.

## 4. Claims and Pass Criteria

| # | Claim | Pass criterion (no pose detector needed) |
|---|---|---|
| 1 | Rig spec v1 + auto profile from VRM bone map | Profiles generated for all 4 rigs with no hand-tuned signs |
| 2 | One canonical pose works on every rig | FK check: each bone's world direction matches canonical within **2°** on all 4 rigs |
| 3 | One clip works on every rig | One Mixamo or CMU-BVH clip converted once to canonical passes the same FK check per frame |
| 4 | Proportion rebake | Legs `+25%`, arms `-15%`, height `×0.6` and `×1.2`: rebaked IBMs match new rest within `1e-4`, no detachment |
| 5 | Slots follow | 1 skinned outfit + 1 rigid hat: garment-to-body distance within **5 mm** of original, hat stays seated |
| 6 | Contacts | Sitting pose with legs `+25%` keeps both feet on the floor (`<= 1 cm`) via grounding/IK |

## 5. Assets

- **Quaternius UBC** (`CC0-1.0`, `input/quaternius-ubc/`: `Animated-Human.glb`, `Cleric.glb`, `Monk.glb`, `Mannequin.glb`)
- **Khronos fixtures** (`CC-BY-4.0`, committed: `assets/test/CesiumMan.glb`, `assets/test/RiggedFigure.glb`)
- **Mixamo citizen** from `S-011` (`input/sketchfab/`)

`/input` is gitignored; record provenance and do not commit `/input` files.

## 6. Risks

- Twist bones and A-pose rests.
- Skinning weights deforming poorly at extreme lengths (elbows, knees).
- Root-motion scaling across different hip heights.
- Rigs missing `chest` or `neck` (partial bone maps).

## 7. Out of Scope

Cloth simulation, procedural refitting of arbitrary third-party garments, facial expressions/visemes, finger IK.

## 8. Task Map

- **M-008 (proof):** `T-088` (morph inspection, done), `T-089` (runtime `morphWeights`, done), `T-090` (canonical spec v1), `T-091` (`RigProfile` + FK check), `T-092` (canonical clips), `T-093` (Rust proportion rebake compiler), `T-094` (scaled rigid sockets), `F-036` (2-bone IK + grounding), `S-018` (6-claim verification).
- **M-009 (il_teatrino readiness):** `T-095` (`schemaVersion` 2 migration, folding `T-072`), `T-071` (strict session open garment check), `F-035` (`CharacterDef`), `T-096` (dynamic bounds), `T-097` (per-character `ResourcePolicy`), `F-037` (garment body-part masking), `T-098` (`docs/il-teatrino-seed.md` cut list).
