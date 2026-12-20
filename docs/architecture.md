# Technical Architecture — Ragatta (Native Linux Rust)

This document specifies the native Linux Rust architecture for **Ragatta**, unifying:
- **Authoritative SceneDB + Typed `Diff` + Pure `reconcile()`** (modeled on `Create3D`),
- **Dual-Mode Studio (`Asset Studio` + `Scene Compositor`) over a Shared Content-Addressed glTF Runtime**,
- **Photo-Mode Optical Camera & Multi-Pass Offscreen Capture** (PBR, 2-tone cel+outline, depth, semantic mask),
- **AI Control Plane (`ragatta-api`: MCP + Local HTTP REST API)** sharing the exact same `Diff` / query bus as the GUI,
- **Derived 3D Runtime Projection (`Bevy ECS / Vulkan wgpu`)** with Interactive vs. Deterministic Capture modes, and
- **First-Class Linux Resource Governance (`ragatta-sysmon`: `/proc/meminfo`, Linux PSI, Vulkan/DRM VRAM, Watchdog & 3-Tier Recovery)**.

---

## 1. Cargo Workspace & Crate Topology

```mermaid
flowchart TB
    subgraph CLIENTS["Frontends & AI Control Plane"]
        APP["ragatta-app\n(Native Linux UI: bevy_egui + egui_dock\nAsset Studio, Scene Compositor, Photo-Mode HUD)"]
        API["ragatta-api\n(MCP Server [stdio/SSE] + Local REST API [axum]\nAI Scene Control & Photo Capture)"]
        CLI["ragatta-cli\n(Headless Vulkan/Lavapipe Exporter\nBatch Photos, Contact Sheets, Sequences)"]
    end

    subgraph CORE["Zero-GPU Pure Rust Core (100% cargo-testable)"]
        CORE_C["ragatta-core\nAppState, AssetDef, SceneDoc, CutDef, CutBeat,\nDiff, SideEffect, pure reconcile(), Undo/Redo,\nResourcePolicy::can_accept_diff()"]
        BUS["ragatta-bus\nTyped Sync DiffBus + Async EventBus\nStructured Ring-Buffer Logger"]
        SYSMON["ragatta-sysmon (Linux Native OS Thread)\n/proc/meminfo, Linux PSI (/proc/pressure/*),\nVulkan VK_EXT_memory_budget / DRM sysfs,\nAtomicU64 Watchdog + Emergency Checkpoint"]
    end

    subgraph RUNTIME["Derived Continuous 3D Runtime (Native Vulkan / wgpu)"]
        RT["ragatta-runtime\nContent-Addressed glTF Residency Cache (LRU),\nBevy ECS Projection (glTF rigs, animations, textures),\nPhoto-Mode Camera + Cel/PBR/Depth/Mask Passes,\nRuntimeDirectors & Deterministic seek_and_settle()"]
    end

    APP --> BUS
    API --> BUS
    API --> RT
    CLI --> CORE_C
    CLI --> RT
    BUS --> SYSMON
    SYSMON -- "ResourceEvent / PressureLevel" --> BUS
    BUS -- "guarded Diff" --> CORE_C
    CORE_C -- "SideEffects" --> RT
    RT -- "Runtime Feedback Diffs & Events" --> BUS
    APP --> RT
```

### Core Architectural Invariants
1. **Zero Renderer Handles in `ragatta-core`:** `AppState` holds strictly `Serialize + Deserialize + Clone` Rust structs. Zero Bevy `Entity`, `Handle<Mesh>`, or `wgpu::Buffer` ever enters `AppState`.
2. **Bevy ECS Is Strictly a Derived Projection:** Bevy ECS never owns the authoritative document. **Soft Restart** can tear down and rebuild the entire Bevy world from `AppState` at any time.
3. **Single Source of Truth for glTF Geometry & Textures:** `AssetRuntime` caches each `.glb`/`.gltf` once by SHA-256 `content_hash`. Scenes store lightweight `Placement` records.
4. **GUI, CLI, and AI Use the Same Pipe:** `ragatta-app` (human) and `ragatta-api` (MCP/REST AI agent) dispatch identical `Diff`s through `ResourcePolicy` and `reconcile()`. The app's viewport incrementally updates the capture engine's projection (`ragatta_runtime::live`) in its own windowed Bevy world, and its photos go through a headless `CaptureEngine`, so what it shows and shoots matches the CLI and API (see [app.md](app.md)).

