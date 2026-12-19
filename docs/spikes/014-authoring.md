# S-014 · Directing two shots on one set

Use three vocabularies over the same session. Editor owns identity and reuse.
Theater describes what happens in a shot. Human Pose describes articulation
inside a performer. Keep scene JSON as the interchange format for the first two
where supported. Keep rig-independent observations separate until calibrated.

## Rehearsal

Load [duet](../schemas/storyboard.example.json) with
[the fixture library](../../assets/test/test-library.json). The group translates
both actors one metre right. The wide shot sees the pair at 35 mm. Cut to 55 mm
on the seated actor and halve the key intensity. Return to wide to recover the
original clip and light. Run `cargo test -p ragatta-core --test storyboard`
to check evaluated frames 0, 12 and 23 without a renderer.

| Owner and scope | Edit | MCP today or implementation gap |
|---|---|---|
| Editor, session | Open a working copy and save it | open_session, duplicate_session, save_session. Use load_scene for a file outside session sync |
| Editor, scene | Choose performers and place each once | list_assets, add_placement, update_placement, get_scene |
| Editor, group | Move stage with both members | upsert_group with the full member list. Joining preserves world position, then moving the group moves both |
| Editor, cut | Create wide and close | upsert_cut with complete anchors. Cloning remains F-029 |
| Theater, camera | Frame the close shot | set_camera then save_camera_to_cut at both anchors. Automatic framing F-033, tracking T-055 |
| Theater, light | Dim only close | upsert_light with key, then upsert_cut with overrides on both anchors. The dim beat further reduces intensity on frames 8–15 |
| Theater, posture | Seat only actor | set_cut_override on both anchors with pose_or_anim seated. Clear both to inherit clip0 |
| Theater, blocking | Turn, direct gaze, attach a hand prop | Manual update_placement affects the base. Facing T-056, lookAt/aimAt T-062, sockets T-057 |
| Theater, effects | Layer a flash over close | `FX-SPRITE` placement, shown only in close with set_cut_override visible, optionally socketed to a hand (T-066). Particle beats only approximate sparks |
| Human Pose, asset | Author seated once | upsert_pose edits a shared library entry in memory. Use a fresh pose ID for independent edits. Persistence T-065 |
| Editor, review | Compare the shots | render_sequence for evaluated frames. export_contact_sheet via MCP, direct still by frame F-031 |

## Boundaries for implementation

- Scene fields use camelCase, tool parameters follow the [MCP API](../ai-api.md).
  A group member's anchor transform is group-local. A placement_path beat
  runs after interpolation and can mask that transform (B-020).
- CutAnchor.lights overrides intensity and colorHex by scene light ID.
  Both anchors inherit omitted fields from the scene. Frame evaluation
  interpolates them before beats. Switching an anchor shows static lighting.
- Leave body facing on the placement. Resolve world targets against evaluated
  joints, then attach props. Bulk cut selection belongs to T-058.
- Apply [calibrated poses](013-pose.md) to [modular actors](015-characters.md).
  For T-063 derive jitter from the seed and stable placement ID so reordering
  a crowd cannot reshuffle it. Keep authored overrides above procedural defaults.


## M6 JSON contracts

- **F-023 (implemented static cut light override on `CutAnchor.lights`):**
  ```json
  "lights": { "key": { "intensity": 1.0, "colorHex": "#ffd8b0" } }
  ```
### Proposed contracts for open M6 tasks

- **T-056 (placement `facing`):**
  ```json
  "facing": { "target": "partner", "axis": "+Z", "lockUp": true }
  ```
- **T-057 (placement/cut `sockets`):**
  ```json
  "sockets": [{ "joint": "hand.R", "assetId": "PROP-BATON", "offsetM": [0, 0.02, 0], "rotDeg": [0, 0, 0] }]
  ```
- **T-062 (`lookAt` and `aimAt`):**
  ```json
  "lookAt": { "target": [1.0, 1.6, 0.0], "joints": ["neck", "head"], "weight": 0.8 },
  "aimAt": { "joint": "hand.R", "target": "partner:chest", "axis": "+Z" }
  ```
- **T-063 (`poseVariation` seeded jitter):**
  ```json
  "poseVariation": { "seed": 42, "maxDeg": 4.0, "joints": ["spine", "neck", "upper_arm.L"] }
  ```
- **T-066 (`builtin:sprite` placement, not a beat):** superseded the `billboard` beat proposed here. A placement already has cut `visible` overrides, undo and history, groups, socket attachment and mask/depth/cel passes; a beat would have needed each one again. A placement shows per cut, not per frame. Frame-level flicker inside a cut stays out of scope until a shot needs it.
  ```json
  { "id": "flash", "asset_id": "FX-SPRITE", "transform": { "pos": [0.5, 1.2, 0.2], "scale": [0.6, 0.6, 1] }, "material_overrides": { "color": "fx/muzzle.png" } }
  ```
