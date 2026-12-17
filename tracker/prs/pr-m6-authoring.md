# PR plan for m6-authoring

Planned after #10. Estimated 10–16 files and 350–500 changed lines including tests, docs and tracker updates. **Bundle before opening.** See [sizing and completion rules](README.md#sizing-and-completion).

Define the vocabulary for photo and storyboard composition in the spike docs and JSON examples. Start with a shared set, two shots, and independent camera, lighting and pose changes.

## Implementation order

1. **S-014** Specify the Editor, Theater/Blocking and Human Pose boundaries. Show which edits affect the base scene, a group, one cut or one rig. Map each example to existing or missing MCP operations.

2. **S-013** Compare MMPose, RTMPose/RTMW, RTMPose3D and SMPL approaches for reference extraction and canonical pose JSON. Document coordinates, joint mapping and retargeting limits on two rigs.

3. **S-015** Evaluate shared skeletons, interchangeable meshes and sockets using the candidate pipelines in the tracker. Record asset licenses and skinning constraints.

## Acceptance and limits

Review the example edits against the current scene schema and record decisions and gaps before freezing new tools. File missing implementations through tracker.py, link them to S-012 and keep that retest blocked. Production importers, new dependencies and asset distribution are outside this research.
