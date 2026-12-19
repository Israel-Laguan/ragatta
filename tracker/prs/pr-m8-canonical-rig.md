# PR plan for m8-canonical-rig

Independent of M-007 (touches rig, assembly, and spike code, not the reactive runtime). See [sizing and completion rules](README.md#sizing-and-completion) and [S-018](../../docs/spikes/018-canonical-rig.md).

**Size note:** This bundle will likely exceed 1,000 changed lines if shipped as one PR. Plan to split at `T-092` | `T-093` into `m8-canonical-rig` (`T-090`, `T-091`, `T-092`) and `m8-rebake` (`T-093`, `T-094`, `F-036`, `S-018`).

## Implementation order

1. **T-090** Canonical rig spec v1 (`ragatta-core` canonical module + doc).
2. **T-091** `RigProfile` auto-generation + `q_raw = R_parent^-1 * q * R_bone` + FK direction check tool (core + MCP/REST).
3. **T-092** Canonical clips: import one Mixamo/CMU-BVH clip once and play on any profiled rig deterministically.
4. **T-093** Proportion rebake compiler (Rust): length-only rest translations, `M_j` rest-mesh skinning, `IBM_j` rewrite, garment rebake, `BlobStore` hash cache.
5. **T-094** Scaled rigid sockets (canonical space, scaled by parent bone length / head size).
6. **F-036** Contacts after proportions: 2-bone limb IK and floor grounding in `studio/rig.rs`.
7. **S-018** Record evidence for all 6 claims on the 4 rigs.

## Acceptance

All six `S-018` claims pass:
1. Auto-generated profiles for CesiumMan, RiggedFigure, Quaternius UBC, and Mixamo citizen without hand-tuned signs.
2. Canonical pose FK world direction within 2° on all 4 rigs.
3. Canonical clip FK check per frame on all 4 rigs.
4. Proportion rebake (`legs +25%`, `arms -15%`, `height x0.6` and `x1.2`): IBMs match new rest within `1e-4`, no detachment.
5. Skinned outfit within 5 mm of body and rigid hat seated after rebake.
6. Sitting pose with `legs +25%` keeps feet on floor within 1 cm.
