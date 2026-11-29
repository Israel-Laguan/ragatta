# Spike 004: How far can Bevy 0.20 be tuned by configuration alone? (S-004)

Date: 2026-11-29. Tracker: S-004. Follow-up to [S-002](002-kiss3d-prototype.md), which tuned kiss3d (shadow atlas 16 -> 4 layers) but ran Bevy at its defaults.
Harness: [spikes/s004-bevy-tuned/](../../spikes/s004-bevy-tuned/) (standalone cargo projects, empty `[workspace]`, own target dirs). **Nothing under `crates/`, `assets/library.json`, `NOTICE` or `.env` was modified**; the patch below is not applied.

## Result in one paragraph

Configuration and feature trimming gets Bevy from pbr **0.93-0.99 s / 418 MB** to **0.79-0.85 s / 401 MB** with byte-identical pixels on every render tested, and from **445 / 331** to **362 / 270** dependencies (literal / normalized), and clean build from **205-207 s** to **156-157 s**. That is real but modest. Bevy still misses the two hard S-002 criteria (deps <= 220, clean build <= 110 s) and is still about 2.3x slower than kiss3d per cold photo. The two tempting memory wins (fewer shadow cascades, smaller shadow map) are **visible** and are rejected. One experiment (`nogpupre`) produced a fast but empty image, and its numbers are invalid.

## 1. Research: ranked list

Ranked by measured gain. "Risk" is risk to pixel output, measured against `target/release/ragatta-cli` on CUT-01/CUT-02 (start and end, pbr and mask) plus a textured Sketchfab scene. Time figures have about +-0.05 s noise.

| # | Change | Gain (measured) | Risk to pixels | Source |
|---|---|---|---|---|
| 1 | Replace `3d_bevy_render` + `scene` with an explicit feature list (drops the `3d_api` umbrella: `bevy_text`, `hdr`, `smaa_luts`, `bevy_gizmos`, `bevy_animation` feature, etc.) | deps 445 -> 362 (331 -> 270 normalized), clean build 205-207 -> 156-163 s (-21 to -24 %), RSS -16 MB | none measured (identical, incl. textured scene). `morph` and `bevy_mikktspace` are kept on purpose (see 3) | `bevy-0.20.1/Cargo.toml:2732-2753` (`3d_api`, `3d_bevy_render`), `:2844-2858` (`common_api`) |
| 2 | `SETTLE_FRAMES` 3 -> 1 | pbr -0.12 s (about 13 %), mask -0.03 s | none on 8 renders; **0 renders an empty frame** (same hash as `nogpupre`) | traced timings (section 3); `studio.rs` |
| 3 | Keep `morph`, `bevy_mikktspace`, `tonemapping_luts`, `ktx2`, `zstd_rust` | 0 extra crates | prevents future breakage: no current asset needs them (checked: 0 morph targets, 0 normal-mapped prims without tangents), but Sketchfab characters are named "blendshapes" | `cargo tree`; asset JSON |
| 4 | 2 cascades instead of 4 (`CascadeShadowConfigBuilder`) | -32 MB (shadow atlas 4x2048^2 depth32 = 64 MB -> 32 MB) | **rejected**: not identical on CUT-01 (0.41 %, max 2/255) and **visibly different on the textured classroom** (3 %, max 121) | `bevy_light-0.20.1/src/cascade.rs` (default 4 cascades); `bevy_pbr-0.20.1/src/render/light.rs:1540` (layers = cascades) |
| 5 | `DirectionalLightShadowMap { size: 1024 }` | -48 MB | **rejected**: 5.3 % of pixels, max 59 | `bevy_light-0.20.1/src/directional_light.rs:193-199` (default 2048) |
| 6 | 1 cascade, or size 512 | -48 to -60 MB | **rejected**: 18-19 % of pixels, max 107-110 | same |
| 7 | `opt-level = 1` (release) | clean build 207 -> 163 s | pixels identical, but runtime is slower (+0.05-0.1 s). Net negative | Cargo profile docs |
| 8 | `MeshCompressionArgs::regular()` on `GltfPlugin` | -9 MB | **changes pixels**: 1123 px (0.07 %), max 104, on silhouettes | `bevy_mesh-0.20.1/src/mesh.rs:271-300`, `bevy_gltf-0.20.1/src/lib.rs:247` |
| 9 | `GltfLoaderSettings.load_meshes = RENDER_WORLD` | -6 MB | none; warm `batch` captures still identical | `bevy_gltf-0.20.1/src/loader/mod.rs:188-196` |
| 10 | Drop one of `bevy_gizmos_render`, `bevy_anti_alias`, `bevy_post_process`, `gltf_animation`, `scene`->`bevy_world_serialization` | 1-3 deps, 0-6 MB, build time within noise | none | `cargo tree -i`; `bevy_gltf` needs `bevy_world_serialization`, so `scene` cannot go entirely |
| 11 | `codegen-units = 1` | RSS -15 MB, but clean build +14 % | none | Cargo profile docs |
| 12 | `strip = true` | binary 125 -> 74 MB; no change to time, RSS or build | none | Cargo profile docs |
| 13 | `lto = "thin"` / `"fat"` | none / none; fat costs 2.4x build time | none | Cargo profile docs |
| 14 | No effect at all (measured): `PbrPlugin.prepass_enabled = false`, `add_default_deferred_lighting_plugin = false`, `NoIndirectDrawing`, `ClusterConfig::Single`, `WgpuSettings.backends = VULKAN`, `memory_hints = MemoryUsage`, `AssetMetaCheck::Never`, `load_materials = RENDER_WORLD`, camera inactive while loading | 0 | none (identical) | `bevy_pbr-0.20.1/src/lib.rs:126-141`, `bevy_render-0.20.1/src/settings.rs:39-67` |
| 15 | `PbrPlugin.use_gpu_instance_buffer_builder = false` | looked fast (0.60 s / 377 MB) | **invalid**: renders only the clear colour (100 % of pixels differ). Cause not investigated | `bevy_pbr-0.20.1/src/lib.rs:126-141` |

