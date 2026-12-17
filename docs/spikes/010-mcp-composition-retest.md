# Spike 010: Real-Agent MCP Composition Retest

Status: blocked | Tracker: S-010 | Milestone: M-006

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
