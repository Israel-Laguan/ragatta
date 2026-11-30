# M4 plan: build the functionality, then the desktop app

Status: in progress, 2026-11-29. M-002 is closed (PR #3 merged). Order is now M-004 (functionality), then M-003 (ragatta-app).
Workstreams A (A1–A3) and B (B1–B2) are implemented; C (particles), D (MCP over HTTP), and E (hardware resource governance) remain in the backlog. Sizes are S (days), M (about a week), L (more), as rough relative effort, not dates.

## 1. Where we are (verified in the code, not assumed)

| Area | Today |
|---|---|
| Passes | `pbr`, `mask`, `depth` (16-bit, linear over 30 m), `cel` (CPU composition of the other three). Deterministic on llvmpipe and on the Intel iGPU, per adapter. |
| Cuts | `CutDef` has `start` and `end` anchors and `durationFrames`. `state_at(cut, frame)` interpolates camera and placement transforms, and `ragatta-cli sequence` / `render_sequence` (REST/MCP) render PNG frame sequences. |
| Beats | `CutDef.beats` is `Vec<CutBeat>` (`light`, `camera_shake`, `placement_path`), evaluated in `state_at` and editable via `list_beats`, `upsert_beat`, and `remove_beat`. Unknown kinds (including `particles` until C1) round-trip. |
| Clips | `bevy_animation` is enabled; `play_clip` seeks `AnimationPlayer` deterministically modulo clip duration for `anim_time_sec`. Poses are joint tables (T-008). |
| API | REST (axum) and MCP over stdio. `rmcp` 3.12. MCP over HTTP (D) is not yet implemented. |
| Resource governance | RAM ladder works. PSI is unavailable on this kernel (B-003) and Intel iGPU reports no DRM VRAM (T-011). |
| CI | fmt, clippy, tests on llvmpipe, including fixture render tests (`assets/test/`). Coverage job runs on main only. |

## 2. Goal and exit criteria

Goal: a scene can be authored once and exported as a deterministic, animated frame sequence, from the CLI and from MCP/REST, with the resource governor trustworthy on this hardware.

M4 is done when all of these hold:
1. `ragatta-cli sequence --cut <id> --fps 24 --out-dir ...` writes one PNG per frame (cel/pbr/depth/mask), and the SHA-256 of every frame is identical across 3 cold runs on llvmpipe (and across 3 on the Intel iGPU).
2. A cut with one beat of each kind (light, camera shake, placement path, particles) renders, and its frames differ where the beat is active and match the no-beat render where it is not.
3. A character plays a baked clip at a requested time deterministically (CesiumMan in CI; T-039's CHAR-SKETCHFAB-A, Basic Human Male, `male_Walk` locally).
4. MCP is reachable over HTTP with a smoke test, alongside stdio.
5. GPU memory is read on the Intel iGPU and feeds `ResourcePolicy`; PSI either works or is documented as a kernel setting with a graceful fallback.
6. CI is green and exercises 1 to 4 without gitignored models.

## 3. Workstreams

### A. Frame sequences and clip playback (foundation, do first)
Everything else (beats, particles) needs "state at frame f", so this comes first.
- **A1 (M)** `state_at(cut, frame)` as a pure function in `ragatta-core`: interpolate camera and placement transforms between anchors over `durationFrames` (easing: linear first). Unit-tested without a GPU.
- **A2 (M)** Clip playback in the runtime: add `bevy_animation`, sample a clip at `anim_time_sec` deterministically (seek, no wall clock). **Includes T-035** (CHAR-SKETCHFAB-A pose through its clip; B-009's floating-head and cloth defects belonged to the tactical model, which T-039 replaced).
- **A3 (S)** `ragatta-cli sequence` and a REST/MCP `render_sequence` over the warm engine, with a per-frame progress event on the bus. Output: PNG sequence. Video (ffmpeg) is out of scope unless you ask.
- Risk: `bevy_animation` increases build cost and dependencies. T-026 trimmed 445 to 362 dependencies and 205 to 157 s clean build, so measure before and after and record both.

### B. Timeline beats (needs A1)
- **B1 (M)** Typed `CutBeat` in `ragatta-core`, replacing the opaque `Vec<Value>`. Keep manifest round-tripping: unknown kinds stay readable. Kinds: `light` (intensity/colour keyframes), `camera_shake` (seeded noise from `deterministicSeed`), `placement_path` (waypoints with speed), `particles` (see C).
- **B2 (M)** Evaluate beats inside `state_at`; API tools to list, upsert and delete beats (undoable `Diff`s, like the rest).
- Risk: seeded shake must not use wall-clock or thread RNG. The seed already exists in the manifest.

### C. Particles (spike first)
- **C0 (S, spike)** `bevy_hanabi` 0.20.0 depends on `bevy ^0.20` (checked on crates.io), so it matches our Bevy. Question to answer with numbers: is a seeded hanabi system byte-identical across 3 cold runs on llvmpipe and on the Intel iGPU, and what does it add to build time and dependencies? Decision rule: identical hashes and under about +20% clean build, otherwise fall back to a CPU-simulated seeded particle system rendered as instanced quads.
- **C1 (M to L)** Particle beat kind on whichever backend C0 picks, plus an example.

### D. MCP over HTTP (independent, can run in parallel)
- **D1 (S to M)** Rename F-005 from "SSE" to **streamable HTTP**: `rmcp` 3.12 exposes `transport-streamable-http-server` and only a client-side SSE feature, and streamable HTTP is the transport the MCP spec now uses. Mount it on the existing axum server, bind to loopback by default, keep stdio.
- Risk: exposing tool control over HTTP. Loopback only by default, and an explicit flag plus a token for any other bind.

### E. Resource governance (independent, spike-shaped)
- **E1 (S)** B-003: check `/proc/pressure` and the kernel config (`CONFIG_PSI`, `psi=1` boot parameter) before touching code. The tracker note already says this. Outcome is either a documented setting or "RAM-only fallback is the supported mode".
- **E2 (M)** T-011: read GPU memory through `VK_EXT_memory_budget` (via wgpu's Vulkan hal on the render thread), feed `ResourceSnapshot`, test on the Intel iGPU and fall back cleanly on llvmpipe.

### F. Polish (pick with you; none are committed)
Candidates that came out of M2 measurements, with evidence:
- A `--no-shadows` / per-scene shadow switch and a documented crowd recipe (shadows are about 60% of per-placement cost; see the T-014 note).
- Real two-tone cel (separate the shade from albedo with an unlit albedo pass); today it is a luma threshold on the lit result.
- Per-scene depth range instead of the fixed 30 m.
- T-034: re-compose the example manifest for the classroom (students currently clip through desks).
- Normal map and metallic/roughness override slots (textures are base colour only).

## 4. Order and dependencies

```mermaid
flowchart LR
  A1[A1 state_at] --> A3[A3 sequence CLI/API]
  A1 --> B1[B1 typed beats] --> B2[B2 evaluate + API]
  A2[A2 clips + T-035] --> A3
  C0[C0 particle spike] --> C1[C1 particle beat]
  B2 --> C1
  D1[D1 MCP over HTTP]
  E1[E1 PSI check] --> E2[E2 VK memory budget]
```

Suggested PR slicing (one PR each, tracker updated inside the same PR, per the done-at-PR-ready rule):
1. A1 + A3 (sequence without beats). Smallest end-to-end slice, and it unlocks everything.
2. A2 + T-035.
3. B1 + B2.
4. C0 (spike note only), then C1.
5. D1, and E1 + E2, in any order, alongside the above.
6. F items you select, last.

## 5. Decisions (confirmed by the owner, 2026-11-29)

1. Order: M-004 (functionality) before M-003 (desktop app). T-034 and T-035 moved into M-004.
2. F-005 is now "MCP over streamable HTTP" (loopback by default, explicit flag plus token for anything else).
3. Sequence output is a PNG sequence only; no ffmpeg step.
4. Particles follow the C0 rule: `bevy_hanabi` only if byte-identical across 3 cold runs and under about +20% clean build, else CPU-seeded instanced quads.
5. Polish (section F): nothing committed except T-034. Pick more later, with evidence.

### Tracker mapping

| Plan | Item | Plan | Item |
|---|---|---|---|
| A1 | T-036 | C0 | S-005 |
| A2 (includes T-035) | F-007 | C1 | F-009 |
| A3 | F-008 | D1 | F-005 |
| B1 | T-037 | E1 | B-003 |
| B2 | T-038 | E2 | T-011 |

## 6. Risks to watch

- **Determinism across adapters:** hashes are stable per adapter, not across adapters (Intel differs from llvmpipe for pbr, depth and cel). Tests assert same-adapter reproducibility only; keep it that way.
- **Build cost:** every new Bevy feature or crate (animation, hanabi) is measured against the T-026 baseline.
- **Scope creep in "polish":** it has no items yet, so nothing is committed until you pick.
- **CI cost:** sequence tests must use the fixture scene and small frame counts.