Items from the brief with no knob to turn, from source and defaults:
- **Msaa**: already `Msaa::Off` in `studio.rs`. **HDR**: off (`Hdr` is a marker component in `bevy_camera-0.20.1/src/components.rs:89`; the camera does not carry it). **Bloom / SSAO**: not added to the camera, so they cost nothing.
- **Render target**: already `Rgba8UnormSrgb`; about 6 MB.
- **Mip generation**: `grep generate_mip` finds nothing in `bevy_gltf`, `bevy_core_pipeline` or `bevy_render`, so the glTF path does not generate mips. `MipGenerationPlugin` exists in `bevy_core_pipeline` (not investigated).
- **`synchronous_pipeline_compilation: true`** in `studio.rs` is a **no-op here**: its doc says it has no effect without the `multi_threaded` feature (`bevy_render-0.20.1/src/lib.rs:162-164`), and `cargo tree -e features` shows `multi_threaded` is not enabled. Pipelines compile synchronously anyway.
- **Tonemapping LUT**: `Tonemapping::default()` needs the `tonemapping_luts` feature (`bevy_core_pipeline-0.20.1/src/tonemapping/mod.rs:55-68`, KTX2 files, hence `ktx2` + `zstd_rust`). Not removed, because the default look depends on it. Not tested.

