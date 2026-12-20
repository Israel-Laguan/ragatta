# AI Control Plane — MCP & Local REST API (`ragatta-api`)

**Ragatta** is built to be **AI-controllable out of the box**. Both the **MCP server** (Model Context Protocol, `stdio` or streamable HTTP) and the **local REST API** (`axum` on `127.0.0.1:<port>`) bind directly to `ragatta-bus` and the `CaptureEngine`, meaning AI agents operate on the exact same `AppState` and `Diff` pipeline as a human user in the GUI.

---

## 1. Design Principles for AI Control

1. **Same Transactional Bus:** Every AI mutation dispatches a typed `Diff` through `ResourcePolicy::can_accept_diff()` and `reconcile()`. Human Undo (`Ctrl+Z`) cleanly reverts AI edits, and the GUI viewport updates live when an agent moves a camera or poses a doll.
2. **Deterministic Photo Capture:** Calling `capture_photo` awaits `seek_and_settle()` before reading back the Vulkan render target, guaranteeing the returned PNG matches the exact requested camera, pose, and render pass.
3. **Safe Resource Boundaries:** If an AI agent attempts to spawn too many heavy glTFs under tight Linux RAM/VRAM, `can_accept_diff()` returns a structured `ResourceBlockReason` JSON error instead of crashing the app.

---

## 1b. MCP transports

- **stdio:** `ragatta-api --mcp-stdio` (stdout is reserved for MCP).
- **Streamable HTTP:** `ragatta-api --mcp-http 127.0.0.1:7979` serves the same tools at `http://127.0.0.1:7979/mcp`. It can run alongside `--rest` and `--mcp-stdio`. Loopback binds need no token.
- **Token:** if `RAGATTA_MCP_TOKEN` is set, every request must send `Authorization: Bearer <token>` (401 otherwise). The token is never printed.
- **Non-loopback bind:** Ragatta is a local tool, so the default build refuses it. For remote use, either tunnel to a loopback bind (`ssh -L 7979:127.0.0.1:7979 host`) or build with HTTPS support (T-040):
  ```bash
  cargo build -p ragatta-api --features tls
  RAGATTA_MCP_TOKEN=... ragatta-api --mcp-http 0.0.0.0:7979 --allow-remote --tls-cert cert.pem --tls-key key.pem
  ```
  A `tls` build still refuses a non-loopback bind without `--allow-remote`, `--tls-cert`/`--tls-key` and a token of at least 16 characters, so the token never travels in cleartext. The loopback-only `Host` check is then off and the token is the only guard. `--tls-cert`/`--tls-key` also work on a loopback bind.

---

## 2. Core MCP Tools & Equivalent REST Endpoints

