# Ragatta desktop app (`ragatta-app`)

A native Linux window over the same state, Diffs and renderer as the CLI and the MCP/REST API.

```bash
cargo run -p ragatta-app -- --scene docs/schemas/scene-manifest.example.json
# options: --library assets/library.json (default; repeat to combine libraries, a duplicate id is an error) --blob-dir .ragatta/blobs (default, shared with ragatta-api)
#          --sessions-dir .ragatta/sessions (default, shared with ragatta-api) --session <name> (open a saved session; not with --scene)
```

Building it needs the Wayland client headers (`wayland-sys` asks pkg-config for `wayland-client` even though the library is loaded at runtime): `sudo apt-get install libwayland-dev` on Debian/Ubuntu. X11 needs no extra packages.

Every edit goes through `ragatta-bus` as a `Diff`: the same resource policy, validation, log and undo history as an AI agent's edits. Panels that edit an asset, placement, light or cut work on a draft; **Apply** sends one Diff (one undo step), **Revert** drops the draft.

Clean drafts follow edits and undo. A rejected edit leaves your work in place. If another process reloads the same session and changes the item you were editing, the Inspector or Cuts tab flags the draft as stale. **Revert** loads the latest values. **Reapply** sends your draft through validation again and can replace outside changes. If the item was removed, discard the draft or undo the removal first. Opening a scene explicitly resets scene and cut selections, even for the same scene ID.

The Photo tab tracks capture progress even while hidden. You can continue editing while a capture renders its submitted snapshot. The next capture becomes available when the worker finishes or reports a failure.

## Layout

