# Spike 002: kiss3d 0.47 prototype (S-002)

Date: 2026-11-29. Prototype: [spikes/s002-kiss3d/](../../spikes/s002-kiss3d/) (standalone cargo project, detached with an empty `[workspace]`, own `target/`). Nothing under `crates/`, `assets/`, `NOTICE` or `.env` was touched.

## Verdict: NO-GO (two of the hard criteria fail)

The go criteria were "all required". Two fail: **unique dependencies (252-311 vs ≤ 220)** and **clean release build time (0.54-0.57x of Bevy vs ≤ 0.5x)**. The build-time miss is narrow (the CPU-time ratio is exactly 0.50). Everything about *rendering* passes, and kiss3d is clearly faster and lighter than Bevy at runtime. Whether those two thresholds should be relaxed, or option B (wgpu + gltf) started, is a separate decision for the owner. Neither was started.

## Results

| # | Criterion | Target | Measured | Result |
|---|---|---|---|---|
| 1 | Posed character, shadows, textures, valid mask | all four | Pose from joint table (no kiss3d patch), self-shadow visible, JPEG + PNG textures render, mask has exactly 1 flat colour per placement (see caveats 1-3) | **PASS** |
| 2a | Determinism, pbr (llvmpipe, cold process) | 10/10 identical SHA-256 | 10/10 identical (`f31634f4...`) | **PASS** |
| 2b | Determinism, mask | 10/10 identical | 10/10 identical (`a72a03ec...`) | **PASS** |
| 3 | pbr 1672x941 wall time | ≤ 0.9 s | **0.35-0.36 s** (default atlas: 0.65-0.70 s) | **PASS** |
| 4 | pbr max RSS | ≤ 420 MB | **327-328 MB** (default atlas: 718 MB, see caveat 4) | **PASS** (needs a config call) |
| 5 | Unique dependencies | ≤ 220 | **311** with the brief's literal command; **252** normalized (see below) | **FAIL** |
| 6 | Clean release build | ≤ 0.5x Bevy's | 118.0 s and 107.8 s vs Bevy 208.3 s and 198.6 s: ratio **0.57 / 0.54** | **FAIL** (narrow) |
| 7 | Licenses MIT/Apache-2.0 compatible | compatible | All permissive (see Licenses) | **PASS** |
| 8 | `egui` feature compiles | compiles | `cargo check --release --features egui` OK (24.7 s) | **PASS** |

Also measured (not criteria), same method for both, 5 warm runs after a discarded first run:

| | kiss3d | Bevy (re-measured today) | T-025 baseline |
|---|---|---|---|
| pbr 1672x941 | 0.35-0.36 s, 327-328 MB | 0.95-1.00 s, 418-419 MB | 0.91-0.93 s, ~420 MB |
| mask 1672x941 | 0.26-0.29 s, 229 MB | 0.65-0.73 s, 364-365 MB | 0.65-0.66 s, ~365 MB |
| clean release CPU time | 10m57-11m07 | 21m59-22m15 | n/a |
| target/ size after clean build | 1.3 GB | 1.6 GB (lib only, `-p ragatta-runtime`) | n/a |

Method: `bench.py` (`os.wait4` for wall time and max RSS, 1 process per run, `WGPU_ADAPTER_NAME=llvmpipe`, CUT-02 of `docs/schemas/scene-manifest.example.json`). The machine was not idle during the builds (browser + editor, load average 3-10), so build times carry roughly ±5-10% noise. Bevy was built second in run 1 and first in run 2.

### Dependency count

`cargo tree --prefix none --edges normal | sort -u | wc -l`: kiss3d spike **311**, with `--features egui` more; Bevy `ragatta-runtime` **445**. That command counts `(*)` repeat-marker lines as separate entries. Stripping the markers and path suffixes gives **252** (kiss3d), **281** (kiss3d + egui) and **331** (Bevy). kiss3d fails the 220 limit either way and saves about 24-30 % of the dependencies, not enough. Heavy hitters that cannot be dropped: `winit` (required even headless), `wgpu`/`naga`, `image`, `gltf`, `wesl`, `rusttype`.

