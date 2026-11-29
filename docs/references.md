# Open-Source References & Rust / glTF Ecosystem Analysis — Ragatta

This catalog summarizes the open-source repositories, native Rust crates, and asset workflows evaluated for **Ragatta**.

---

## 1. Deep Architectural References

| Repository | Stack & Status | Strongest Patterns to Borrow | Limitations / What to Skip |
| :--- | :--- | :--- | :--- |
| [**rsasaki0109/Create3D**](https://github.com/rsasaki0109/Create3D) | **Rust** · SceneDB + **Bevy ECS** + **egui** + **wgpu** *(MIT / Apache-2.0)* | **Closest direct Rust blueprint.** Authoritative `SceneDB` (`c3d-scene-doc`) mutated via typed transactions (`c3d-scene-ops`), Bevy ECS as derived projection, SHA-256 blobs (`c3d-asset-db`), editor core (`c3d-editor-core`). **Extraction plan:** clone outside `ragatta/`, audit `c3d-rhi` glTF-skinning support, extract DB/Ops/Sync crates with attribution; leave `c3d-urdf`, `c3d-asset-pointcloud`, and `c3d-asset-gsplat` behind. | Robotics/point-cloud focus; no Photo-Mode Cut timeline, MCP/REST API, or Linux PSI emergency freeze. |
| [**vibe-stack/super-terrain**](https://github.com/vibe-stack/super-terrain) | TS · R3F + WebGPU + Workers | `FrameBudgetScheduler`, bounded LRU GPU residency, revisioned async swaps, telemetry HUD. Port these algorithms into `ragatta-sysmon` + `ragatta-runtime`. | Browser-bound; terrain-specific. |
| [**pascalorg/editor**](https://github.com/pascalorg/editor) | TS · R3F + WebGPU + Zustand + Zundo | Clean `core` / `viewer` / `editor` boundaries, dirty-node reactive updates, AI/MCP tool patterns. | Browser-bound; AECO/BIM-oriented. |
| [**awplanets/awplanet**](https://github.com/awplanets/awplanet) | TS · React + Three.js + Electron *(non-commercial)* | Director camera modes & storyboard Cut timeline UX intuition. | Electron overhead; non-commercial license (study UX only). |

---

## 2. Native Linux Rust Crate Stack

| Layer | Crates | Role in Ragatta |
| :--- | :--- | :--- |
| **Core State & Schemas** | `serde`, `serde_json`, `sha2`, `thiserror` | `AppState`, `Diff`, `reconcile()`, `scene.json` manifests, content-addressed asset IDs. |
| **3D Runtime (Vulkan / `wgpu`)** | `bevy` (`bevy_gltf`, `bevy_animation`, `bevy_pbr`, `bevy_picking`, `bevy_render`), `wgpu` | Native Linux Vulkan rendering, glTF/GLB rigged meshes, baked animations & textures, Photo-Mode camera FOV, Cel/Depth/Mask passes (depth via distance fog, cel composed on the CPU; no custom WGSL yet), offscreen PNG capture. |
| **Gizmos & Camera** | `transform-gizmo-bevy`, `bevy_panorbit_camera` | Interactive 3D placement gizmos & free-fly/orbit Photo-Mode camera controls. |
| **AI Control Plane** | `rmcp` (or lightweight JSON-RPC stdio/SSE MCP), `axum`, `tokio` | Exposes `ragatta-bus` & `CaptureEngine` to AI agents via MCP and local HTTP REST. |
| **Primary Linux UI** | `bevy_egui` + `egui_dock` | Zero-copy native Vulkan UI (Asset Studio, Scene Compositor, Pose Viewer, Cut Timeline, Resource HUD). |
| **Linux Telemetry** | `/proc/meminfo`, `/proc/pressure/*` (PSI), `sysinfo`, `wgpu`/`ash` (`VK_EXT_memory_budget`) | Dedicated OS thread monitoring RAM, PSI stalls, VRAM, and `AtomicU64` frame heartbeat. |

---

## 3. glTF & Three.js Model Interoperability

- **Three.js Models:** Export Three.js scenes/meshes via `GLTFExporter` to `.glb` (preserving hierarchy, PBR textures, and morph/skin data) and import directly into Ragatta's Asset Studio.
- **Rigged Dolls & Baked Poses:**
  - **Quaternius Universal Animation Library (CC0):** Free low-poly rigged mannequins + clip library in `.glb`.
  - **Mixamo + Blender → `.glb`:** Author or retarget custom poses, bake as named 1-frame clips or multi-frame animations, and import once into Ragatta's library.
