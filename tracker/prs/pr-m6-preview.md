# PR plan for m6-preview

Planned after m6-assets and [#14](https://github.com/Israel-Laguan/ragatta/pull/14). Estimated 15–23 files and 500–750 changed lines including tests, docs and tracker updates. **Bundle before opening.**

**Status (2026-12-18):** T-060 and T-064 implemented on branch `m6-preview` with the hardening pass (head-top estimate, fewer mask renders, collision error, straight-up/down camera, torso fallback, label clamping); tracker items done. Owner waived the 1,000-line cap for this PR (2026-12-18); measured size is recorded in the README row when opened.

Use the same evaluated camera and frame in runtime projection, MCP reporting and optional capture diagnostics.

## Implementation order

1. **T-060** Report visibility, normalized screen position, height, occlusion and evaluated world positions for head, neck and hands. Mark unavailable observations explicitly.

2. **T-064** Draw an opt-in center crosshair, thirds grid, placement boxes and IDs from the same report.

## Acceptance and limits

Check centered, clipped, hidden and overlapping fixtures plus a missing bone. Match overlay bounds to report coordinates. Verify the default capture hash is unchanged. Exclude camera movement and pose authoring.

Include boolean `headClipped`, numeric `headTopMargin`, and torso height fraction in `T-060`'s frame report, and add a fixture check for them so automated pose/framing loops can verify framing directly.
