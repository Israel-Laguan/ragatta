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
| Editor, cut | Create wide and close | Predeclare both in JSON. Cut creation awaits F-023, cloning F-029 |
| Theater, camera | Frame the close shot | set_camera then save_camera_to_cut at both anchors. Automatic framing F-033, tracking T-055 |
| Theater, light | Dim only close | Predeclare key in scene. upsert_beat with dim for frames 0–23. F-023 for light CRUD and static cut overrides |
| Theater, posture | Seat only actor | set_cut_override on both anchors with pose_or_anim seated. Clear both to inherit clip0 |
| Theater, blocking | Turn, direct gaze, attach a hand prop | Manual update_placement affects the base. Facing T-056, lookAt/aimAt T-062, sockets T-057 |
| Theater, effects | Layer a flash over close | Textured billboards T-066. Particle beats only approximate sparks |
| Human Pose, asset | Author seated once | upsert_pose edits a shared library entry in memory. Use a fresh pose ID for independent edits. Persistence T-065 |
| Editor, review | Compare the shots | render_sequence for evaluated frames. Contact sheets via MCP F-023, direct still by frame F-031 |

## Boundaries for implementation

- Scene fields use camelCase, tool parameters follow the [MCP API](../ai-api.md).
  A group member's anchor transform is group-local. A placement_path beat
  runs after interpolation and can mask that transform (B-020).
- Evaluate static cut lighting over scene defaults before timeline beats in
  F-023. Today CutAnchor accepts camera and placements only. A full-length
  beat changes intensity or color during frame evaluation. Switching an
  anchor alone is insufficient to demonstrate the beat.
- Leave body facing on the placement. Resolve world targets against evaluated
  joints, then attach props. Bulk cut selection belongs to T-058.
- Apply [calibrated poses](013-pose.md) to [modular actors](015-characters.md).
  For T-063 derive jitter from the seed and stable placement ID so reordering
  a crowd cannot reshuffle it. Keep authored overrides above procedural defaults.
