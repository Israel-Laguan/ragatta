# M-006 motion and retest evidence, 2026-12-19

S-010 awaits a direct Codex MCP connection. S-012 does not depend on RTMW3D matching the Matrix film pose. [T-068](013-pose.md#motion-follow-up-2026-12-19) is closed against its original retargeting and MCP persistence scope. S-012 remains blocked on its own remaining retest and real-agent prerequisites. These results cover scripted regressions using isolated sessions, local assets and software Vulkan on Linux. Neither spike has real-agent acceptance.

## Reproduction

```sh
cargo test -p ragatta-api --test cut_edits -- --nocapture
WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test retests -- --ignored --nocapture --test-threads=1
WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test smoke --test mcp_http authoring
```

The local tests use the S-011 library, its four generated scenes under `spikes/s011-matrix-stress/out` and the licensed models in `input/sketchfab`. Follow [S-011](011-json-packs-crowds-stress.md) to prepare the files. Renderer tests run explicitly so missing files cannot silently count as passes.

## Automated checks

- **POV.** The S-015 Business-Man fixture used a bundled mesh slot with a mapped head and two real eye joints. The camera matched the eye midpoint within 1 cm. Removing both eye mappings selected the head. Removing the head too returned 400 and preserved the scene and previous undo step.
- **Head clearance.** A local glTF fixture placed the same 40 cm crown under the head or its parent. Mesh-sourced tops remained unclipped at both scales. The bone estimate understated crown height by 0.040 m at 0.6 scale and 0.360 m at 1.4 scale. Its excess reported margin measured 0.0083 and 0.0972 respectively at 320×180. Keep bone clearance unverified (T-078).
- **Clip residency.** Two cuts alternated RiggedFigure and CesiumMan playing clip0. Repeated frame-zero reports and 320×180 semantic mask pixels matched across sequence and contact sheet captures. Sequence file digests matched the reported SHA-256. Contact sheet cells have no individual reported digest, so the test compares their decoded pixels directly.
- **Freeze.** The in-process Rust service applied four group edits to a deterministic 245-walker, 50-waiter fixture. In one debug run the walk/wait calls took 427/93 ms at start and 498/108 ms at end. Each undid in one step and redid successfully. All 60 evaluated frames matched the 590-entry per-placement baseline.
- **Facing.** Neo's target yaw matched −90° within 0.5°. Morpheus at (13.42, 1.55) in XZ faces the camera at (14.85, 0.15) at 134.39°. The generator supplies 180°, a 45.61° discrepancy. The test verifies the actual direction and a separate test covers a known forward axis. The original hand-authored comparison remains unresolved (T-079).

## Screen targets

The Rust service used frame zero of each generated cut, preserving the camera, path beats and samples for three principals. The checks evaluate left-to-right neck order and the middle torso fraction with a tolerance of 0.02 at 480×202. Each took four frame-report rounds versus the historical three to six manual iterations. An initial crossing request at 0.30/0.50/0.70 returned torso 0.1802 for 0.23. Spreading the outer targets to 0.24 and 0.76 accommodated the crowd spacing. The other cuts use 0.30/0.50/0.70.

| Cut | Principals from left to right | Measured horizontal coordinates | Torso requested / measured |
|---|---|---|---|
| CROSSWALK | wait_004, wait_007, wait_010 | 0.2390, 0.4922, 0.7689 | 0.23 / 0.2172 |
| BUMP-OTS | bump_a, neo, morpheus | 0.3581, 0.4898, 0.6875 | 0.45 / 0.4403 |
| RED-POV | red_dark_0, red, red_dark_3 | 0.3477, 0.4368, 0.7194 | 0.28 / 0.2655 |
| AGENT-3SHOT | neo, morpheus, agent | 0.3357, 0.4528, 0.6837 | 0.49 / 0.4914 |

The bump's first target missed by 0.134 normalized units. The three close crops had margin violations (T-080). Full crowd occlusion, B-019, sampled freezes, hand sockets and the film comparison await the S-012 gate.

## Transport and manual coverage

The Rust clients exercise stdio MCP, Streamable HTTP MCP and REST with the same storyboard. The script checks invalid edits, unknown bulk members, a vertical facing target, frame without anchor, unmapped POV, the literal placement ID `bulk`, and undo/redo. Overlay captures at 336×144, 144×256 and 160×90 check dimensions and recomputed SHA-256 against the response. The script performs no automatic retries. A separate service test checks framed cameras and group overrides across strict reopen, export and stale-save rejection.

The direct agent runs, interactive viewport and cuts-panel checks, visual comparison of margin warnings and long cut-switch sessions remain pending. [S-010](010-mcp-composition-retest.md) records fixture preparation. No reference frames, model files, sessions or generated images are committed.