| MCP Tool Name | REST Endpoint | Purpose |
| :--- | :--- | :--- |
| `list_assets` | `GET /api/v1/assets` | List library glTF assets with `nodes`, selectable node names, transformed bounds, clip durations, `morphTargets`, attribution, poses, `material_slots`, `bone_tags` and memory footprint. Forward axis is unknown unless supplied by metadata; glTF itself does not standardize one. |
| `import_asset` | `POST /api/v1/assets/import` | Import a `.glb` / `.gltf` file (including Three.js `GLTFExporter` outputs) into the library and extract node hierarchy, transformed bounds, clip durations, `morphTargets`, armature relationships and materials. Optional `source_node` must be a unique named node; optional `attribution` is retained. Poses, `rigProfile` and `resetToBindPose` are authored in `assets/library.json` (or via `UpsertPose`), not through this call. |
| `inspect_asset` | `POST /api/v1/assets/inspect` | Supply exactly one of `asset_id` (library entry) or server-local `path`. Returns selectable node names and hierarchy, related meshes and armatures, transformed glTF POSITION `bounds`, `boundsPose` (`"bindPose"`), optional `bindPoseWarning` (`"bindPoseAppearsHorizontal"` when a clip-bearing asset's bind pose is much wider/deeper than tall), renderer-aligned per-node `groundingBounds`, height where POSITION accessor metadata exists, clip durations, `morphTargets` (`mesh.extras.targetNames`, fallback `target<index>`), forward-axis availability and attribution. An optional finite positive `target_height_m` adds `recommendedUnitScale` (`recommendedScaleTarget: "assetUnitScale"`) and `recommendedPlacementScale` (`recommendedUnitScale / unitScale` when `unitScale > 0`), leaving `unitScale` unchanged. Inspection matches rendered glTF scene 0; missing bounds and axis metadata are reported as unknown rather than guessed. |
| `upsert_pose` | `PUT /api/v1/assets/:id/poses/:pose` | Create or edit a named pose of a library asset: `bone_overrides` (bone name, mapped through the asset's `rigProfile.bones`, to local Euler XYZ degrees; listed bones are set, others keep their value, `null` removes one), `root_offset`, `label`, `source_clip` (one of the asset's `clips`: that clip with the overrides layered on top) and `sample_time_sec` (freeze the clip; omitted: a new or replaced pose keeps playing, changing `source_clip` unfreezes an edited pose, any other edit keeps the current value). `replace: true` starts from an empty pose (the label is kept); `root_offset` is in the root node's local space. A placement shows it through `pose_or_anim`. Validated for finite numbers, rig bone-map conflicts and `source_clip` membership (a bone whose node is missing from the model is skipped when rendering) and undoable. **Scene-local (T-065):** requires an active scene; the edit starts from the scene's pose of that id, else the library's, and is stored in the scene's `poseOverrides` (asset id → pose id → pose), where it shadows the library pose of the same id. It is saved with the scene: attached sessions autosave, otherwise call `save_session`. The library file and other library poses are never written. Returns `{ assetId, pose }`. |
| `upsert_assembly` | `PUT /api/v1/assets/:id/assembly` (body: the assembly) | Create or replace the character assembly of a library asset in the active scene (T-069): `{ skeleton, slots: { slot: { variants: { id: component } } }, materials? }`. A component is `{ kind: "skin", sourceUri, provenance }` (a skinned glTF rebound onto the asset's skeleton; the rebind is refused when the inverse bind poses differ) or `{ kind: "node", node, provenance }` (a node of the asset's own glTF, shown or hidden). Every component needs `provenance { author, sourceUrl, version, license }`; the license must be in the active scene's allowlist. `sourceUri` is an absolute path here (in a library file a relative one resolves against the file). Each `skin` file must parse as a glTF (400 otherwise): an export copies it. A malformed assembly (missing required field) is 400. An incomplete provenance, an unlisted license (e.g. `PENDING-VERIFICATION`), an empty slot, or a replacement that removes a variant a placement has chosen is 422, and nothing changes. **Scene-local, like poses (T-065):** needs an active scene; the assembly is stored in the scene's `assemblyOverrides` (asset id → assembly), shadows the asset's library assembly, is saved with the scene (attached sessions autosave, otherwise call `save_session`) and is checked against that scene's allowlist again when the scene loads. The library file is never written; an assembly written into a library asset entry is the shared default. `export_scene` puts the effective assembly in the bundle's library (garment files copied, component provenance added to `ATTRIBUTION.md`). Undoable. Returns `{ assetId, assembly }`. |
| `set_assembly_choice` | `PUT /api/v1/placements/:id/assembly` | Choose the variant a placement wears in an assembly slot (`slot`, `variant`). Unchosen slots inherit the character choice or fall back to the first variant. Choices belong to the placement: they are saved with the scene and exported with it, and two placements of one asset can differ. Unknown slots or variants are rejected with 422. Needs an active scene. Undoable. |
| `set_license_allowlist` | `PUT /api/v1/license-allowlist` | Replace the active scene's license allowlist for assembly components (`licenses`). Initial value when never set: `CC0-1.0`, `CC-BY-4.0`. It is saved with the scene next to the assemblies it governs, and a scene whose assemblies break its own list is rejected at load; a list that the scene's own assemblies (or the library assemblies of its placed assets) break is refused with 422, so a saved scene always reopens. A library file's assemblies need complete provenance but are not license-checked at import: the scene that uses them applies its own list when it loads. Undoable. |
| `pose_test_sheet` | `POST /api/v1/capture/pose-test-sheet` | Render a rig's axis test sheet (T-059). Supply `asset_id` and optional `bones` (canonical names; default every resolved joint), `angle_deg` (default 45, `0 < angle <= 180`), `width`/`height` per probe (default 360×480) and relative `out_dir` (default `pose-test-<asset_id>`). Each bone is rotated by −angle and +angle about local X, Y and Z through the `boneMap`, exactly as a pose would be, in one pbr render per probe of the asset alone (key light, 3/4 view framed on the rendered rest pose). The rows of `contact-sheet.html`/`.png` are `bone.axis` and the columns are `neg` \| `pos`. The active scene, library and undo history are unchanged. Returns `{ assetId, angleDeg, html, png, probes: [{ bone, axis, node, nodeAxes, neg, pos }] }`, where `nodeAxes` is where the canonical unit axis lands on the rig node. Verified results for the S-011 rigs are in [S-013](spikes/013-pose.md#rig-axis-test-sheets-t-059). |
| `list_sessions` | `GET /api/v1/sessions` | Returns `{ dir, current, sessions, revisions }`; each revision is a SHA-256 of that session file's current bytes. Session manifests (`<name>.json`) are listed by name in `--sessions-dir` (default `.ragatta/sessions/`). The current session is **autosaved** about 1 s after the last edit. While the scene has no unsaved edits, the API polls the file's mtime at 2 Hz and **reloads** an outside change as one undoable `LoadScene`. Before autosaving, the API keeps any outside change detected by its mtime check as `<name>.conflict-<unix ms>.json`. Writes with the same mtime can go undetected, and an outside write that lands between the conflict check and the atomic rename can be overwritten without a copy. `current` is `null` until a session is opened, created or saved. A successful `load_scene` (path or inline) clears `current`. Undoing the opening load or latest external reload also stops syncing and preserves the file on disk. The bus emits `savedTo { path, conflict }` and `sessionReloaded { path }`. |
| `open_session` | `POST /api/v1/sessions/:name/open` | Open a saved session as the active scene: one undoable `LoadScene` through the bus. Returns `{ session, sceneId, missingAssets, unresolvedDependencies, selectedCutId, revision }`. Set `{ "strict": true }` to reject missing library IDs, model files or referenced glTF side files. The target's dependencies are checked before flushing and checked again after flushing, before replacing the active scene. A dirty current session may therefore be flushed before the second check returns `409`. In lenient mode the unresolved list is returned. The last selected cut is restored; a missing/invalid selection falls back to the first cut by order. 404 if the session does not exist. `ragatta-api --session <name>` does the same at startup (not with `--scene`). |
| `new_session` | `POST /api/v1/sessions` | Body `{ "name": ... }`. Create a blank scene (id and name = the session name), write it to the sessions directory and make it active (undoable). Names are 1-64 characters from `A-Z a-z 0-9 _ -` (400 otherwise); an existing name is 409. |
| `save_session` | `PUT /api/v1/sessions/:name` | Save the active scene as the session (atomic write, replaces an existing session of that name; 409 with no scene). Optionally send `{ "revision": "<sha256>" }` from `list_sessions`, `open_session` or the previous save to reject a stale save with 409 `staleRevision`. Returns the new revision. |
| `duplicate_session` | `POST /api/v1/sessions/:name/duplicate` | Body `{ "to": ... }`. Copy a session to a new name (409 if `to` exists); does not open it. MCP: `name` and `to`. |
| `get_scene` | `GET /api/v1/scene` | Return `scene` (the base manifest), `activeCutId`, `activeAnchor`, `activeCamera`, `renderPass`, `effectivePlacements` and `effectiveLights` for the selected anchor. |
| `get_scene_summary` | `GET /api/v1/scene/summary` | Return scene identity and render settings, active cut/anchor/camera, and counts for placements, groups, cuts and lights, without the manifest or effective placement list. |
| `inspect_scene` | `POST /api/v1/scene/inspect` | Supply one or more of `placement_ids`, `group_ids`, `cut_ids`, `light_ids`. Returns only those records; placements include base and effective values for the selected cut anchor. Unknown requested IDs fail with 404. |
| `load_scene` | `POST /api/v1/scene/load` | Load a `scene.json` manifest into the compositor. |
| `export_scene` | `POST /api/v1/scene/export` | Write the active scene, its used library entries, available glTFs and `ATTRIBUTION.md` into a new relative directory under the configured output root. Missing/unsafe model side files and external texture paths from asset material slots or placement overrides are listed as `unresolvedDependencies`; `#` colour values are not dependencies. This is separate from session save and does not change or save the active session. Existing export directories and paths outside the output root are rejected. |
| `add_placement` | `POST /api/v1/placements` | Instantiate a library asset into the scene (`asset_id`, `transform`, `pose_or_anim`, `material_overrides`, optional `morph_weights` `{ name: weight }` synced onto base and rebound garment meshes, optional `pose_variation`; see [Seeded pose variation](#seeded-pose-variation)). |
| `snap_to_ground` | `POST /api/v1/placements/:id/snap-to-ground` | Adjust the placement so its lowest transformed glTF bound reaches world y=0. Compiled characters, profiled rigs and morphed placements use evaluated mesh bounds with cut overrides disabled. Static assets use the selected source node, unit scale, pivot, placement rotation/scale and group transform. One undoable transform update; reports an actionable error if bounds are unavailable and a `boundsWarning` when it must use stored node bounds because reinspection failed. |
| `update_placement` | `PATCH /api/v1/placements/:id` | Move/rotate/scale a placement, change its pose/clip timestamp, toggle visibility, override material slots (`#RRGGBB` replaces a slot's texture; see [FX sprites and slot colours](#fx-sprites-and-slot-colours)), replace `morph_weights` (`{}` clears them; omitted leaves them unchanged; applied to base and rebound garment meshes), or set `pose_variation` (`null` clears it; omitted leaves it unchanged). `sockets`, `look_at` and `aim_at` attach props to joints and aim the head or a limb; see [Sockets and lookAt/aimAt](#sockets-and-lookataimat). All fields in one request apply together or not at all, as one undo step. |
| `update_placements` | `PATCH /api/v1/placements` | Body `{ "updates": [{ "id": ..., ... }] }` using the same typed fields as `update_placement`. Targets must be unique. The whole request is all or nothing and one undo step; an empty or invalid batch changes nothing. |
| `remove_placement` | `DELETE /api/v1/placements/:id` | Remove a placement from the scene. |
| `remove_placements` | `DELETE /api/v1/placements` | Remove several placements (`ids`) at once: all or nothing, one undo step. |
| `list_groups` | `GET /api/v1/groups` | The scene's groups with `transform`, `visible`, `poseVariation` and `members` (placement ids). |
| `upsert_group` | `PUT /api/v1/groups/:id` | Create or update a group (`name`, `transform`, `visible`, `members`; a hidden group hides its members). A group is one level deep and holds placements; a member's own `transform` becomes local to the group, so moving the group moves it (cut-anchor overrides and `placement_path` beats are local too). `members` is the full member list; joining or leaving keeps the placement's world transform. `pose_variation` gives every member seeded joint offsets (`null` clears it; omitted keeps it). Atomic, one undo step. |
| `remove_group` | `DELETE /api/v1/groups/:id` | Delete a group. Body `{ "delete_members": true }` deletes its placements too; by default they are ungrouped and keep their world transform. |
| `list_actions` | `GET /api/v1/actions` | The scene's shared actions (T-061): `{ actions: { id: [placement_path beats] }, warnings }`. Warnings are `actionMissing` (an `action_ref` naming a missing action; dormant) and `placementPathOverridesPosition` for shared paths, in each cut's local frames with `actionRefId` and `actionId`. |
| `upsert_action` | `PUT /api/v1/actions/:id` | Body `{ "beats": [...] }`: create or replace an action, an ordered list of `placement_path` beats in the action's own source frames (example: `docs/schemas/shared-action.example.json`). A cut plays it with an `action_ref` beat `{ kind, id, startFrame, endFrame, actionId, sourceStartFrame? }` at source frame `sourceStartFrame + frame - startFrame` (default 0), in place in the cut's beat order, so a later active path wins. Scene FPS and path speeds are unchanged; cameras, shake, clip samples and duration stay per cut. An empty list, an empty id, a duplicate path id, a bad frame range, a nested `action_ref` or any other kind is 422 and changes nothing. Saved with the scene. MCP supplies `id`. Undoable. Returns the `list_actions` result. |
| `remove_action` | `DELETE /api/v1/actions/:id` | Remove an action. Its `action_ref` beats stay in their cuts, dormant, and are reported as `actionMissing` until the action returns. An unknown id is 422. Undoable. |
| `upsert_bone_tag` | `PUT /api/v1/assets/bone-tags` | Supply `asset_id` and a complete `tag` with `id`, `boneName`, `shape`, `colorHex`, `offset` and `scale`. Replaces the tag with that ID in memory. Returns `tagId`. Use `sphere`, `cube` or `box` for markers on placements with that tag active. |
| `clone_placement` | `POST /api/v1/placements/:id/clone` | Copy the base placement 0.5 m along world X, preserving group membership, pose, tags and materials. MCP supplies `id`. Optional `new_id` defaults to the first available numbered suffix. Returns `placementId`. One undo step. |
| `upsert_light` | `PUT /api/v1/lights` | Supply a complete `light` object with `id`, `kind` (point or directional), `pos`, `colorHex`, nonnegative `intensity` and optional `target`, `castShadow`. Returns `lightId`. |
| `remove_light` | `DELETE /api/v1/lights/:id` | Remove the scene light. References in cuts and beats remain dormant until the light returns. MCP supplies `id`. |
| `upsert_cut` | `PUT /api/v1/cuts` | Supply a complete `cut` object with `id`, `name`, `order`, `durationFrames`, `deterministicSeed`, `start`, `end` and optional `beats`. Replaces both anchors and all beats. Returns `cutId` and `warnings`. |
| `list_cuts` | `GET /api/v1/cuts` | Return compact cut metadata sorted by `order`, including per-anchor override counts, beat counts and whether each cut is selected. |
| `inspect_cut` | `GET /api/v1/cuts/:id` | Return the full authored cut and its warnings: placement-path conflicts, camera-follow warnings, and `animSampleIgnored` for an anchor `anim_time_sec` whose selection no longer plays a clip (for example after freezing the pose). |
| `clone_cut` | `POST /api/v1/cuts/:id/clone` | Copy both anchors, beats and samples, preserving the source. Optional body `{ "new_id": ... }`; otherwise uses the first free `<id>_<number>`. Appends the copy to cut order; an existing requested ID returns 409. |
| `patch_cut` | `PATCH /api/v1/cuts/:id` | Sparse metadata patch for `name`, `order`, `duration_frames` and/or `deterministic_seed`. Unspecified fields, anchors and beats are preserved. An `order` already used by another cut returns 409. Use existing anchor tools for camera and placement edits. |
| `remove_cut` | `DELETE /api/v1/cuts/:id` | Remove a cut with its anchors and beats. Clears the selection if active. MCP supplies `id`. |
| `undo` / `redo` | `POST /api/v1/undo` or `POST /api/v1/redo` | Step through shared edit history. Returns `changed`, false when the stack is empty. Undoing a session load detaches sync. |
| `set_render_pass` | `PUT /api/v1/render-pass` | Set `pass` to `pbr`, `cel`, `depth` or `mask` without moving the camera. Returns `renderPass`. |
| `set_camera` | `PUT /api/v1/camera` | Move the Photo-Mode camera (`pos`, `target`, `focal_length_mm`, `roll_deg`, `render_pass`). |
| `switch_cut` | `POST /api/v1/cuts/:id/activate` | Select a cut’s `start` or `end` anchor, including static placement and light overrides. |
| `save_camera_to_cut` | `POST /api/v1/cuts/:id/save-camera` | Persist the current Photo-Mode camera into a Cut's `start` or `end` anchor. Returns `warnings` (`cameraFollowOverridesCamera` when a follow beat is active on that anchor). |
| `set_cut_override` | `PUT /api/v1/cuts/:id/overrides/:placement` | Set or clear how one placement looks at one anchor of a cut (`anchor`: `start` (default) \| `end`). Give `visible`, `transform` `{pos,rot,scale}`, `pose_or_anim`, `anim_time_sec`, `morph_weights`, `sockets`, `look_at` and/or `aim_at`; omitted fields keep their value. At an anchor, `sockets: []` and `look_at`/`aim_at: null` remove the base value (these switch at the cut midpoint like the pose), and `morph_weights: {}` clears base weights there (`morph_weights` interpolates linearly across the cut). A transform is replaced as a whole, so omitted `rot` and `scale` default to `[0,0,0]` and `[1,1,1]`. `anim_time_sec` is a finite absolute clip sample and requires a playing clip or unfrozen clip pose at that anchor. When either anchor has a sample, the clip time interpolates across the cut; an omitted anchor falls back to the base placement time (or zero). If neither anchor has a sample, existing base-time-plus-frame playback remains. A sample whose anchor selection does not play a clip, or on the end anchor of a one-frame cut, is ignored and reported as `animSampleIgnored`. `unset` lists fields to remove (`visible`, `transform`, `pose_or_anim`, `anim_time_sec`, `morph_weights`, `sockets`, `look_at`, `aim_at`) so they fall back to the base placement; a field cannot be both set and unset, and unsetting the last field removes the override. A sample is validated against the merged override, so unsetting a pose re-checks the remaining selection. An edit that leaves the override unchanged records no undo step. `clear: true` deletes the whole placement override at that anchor and ignores the other fields. MCP: cut id is `id`, plus `placement_id`. Undoable. Returns `{ cutId, anchor, placementId, override, warnings }` (`override` is null after a clear). |
| `apply_cut_overrides` | `PUT /api/v1/cuts/:id/overrides/bulk` | Apply one edit to many placements at one anchor of a cut (`anchor`: `start` (default) \| `end`). Select with exactly one of `placement_ids` or `group_id` (every member). Give `translate` `[dx,dy,dz]`, `pose_or_anim` and/or `visible`. `translate` is a world-space offset added to each placement's position at that anchor (its override, else its base position) and stored group-local, so members keep their relative layout; rotation and scale are kept. Other override fields keep their value, and a changed `pose_or_anim` is checked against an existing `anim_time_sec` like `set_cut_override`. All overrides are one atomic `Batch`: one unknown placement or invalid override changes nothing (404/400), and one undo reverts the whole edit. An edit that changes nothing records no undo step. Base placements and other cuts are untouched. Repeated IDs are edited once. Over REST, a body with neither `placement_ids` nor `group_id` on this path is a `set_cut_override` for a placement whose id is `bulk`. MCP: cut id is `id`. Returns `{ cutId, anchor, placementIds, overrides, warnings }`. |
| `face_placement` | `POST /api/v1/placements/:id/face` | Turn a placement's body to face exactly one of `point` `[x,y,z]` (world), `target_placement_id` (its position in the same scope) or `camera` `{cut_id, anchor \| frame}` (that evaluated frame's camera position). `scope` is required: `base` edits the placement's transform; `cut` edits its override at `cut_id`'s `anchor`, merging into the existing override (the base placement is untouched). Only world yaw changes; pitch, roll, position and scale stay as authored, in group-local space for grouped placements. The asset's `forwardAxis` is the facing axis; without one, local +Z is assumed and `forwardAxisFallback` is true. A target straight above or below, or a vertical forward axis, returns 400 without changes. MCP: placement id is `id`. Undoable. Returns `{ placementId, scope, transform, forwardAxis, forwardAxisFallback }`, plus `cutId`, `anchor` and path `warnings` in cut scope. |
| `frame_cut` | `POST /api/v1/cuts/:id/frame` | Solve and save a static camera for one anchor of a cut. See [Framing](#framing). MCP: cut id is `id`. Undoable. Returns `warnings` like `save_camera_to_cut`. |
| `list_beats` | `GET /api/v1/cuts/:id/beats` | A cut's timeline beats, its seed and length. A beat runs over `startFrame..=endFrame` of the cut on top of the start/end interpolation; outside that range it does nothing, so those frames match the cut without beats. |
| `upsert_beat` | `POST /api/v1/cuts/:id/beats` | Add or replace (same `id`) a beat, validated and undoable. Kinds: `light` (`lightId`, `intensity: [from,to]` and/or `colorHex: ["#rrggbb","#rrggbb"]`, ramped across the range), `camera_shake` (`amplitudeM`, `amplitudeRollDeg`, `frequencyHz`; smooth noise seeded by the cut's `deterministicSeed`, no wall clock), `placement_path` (`placementId`, `waypoints`, `speedMetersPerSec`; holds at the last waypoint). `particles` (`origin`, optional `ratePerSec` 30, `lifetimeSec` 1, `speedMetersPerSec` 1, `gravityMps2` 0, `sizeM` 0.05, `colorHex`; CPU-seeded camera-facing quads in the pbr pass and the pbr layer of cel (not mask or depth), none outside the frame range; example in `docs/schemas/particles-beat.example.json`). `action_ref` (`actionId`, optional `sourceStartFrame`; plays a shared action, see `upsert_action`). `camera_follow` (`placementId`, `offsetM` `[x,y,z]`, optional `lookOffsetM` (default zero) and `lookAtPlacementId` (default the followed placement); world-space metres; the camera sits at the placement's world position plus `offsetM` and aims at the look target plus `lookOffsetM`; lens and roll keep their interpolated values; example in `docs/schemas/camera-follow.example.json`). Any other kind is stored and written back untouched but not rendered. |
| `remove_beat` | `DELETE /api/v1/cuts/:id/beats/:beat` | Remove a beat by id. |
| `capture_photo` | `POST /api/v1/capture/photo` | Render the live camera using optional `width`, `height`, `pass` and `out_path`. Returns `{ path, width, height, pass, sha256 }` and an [MCP preview](#single-image-captures). `depth` writes a 16-bit grey PNG: value = 1 - distance/30 m (near white, far black, linear, distance along the view ray). `cel` is composed on the CPU from the pbr, depth and mask renders of the same frame: shadow pixels (luma < 0.30) are darkened to 60 %, and silhouettes and depth discontinuities get a dark outline. |
| `capture_still` | `POST /api/v1/capture/still` | Evaluate a named `cut_id` at an `anchor` or zero-based `frame`. Accepts the same output settings as `capture_photo`. Optional `overlay: true` draws a centre crosshair, thirds grid and each placement's box and ID from the [frame report](#frame-report) of the same frame (off by default, which leaves the capture bytes unchanged; rejected for `depth`; filter with `overlay_placements` or `overlay_kinds`). Returns the photo metadata plus `cutId`, `frame`, `warnings` and an [MCP preview](#single-image-captures). |
| `frame_report` | `POST /api/v1/capture/frame-report` | Read-only report for `cut_id` at an `anchor` or zero-based `frame`, with optional `width` and `height`; selection and default size match `capture_still`. See [Frame report](#frame-report). |
| `export_contact_sheet` | `POST /api/v1/capture/contact-sheet` | Render each cut’s first and last evaluated frames in scene order. Optional `width`, `height` and `pass` default to scene dimensions and active pass. Relative `out_dir` defaults to `contact-sheet`. Returns `html`, `png` and `cutIds`. Keep the anchor PNGs alongside the HTML. Use unique filename-safe cut IDs, up to 300 cuts and a 256 MiB combined RGBA canvas. |
| `render_sequence` | `POST /api/v1/capture/sequence` | Render the frames of a cut, linearly interpolated between its start and end anchors (`cut_id`, `passes`, `from`/`to`, `width`, `height`, `out_dir`). Frame 0 is the start anchor, the last frame the end anchor; visibility and pose switch at the midpoint. At most 600 images per call; per-frame progress is written to the log. Returns `{ cutId, frames: [{ path, width, height, sha256 }] }`. CLI: `ragatta-cli sequence`. A placement whose `pose_or_anim` names one of its asset's baked clips (`clips` in the library: the clip id is the glTF animation's name, an unnamed animation is `clip<N>`; the list may be partial or reordered, and a name the file does not have is a capture error) shows that clip at `anim_time_sec`. Time wraps modulo clip duration. Without cut-anchor samples, sequence time is `anim_time_sec + frame / fps`. If either anchor supplies `anim_time_sec`, its absolute sample interpolates to the other anchor (missing values fall back to the base time or zero), with no extra frame offset. |
| `get_resource_status` | `GET /api/v1/system/resources` | Return live Linux telemetry (`ram_used_mb`, `ram_available_mb`, `psi_memory_avg10`, `psi_available`, `vram_used_mb`, `pressure_level`). `psi_available: false` means the PSI stall values are a constant 0, not "no pressure"; the ladder then runs on the RAM and VRAM ratios (see architecture.md section 5). `vram_source` is `drm`, `vulkan` or `null`. |

---

### Lighting and capture

Each anchor has a camera and optional `placements` and `lights` maps. To keep the key light warm throughout one shot, put the following field on both anchors of the cut sent to `upsert_cut`.

```json
{"lights": {"key": {"intensity": 1.0, "colorHex": "#ffd8b0"}}}
```

An omitted field inherits the scene light’s value. Remove the entry to clear both overrides. Sequence frames interpolate the anchor intensities and color channels before applying active light beats. In the [storyboard](schemas/storyboard.example.json), the key has intensity 2 in wide, 1 in close and 0.5 during frames 8–15 of close. The base light stays unchanged.

Output paths must be relative to the server output directory. Capture preflight rejects existing symbolic links below this directory. Keep that directory under server control during rendering.

### Seeded pose variation

`pose_variation` is `{ "seed": u64, "maxDeg": degrees in 0..=180, "joints": [canonical bone names] }` on a placement or a group (T-063). Each listed joint gets an independent signed offset in `-maxDeg..=maxDeg` on each local Euler axis. The offset is drawn from the seed, the layer (group or placement) and the **placement id**, so the same seed always gives the same result and reordering or adding crowd members leaves every existing member unchanged. A group's offsets (drawn per member id) and the placement's own add per axis. They are then added to the selected pose's bone rotation, or layered on a playing clip or the rest pose. Joints go through each asset's `rigProfile.bones`. A joint that a rig lacks is skipped. Variation never changes `anim_time_sec` or clip sample times. Both fields are optional and saved with the scene; manifests without them still load (`schemaVersion` stays 1).

### Seeking a placement and checking motion

To seek the base placement's current clip, send `{"id":"actor","anim_time_sec":0.25}` to `update_placement`, or PATCH `/api/v1/placements/actor` with `{"anim_time_sec":0.25}`. The selection stays unchanged. To switch clips and seek in one edit, also supply `pose_or_anim`. The stored value is a finite offset in seconds. Rendering wraps it modulo the clip duration, including negative offsets. An evaluated frame adds `frame / fps` before wrapping unless cut-anchor samples are present; sampled cut times interpolate as absolute times and are not advanced by another frame offset.

A named pose with a playing source clip also supports seeking. A frozen pose uses its own `sampleTimeSec`. A timestamp on a frozen, static, unknown or absent selection fails the entire patch. Choose a playable clip or change the frozen sample with `upsert_pose`. A cut's pose override still takes precedence over the base selection.

When evaluating a cut, Ragatta interpolates the anchor transforms, applies active path, light and particle beats in list order, then the last active `camera_follow` (on the group-composed world positions after the paths), then `camera_shake` on top, and finally composes the group transforms of the placements. Outside a follow's range the interpolated camera is kept; a follow that names a missing placement stays dormant, and a follow whose camera would sit on its target is rejected (same placement and offsets) or skipped for that frame (separate target). During its inclusive frame range a `placement_path` replaces the local position, even at zero speed. Rotation and scale still interpolate. The last active path for the same placement wins; an `action_ref` contributes its action's paths at its own position in the list, evaluated at the ref's source frame. Edit the waypoints to change the route. Shorten or remove the beat to restore the interpolated position.

`upsert_cut`, `list_beats`, `upsert_beat` and `remove_beat` report the cut's current conflicts in `warnings`. A transform edit through `set_cut_override` reports conflicts for that anchor. A `capture_still` warning applies to the requested frame. Look for `reason: "placementPathOverridesPosition"` with `cutId`, `placementId`, `beatId`, affected `anchors` and the path's `startFrame` and `endFrame` within the cut. These warnings leave the authored transforms and paths intact. Cut listings and beat edits also report `followPlacementMissing` (`beatId`, `placementIds`) for a dormant follow and `cameraFollowOverridesCamera` (`beatId`, `anchors`) for a follow active on an anchor frame; `frame_cut` and `save_camera_to_cut` return the latter for the anchor they edited, because the follow replaces that saved position and target when the cut is rendered.

### Single-image captures

Use `capture_photo` for the live Photo-Mode camera and selected anchor. Use `capture_still` to evaluate a cut from a snapshot with the same camera interpolation, placement overrides, clip time and beats as `render_sequence`. Neither action changes the selected cut, camera, session or undo history.

Both tools default to the scene dimensions and active render pass. Choose `pbr`, `cel`, `depth` or `mask` to override the pass for this image. The response uses the corresponding engine name (`PbrLit`, `CelOutline`, `Depth` or `SemanticMask`). The path, dimensions and SHA-256 always describe the full PNG saved under `--out-dir`.

On MCP stdio and Streamable HTTP, `content[0]` is JSON text. By default `content[1]` is a base64 `image/png` preview scaled proportionally to at most 512 pixels on its longest edge. Smaller images keep their dimensions. Use `path_only: true` on MCP to skip PNG readback and receive the metadata alone. REST always returns metadata alone. Sequences and contact sheets keep their existing file-based responses.

For `capture_still`, use a unique, filename-safe cut ID. Omit both selectors for the start frame. The `end` anchor resolves to the last frame, which is also frame 0 for a single-frame cut. Supplying both selectors, an invalid anchor or a frame outside the cut fails before rendering.

These MCP arguments work with the [storyboard fixture](schemas/storyboard.example.json) and `assets/test/test-library.json`. For REST, send the arguments object to `POST /api/v1/capture/still` and omit `path_only`.

```json
{"tool":"capture_still","arguments":{"cut_id":"close","frame":12,"width":960,"height":540,"pass":"pbr","out_path":"review/dim.png"}}
```

```json
{"tool":"capture_still","arguments":{"cut_id":"close","anchor":"end","path_only":true}}
```

Check `warnings` before treating a still as complete. Each dependency warning identifies the visible `placementId`, its `assetId`, the `reason` and the unresolved `value`. A missing library entry can appear as a placeholder and an unknown pose or clip can leave the figure in its default pose. Missing model files can prevent rendering. In that case the capture error carries the dependency warnings and MCP returns no image. Dependency checks exclude hidden placements, including members of hidden groups.

### Frame report

`frame_report` renders the frame's semantic mask in memory (nothing is written, no scene state changes) and returns `{ cutId, frame, width, height, placements }` with one record per visible effective placement. Screen values are normalized viewport units, origin top-left; `bounds` is the placement's in-frame silhouette. Two visible placements whose IDs hash to the same mask colour fail the report with a 400 naming both; rename one.

| Field | Meaning |
|---|---|
| `visible`, `visibleFraction` | `visible` is true when any pixel survives occlusion. `visibleFraction` is surviving pixels over the placement's in-frame silhouette rendered alone: 0 fully hidden, 1 clear. |
| `screen`, `bounds`, `height` | Bounds centre `[u, v]`; `{left, top, right, bottom}`; bounds height as a fraction of the image. |
| `landmarks` | `head`, `neck`, `hand.L`, `hand.R`, `eye.L`, `eye.R`, each `{ world, screen }` from the evaluated pose. Pass `include_body_landmarks: true` to also read `upper_arm`, `forearm`, `thigh`, `shin` and `foot` with both `.L` and `.R` suffixes. The default report and the `frame_cut` target list stay unchanged. `screen` can lie outside 0..1. Rigs name nodes through the asset's `rigProfile.bones`; an unmapped canonical name is used as the node name. |
| `headTopMargin`, `headClipped`, `headTopSource` | The head top's normalized `v` (distance from the top edge); `headClipped` is true below `0.04` (S-013). The highest evaluated vertex attached to the head supplies `mesh`. The `bone` fallback adds the vertical head-to-neck distance to the head joint, or uses the head alone if the neck is unavailable. |
| `torsoHeightFraction` | Projected distance from the shoulder midpoint (`upper_arm.L/R`, else `chest`, else `neck`) to the hip midpoint (`thigh.L/R`, else `pelvis`, else `spine`) over image height. |
| `unavailable` | Reason for every `null` above: `noInFrameSilhouette`, `noSkeleton` (box, room or placeholder), `missingBone` or `behindCamera`. |

### Framing

`frame_cut` renders frame reports for a candidate camera, adjusts it and repeats, for up to four rounds. It stops early once every target is within 0.005 or one pixel, whichever is larger. It then saves the result to the destination anchor only, as one undoable `setCutCamera` diff. The live camera, placements, the other anchor and other cuts are unchanged.

| Input | Meaning |
|---|---|
| `anchor` | Anchor whose camera is replaced: `start` (default) or `end`. |
| `frame` | Zero-based frame whose evaluated state is framed. Requires an explicit `anchor`. Without it, the destination anchor's own frame is used. |
| `targets` | `[{placement_id, screen_u, screen_v, torso_height_frac?, landmark?}]`, in normalized screen units with the origin at the top left. The point placed is the placement's silhouette centre, or `landmark` (`head`, `neck`, `hand.L`, `hand.R`, `eye.L`, `eye.R`). `torso_height_frac` sets the camera distance through the report's `torsoHeightFraction`. |
| `margin` | Minimum gap between each target's silhouette and the image edges (default `0.05`, must be below `0.45`). When no target has a torso fraction, the camera dollies back until the targets fit. |
| `pov_placement_id` | Eye-level POV. The camera is placed at the midpoint of that placement's evaluated `eye.L` and `eye.R`, or at its `head` (`eyeSource: "head"`). Only the aim is solved. If the placement has neither, the call returns 400 and the cut is unchanged. |
| `width`, `height` | Report size; defaults to the scene's. |

Without a POV, the camera moves and keeps the destination anchor's view direction. Every mode keeps the focal length, sensor height and roll.

The top-of-head guard applies only when `headTopSource` is `mesh`, meaning the top of the head meshes as evaluated through the placement's pose and transforms. If that head is clipped, the solve pulls its top below the clip margin. This is a vertical-only constraint, so it does not move targets sideways. A `bone` head top is an unscaled estimate, so it is never used as a guard, and its `headClearance` is reported as `unverified`.

Unmet constraints do not fail the call. The camera from the last round is saved, and the problems are listed in `diagnostics`.

The call returns `{ cutId, anchor, frame, camera, report: {width, height, placements}, diagnostics }`. `diagnostics` holds:
- `eyeSource`: `eyes`, `head` or null;
- `residuals`: per target, the `want` and seen `screen` positions, the `error` and the torso fractions;
- `marginViolations`: `[{placementId, edges}]`;
- `headClearance`: per target, `ok`, `clipped`, `unverified` or `unavailable`;
- `rounds`.

A request fails without changes in these cases: a target is unknown or not visible at that frame, a requested landmark or torso is unavailable, or a value is out of range.

### Local session synchronization check

Run the opt-in test from the repository root with Mesa llvmpipe available.

```bash
WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test smoke mcp_session_watcher_cold_runs -- --ignored --nocapture
```

Each run starts two fresh API processes with a shared temporary session directory and separate output and blob directories. A scripted MCP client hides an actor. Within 15 seconds the watcher must reload the autosave. The test checks the saved scene, both live states and independently hashed mask PNGs, then repeats with a fresh pair of processes. This covers scripted synchronization. Real-agent composition is tracked in [S-010](spikes/010-mcp-composition-retest.md).

### Sockets and lookAt/aimAt

T-057 and T-062 are set with `update_placement` (base) or `set_cut_override` (one anchor):

```json
{ "id": "agent",
  "sockets": [{ "joint": "hand.R", "placementId": "gun", "offsetM": [0, 0.02, 0], "rotDeg": [0, 0, 0] }],
  "look_at": { "target": "neo:head", "joints": ["neck", "head"], "weight": 0.8 },
  "aim_at": { "joint": "upper_arm.R", "target": [1.0, 1.4, -3.0], "axis": "+Y" } }
```

- A socket stores the attached placement's id on the parent. Each frame, that placement's root follows the evaluated joint. `offsetM` is in metres along the joint's axes, `rotDeg` is applied after the joint's rotation, and the prop keeps its own scale. A placement has at most one socket parent.
- A target is a world point or `"placement:bone"`, evaluated at the rendered frame, so a moving bone is tracked. `lookAt` turns the evaluated head toward the target. Its gaze is the asset's `forwardAxis` (else +Z) as carried by the last joint from the rest pose, so a pose that already turned the head is corrected. The listed joints share the turn in order, the direction is re-solved from where the head ends up, and `weight` (0 keeps the pose, 1 looks straight at the target) scales it. `aimAt` points one bone's local `axis` at the target. It is one bone, not IK.
- Constraints apply after pose, pose variation and clip evaluation, then sockets follow the resulting joints. The body transform is unchanged, so `face_placement` still owns body facing.
- Joints are canonical names from the asset's `rigProfile.bones` (or recorded node names). Edits are rejected and change nothing for:
  - an unknown placement or joint
  - a self-target
  - a second socket parent
  - a dependency cycle, checked on the base scene and every cut anchor
  - removing a placement that something still references
- A degenerate target makes `capture_still` and `frame_report` fail with an error naming the placement, without changing the scene. Degenerate means a target at the joint's position, or an axis that cannot be turned.
- `frame_report` landmarks reflect the solved pose. Verify an attached prop against `landmarks["hand.R"].world`.

### FX sprites and slot colours

T-066 uses the library's `FX-SPRITE` (`builtin:sprite`), a unit quad centred on its pivot that faces the capture camera, roll included. Its placement `rotation` is ignored, and `scale` `[w, h, 1]` is its size in metres. Set the `color` slot to a PNG path for an alpha-blended texture, or to `#RRGGBB` for a flat colour. Mask and depth passes, and therefore `frame_report` and cel outlines, count only texels with alpha >= 0.5. A missing texture fails the capture. The next capture reloads it.

A sprite is an ordinary placement: undo, groups, cut `visible` overrides and sockets apply. Show a muzzle flash in one cut only by hiding it in the base and showing it at that cut's anchor:

```json
{ "tool": "add_placement", "args": { "id": "fx_1", "asset_id": "FX-SPRITE", "transform": { "pos": [0, 1.2, 0], "scale": [0.4, 0.4, 1] }, "material_overrides": { "color": "fx/muzzle.png" } } }
{ "tool": "update_placement", "args": { "id": "agent", "sockets": [{ "joint": "hand.R", "placementId": "fx_1", "offsetM": [0, 0.15, 0] }] } }
{ "tool": "update_placement", "args": { "id": "fx_1", "visible": false } }
{ "tool": "set_cut_override", "args": { "id": "shot_3", "placement_id": "fx_1", "visible": true } }
```

A socket places a sprite on the joint, and the camera still sets its orientation. Captures face the capture camera. The live viewport turns sprites to the orbit view every frame.

B-021: a `#RRGGBB` value on a glTF material slot that has a texture **replaces** the texture with that flat colour. It does not tint the texture. A file path sets the texture on a white base. Slots you do not edit keep their original materials.

### Recommended MCP blocking & VLM self-critique workflow

Per [S-017](spikes/013-pose.md#s-017-decision-keypoint-posecamera-math-vs-native-mcp-blocking-2026-12-19), use Ragatta's native blocking and framing tools rather than external 2D/3D keypoint detectors for pose/camera math:

1. **Base pose:** Select a reusable semantic `NamedPose` (from the asset's library poses, `assets/poses/*.json` retargeted to a calibrated rig via `spikes/s013-pose-retarget/retarget.py`, or `upsert_pose` for scene-local adjustments; add `pose_variation` for crowds).
2. **Props & contacts:** Attach hand or body props via `sockets` so props track the evaluated joint automatically.
3. **Body direction:** Set root facing with `face_placement` (`point`, `target_placement_id`, or `camera`) instead of hand-computing yaw.
4. **Gaze & limb aim:** Direct head gaze with `look_at` and limb aim with `aim_at` in world space (`"placement:bone"` or `[x, y, z]`).
5. **Camera & distance math:** Solve camera position and framing with `frame_cut` (`targets` with `screen_u`/`screen_v`/`torso_height_frac`, `margin`, or `pov_placement_id`).
6. **Verify & iterate:** Inspect `frame_report` alongside `capture_still(overlay: true, overlay_placements: [...])` and refine via VLM visual self-critique.

## 3. Example AI Photo-Mode Loop (JSON)

```json
// 1. Agent places a rigged character from the library
{
  "tool": "add_placement",
  "arguments": {
    "id": "pl_hero_01",
    "asset_id": "CHAR-HERO",
    "transform": { "pos": [-2.6, 0.0, -1.6], "rot": [0.0, -0.35, 0.0], "scale": [1.0, 1.0, 1.0] },
    "pose_or_anim": "seated_chin_on_right_palm"
  }
}

// 2. Agent moves the Photo-Mode camera to an 85mm telephoto framing
{
  "tool": "set_camera",
  "arguments": {
    "pos": [-2.42, 1.24, 3.05],
    "target": [-2.6, 1.18, -1.6],
    "focal_length_mm": 85,
    "roll_deg": 0,
    "render_pass": "cel"
  }
}

// 3. Agent snaps a deterministic 1672x941 photo
{
  "tool": "capture_photo",
  "arguments": {
    "width": 1672,
    "height": 941,
    "out_path": "cut04-photo.png"
  }
}
```

### Canonical Rig & Motion (M-008)

| MCP tool | REST endpoint | Purpose |
|---|---|---|
| `generate_rig_profile` | `POST /api/v1/assets/{id}/rig-profile` | Auto-generate canonical `RigProfile` from glTF rest pose and available joint mappings |
| `check_canonical_fk` | `POST /api/v1/rig/fk-check` | Independent FK direction check against canonical pose or clip |
| `upsert_canonical_pose` | `PUT /api/v1/canonical/poses/{id}` | Create/update reusable canonical pose (quaternion or S-013 Euler JSON) |
| `import_canonical_clip` | `POST /api/v1/canonical/clips/import` | Import glTF animation into reusable canonical clip |
| `rebake_character` | `POST /api/v1/assets/{id}/rebake` | Proportion-rebake profiled character & skinned garments (`BlobStore` cached) |
| `set_placement_asset` | `PUT /api/v1/placements/{id}/asset` | Switch a placement to another library asset (e.g. a rebaked character) |

## Character identities and v2 migration

Use `cargo run -p ragatta-cli -- upgrade --library old-library.json --scene old-scene.json --out-dir upgraded` with a fresh directory. The scene is optional. Keep the original files and source models for rollback. Older readers may reject v2 documents. A v2 library contains `schemaVersion`, `assets` and `characters`. A v1 asset array still loads. Supply the source rig during upgrade to resolve legacy names and Euler angles.

| MCP | REST under /api/v1 | Body |
| --- | --- | --- |
| list_characters | GET /characters | none |
| upsert_character | PUT /characters | `{"id":"guest","assetId":"TEST-CESIUMMAN"}` |
| set_placement_character | PUT /placements/partner/character | `{"character_id":"guest"}` |

For MCP assignment include `"id":"partner"`. Pass null for character_id to detach. Add a character to the library's characters array to share it across scenes. Upsert replaces the complete local definition in characterOverrides and shadows the same library ID. Definitions can include proportions, morphWeights and assemblyChoices. Use characterId alongside assetId in saved placements. Compiled geometry is derived on demand. Undo restores the previous binding or definition.

Named poses in v2 store XYZW quaternion deltas in `rotations` for canonical bones and `nodeRotations` for other nodes. The Euler authoring adapter still accepts `bone_overrides`. Upgraded poses keep the original XYZ angles in `eulerHints` for per-axis variation and compatibility responses while the angles still match the quaternion. Explicit `legacyMap` aliases and axis conventions take priority over inferred names. During upgrade, rig correction converts a local delta into the canonical rest frame. A missing source file can leave legacy mappings and angles unresolved. Restore the model and repeat the upgrade before removing v1 inputs.

Define vertex groups in the assembly, for example `"bodyRegions":{"chest":[{"mesh":0,"primitive":0,"vertices":[3,4,5]}]}`. Use `"hideRegions":["chest"]` on a skin or node variant. The selected variants contribute a union of hidden vertices per primitive. A triangle disappears when all three vertices belong to that union. Indices are zero-based and refer to the original body mesh. Strict session open checks the selected skin files before switching scenes.
