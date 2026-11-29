# Spike 001: Alternatives to Bevy for the Ragatta runtime

Status: decided 2026-11-29 (keep Bevy; S-002 prototypes kiss3d) · Tracker: S-001 · Date: 2026-11-29

## Question

Should `ragatta-runtime` keep Bevy 0.20 as its renderer, or move to something smaller? The runtime needs skinned glTF rigs, PBR with shadows, deterministic offscreen PNG capture, and a path to a desktop UI.

## What we know from Milestone 1

- Bevy works end to end today. Skinned rigs render, poses apply, and the same camera gives byte-identical PNGs on repeat runs (Intel GPU and llvmpipe both checked).
- The cost is size and churn:
  - `ragatta-runtime` has **443** unique dependencies. **94** of them are `bevy*` crates. `ragatta-core` has 17.
  - The clean build of the runtime crate took about 3m40s on an 8-core machine. That number is approximate: some of the build cache was already warm.
  - Bevy 0.20 renamed APIs we had to adapt to: `SceneRoot` became `WorldAssetRoot`, and `SubApps` and `TimeUpdateStrategy` shifted.
  - `target/` reached 9.7 GB during the first build. It filled the disk.
- Bevy's ECS is only used as a derived projection. The authoritative state is `AppState`, which doesn't depend on Bevy. So swapping the renderer doesn't touch the core, bus or API.

## Options

Facts below come from reading the source or the GitHub and crates.io metadata. "Not verified" means I didn't check it.

| Option | Skinned glTF | PBR and shadows | Offscreen capture | Maintenance (checked 2026-11-29) | Fit with our design | Effort to match M1 |
|---|---|---|---|---|---|---|
| **A. Keep Bevy 0.20** | Yes. Proven in M1. | Yes. Proven in M1. | Yes. Proven in M1. | Active. bevyengine/bevy pushed 2026-11-27, 50k stars. Breaking changes each release. | Good. Bevy stays a derived projection. | None (current state) |
| **B. wgpu + `gltf` crate, own renderer** | `gltf` parses skins and animations (we already use it). Skinning shader is ours to write. | Ours. Basic PBR plus a shadow map. | Yes. We already do readback in Bevy, and wgpu can do the same. | wgpu pushed 2026-11-27, Apache-2.0. `gltf` pushed 2026-05-11. We own all the render code. | Best. Plain structs, no ECS. Matches the proposal's Vulkan/wgpu plan. | High. Skinning is moderate. PBR and shadows are the bulk. |
| **C. three-d 0.19 (MIT, OpenGL via `glow`)** | No. The renderer has no skinning code and `three-d-asset`'s glTF loader doesn't parse skins. We would add it ourselves. | Not verified | Not verified. It's OpenGL, not wgpu or Vulkan. | Active. pushed 2026-06-24, 1.7k stars. | Partial. Departs from the Vulkan/wgpu plan. | Medium to high |
| **D. Fyrox 1.0.1 (full engine)** | Likely. Vertices have bone weights and indices, and there's a glTF loader (`resource/gltf`). Not run. | Not verified | Not verified | Not checked | Poor. It's a scene-graph engine with an editor, which conflicts with "state is authoritative, the renderer is derived". | High, and it means adopting the engine |
| **E. rend3 0.3.0** | Skeleton manager exists. No glTF loader in the crate. | Not verified | Not verified | **Archived** on GitHub, last push 2024-07-08. | — | Do not adopt |
| **F. ozz-animation-rs 0.11** | Yes, for animation sampling and skinning math. It is not a renderer and doesn't read glTF. | — | — | Not checked | Possible as an animation library only, with a glTF-to-ozz conversion step | Medium |
| **G. Reuse Create3D's renderer** | No. `renderer/` has no skin or joint references. | — | — | pushed 2026-06-17, MIT/Apache-2.0 | Not useful for this | — |

## Recommendation

**Do not switch yet. Run option B as a timeboxed prototype (S-002) before deciding.**

Reasons:

1. Bevy is the only option verified end to end. Replacing it now means re-proving skinning, PBR and deterministic capture.
2. Its real costs are build size and API churn. Those costs are real but tolerable at this stage.
3. Option B fits the architecture best and matches the proposal. It is also the only one that gives us control over determinism, which is a core requirement. Its price is writing the render path ourselves.
4. Option C is attractive on maintenance, but it's OpenGL, not Vulkan or wgpu, and it still needs skinning written by us.
5. Options D and E are poor fits. D brings its own editor and scene model. E is archived.

Reuse list if we go with B:
- `gltf` crate (Apache-2.0/MIT) for parsing skins, joints and animations.
- Our existing `blob.rs`, adapted from Create3D (MIT/Apache-2.0), and the SHA-256 hashing.
- Optional: `ozz-animation-rs` if we need its deterministic sampler later.

## Prototype criteria for option B (fallback if kiss3d fails)

Go / no-go, all on llvmpipe:

- Renders the `Woman (Rig)` from `input/source/HumanModels.glb` with the `seated_chin_on_right_palm` joint table skinned on the GPU.
- Offscreen PNG with a SHA-256 that repeats across runs.
- Under about 1,500 lines of our own code.
- Clean build time under half of Bevy's. Measure the same way, from a cold cache, for both.
- Output visually matches the M1 photo for CUT-02 closely enough for a human to accept it.

If the prototype misses, keep Bevy and close S-001 with the reasons written here.

## Update 2026-11-29: deep-research results

Full results: [001-research-results.md](001-research-results.md). What changes:

- **New candidate: kiss3d 0.47** (Dimforge, BSD-3-Clause, wgpu 30, revived January 2026). Checked in its source: headless offscreen rendering, GPU skinning where joints are ordinary scene nodes (so joint-table posing should work without clips), PBR with shadows, JPEG via `image`, and an offscreen segmentation snapshot that could replace our mask pass. Not checked: joint-name lookup (nodes don't keep glTF names, we'd map by index), custom cel/outline shaders, determinism, build size.
- **"Trim Bevy" is mostly done already.** The runtime already uses `default-features = false`; the 443 dependencies are the trimmed number. Remaining candidates (`bevy_gizmos_render`, `bevy_anti_alias`, `bevy_post_process`, `scene`) are unmeasured. That belongs to T-026.
- **Ruled out with reasons:** Fyrox (headless drops the renderer; OpenGL), three-d (OpenGL, no skinning), rend3 (archived, no fork), renderling (stale release, rust-gpu toolchain), external-process options (Godot, Blender, headless Chromium).
- **Determinism:** all wgpu options share the same llvmpipe risks. Hashes repeat on one machine; across machines they need a pinned Mesa/LLVM version.

### Revised recommendation

Keep Bevy for now. Replace S-002's target: prototype **kiss3d** (3 days) instead of a renderer of our own, using the go/no-go criteria in the results file. If kiss3d fails on joint posing or determinism, fall back to the original wgpu + gltf prototype. Bevy feature trimming continues separately under T-026.

## Decision (2026-11-29)

- Keep Bevy 0.20 as the renderer for now.
- S-002 is retargeted to a 3-day **kiss3d 0.47** prototype. Go/no-go criteria: section 6 of [001-research-results.md](001-research-results.md).
- If kiss3d fails on joint posing or determinism, S-002 falls back to option B with the criteria above.
- Bevy feature trimming continues under T-026, independent of S-002.

## Notes

- Dependency and build figures come from `cargo tree` and the runtime build in M1, not from a controlled benchmark.
- The GitHub and crates.io figures were read on 2026-11-29. Re-check before deciding.
