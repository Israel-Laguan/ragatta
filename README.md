# Ragatta

Ragatta implementation through M-009 is complete. Development of the shot editor continues in [Il Teatrino](https://github.com/Israel-Laguan/il_teatrino), a [Jackdaw](https://github.com/jbuehler23/jackdaw) extension. See the [closeout and editor decision](docs/jackdaw-closeout.md) and the [tracker](tracker/BOARD.md).

**Ragatta** is a native Linux Rust **glTF Scene Compositor & Photo-Mode Studio** built for assembling 3D scenes from reusable rigged/textured glTF models, framing them with a free-moving optical camera across multiple **Cuts**, capturing deterministic photo-mode renders, and exposing an **MCP + REST API** so AI agents can drive scene composition and photography programmatically.

## Core Goals

1. **glTF-First Asset Library (`Asset Studio`):** Import `.glb` / `.gltf` models (including Three.js-exported scenes, Quaternius/Mixamo rigs, or Blender assets) baked with skeletons, animations, and textures. Inspect and refine named poses, animation clips, and material slots once in an internal content-addressed library.
2. **Scene Composition & Cuts (`Scene Compositor`):** Compose scenes by placing lightweight references (`Placement`) to library assets—never duplicating heavy meshes—and organize shots as **Cuts** (camera + placement transforms + poses + lighting over time).
3. **Photo-Mode Camera & Deterministic Capture:** Move an optical camera (`24mm`–`135mm`, orbit/fly/lookAt, roll/Dutch tilt) anywhere in the scene and snap deterministic photo-mode images (`PNG`, depth/mask passes, cel/PBR modes, contact sheets, and 24fps sequences).
4. **AI-Controllable via MCP & REST API:** Expose the studio's typed `Diff` & query bus over **Model Context Protocol (MCP)** and a **local HTTP REST API**, allowing AI agents to inspect library assets, place/pose characters, position the camera, switch cuts, and take photos.
5. **Native Linux Performance & Resource Governance:** Built in Rust (`Bevy ECS` derived projection + `Vulkan / wgpu` + `egui_dock`) with a dedicated Linux OS telemetry thread (`/proc/meminfo`, Linux PSI, Vulkan/DRM VRAM) for graceful degradation and crash-safe checkpoints.

## Quickstart (Milestone 1)

```bash
cargo test --workspace                       # core, bus, sysmon unit tests + CLI/API smoke tests

# Photo of the example manifest, CUT-02, with the camera moved to 85mm (--software = llvmpipe, byte-identical anywhere)
cargo run -p ragatta-cli -- photo --scene docs/schemas/scene-manifest.example.json \
  --cut CUT-02 --pos=-2.42,1.24,3.05 --focal 85 --pass pbr --software --out renders/cut02.png

cargo run -p ragatta-api -- --rest 127.0.0.1:7878 --scene docs/schemas/scene-manifest.example.json   # REST
cargo run -p ragatta-api -- --mcp-stdio --scene docs/schemas/scene-manifest.example.json            # MCP
cargo run -p ragatta-app -- --scene docs/schemas/scene-manifest.example.json                        # desktop app
```

The library lives in `assets/library.json`. Render passes: `pbr`, `mask`, `depth` (16-bit grey PNG, near white, linear over 30 m) and `cel` (two-tone shade + outline, composed on the CPU from the pbr, depth and mask renders: about 1.5x the time of `pbr` on llvmpipe, about the same on an Intel iGPU).

**Models the example needs.** `/input` is gitignored, so a clean checkout does not have them:
- `input/source/HumanModels.glb`: the two student characters (Sketchfab "Human Models Set - Male/Female (Rigged)" by lzyassoul, CC Attribution).
- `input/sketchfab/LowPoly-Stylized-Classroom-35762c5a/scene.gltf`: the classroom, CC Attribution. Fetch it with `python3 tools/sketchfab/sketchfab_dl.py https://sketchfab.com/3d-models/lowpoly-stylized-classroom-35762c5a787e40c8b1daae410c1429de` (needs a personal Sketchfab API token, see [tools/sketchfab/README.md](tools/sketchfab/README.md)).

Without them, use the self-contained fixture scene (two CC-BY test figures committed under `assets/test/`, see its `ATTRIBUTION.md`):

```bash
cargo run -p ragatta-cli -- photo --library assets/test/test-library.json --scene assets/test/scene.json \
  --pass cel --software --out renders/fixture.png
```

All cuts in one process (warm renderer): `ragatta-cli cuts --scene <manifest> --pass pbr --pass mask --out-dir renders/all --software`; arbitrary job lists: `ragatta-cli batch jobs.txt`.

Frame sequences: `ragatta-cli sequence --scene <manifest> --cut CUT-01 --pass cel --out-dir renders/seq --software` renders every frame of a cut, linearly interpolated between its start and end anchors (frame 0 is the start anchor, the last frame the end anchor), as `<CUT>-<frame, 5 digits>-<pass>.png`; `--from`/`--to` pick a range. The same is available as `render_sequence` over REST and MCP.

For a single evaluated frame without switching cuts, call [`capture_still`](docs/ai-api.md#single-image-captures) over REST or MCP with `cut_id` and optional `frame` or `anchor`. Omit both selectors to capture the start frame. MCP includes a PNG preview up to 512 pixels across the longest edge for this tool and `capture_photo`. Set `path_only` to `true` for metadata alone.

## Documentation Index
[Storyboard authoring and pose research](docs/spikes/014-authoring.md)

| Document | Contents |
| --- | --- |
| [docs/proposal.md](docs/proposal.md) | Vision, native Linux Rust rationale, `Create3D` extraction plan, and phased roadmap. |
| [docs/architecture.md](docs/architecture.md) | Cargo workspace (`ragatta-core`, `ragatta-bus`, `ragatta-sysmon`, `ragatta-runtime`, `ragatta-api`, `ragatta-app`, `ragatta-cli`), `State + Diff + reconcile()`, Runtime Directors, and Linux PSI/VRAM governance. |
| [docs/app.md](docs/app.md) | The desktop app: layout, panels, viewport controls and limits. |
| [docs/jackdaw-closeout.md](docs/jackdaw-closeout.md) | Why the follow-on editor uses Jackdaw, evidence, tradeoffs and the boundary with Ragatta. |
| [docs/ai-api.md](docs/ai-api.md) | **MCP Tools & Local REST API** specification for AI-driven scene composition, camera movement, and photo-mode capture. |
| [docs/references.md](docs/references.md) | Evaluated Rust & 3D ecosystem references (`Create3D`, `super-terrain`, `Pascal`, `awplanet`, Bevy/wgpu/MCP crates). |
| [docs/schemas/scene-manifest.example.json](docs/schemas/scene-manifest.example.json) | Example Ragatta scene manifest demonstrating library placements, optical cameras, cuts, and photo-mode capture settings. |
| [docs/spikes/001-renderer-alternatives.md](docs/spikes/001-renderer-alternatives.md) | Spike: Bevy vs. alternative renderers, with a recommendation and a prototype plan. |
| [tracker/BOARD.md](tracker/BOARD.md) | Internal tracker board for milestones, features, tasks, bugs and spikes. Edit via `python3 tracker/tracker.py` (`list`, `add`, `move`, `note`, `show`). |

## Disk hygiene

Never delete `./target`. Spike/scratch `target/` dirs go when their spike is Done: `tools/clean-targets.sh` (dry run) or `--yes`. Check `df -h /` before each build.
