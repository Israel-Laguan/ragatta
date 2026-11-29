# Tool Proposal & Architectural Analysis — Ragatta

## 1. Executive Summary

**Ragatta** is a standalone, native Linux Rust **glTF Scene Compositor & Photo-Mode Studio** with an embedded **MCP + REST API** control plane for AI agents.

It is designed around two tightly coupled workflows sharing one asset runtime:
1. **Asset Studio (Import → Refine → Save):** Import `.glb` / `.gltf` models (including Three.js-exported models, Blender rigs, or CC0 mannequin packs) baked with skeletons, animations, and textures. Inspect joints/clips, save named static **poses**, define material/texture slots and optional bone-attached tags, and store each model once in an internal content-addressed **Asset Library**.
2. **Scene Compositor & Photo-Mode (Compose → Direct → Shoot):** Build scenes from lightweight `Placement` references to library assets, arrange lighting, organize **Cuts** (scene state keyframes over time), move an optical **Photo-Mode Camera** (`24mm`–`135mm`, orbit/fly/lookAt, roll) anywhere in the scene, and export deterministic still photos, multi-pass renders (PBR, 2-tone cel+outline, depth, semantic mask), contact sheets, and frame sequences—either interactively in the Linux desktop UI or programmatically via **MCP / REST API**.

---

## 2. Why Native Linux Rust (`Vulkan / wgpu`)

| Requirement | Browser / React / Electron / Tauri (Linux) | Native Linux Rust (`Bevy ECS` + `Vulkan / wgpu`) |
| :--- | :--- | :--- |
| **Memory & Performance** | V8 heap caps, GC pauses, Electron ~300–500 MB baseline, WebKitGTK weak WebGPU support on Linux. | Native binary, zero GC pauses, direct Vulkan memory management, fast glTF loading and GPU instancing. |
| **Linux System Resource Governance** | Blind to `/proc/meminfo`, Linux PSI, and real GPU VRAM heaps. | Dedicated `ragatta-sysmon` OS thread reads `/proc/meminfo`, Linux **PSI** (`/proc/pressure/*`), and Vulkan `VK_EXT_memory_budget` / DRM `sysfs` to degrade gracefully before OOM. |
| **Headless Photo Capture & AI Server** | Requires spawning headless Chromium / Playwright just to take a screenshot. | Native `ragatta-cli` and `ragatta-api` render offscreen directly on Vulkan (or Mesa Lavapipe in CI) with sub-second turnaround for AI tool calls. |

---

## 3. Core Architectural Pillars

1. **Dual-Mode Split (`Asset Studio` + `Scene Compositor`) over Shared Asset Runtime:**
   - Heavy glTF meshes, skeletons, animation clips, and textures live **once** in a SHA-256 content-addressed cache.
   - Scene manifests (`scene.json`) stay pure, small, and Git-diffable (`placements`, `cameras`, `lights`, `cuts`).
   - Instancing ladder: automatic GPU batching for static props $\to$ cloned skeletons for hero rigged dolls $\to$ GPU-skinned instancing for dense crowds.

2. **Authoritative `AppState` + Typed `Diff` + Pure `reconcile()`:**
   - Every mutation—whether from a UI gizmo, a Cut switch, or an **AI agent calling MCP/REST**—enters as a typed `Diff` through `reconcile(&AppState, Diff) -> (AppState, Vec<SideEffect>)`.
   - Unlocks deterministic Undo/Redo, atomic crash-safe checkpoints, and clean separation between logical scene state and derived Bevy ECS runtime handles.

3. **Photo-Mode Camera + Dual Evaluation Modes (`Interactive` vs. `Deterministic Capture`):**
   - **Interactive Mode:** Smooth async asset loading, particle crossfades, and responsive 60fps camera movement.
   - **Deterministic Capture Mode (`seek_and_settle`):** Blocks until required glTFs/textures are resident, resets PRNG seeds, steps fixed `1/24s` (or `1/60s`) simulation ticks to the target frame, moves the Photo-Mode camera to the exact `pos` / `target` / `focal_length_mm` / `roll_deg`, and renders a deterministic PNG/mask/depth buffer.