---

## 2. Authoritative Data Model (`crates/ragatta-core`)

```rust
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type AssetId = String;
pub type SceneId = String;
pub type PlacementId = String;
pub type CutId = String;
pub type Vec3Arr = [f32; 3];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Transform3D {
    pub pos: Vec3Arr,
    pub rot: Vec3Arr,   // Euler XYZ radians
    pub scale: Vec3Arr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoneTag {
    pub id: String,               // e.g. "left_wrist_marker", "collar_prop"
    pub bone_name: String,        // glTF skeleton bone or node name
    pub shape: String,            // "sphere" | "cube" (alias "box")
    pub color_hex: String,
    pub offset: Vec3Arr,
    pub scale: Vec3Arr,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum InstancingMode { CloneSkinned, InstancedStatic, InstancedSkinned }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryEstimate {
    pub geometry_bytes: u64,
    pub texture_bytes: u64,
    pub skinning_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedPose {
    pub id: String,
    pub label: String,
    /// A clip of the asset: its skeleton with `bone_overrides` layered on top. No `sample_time_sec`: the clip plays (the
    /// placement's `animTimeSec`, advancing through a cut unless a cut anchor sets its own `animTimeSec`, which then
    /// interpolates between the anchors); with it: frozen at that time.
    pub source_clip: Option<String>,
    pub sample_time_sec: Option<f32>,
    pub bone_overrides: BTreeMap<String, Vec3Arr>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetDef {
    pub id: AssetId,
    pub kind: AssetKind,          // Character | Environment | Prop | Vehicle
    pub name: String,
    pub source_uri: String,       // .glb / .gltf (including Three.js glTFExporter outputs)
    pub content_hash: String,     // SHA-256 for LRU residency cache
    pub instancing_mode: InstancingMode,
    pub memory_estimate: MemoryEstimate,
    pub bounds: Option<Bounds3>,  // transformed glTF POSITION bounds, when accessor metadata exists
    pub nodes: Vec<AssetNode>,    // selectable named nodes and their mesh/armature relationships
    pub clip_durations_sec: BTreeMap<String, f32>,
    pub forward_axis: Option<Vec3Arr>, // not standardized by glTF; absent unless explicitly known
    pub material_slots: BTreeMap<String, String>, // slot -> default color hex or texture URI
    pub poses: BTreeMap<String, NamedPose>,
    pub clips: Vec<String>,
    pub bone_tags: Vec<BoneTag>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AssetKind { Character, Environment, Prop, Vehicle }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Placement {
    pub id: PlacementId,
    pub asset_id: AssetId,
    pub name: String,
    pub transform: Transform3D,
    pub pose_or_anim: Option<String>,
    pub anim_time_sec: Option<f32>,
    pub visible: bool,
    pub material_overrides: BTreeMap<String, String>,
    /// Ids of the asset's bone tags to draw (B-018): a flat `sphere` or `cube` on the tag's bone, sized by `scale` in metres.
    pub active_tags: Vec<String>,
    pub group: Option<GroupId>,   // one level deep; `transform` is then local to the group
    pub pose_variation: Option<PoseVariation>, // T-063: { seed, maxDeg, joints }, added to the group's, keyed by placement id
}

/// `SceneDoc.groups: BTreeMap<GroupId, GroupDef>` (GroupId = String).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GroupDef {
    pub id: GroupId,
    pub name: String,
    pub transform: Transform3D,   // applied to every member; non-zero scale (|s| >= 1e-6)
    pub visible: bool,            // false hides every member
    pub pose_variation: Option<PoseVariation>, // per-member seeded joint offsets
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraDef {
    pub id: String,
    pub name: String,
    pub pos: Vec3Arr,
    pub target: Vec3Arr,
    pub roll_deg: f32,
    pub focal_length_mm: f32,     // e.g. 24, 35, 50, 85, 100, 135mm
    pub sensor_height_mm: f32,    // 24.0mm full-frame reference -> exact vertical FOV
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CutAnchor {
    pub camera: CameraDef,
    pub placements: BTreeMap<PlacementId, PlacementOverride>,
    pub lights: BTreeMap<String, LightOverride>, // optional intensity and colorHex per scene light, before beats
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CutDef {
    pub id: CutId,
    pub order: u32,
    pub name: String,
    pub duration_frames: u32,
    pub deterministic_seed: u64,
    pub start: CutAnchor,
    pub end: CutAnchor,
    pub beats: Vec<CutBeat>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum RenderPassMode { PbrLit, CelOutline, Depth, SemanticMask }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppState {
    pub schema_version: u32,
    pub mode: StudioMode,         // AssetStudio | SceneCompositor
    pub library: BTreeMap<AssetId, AssetDef>,
    pub scenes: BTreeMap<SceneId, SceneDoc>,
    pub active_scene_id: Option<SceneId>,
    pub active_cut_id: Option<CutId>,
    pub active_camera: CameraDef, // Live Photo-Mode camera (free-move or synced to Cut)
    pub render_pass: RenderPassMode,
}
```

