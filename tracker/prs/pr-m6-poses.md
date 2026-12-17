# PR plan for m6-poses

Planned after m6-assets, m6-authoring. Estimated 18–27 files and 600–850 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

Build on the pose contracts, current bone maps and the S-011 crowd_wait_poses prototype in the generator.

## Implementation order

1. **T-059** Provide a per-rig pose test sheet showing bone-axis direction and sign.

2. **T-065** Record the persistence decision before changing storage. Round-trip MCP pose edits through the chosen library or scene-local representation.

3. **T-063** Expose seeded standing variations for head, arms and stance on placements or groups.

## Acceptance and limits

Test two rigs, unchanged clip sample times, restart and reload, identical seeds and distinct variations. Check that edits cannot overwrite unrelated library entries. Keep model training and modular character import outside this PR.

Reorder the crowd and verify each placement ID retains its seeded variation.

In `T-059`, verify each rig's knee-bend flexion sign (`+X` vs. `-X`) and `resetToBindPose` safety (catching `-90°` `Rig` parent hierarchies like `SUIT`).
