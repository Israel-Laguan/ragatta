# Spike 010: Real-Agent MCP Composition Retest

Status: prerequisites complete, blocked on direct agent access | Tracker: S-010 | Milestone: M-006

## Gate

Keep this spike blocked until **F-021, F-022, F-023, F-024, F-029, F-030, F-031, F-032, F-033, F-034, T-046, T-070, B-012, and B-013** are done. Check each ticket before moving S-010 out of Blocked; the tracker does not unblock it automatically. See [S-006](006-ai-integration-testing.md#interactive-composition-exercise) for the baseline and workarounds this retest should eliminate.

## Setup

- Use an isolated session and output directory, a documented local renderer, and two licensed character assets with visibly distinct animation samples plus individually selectable trees. Prefer reproducible fixtures; if reusing Sketchfab assets, stage them locally and record asset IDs, versions or hashes, and attribution. No live asset search or credentials should be needed during the run.
- Start with Claude Code as the S-006 comparison. Try Codex and another client or loopback HTTP where available and authorized. Record client, model, transport, renderer, prompt, and status per run. A scripted MCP run can verify behavior but does not count as real-agent coverage. Report unavailable clients or unsupported image content separately.

## Acceptance Run

1. Ask the agent to make two characters dance facing one another in a tree clearing, then create a closer shot with different poses for both, then a first-person shot of the female dancer from the male dancer's viewpoint. Do not prescribe the tool-call sequence.
2. Verify the agent can inspect the asset nodes and clip durations, verify a target-height-based unitScale recommendation, ground and arrange individual trees, and batch a multi-placement edit. Exercise an invalid node or placement ID and verify the failed edit reports an actionable error without partially applying the batch.
3. Verify all three cuts share the same two dancer placements. The second cut changes both pose samples and positions without affecting the first or the base scene. The third uses an evaluated eye/head transform when available and keeps the female framed without the male obstructing the lens. An estimated viewpoint or a cropped dancer is a limitation to record, not a pass for the corresponding check.
4. Capture each shot directly by cut ID and anchor or frame without changing the active cut. Verify the agent receives and uses inline previews to inspect framing, including raised hands. Independently check the three PNGs, dimensions, and reported hashes. Exercise a timestamp-only update and check the still-capture pass schema against the implementation.
5. Save the named session, restart the server, reopen it, and recapture. Verify cuts, pose samples, asset references, and selected cut are preserved, or that the documented fallback applies. Check that a stale explicit save is rejected, a strict open with a missing glTF dependency leaves the current session intact, and a portable export either opens from a clean location or reports its remaining external dependencies explicitly. Use T-046 for independent cross-process sync evidence.

The agent portion must work without shell/file access, manual manifest round-trips, or duplicate dancers. An operator may prepare fixtures, start and restart the server, and independently verify results. Record tool calls, payload sizes, corrective attempts, discrepancies, and any remaining workarounds. Compare render hashes only for equivalent state and renderer, not across arbitrary agent decisions or machines.


## Preflight on 2026-12-19

All 14 gate items are done with T-070. The current Codex session has no direct Ragatta MCP connection. The authorized client must be able to perform the exercise with only the Ragatta tools. No other client or paid run was used. The three-shot acceptance exercise, inline visual corrections, restart and friction comparison remain pending.

The scripted Python stdio MCP client used an isolated temporary session and the local dancing-forest library. Three `inspect_asset` calls succeeded without retries. The same explicit 1.75 m test height was used for arithmetic on each asset, including the forest pack. Each source height times its recommended scale reproduced 1.75 m within 0.00001 m. No height was inferred, no assets were modified and this check produced no PNGs.

| ID | Source height | Recommended unit scale | Selectable nodes | Clip duration | Local scene.gltf SHA-256 |
|---|---:|---:|---:|---|---|
| DANCER | 188.833801 | 0.00926741 | 100 | Take 001, 44.667 s | `51d5ea1d97a3ada4d18d912cb194c53d68adc0226ef1557f8c306a1afb98993c` |
| DANCER_FEMALE | 0.284656 | 6.147765 | 69 | TheFirst_upload, 2 s | `6d0e288ff4224da08aa0fb43e724318cc9f81176f49ce3081401f0565a135e9f` |
| FOREST | 33.754551 | 0.051845 | 63 | None | `474e5559611289a8caabed950ef1bbd49b807c01b765cc6e18bf447e0bd2d999` |

The three local Sketchfab downloads carry their own attribution and licence files. See [automated retest evidence](012-motion-retests.md) for transport coverage and the T-078 head-clearance limitation.

The independent T-046 watcher check passed with two cold editor/watcher pairs. Each pair reproduced the same 160×96 llvmpipe mask after cross-process reload. The SHA-256 was `34d6e73af1629757cfe1e76283ffd3b5b9cac672ce2c1b009b92f7f937a516f9`. Reproduce with `WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test smoke mcp_session_watcher_cold_runs -- --ignored --nocapture`.