`SceneDoc.selected_cut_id` (serialized as `selectedCutId`) records the selected cut when a session is saved. Loading restores it when it still exists; otherwise the first cut by `order` is selected.

`SceneDoc.actions` (`actions`: action id → ordered `placement_path` beats, T-061) holds shared actions. A cut's `action_ref` beat plays one on the cut's own timing (`sourceStartFrame + frame - startFrame`); scenes without actions omit the field, so older manifests load and save unchanged.

`SceneDoc.pose_overrides` (`poseOverrides`: asset id → pose id → `NamedPose`, T-065) holds the scene's own poses. A placement's `pose_or_anim` resolves to the scene pose first, then the library pose, so pose edits travel with the session file and the library is never written. Loading validates each scene pose against its asset like a library pose; poses of a missing asset are kept.

---

## 3. Transactional `Diff`, Pure `reconcile()`, & `SideEffect`s

Every mutation (from UI, CLI, or AI MCP/REST) enters as a `Diff`:

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Diff {
    // Asset Studio
    ImportAsset { asset: AssetDef },
    UpsertPose { asset_id: AssetId, pose: NamedPose }, // T-065: into the active scene's poseOverrides, not the library
    UpsertBoneTag { asset_id: AssetId, tag: BoneTag },

    // Scene Compositor
    LoadScene { scene: SceneDoc },
    AddPlacement { scene_id: SceneId, placement: Placement },
    RemovePlacement { scene_id: SceneId, placement_id: PlacementId },
    UpdateTransform { scene_id: SceneId, placement_id: PlacementId, transform: Transform3D },
    SetPose { scene_id: SceneId, placement_id: PlacementId, pose_or_anim: String, anim_time_sec: Option<f32> },
    SetPoseVariation { scene_id: SceneId, placement_id: PlacementId, variation: Option<PoseVariation> },
    SetMaterialOverride { scene_id: SceneId, placement_id: PlacementId, slot: String, value: String },
    // Groups: one level deep; a member's transform is local to its group. Joining/leaving keeps the world transform.
    UpsertGroup { scene_id: SceneId, group: GroupDef },
    RemoveGroup { scene_id: SceneId, group_id: GroupId, delete_members: bool },
    SetPlacementGroup { scene_id: SceneId, placement_id: PlacementId, group_id: Option<GroupId> },
    // Shared actions (T-061): placement_path lists that cuts play through action_ref beats. Removing one leaves its refs dormant.
    UpsertAction { scene_id: SceneId, action_id: String, beats: Vec<CutBeat> },
    RemoveAction { scene_id: SceneId, action_id: String },
    // Several Diffs as one: all or nothing, one undo step, effects concatenated. Must be non-empty and must not contain Undo/Redo. The resource policy estimates its members.
    Batch { diffs: Vec<Diff> },

    // Photo-Mode Camera & Cuts
    SetActiveCamera { camera: CameraDef },
    SwitchCut { cut_id: CutId, anchor: CutAnchorMode, hard_cut: bool },
    SaveCameraToCut { cut_id: CutId, anchor: CutAnchorMode },
    SetCutCamera { cut_id: CutId, anchor: CutAnchorMode, camera: CameraDef },
    SetRenderPass { pass: RenderPassMode },

    // Async Runtime Feedback & Recovery
    RequestParticleChange { scene_id: SceneId, particle_id: String, config: ParticleConfig },
    ParticleTransitionProgress { particle_id: String, status: ParticleStatus, blend: f32 },
    ParticleTransitionFinished { particle_id: String },
    Undo,
    Redo,
    RestoreCheckpoint { snapshot: Box<AppState> },
}
```

---

## 4. Runtime Directors vs. Deterministic Photo-Mode Capture

Continuous subsystems (`AnimationDirector`, `ParticleDirector`, `LightingDirector`, `CameraDirector`) implement both:
1. **`tick_interactive(dt_sec, state, budget) -> Vec<Diff>`:** Smooth async glTF loading, double-buffered particle crossfading (`8–20` frames), and non-blocking UI updates.
2. **`seek_and_settle(cut, frame_index, state) -> Result<(), RuntimeError>`:** Waits for required glTF/texture residency, resets PRNG to `cut.deterministic_seed`, steps fixed-timestep simulation to `frame_index`, positions the Photo-Mode camera, and renders deterministic `PNG` outputs (`PbrLit`, `CelOutline`, `Depth`, `SemanticMask`).

---

## 5. Native Linux Resource Governance & Safety Net (`crates/paragate-sysmon` → `ragatta-sysmon`)

- **Real Linux Kernel & GPU Telemetry Thread (`2 Hz`):**
  - `/proc/meminfo` + `/proc/self/statm` (OS RAM & process RSS)
  - Linux PSI `/proc/pressure/memory` & `/proc/pressure/cpu` (`some avg10`, `full avg10`)
  - Vulkan `VK_EXT_memory_budget` (read by the render thread through wgpu's Vulkan hal after init and after every capture; used = this process, total = the driver's budget for it) / DRM `sysfs` VRAM. DRM VRAM wins when readable; otherwise the Vulkan budget fills `vram_used_mb` / `vram_total_mb`. On an iGPU the budget is shared system RAM; with no source the fields stay `null` and governance is RAM-only.
- **PSI is optional.** `/proc/pressure/*` exists only if the kernel was built with `CONFIG_PSI=y` and PSI is enabled. Some kernels build it with `CONFIG_PSI_DEFAULT_DISABLED=y`, so `/proc/pressure` is missing until you boot with `psi=1` on the kernel command line. Without PSI, sysmon reports 0 for the stall values and the ladder is driven by the RAM and (when readable) VRAM ratios. **Running without PSI is supported**; `get_resource_status` exposes `psi_available` so a 0 is not mistaken for "no pressure". To enable PSI: add `psi=1` to `GRUB_CMDLINE_LINUX_DEFAULT`, run `update-grub`, reboot, and check `cat /proc/pressure/memory`.
- **Preventive Gate (`can_accept_diff`):** Blocks heavy imports/spawns before allocation if projected RAM or VRAM exceeds `85%` safe headroom.
- **Desktop pressure (F-027).** The HUD and action previews share the latest 2 Hz monitor snapshot. The ladder runs from Normal through Soft and Hard to Emergency. Emergency freezes allocations and scene loads. Non-allocating edits remain available. Dispatch samples again before the bus checks policy.
- **Watchdog (F-028).** An OS thread checks the UI heartbeat against a 2.5 s deadline, extended to 10 s per frame during capture and projection warm-up. On a stall it takes the last immutable, successfully settled state, serializes the existing `AppState` JSON and atomically replaces `.ragatta/checkpoint.json` using the sysmon writer. A bounded channel carries the outcome to a non-modal overlay on the next responsive frame. The next beat re-arms detection.
- **Manual recovery.** Soft restart requests `RebuildProjection` without changing history. Reload session reads the stamped file without a flush and dispatches one `LoadScene`. Restore checkpoint validates disk input and dispatches one `RestoreCheckpoint`. Only matching active scene IDs retain autosave. Checkpoints omit transient particles, UI drafts and session names.

---

## 6. Proposed Cargo Workspace Layout

```text
ragatta/
├── README.md
├── docs/
│   ├── proposal.md
│   ├── architecture.md
│   ├── ai-api.md                 # MCP + Local REST API spec
│   ├── references.md
│   └── schemas/
│       └── scene-manifest.example.json
├── Cargo.toml                    # Workspace manifest (when initialized)
└── crates/
    ├── ragatta-core/             # Pure Rust: AppState, Diff, reconcile, Undo, ResourcePolicy
    ├── ragatta-bus/              # Sync DiffBus + Async EventBus + RingBufferLogger
    ├── ragatta-sysmon/           # Linux /proc/meminfo, PSI, Vulkan/DRM VRAM, Watchdog thread
    ├── ragatta-session/          # Named sessions (scene manifests in a sessions dir): store, autosave and outside-change watch
    ├── ragatta-capture/          # Bevy-free capture contract: CaptureRequest/Result, RuntimeError, BlobStore, Capturer trait
    ├── ragatta-runtime/          # Bevy ECS projection, glTF/Three.js loader, Photo-Mode shaders & capture
    ├── ragatta-api/              # MCP Server (stdio/SSE) + Local REST API (axum)
    ├── ragatta-app/              # Native Linux desktop GUI (bevy_egui + egui_dock)
    └── ragatta-cli/              # Native headless Vulkan/Lavapipe CLI photo & contact-sheet exporter
```

## 7. Sessions (`ragatta-session`)

A session is a scene manifest (`<name>.json`) in the sessions directory, shared by the app and `ragatta-api`. It is not a new kind of state: `AppState` stays the only truth, and everything a session does to it is a Diff.

- **Open / new** = one `Diff::LoadScene` through `DiffBus` (resource policy, history, log, undo).
- **Autosave:** the current session is dirty when the active scene differs from what its file last held; it is written (atomically, `write_atomic`) 1 s after the last change. Comparing content, not counting Diffs, means an undone edit never writes and a scene just reloaded is never saved back.
- **Outside edits:** while the session is clean, the file's mtime is polled at 2 Hz (`std::fs`, no watcher dependency). A change is reloaded as **one** undoable `LoadScene` Diff. Parse and validation failures are reported once per file version. If the resource policy blocks a reload, each subsequent poll retries it and reports any further rejection.
- **Last writer wins:** before saving, an outside version detected by its mtime is kept as `<name>.conflict-<unix ms>.json` (excluded from the session list). The copy keeps the source file's permissions and is published only after all bytes are written.
- **Events:** `BusEvent::SavedTo { path, conflict }` and `BusEvent::SessionReloaded { path }`, next to `Applied`/`Rejected` (which are unchanged). The reload's `LoadScene` also produces its own `Applied`.
- **Detach:** the API's `load_scene` (path or inline) and the app's **Open** command flush pending edits and stop syncing on success. Undoing the session's opening load or latest external reload detaches it so autosave preserves the file on disk. Switching sessions and exiting flush pending edits.
- **Limits:** an outside write inside the same mtime tick as our own write can go undetected. An outside write that lands between the conflict check and the rename of a save can be replaced without a conflict copy. The API serializes scene mutations with session switches, reload ticks and shutdown.

### Reactive desktop projection (F-025, F-026)

`DiffBus::dispatch_state` returns the committed snapshot under the history lock. The desktop keeps this snapshot plus uncommitted camera navigation. Its shared broadcast receiver batches applied edits for panel refresh and passes the accumulated effects to `ragatta_runtime::live::apply_effects`. An applied edit with no rendering effects still invalidates panel data. Rejections and session notices update feedback without scheduling scene work.

The viewport resolves placement IDs against the final effective scene, including groups, cut overrides and rig dependencies. Asset definition changes invalidate their users. An unchanged asset referenced by a placement edit leaves its other instances alone. Camera changes turn billboards, and pass selection affects captures only. Startup, explicit rebuild effects and broadcast lag use a full projection. Headless capture continues to rebuild each pass independently.

The desktop records scene loading, session reloads and capture progress in an operation status map outside the scene document. The API tracks agent edits separately. The pure gates drive UI availability and the bus enforces resource policy.
