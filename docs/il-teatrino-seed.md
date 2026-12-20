# Seeding il_teatrino from Ragatta

**Historical proposal.** The later Jackdaw exploration changed the editor direction: [Il Teatrino](https://github.com/Israel-Laguan/il_teatrino) is now a Jackdaw extension, not the headless workspace described below. See the [closeout and decision](jackdaw-closeout.md). This cut list remains useful as an inventory of possible Ragatta capabilities and attribution requirements; it is not a record that those crates were copied or integrated.

Start a separate repository from a recorded, tested M-009 revision. Record its commit and the copied paths in the new NOTICE. This cut list applies to the new repository only. Keep Ragatta able to read existing projects.

## Workspace cut

| Crate | First cut |
| --- | --- |
| ragatta-core | Keep reconciliation, history, camera, cuts, AssetDef and Placement. Use CharacterDef, RigProfile and canonical rotations for humanoids. Replace boneMap authoring and per-asset assembly overrides with typed character wardrobe slots and region masks. |
| ragatta-bus | Keep serialized edits and preparation before publication. Reject failed compiles atomically. |
| ragatta-session | Keep snapshots, strict dependency checks and recovery. Read v2 in the seed and direct v1 projects through Ragatta's upgrader. |
| ragatta-capture | Keep BlobStore, glTF loading, rig evaluation, rebaking, masking and framing. Drop sourceNode slicing and require complete input models. |
| ragatta-sysmon | Keep telemetry, per-character budgets and resource limits. |
| ragatta-runtime | Keep headless rendering, camera passes, skinning, morphs and evaluated bounds. Adapt wardrobe spawning to compiled assets. |
| ragatta-api | Keep the REST and MCP transports and service shell. Expose scene, character and capture operations. Remove raw assembly editing and detector feedback. |
| ragatta-cli | Adapt startup to the seed workspace. Keep library loading, validation, notices and single-frame capture. |
| ragatta-app | Defer the desktop shell until the headless contract passes. Port the character picker and viewport against that contract later. |

Environments, props, vehicles and other non-humanoids keep the ordinary AssetDef, BlobStore and Placement path. A humanoid placement resolves its character ID in the scene first and then the library. Persist the definition and the original asset reference. Regenerate compiled geometry from those inputs on a cold cache.

Exclude Sketchfab download and preparation scripts, the T-068 detector loop, local inputs, credentials, build products, sessions and blob caches. Keep offline numerical rig checks independent of detector services.

## Redistribution review

Carry the MIT OR Apache-2.0 licensing, license texts, attribution comments and NOTICE. Preserve Create3D provenance for core history and capture blob storage. Audit dependencies and their notices after trimming the workspace. For any copied Khronos sample, carry assets/test/ATTRIBUTION.md, source links, author credits, CC BY 4.0 terms and a record of modifications. Check each asset individually. Keep Quaternius CC0 source records if those models are added. Leave local citizen, Sketchfab and other external models out until redistribution rights and credits for each file and texture are documented.

## First pull request and review

1. Copy the minimal headless workspace, license files, lockfile and one redistributable rig plus a primitive prop. Remove dependencies on the omitted app and scripts. Document the upstream revision and reproduction command.
2. Load two scenes sharing one character. Override its proportions and wardrobe in one, reopen both, and verify isolation and undo. Exercise one canonical pose, garment mask and a missing garment on strict open.
3. Compare cold and warm cache captures, check grounded feet and visible head, and reject an over-budget second character without changing the scene. Run formatting, strict Clippy, workspace tests and the transport smoke tests on a clean checkout.

Review the patch against the nine crate boundaries above. Check that the example runs without ignored inputs, that no cache path is serialized, and that all redistributed files appear in the attribution inventory. Defer editor integration, additional rigs and garment transfer research to subsequent changes.
