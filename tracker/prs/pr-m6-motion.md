# PR plan for m6-motion

Planned after m6-cuts, m6-framing. Estimated 15–23 files and 500–800 changed lines including tests, docs and tracker updates. **Bundle before opening.** See [sizing and completion rules](README.md#sizing-and-completion).

Extend core beat and camera evaluation plus MCP authoring after the static composition work.

## Implementation order

1. **T-055** Follow a placement over a cut with camera offset and look target evaluated at the requested frame.

2. **T-061** Share action beats across coverage cuts while preserving cut-local cameras and timing.

## Acceptance and limits

Compare two cameras on the same action at start, midpoint and end, including a curved path. Verify deterministic random access, missing references and compatibility with inline beats. Exclude unrelated timeline editing.

Reference one shared beat from both cuts. Edit it once and verify both change after reload while each camera and local timing remain independent.