| Tab | What it does |
| --- | --- |
| **Viewport** | The live scene (the capture engine's projection, PBR). HUD: camera and target coordinates, focal length (and zoom vs 50 mm), field of view, distance to the target, the ground point under the cursor; toggles for the world axes (with an origin marker), a one-metre ground grid and the loader blur: the axes and grid are depth-tested Bevy gizmos (hidden behind geometry), all three on by default and session only. While a scene loads the viewport is blurred and dimmed behind the overlay; edits are blocked until it settles. Selected placements get an orange bounding box (gizmo, bind-pose mesh bounds). **Ctrl+D** clones the selected placements (the outliner Clone button) as one undo step. |
| **Library** | Import a `.glb`/`.gltf` (path + kind), filter, select an asset. |
| **Outliner** | Groups (a tree: each group with its placements), placements and lights. Click selects; **Ctrl+click** toggles, **Shift+click** selects a range. **Add** from the library, **Clone**, **Group** (the selected placements, at their centre), **Ungroup**, **Delete** (button or the Delete key); **Clone** and **Group** act on the selected placements and **Ungroup** on selected groups and grouped placements (other rows are skipped), **Delete** on every selected item; each is one undo step (**Add** makes one new placement). Deleting a group asks whether to delete its contents or ungroup them (they keep their world position). Eye boxes hide a placement or a whole group. |
| **Inspector** | The last thing picked: an asset (name, kind, unit scale, material slots, poses, bone tags; a placement draws the tags its `activeTags` lists as flat marker shapes on their bones, sized in metres, not in the mask pass), a placement (transform, pose/clip and clip time for a clip or unfrozen clip pose, negative times seek back, material overrides) or a light (kind, colour, intensity, position, target, shadows) or a group (name, transform, visible; its members move with it). With several placements selected it edits them together: each field shows the shared value or *mixed*, **Apply to all** sets the edited fields on every one, and **Move by** offsets them all by the same amount. |
| **Cuts** | Switch the view to a cut's start/end, add/duplicate/remove/edit cuts (**Duplicate cut** copies anchors, beats and clip samples and orders the copy last), save the current camera into an anchor, a frame timeline of the cut's beats and a JSON beat editor (any beat kind). |
| **Photo** | Focal length (presets 24-135 mm) and roll, render pass, output size and folder; **Capture photo** (current view), **Export sequence** (every frame of a cut), **Contact sheet** (start and end of every cut + `contact-sheet.png/.html`). Captures run on the headless capture engine in the background with a progress bar; file names match the CLI. |

The menu bar includes **File > Sessions**, **Recovery**, the scene path, **Open**, **Save**, **Undo** and **Redo**.

## Pressure and recovery

The viewport shows **Normal**, **Soft**, **Hard** or **Emergency** pressure. Hover over a disabled import, placement edit, clone or scene load to see the reason. Even under Emergency pressure you can still delete objects, undo and save.

If the interface stalls for more than 2.5 seconds (10 seconds during capture or pipeline warm-up), the watchdog tries to save the last settled state to `.ragatta/checkpoint.json`. When the interface responds again, a dismissible notice reports whether the write succeeded. You can also use **Recovery** after restarting the app.

- **Soft restart** rebuilds the viewport from the current state. It keeps drafts, history and the current session.
- **Reload session** reads the attached session from disk without first saving pending edits. Undo brings back the previous state and detaches the session.
- **Restore checkpoint** restores the saved application state in one undo step. It leaves session files untouched until a normal save or autosave. **Matching scene IDs keep autosave attached, even if the checkpoint came from a different session name.** A different ID detaches the session and clears the scene path.

## Sessions

A session is a scene manifest `<name>.json` in the sessions directory (`--sessions-dir`, default `.ragatta/sessions/`, the same folder `ragatta-api` uses). **File > Sessions** has a name field and **New** (a blank scene, written to disk and opened), **Save** (the active scene to the typed name, or to the current session when the field is empty), **Duplicate** (the current session to the typed name, not opened) and a list of saved sessions: click one to open it. Opening and creating are one `LoadScene` Diff through the bus, so they are undoable like any edit. **New**, **Duplicate** and **Save** as another name never replace an existing session; only saving over the current session does. Names are 1-64 characters from `A-Z a-z 0-9 _ -`. The current session is autosaved about 1 s after the last change to its scene, and reloaded (one undoable `LoadScene`) when another process changes its file while the scene has no unsaved edits; if an autosave would overwrite such a change, the outside version is kept as `<name>.conflict-<unix ms>.json` (last writer wins). Opening a scene by path with **Open** stops syncing the session. Undoing the opening load or latest external reload also stops syncing and preserves the file on disk. Switching sessions and quitting first save pending edits. Limit: the file's mtime is polled at 2 Hz, so two writes inside one mtime tick can be missed.

The selected cut is saved with the scene. Reopening restores it when it still exists; if the selection is absent or stale, the first cut by `order` is selected.

## Groups

A group is one level deep: it holds placements, not other groups. A member's own transform is local to the group, so moving the group moves it; cut-anchor overrides and `placement_path` beats are local too. Joining or leaving a group keeps a placement's world position. The same Diffs are in the REST/MCP API (`upsert_group`, `remove_group`, `remove_placements`, see [ai-api.md](ai-api.md)).

## Tests

The panels are driven without a window or GPU by `egui_kittest` (`crates/ragatta-app/tests/panels.rs`, `sessions.rs`): clicks on the real widgets, then assertions on the `AppState` the bus ends up with. `cargo test -p ragatta-app`.

## Controls

| Input (cursor over the viewport) | Action |
| --- | --- |
| Left drag | Orbit around the target |
| Right or middle drag | Pan |
| Wheel | Dolly towards / away from the target |
| W A S D, Q E (Shift: faster) | Fly |
| Ctrl+Z / Ctrl+Shift+Z / Ctrl+S | Undo / Redo / Save |

Camera moves are not recorded one by one: they are committed as a single step just before the next edit, so Undo walks back the edit first and then the camera move. Focal length and roll from the Photo tab behave the same way.

## Limits

- The viewport always shows the PBR pass; the selected pass applies to captures.
- Per-cut placement overrides (a cut anchor's own transforms and clip samples) are not editable in the UI yet; the Inspector edits the base placement. Use `set_cut_override` through MCP or REST.
- Gizmos and the loader blur exist only in the app: headless captures never see them. The blur is a 9x9 box blur whose radius follows the loader fade; see `viewport_helpers.rs`.

## Editing a cast

Drop a model file into the window to start import. The library generates point previews from mesh vertices in the background. Choose an identity in the placement inspector. Scene character edits shadow shared library definitions. Use the viewport axis handles to move, rotate or scale a selection and release to commit the edit. For precise arrangements use grid snapping and axis alignment. Scene templates provide starting layouts.
