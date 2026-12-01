# Ragatta desktop app (`ragatta-app`)

A native Linux window over the same state, Diffs and renderer as the CLI and the MCP/REST API.

```bash
cargo run -p ragatta-app -- --scene docs/schemas/scene-manifest.example.json
# options: --library assets/library.json (default) --blob-dir .ragatta/blobs (default, shared with ragatta-api)
```

Building it needs the Wayland client headers (`wayland-sys` asks pkg-config for `wayland-client` even though the library is loaded at runtime): `sudo apt-get install libwayland-dev` on Debian/Ubuntu. X11 needs no extra packages.

Every edit goes through `ragatta-bus` as a `Diff`: the same resource policy, validation, log and undo history as an AI agent's edits. Panels that edit an asset, placement, light or cut work on a draft; **Apply** sends one Diff (one undo step), **Revert** drops the draft.

## Layout

| Tab | What it does |
| --- | --- |
| **Viewport** | The live scene (the capture engine's projection, PBR). HUD: camera and target coordinates, focal length (and zoom vs 50 mm), field of view, distance to the target, the ground point under the cursor; toggleable world origin and axes. A dimmed loader covers it while a scene loads; edits are blocked until it settles. |
| **Library** | Import a `.glb`/`.gltf` (path + kind), filter, select an asset. |
| **Outliner** | Placements (visibility, add from the library, clone, remove) and lights (add, remove). |
| **Inspector** | The last thing picked: an asset (name, kind, unit scale, material slots, poses, bone tags), a placement (transform, pose/clip and clip time, material overrides) or a light (kind, colour, intensity, position, target, shadows). |
| **Cuts** | Switch the view to a cut's start/end, add/remove/edit cuts, save the current camera into an anchor, a frame timeline of the cut's beats and a JSON beat editor (any beat kind). |
| **Photo** | Focal length (presets 24-135 mm) and roll, render pass, output size and folder; **Capture photo** (current view), **Export sequence** (every frame of a cut), **Contact sheet** (start and end of every cut + `contact-sheet.png/.html`). Captures run on the headless capture engine in the background with a progress bar; file names match the CLI. |

Menu bar: scene path, **Open**, **Save** (writes the manifest), **Undo**, **Redo**.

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
- Per-cut placement overrides (a cut anchor's own transforms) are not editable in the UI yet; the Inspector edits the base placement.
- The origin/axes are drawn over the scene (not hidden behind geometry), and the loader dims instead of blurring: see tracker T-043.