### Licenses

`cargo-deny` is not installed, so licenses come from `cargo tree --format "{p}|{l}"` (raw list reproduced by `cargo tree ... --format "{l}" | sort | uniq -c`). Default build (252 packages): MIT, Apache-2.0, BSD-2/3-Clause (kiss3d itself is BSD-3-Clause), ISC, Zlib, Unicode-3.0, CC0-1.0, 0BSD, Unlicense, all permissive; nothing copyleft. With `egui`:
- `epaint_default_fonts`: `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`. Permissive but not MIT/Apache; it needs attribution in `NOTICE` if the egui feature ships. **Not changed, flagged for a decision.**
- `self_cell`: `Apache-2.0 OR GPL-2.0-only`. Apache-2.0 applies; egui-only.

## Evidence (images)

Scratch folder (tmpfs, volatile: copy anything you want to keep):
`/tmp/claude-1000/-home-anthony-code-ytgrow-ragatta/102427b8-a4f3-44c8-a4ad-ea239cc9add2/scratchpad/cmp/`

| File | What |
|---|---|
| `side_by_side_pbr_bevy_left_kiss3d_right.png` | **CUT-02 comparison**: Bevy left, kiss3d right |
| `bevy_cut02_pbr.png` / `kiss3d_cut02_pbr.png` | Full-size 1672x941 sources |
| `side_by_side_mask_bevy_left_kiss3d_right.png` | Mask: Bevy vs kiss3d (flat pass) |
| `side_by_side_textures_bevy_left_kiss3d_right.png` | Sketchfab classroom + character (JPEG and PNG textures) |
| `mask_flat_left_vs_snap_segmentation_right.png` | Evidence for caveat 2 |
| `kiss3d_cut02_cel.png` | The custom wesl cel + outline pass |

Framing is pixel-aligned with Bevy (same head position). Pose matches (chin on right palm, chest self-shadow). Lighting is calibrated by eye (ambient 0.22, key gain 3.5): lit skin 163 vs Bevy 183, wall 175 vs 170, shadowed skin 101 vs 104 (sRGB values). The mask matches Bevy to ±1 per channel with one differing silhouette pixel out of 1.57 M. In the textured scene kiss3d renders the metallic character noticeably darker than Bevy (no environment lighting); the detached head is in the asset (Bevy shows it too).

## Findings and caveats

