# PR plan for m6-sockets

Planned after m6-poses, m6-preview. Estimated 19–28 files and 700–950 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

Extend the core placement model, runtime bone evaluation and MCP tools using calibrated rigs and frame reports.

## Implementation order

1. **T-057** Attach a prop to a named bone with a local offset. Follow the evaluated joint through body rotation, posed frames and clips.

2. **T-062** Resolve world-space head and neck lookAt and limb aimAt independently of body facing.

## Acceptance and limits

Verify prop alignment against reported hand coordinates and target direction across two frames. Cover missing joints, cycles, unreachable targets and undo. Require working bone transforms first. Exclude full-body motion synthesis.

Check hand attachment separately under body rotation, pose overrides and clip playback. Verify head and neck lookAt and limb aimAt for point and moving bone targets with body facing unchanged.
