# Spike 001: Deep-research results (renderer alternatives)

Source: external deep-research run, 2026-11-29, using the S-001 research prompt. Condensed from the original report; claims keep the report's own labels. **Section 0 was added afterwards from local checks and overrides the report where they disagree.**

## 0. Local verification (added 2026-11-29, from source in `~/.cargo/registry`)

| Report claim | Checked against | Result |
|---|---|---|
| "Trim Bevy with `default-features = false`" is the first step | `crates/ragatta-runtime/Cargo.toml` | **Already done.** We use `default-features = false, features = ["std", "default_app", "3d_bevy_render", "scene", "jpeg"]`. The 443-dependency count is *after* trimming. |
| Bevy feature contents unknown (report could not read Cargo.toml) | `bevy-0.20.1/Cargo.toml` | `3d_bevy_render` = `3d_api, bevy_render, bevy_core_pipeline, bevy_gizmos_render, bevy_anti_alias, bevy_gltf, bevy_pbr, bevy_post_process, gltf_animation`. Candidates to drop: `bevy_gizmos_render`, `bevy_anti_alias`, `bevy_post_process`, `scene` (if unused). Saving not measured. |
| kiss3d 0.47.0, BSD-3-Clause, wgpu 30 | `cargo info kiss3d`, `kiss3d-0.47.0/Cargo.toml` | Confirmed. Features: `egui`, `recording`, `rt_switcher`, `serde`. Required deps include `wgpu 30`, `winit 0.30`, `gltf 1.4`, `image 0.25 (default-formats)`, `wesl 0.4`, `rusttype`. |
| JPEG support unknown | same | `image` is built with `default-formats`, which includes JPEG. |
| Segmentation mask only on `Window`, not offscreen | `src/window/offscreen.rs:284,296` | **Available offscreen too**: `snap_segmentation` and `snap_segmentation_colored`. |
| Skin3d joint-table posing unknown | `src/scene/object3d.rs:42-113` | Joints are scene nodes (`Vec<Weak<RefCell<SceneNodeData3d>>>`); the palette is recomputed every frame from their transforms. So posing by setting joint node transforms should work without baked clips. **But** scene nodes don't store glTF names and `GltfModel` exposes only `root` and `player`; mapping our joint names (Rigify / `mixamorig:`) to nodes needs our own glTF-index walk. Not run. |
| (not in report) | `Rc<RefCell<..>>` in scene graph | kiss3d scene is not `Send`; it must live on one thread. Our `CaptureEngine` already owns the renderer on a dedicated thread, so this fits. |
| (not in report) | `winit` is a required dependency | Headless use still compiles winit; check it doesn't need a display at runtime. |

## 1. Recommendation (as given by the report)

Trim Bevy now (feature trimming plus linker/cache tuning), and run a 3-day go/no-go prototype of **kiss3d 0.47** as the top replacement, ahead of a custom wgpu renderer. Confidence: medium. The fact that would switch the pick to wgpu-own: kiss3d can't take per-joint transforms from our joint tables, or fails byte-exact determinism on llvmpipe.

## 2. Comparison

| Option | Skinning + joint posing | PBR, shadows, JPEG/PNG | Headless PNG, determinism, mask | Custom WGSL (cel, depth) | wgpu/Vulkan + egui | License | Maintenance | Deps / build | Effort to match M1 |
|---|---|---|---|---|---|---|---|---|---|
| Bevy 0.20 (current) | Yes (ours) | Yes (ours) | Yes (ours) | Yes (render graph) | Yes (bevy_egui) | MIT/Apache-2.0 | Active; breaking release every ~3-4 months | 443 deps, ~3m40s, 9.7 GB target | Done |
| Bevy 0.20 further trimmed | Yes | Yes | Yes | Yes | Yes | same | same | Unknown saving (see §0) | Low (1-2 days) |
| kiss3d 0.47 | GPU Skin3d yes; posing likely (see §0) | Yes; JPEG yes (§0) | `read_pixels` + offscreen segmentation (§0); determinism unknown | wesl 0.4 shaders | wgpu 30, optional egui 0.36 | BSD-3-Clause | Active; 0.47.0 on 2026-10-04, 12 releases in 2026 | Unknown | Low-medium (3-day spike) |
| Own (wgpu + gltf) | Write it | Write it | wgpu readback; determinism in our hands | Full control | Yes (egui-wgpu) | permissive | We own it | Smallest | High (weeks) |
| renderling | glTF skinning listed | PBR + shadows | Headless listed; mask unknown | rust-gpu + WGSL | wgpu | MIT/Apache-2.0 | crates.io 0.2.3 ~4 years old; git head unknown | Heavy (cargo-gpu toolchain) | Medium-high |
| scena 1.10 | Animation listed; skinning unknown | glTF PBR + shadows | Headless, deterministic tests; mask unknown | Unknown | wgpu | Unknown | Active (1.10.6) | Unknown | Unknown |
| Fyrox 1.0.1 | Yes | Yes | **No**: headless mode drops the renderer | Yes | **No**: OpenGL | MIT | Active | Unknown | Not viable |
| three-d 0.19 | No GPU skinning found | OpenGL only | Window-bound | GLSL | **No**: glow/OpenGL | MIT | 0.19.0 | Unknown | Not viable |
| rend3 | Yes | Yes | Unknown | Yes | wgpu | MIT/Apache-2.0/Zlib | **Archived**; no maintained fork found | Unknown | Not viable |
| ozz-animation-rs 0.11 | Animation math only | — | — | — | — | MPL-2.0 | ~1 year since release; needs nightly for SIMD | — | Poor value without clips |