4. **AI Control Plane (`MCP + Local HTTP REST API`):**
   - Runs in-process (or headless daemon) wired directly into `ragatta-bus`:
     - **Reads** `AppState` snapshots (`list_assets`, `get_scene`, `list_cuts`, `get_camera`, `get_resource_status`).
     - **Mutates** via `Diff`s (`add_placement`, `set_pose`, `set_camera`, `switch_cut`, `set_material_override`).
     - **Shoots** via `capture_photo` (returns file path / base64 PNG immediately to the AI client).

5. **Linux Resource Monitor (`ragatta-sysmon`) + Watchdog + 3-Tier Recovery:**
   - Preventive `can_accept_diff()` checks block OOM-inducing spawns before GPU allocation.
   - `Normal` $\to$ `Soft` $\to$ `Hard` $\to$ `Emergency` policy ladder + `AtomicU64` heartbeat watchdog + `Soft Restart`, `Reload Checkpoint`, and `Full Reset`.

---

## 4. `Create3D` Extraction & Standalone Repo Strategy

[`rsasaki0109/Create3D`](https://github.com/rsasaki0109/Create3D) is dual-licensed (**MIT / Apache-2.0**) and uses the exact `SceneDB -> Diff/Ops -> Bevy ECS projection + egui + wgpu` pattern. Rather than forking its robotics/point-cloud monorepo, **clone it locally outside `ragatta/` (e.g. `../Create3D` or `/tmp/Create3D`) and extract surgically**:

| `Create3D` Module | Decision | Rationale |
| :--- | :--- | :--- |
| `c3d-scene-doc`, `c3d-scene-ops`, `c3d-asset-db`, `c3d-editor-core` + SceneDB $\leftrightarrow$ Bevy sync bridge | **Extract / Adapt** (with MIT/Apache-2.0 attribution) | Saves ~2–3 weeks: content-addressed SHA-256 asset storage, transactional ops + Undo/Redo, selection/commands, and derived Bevy ECS projection sync. |
| `c3d-urdf` (robotics), `c3d-asset-pointcloud`, `c3d-asset-gsplat`, collaboration/network crates | **Leave Behind** | Unneeded robotics/Gaussian-splat complexity and compile-time weight. |
| `c3d-rhi` & viewport renderer | **Inspect Before Deciding** | Verify support for stock `bevy_gltf` skeletal skinning & `bevy_animation`. If it bypasses Bevy's glTF animation pipeline, **skip `c3d-rhi`** and use stock Bevy (`bevy_gltf` + `bevy_animation` + `bevy_pbr` + `bevy_egui`). |
| `ragatta-sysmon`, `ragatta-api` (MCP/REST), `Cut`/`CutBeat`, Photo-Mode shaders & capture | **Build Custom** | Core Ragatta features: AI control plane, Linux PSI/VRAM governance, optical photo-mode camera, and multi-pass export. |

---

## 5. Phased Delivery Roadmap

### Phase 1 — Core glTF Studio, Photo-Mode Camera & AI API
- Cargo workspace: `ragatta-core`, `ragatta-bus`, `ragatta-sysmon`, `ragatta-runtime`, `ragatta-api`, `ragatta-app` (`bevy_egui` + `egui_dock`), `ragatta-cli`.
- **Asset Studio:** Import `.glb`/`.gltf` with rigs, animations, and textures; inspect clips; bake/save named static poses; store in internal library.
- **Scene Compositor:** Place/transform/clone assets, switch poses/animations, set optical Photo-Mode camera (`pos`, `target`, `focal_length_mm`, `roll_deg`), author `Cut`s (`start`/`end`).
- **Photo-Mode Capture:** Snap PNGs (PBR & 2-tone cel+outline modes, optional depth/mask) from UI, CLI, or **MCP / REST API**.

### Phase 2 — Scale, Material Overrides & Operational Resilience
- Shared Pose/Animation Viewer embedded in Asset Studio & Scene Compositor.
- Per-placement & per-cut material/texture slot overrides + GPU-instanced crowds.
- Full `ResourceMonitor` degradation ladder (`Normal` / `Soft` / `Hard` / `Emergency`), `can_accept_diff()`, OS-thread Watchdog, and 3-tier Recovery.
- Contact sheet & multi-cut sequence export.

### Phase 3 — Multi-System Beats, Particles & Production Polish
- Timed `CutBeat` tracks (`frame: 0, 4, 10...`) coordinating lighting, camera shake, path/traffic motion, and GPU particles (`bevy_hanabi` + seeded deterministic capture).
- Optional `ragatta-gpui` shell if Zed-style UI chrome is desired alongside `egui`.