Web sources (the 0.19 -> 0.20 migration guide was an unfinished stub when read, so the 0.20.1 source is the authority): [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/), [0.19 to 0.20 migration guide (draft)](https://bevy.org/learn/migration-guides/0-19-to-0-20/), [bevy_render reorganization note](https://cocalc.com/github/bevyengine/bevy/blob/main/release-content/migration-guides/bevy_render_reorganization.md) (describes moving AA to `bevy_anti_alias` and bloom/DoF to `bevy_post_process`; this is repo `main`, not confirmed as the shipped 0.20 text), [bevy_light on docs.rs](https://docs.rs/bevy_light) (searched version 0.18.1 / 0.19.0-rc.2 only), [Bevy cargo features, 0.19.0-rc.2](https://docs.rs/crate/bevy/0.19.0-rc.2/source/docs/cargo_features.md). Versions: Bevy 0.20.1, wgpu from the lockfile, Mesa llvmpipe.

## 2. Method

Same as S-002 (`bench.py`, adapted to take any binary): process wall time and max RSS from `os.wait4`, `WGPU_ADAPTER_NAME=llvmpipe`, `--software`, CUT-02 of `docs/schemas/scene-manifest.example.json`, 1672x941, 1 discarded + 5 warm runs; determinism = 10 cold processes per pass. Pixel check against the real `target/release/ragatta-cli` (hash, differing pixels, max channel diff via `pixdiff.py`). All cuts: `allcuts.py` (CUT-01 and CUT-02, start and end, pbr and mask = 8 renders). Clean builds: empty on-disk `CARGO_TARGET_DIR`, `cargo build --release --offline`, machine **not idle** (load average 9-14, so +-5-10 % noise). Config rows are runtime switches (`S004=<token>`) in one instrumented binary, whose no-token output is byte-identical to the baseline (control run: pbr 0.92-0.96 s / 419 MB, same hash). Dependency counts for `-p ragatta-runtime`, literal and with `(*)` stripped. Baseline reproduced today: pbr 0.93-0.99 s / 418 MB, mask 0.63-0.72 s / 364-365 MB, deps 445 / 331, clean build **207.1 s and 205.4 s**.

Where the time goes (traced; pbr, one cold process): renderer init done at 85 ms (136 MB already), glTF load done at 263 ms (312 MB), settle frame 1 at 506 ms, frame 2 at 706 ms, frame 3 at 754 ms, screenshot at 934 ms (423 MB). **The first two rendered frames cost about 240 + 200 ms (pipeline compilation on llvmpipe) and later frames about 50 ms**, so most of the remaining time is a fixed first-render cost.

## 3. Results: one change at a time

Baseline row first. "diff" is against the current Bevy output. Times are warm min-max over 5 runs; RSS is max RSS. Build and deps are shown only for rows that change them (others unchanged: 205-207 s, 445 / 331). Build values are single clean runs unless noted.

| Change | pbr time | pbr RSS | mask time | mask RSS | pixel diff vs baseline | clean build | deps (lit / norm) |
|---|---|---|---|---|---|---|---|
| **Baseline (untuned)** | 0.93-0.99 s | 418 MB | 0.63-0.72 s | 364-365 MB | - | 207.1, 205.4 s | 445 / 331 |
| Explicit features (no `3d_api`) | 0.93-0.96 | 402-403 | 0.65-0.69 | 348-349 | identical | 163.0 s | 362 / 270 |
| drop `bevy_gizmos_render` | 0.92-0.96 | 415-416 | 0.65-0.69 | 361-362 | identical | 221.3 s | 443 / 330 |
| drop `bevy_anti_alias` | 0.90-0.95 | 414-415 | 0.62-0.66 | 360-361 | identical | 204.4 s | 444 / 330 |
| drop `bevy_post_process` | 0.90-0.93 | 413 | 0.66-0.69 | 359-360 | identical | 203.8 s | 444 / 330 |
| drop `gltf_animation` | 0.89-0.94 | 418-419 | 0.62-0.68 | 364-365 | identical | 204.7 s | 444 / 331 |
| `scene` -> `bevy_world_serialization` | 0.90-0.93 | 418-419 | 0.66-0.69 | 365 | identical | 195.8 s | 442 / 329 |
| `opt-level = 1` | 0.99-1.03 | 423-424 | 0.69-0.73 | 369-370 | identical | 162.6 s | 445 / 331 |
| `lto = "thin"` | 0.90-0.93 | 421-422 | 0.66-0.73 | 367-368 | identical | 203.0 s | same |
| `lto = "fat"` | 0.89-0.93 | 413-414 | 0.63-0.65 | 359-360 | identical | 489.5 s | same |
| `codegen-units = 1` | 0.94-1.00 | 403-404 | 0.65-0.68 | 350 | identical | 236.8 s | same |
| `strip = true` | 0.94-0.97 | 419 | 0.64-0.67 | 365-366 | identical | 200.7 s (binary 74 MB vs 125 MB) | same |
| `SETTLE_FRAMES` = 1 | 0.81-0.85 | 418-419 | 0.61-0.65 | 364-365 | identical (8/8 renders) | - | - |
| `SETTLE_FRAMES` = 0 | 0.73-0.76 | 415 | 0.58-0.63 | 363-364 | **empty frame**, 100 % differ | - | - |
| shadow map 1024 | 0.88-0.90 | 370-371 | 0.63-0.67 | 353-354 | pbr: 83,420 px (5.3 %), max 59. mask identical | - | - |
| shadow map 512 | 0.84-0.90 | 359-360 | 0.62-0.64 | 350-351 | pbr: 305,202 px (19.4 %), max 110 | - | - |
| 1 cascade (max dist 40) | 0.84-0.88 | 370-371 | 0.66-0.70 | 365-366 | pbr: 282,482 px (18.0 %), max 107 | - | - |
| 1 cascade, max dist 5 / 8 / 15 | 0.86-0.92 | 370-371 | 0.66-0.73 | 364-366 | 1.3 % / 1.3 % / 2.4 %, max 68 / 32 / 42 | - | - |
| 2 cascades (max 40 or 15) | 0.87-0.97 | 386-387 | 0.62-0.70 | 365-366 | CUT-02 identical. CUT-01: 6,474 px (0.41 %), max 2. **Textured classroom (max 40 only): 3.0-3.2 %, max 68-121, visible** | - | - |
| 3 cascades (max 40 or 150) | 0.92-0.99 | 402-403 | 0.67-0.73 | 364-365 | CUT-01: 0.25-0.40 %, max 2 | - | - |
| mesh compression `regular()` | 0.92-1.00 | 410 | 0.67-0.68 | 356 | pbr 1,123 px (0.07 %), max 104. mask 15 px, max 85 | - | - |
| `load_meshes` = RENDER_WORLD | 0.93-1.06 | 412-413 | 0.64-0.68 | 359-360 | identical (warm batch too) | - | - |
| `use_gpu_instance_buffer_builder` = false | 0.60-0.63 | 377 | 0.52-0.55 | 312 | **empty frame**, 100 % differ. Invalid | - | - |
| no effect: prepass off, deferred off, `NoIndirectDrawing`, `ClusterConfig::Single`, Vulkan only, `MemoryUsage` hint, meta check off, `load_materials`, camera inactive during load | 0.88-1.04 | 417-420 | 0.62-0.74 | 364-366 | identical | - | - |

Reading the table: the feature rows other than "explicit features" change nothing measurable (their clean build times, 196-221 s, scatter around the 205-207 s baseline). The explicit-feature row is the one that matters: it removes 83 literal / 61 normalized crates.

## 4. Best combined configuration

Two candidates were built from the pristine crate with the edits applied once (`mkfinal.py`), clean:

| Config | Contents | pbr | pbr RSS | mask | mask RSS | pixels vs baseline | clean build | deps |
|---|---|---|---|---|---|---|---|---|
| **A (recommended)** | explicit features + `SETTLE_FRAMES` 1 | 0.79-0.85 s | 401-402 MB | 0.61-0.67 s | 347-348 MB | **identical on 8/8 renders and the textured scene** | **157.4 s, 156.3 s** | 362 / 270 |
| B (rejected) | A + 2 cascades | 0.80-0.83 s | 369-370 MB | 0.63-0.66 s | 347-348 MB | CUT-01: 0.41 %, max 2. **Textured classroom visibly different** (shadow in the back of the room is lost) | 166.3 s (one run) | 362 / 270 |
| C (rejected) | B + `opt-level = 1` | 0.92-1.00 s | 372-373 MB | 0.73-0.82 s | 351-352 MB | as B | 137.2 s, 138.8 s | 362 / 270 |

**Full determinism check of A** (10 cold processes each, llvmpipe): pbr **1 distinct hash in 10 runs** (`676c0362a455bacd...`), mask **1 distinct hash in 10 runs** (`750830ab863e1f76...`), 0 non-zero exits. Both hashes equal the current Bevy output. B and C also gave 1/10 distinct hashes (their own CUT-01 output differs, as above). The existing `ragatta-cli` smoke tests (3) pass on B's source in the spike copy (the test `ROOT` constant had to be adjusted for the deeper path); **not run on A**, whose only difference is the missing cascade line. Warm `batch` of 4 photos: baseline 2.11 s, with settle 1: 1.80 s, and hashes equal for all four, including the repeated job.

Visual evidence for rejecting B: [textured_cut01_baseline_left_B_right.png](../../spikes/s004-bevy-tuned/out/textured_cut01_baseline_left_B_right.png).

## 5. kiss3d vs Bevy, same go criteria

kiss3d numbers are from S-002 (tuned atlas). Bevy "tuned" is config A. Same method for all.

| # | Criterion | Target | kiss3d (S-002) | Bevy untuned | **Bevy tuned (A)** |
|---|---|---|---|---|---|
| 1 | Posed character, shadows, textures, mask | all | PASS | PASS | PASS (unchanged pixels) |
| 2 | Determinism 10/10, pbr and mask | identical | PASS | PASS | **PASS** |
| 3 | pbr time | <= 0.9 s | 0.35-0.36 s PASS | 0.93-0.99 s FAIL | **0.79-0.85 s PASS** |
| 4 | pbr max RSS | <= 420 MB | 327-328 MB PASS | 418-419 MB PASS (barely) | **401-402 MB PASS** |
| 5 | Unique deps | <= 220 | 311 lit / 252 norm FAIL | 445 / 331 FAIL | **362 / 270 FAIL** |
| 6 | Clean release build | <= 110 s (0.5x Bevy) | 108-118 s, ratio 0.54-0.57 FAIL (narrow) | 205-207 s | **156-157 s FAIL** (ratio to untuned Bevy 0.76) |
| 7 | Licenses | compatible | PASS | PASS | PASS (no new crates) |
| - | mask time / RSS | not a criterion | 0.26-0.29 s / 229 MB | 0.63-0.72 s / 364 MB | 0.61-0.67 s / 347 MB |

What changed: Bevy now passes the pbr time criterion and has more RSS headroom, and the gap to kiss3d is **dependencies 270 vs 252 normalized (+7 %), clean build 157 vs 108-118 s (about 1.4x), RSS 401 vs 327 MB (+23 %), cold pbr time 0.80 vs 0.35 s (2.3x)**. The criteria that kiss3d missed (5 and 6) are still missed by Bevy, by wider margins.

## 6. Recommendation (a recommendation, not a decision)

**Keep Bevy and apply config A.** Reasons, all from the numbers above:
- A gives -14 % pbr time, -24 % clean build, -61 normalized deps and byte-identical pixels, for a one-line constant and one manifest line.
- The remaining Bevy cost is mostly first-render pipeline compilation (about 450 ms of 0.8 s). That cost is paid once per process, and the existing `batch` command amortizes it (4 photos in 1.8 s). kiss3d has not been measured in a warm batch (S-002 caveat 7), so the 2.3x cold-photo gap may be smaller in the M2 workflow. Measure that before deciding.
- Reopening kiss3d would trade a smaller footprint for the open risks in S-002 (no depth/normal/id access for F-001/F-002, re-import per `add_gltf`, 0.x crate). This data does not show a gain large enough to justify that, and kiss3d also fails the build-time and dependency criteria.
- Option B (own wgpu + gltf) is not supported by this data.

If the owner still wants the criteria met, they are the thing to revisit: with this Bevy config the achievable floor is about 270 normalized deps and about 155 s. Neither shadow tuning nor profile settings can close that gap without changing pixels or runtime.

## 7. Patch for `crates/ragatta-runtime` (not applied)

File: [spikes/s004-bevy-tuned/s004.patch](../../spikes/s004-bevy-tuned/s004.patch). Dry-run verified with `patch -p1 --dry-run` from the repo root. Config A:

```diff
--- a/crates/ragatta-runtime/Cargo.toml
+++ b/crates/ragatta-runtime/Cargo.toml
@@ -12,7 +12,7 @@
-bevy = { version = "0.20", default-features = false, features = ["std", "default_app", "3d_bevy_render", "scene", "jpeg"] }
+bevy = { version = "0.20", default-features = false, features = ["std", "default_app", "jpeg", "bevy_render", "bevy_core_pipeline", "bevy_pbr", "bevy_gltf", "bevy_light", "bevy_camera", "bevy_color", "bevy_image", "bevy_mesh", "bevy_shader", "bevy_material", "bevy_window", "bevy_world_serialization", "bevy_mikktspace", "morph", "png", "tonemapping_luts", "ktx2", "zstd_rust"] }
--- a/crates/ragatta-runtime/src/studio.rs
+++ b/crates/ragatta-runtime/src/studio.rs
@@ -27,7 +27,8 @@
 const MAX_LOAD_FRAMES: u32 = 2000;
-const SETTLE_FRAMES: u32 = 3;
+// S-004: the first two frames compile pipelines; one settle frame is byte-identical on every cut tested. 0 renders an empty frame.
+const SETTLE_FRAMES: u32 = 1;
 const MAX_CAPTURE_FRAMES: u32 = 30;
```

The 2-cascade hunk that was **rejected** is kept in `s004-rejected-cascades.patch` for the record only.

## 8. What was not checked

- **Intel GPU and cross-machine determinism**: llvmpipe on this machine only (same open risk as S-002). Timing is also llvmpipe-specific.
- **Other assets and scenes**: tested CUT-01/CUT-02 with `HumanModels.glb` and one textured Sketchfab scene (classroom + two characters, pbr and mask). The tactical-character animation, other poses, instancing (T-014) and Mixamo rigs (T-021) were not rendered with the trimmed features. Dropping `gltf_animation` is safe for rendering but was not exercised with the animated asset.
- **Why `use_gpu_instance_buffer_builder = false` renders nothing** was not investigated, so it may be fixable and fast. `SETTLE_FRAMES` 1 was checked only against these renders; scenes with many or large assets may need more frames, and 0 does not work.
- **Cause of the first-render cost**: which pipelines dominate the two slow frames was not profiled, so there may be a bigger win (for example fewer specialised pipelines) that this "config only" scope did not reach.
- **Tonemapping LUT removal, `Tonemapping` variants, HDR/bloom/SSAO costs**: not tested (not in use, or the default look depends on them).
- **Build-time noise**: the machine was busy (load 9-14). Single-run build rows carry +-5-10 % noise; only A (156-157 s twice) and the baseline (205-207 s twice) were repeated. Warm-process (`batch`) timing for kiss3d was not measured.
- **The real workspace** was not built or tested with the patch (the spike copy was), and `cargo test --workspace` was not run.

**Applied 2026-11-29** on owner approval: workspace release build and tests pass; CUT-02 pbr and mask hashes identical before and after.