Dropped in one line each: Godot `--headless` (no pixels), Babylon NullEngine (no rendering), three.js in headless Chromium (external process, SwiftShader changes), Blender `-b` (external process), Filament (C++, no maintained Rust wrapper), gltf-viewer (unmaintained, no skinning), vork (proprietary, no software Vulkan), miniquad/macroquad (OpenGL, no glTF PBR/skinning), gogpu/g3d (Go), 3d-lab (three.js), charlotte_gltf (no skinning).

## 3. Notes per option

- **Bevy, cost of staying.** Five breaking minor releases in 18 months (0.16 2025-04-24 to 0.20 2026-10-08). 0.18 to 0.19 moved `bevy_gltf`/`bevy_pbr` dependencies, renamed `bevy_scene`, changed `AssetPath` and `Skybox`. No data on hours per migration. Our `AppState` boundary keeps churn in one crate.
- **Bevy, build speed.** `bevy/dynamic_linking` is the biggest dev-build win (not for release). Also `[profile.dev] opt-level = 1` with `[profile.dev.package."*"] opt-level = 3`, sccache, and the mold linker. No Bevy-specific numbers.
- **wgpu-own references.** PooyaEimandar/webgpu (glTF skinning, deferred, PCF shadows), MatthewLacerda2/rusty (64-bone uniform skinning, PCF/PCSS), schell/renderling (MIT/Apache-2.0), wgpu's `examples/features/src/shadow`. Licenses of the first two not found.
- **kiss3d.** Revived by Dimforge in January 2026. `WgpuCanvas::open_headless` needs no display server and supports synchronous and pipelined pixel readback. glTF loader maps metallic-roughness PBR and binds Skin3d.

## 4. Determinism on llvmpipe (applies to all three wgpu options)

- Vulkan specifies error bounds, not bit-exactness. The same hardware and driver are usually deterministic; different Mesa/LLVM versions or SIMD width (AVX2 vs AVX-512) can change bytes. **Cross-machine hashes are fragile.**
- Controls: `LP_NUM_THREADS` (llvmpipe worker threads), pin `VK_DRIVER_FILES` to the Lavapipe ICD, pin the Mesa/LLVM version (container image), MSAA off (sample count 1).
- Our M1 data: repeat runs on one machine are byte-identical on llvmpipe and on the Intel GPU.

## 5. Not verified (and the experiment that settles each)

1. Saving from further Bevy trimming → drop the features in §0, record `cargo tree` count, clean build time, `target/` size.
2. kiss3d joint posing with our rigs → load `HumanModels.glb`, map joint names via glTF node indices, apply a joint table, render.
3. kiss3d custom wesl pass for cel/outline → minimal post-process pass on the offscreen surface.
4. Byte-exact hashes → 10-20 cold runs per pass, `LP_NUM_THREADS` set vs unset; a second machine or container.
5. Licenses of gltf, scena, reference repos → `cargo deny check licenses` or each LICENSE file.
6. Migration hours for our Bevy code → we have no git history yet (T-013), so no data.

## 6. Proposed 3-day kiss3d prototype (from the report, adjusted)

- Day 1: headless offscreen, load classroom + a character, pose from a joint table. **Stop** if posing needs a kiss3d fork.
- Day 2: shadows, JPEG/PNG textures, pbr and mask at 1672x941, a minimal wesl hook.
- Day 3: 10 cold captures per pass on llvmpipe, build time, `target/` size, dependency count.

Go criteria (all required):
- Character posed from a joint table, shadows, textures, valid mask PNG.
- 10/10 identical SHA-256 per pass on llvmpipe.
- pbr ≤ 0.9 s and max RSS ≤ 420 MB at 1672x941 (the T-025 baseline).
- ≤ 220 unique deps and clean release build ≤ 110 s (half of Bevy).
- License check passes; `egui` feature compiles.
