# PR plan for m9-teatrino-prep

Starts after M-008 closes. Migrates Ragatta's character model to the M-008 contract and produces the `il_teatrino` repo-split seed plan. See [sizing and completion rules](README.md#sizing-and-completion).

**Size note:** Expect to split after `T-095` (`schemaVersion` 2 migration) so each PR stays under 1,000 changed lines.

## Implementation order

1. **T-095** (+ **T-072**, **T-071**) Migrate `AssetDef.bone_map` / `BoneTarget::Mapped` and `NamedPose.bone_overrides` to `RigProfile` + canonical poses; `schemaVersion` 2 with v1 loader/upgrader; strict session open checks assembly garment files.
2. **F-035** `CharacterDef`: reusable character identity above `AssetDef`, compiled through the M-008 rebake cache.
3. **T-096** Dynamic bounds: `snap_to_ground`, `frame_report` head top, and framing read compiled/morphed mesh bounds or evaluated joints (remove `HEAD_TOP_OFFSET_M` and static import-time bounds assumptions).
4. **T-097** `ResourcePolicy`: count each compiled `CharacterDef`'s geometry as its own budget, including rebake cache residency.
5. **F-037** Garment body-part masking (hidden vertex groups; morph/cage transfer only if `S-018` shows shared-morph garments are insufficient).
6. **T-098** `il_teatrino` seed plan (`docs/il-teatrino-seed.md`): crate-by-crate cut list, license/attribution carry-over, first-PR scope.

## Acceptance

- Existing v1 scenes and libraries load/upgrade cleanly under `schemaVersion` 2.
- `CharacterDef` placements render with dynamic bounds and accurate `ResourcePolicy` budgets.
- `docs/il-teatrino-seed.md` is complete and reviewed.