1. **Posing needs no patch, but the mapping is ours.** kiss3d nodes keep no glTF names. For a node with a mesh, `children()` = `[one node per kept primitive..., glTF children in document order]` (`loader/gltf.rs`: `add_object` then `add_child`). The spike walks the gltf document next to the node tree and maps names by that rule, asserting it. `HumanModels.glb` has **two rigs with identical bone names**, so (like Bevy) the pose must be applied to every node with the name. `prepend_rotation` equals Bevy's `rotation *= euler`.
2. **`snap_segmentation(_colored)` cannot do a posed mask.** kiss3d's AOV renderer (`builtin/aov.rs`, `aov.wgsl`) has no skinning/deform code, so posed characters render in bind pose (T-pose arm in the evidence image); a throwaway colour frame does not help. Making it work would need an upstream patch. The spike's `mask` pass instead renders through the colour pipeline: black albedo + emissive = placement colour, no lights, `Tonemap::None`, bloom off. Colours are exact to ±1 per channel. The AOV pass also exits 101 (a panic in a global texture manager at teardown, after the output is written) in my run; the `mask-aov` pass is kept only as evidence. The same limit applies to the AOV depth/normals (F-002).
3. **Cel/outline hook exists, with a limit.** A custom `PostProcessingEffect` with a wesl shader (module `import`, `@if(outline)` feature, via the `wesl` crate) works end to end. But post effects get their own LDR targets whose depth texture is never filled (reads 0); the scene depth lives in the canvas and is not exposed. So outlines can come from colour edges (what the spike does), inverted-hull meshes, or a kiss3d patch, not from depth.
4. **Defaults need two overrides.** (a) kiss3d ignores `WGPU_ADAPTER_NAME`: it builds its own instance with `Backends::all()`. `Context::init` is public, so `gpu.rs` (42 lines) picks the adapter and injects it before the surface exists; the adapter name is printed in the output JSON. (b) The default shadow atlas is 2048² x 16 layers (~270 MB): peak RSS 718 MB. A directional light needs one layer per cascade (max 4); `set_shadow_atlas_layers(4)` gives **byte-identical pixels** (same hash as 16 layers) at 327 MB. Fewer than 4 changes the image. A real port must budget 4 per directional light, 6 per point light.
5. **Scene setup order:** the scene can only be built after the offscreen surface exists (kiss3d's global mesh/texture managers are created with it).
6. Determinism holds on one machine, one Mesa/LLVM (llvmpipe, LLVM 19.1.7, 256-bit). Same hashes with `LP_NUM_THREADS=1`. Cross-machine determinism is not tested (same open risk as Bevy).
7. Not measured: warm repeated captures in one process (T-024 / `batch`), instancing (T-014), the 3 other Sketchfab characters, Mixamo rigs (T-021), the Intel GPU.

## What a real port of `ragatta-runtime` would take

My estimate, not measured.

**Carries over:** `CaptureEngine` thread-and-channel shape (the kiss3d scene is `Rc<RefCell>`, one thread, like today); `AppState` projection; the spike's `scene.rs` (159 lines) covers the logic of `spawn_placement` and `apply_ready_gltfs` (348 lines in `studio.rs`). The Bevy load-wait loops, screenshot observer and `Studio::update` poll disappear (kiss3d loads synchronously).

**Work:**
1. Residency and warm renderer: kiss3d `add_gltf` re-imports and re-uploads the file on every call, with no model cache or instancing. T-024 (warm) and T-014 (crowds) need a cache of parsed models or an upstream change. Unknown cost; measure first.
2. Mask pass: use the emissive pass (done); drop `snap_segmentation`.
3. F-001 CelOutline and F-002 Depth: the largest risk. With no depth/normal/id access in post effects and no skinned AOVs, these need either a kiss3d patch or a fork (vendoring Dimforge's crate), or colour-edge/inverted-hull approximations.
4. Material-slot overrides (T-009): `#hex` works by material name (done for slots); texture URIs map to `set_texture_from_file`.
5. Light and exposure calibration against the Bevy look; a golden-image test set.
6. Crate/API risk: kiss3d is 0.x (revived January 2026), maintained by one organization; pin `=0.47.0` as the spike does.

Rough size: pbr + mask parity with tests, about 3-5 working days; the cel/depth passes plus an upstream patch, 1-2 weeks more. If the owner wants to continue with kiss3d, the first step is a cheap follow-up spike: warm repeated captures and the `add_gltf` re-import cost.

## Prototype size

| File | Lines |
|---|---|
| `src/main.rs` | 108 |
| `src/scene.rs` | 159 |
| `src/post.rs` | 103 |
| `src/camera.rs` | 54 |
| `src/gpu.rs` | 42 |
| **Rust total** | **466** |
| `src/cel.wesl` + `src/cel_math.wesl` | 55 |
| `bench.py` | 37 |

For comparison, `crates/ragatta-runtime/src/studio.rs` is 348 lines.

## Reproduce

From the repo root (`cargo` is in `~/.cargo/bin`):

```
(cd spikes/s002-kiss3d && cargo build --release)
WGPU_ADAPTER_NAME=llvmpipe spikes/s002-kiss3d/target/release/s002-kiss3d \
  --scene docs/schemas/scene-manifest.example.json --cut CUT-02 --pass pbr --out /tmp/k.png   # pbr | mask | cel | mask-aov
python3 spikes/s002-kiss3d/bench.py time kiss3d pbr 6    # or: hash kiss3d mask 10, time bevy pbr 6
```

Clean builds: `rm -rf spikes/s002-kiss3d/target && cargo build --release` in the spike; Bevy with `CARGO_TARGET_DIR=<empty dir> cargo build --release -p ragatta-runtime` (the separate Bevy target dir used for the measurement was deleted afterwards; the main `target/` was not touched).
