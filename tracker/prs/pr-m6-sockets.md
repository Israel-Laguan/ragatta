# PR plan for m6-sockets

Planned after [#19](https://github.com/Israel-Laguan/ragatta/pull/19), m6-preview. Estimated 19–28 files and 700–950 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

**Measured (PR #20, after review fixes):** 23 files, 1,346 changed lines (+1,264 / −82). That is over the 1,000-line cap. T-057 and T-062 share the core contract, validation and the runtime rig pass, so splitting at the item boundary would duplicate that work. Merging needs the owner's explicit waiver, recorded here.

Extend the core placement model, runtime bone evaluation and MCP tools using calibrated rigs and frame reports.

## Implementation order

1. **T-057** Attach a prop to a named bone with a local offset. Follow the evaluated joint through body rotation, posed frames and clips.

2. **T-062** Resolve world-space head and neck lookAt and limb aimAt independently of body facing.

## Acceptance and limits

Verify prop alignment against reported hand coordinates and target direction across two frames. Cover missing joints, cycles, unreachable targets and undo. Require working bone transforms first. Exclude full-body motion synthesis.

Check hand attachment separately under body rotation, pose overrides and clip playback. Verify head and neck lookAt and limb aimAt for point and moving bone targets with body facing unchanged.

**From m6-preview (T-060):** the runtime already evaluates bone world positions: `Placed` and `Studio::landmarks` in `crates/ragatta-runtime/src/studio.rs` resolve canonical names through the asset's `boneMap` (unmapped names are used as node names) and read `GlobalTransform`. Extend that lookup for sockets rather than adding a second one. `ragatta_capture::frame::project` gives world-to-screen for lookAt/aimAt checks. "Reported hand coordinates" means `frame_report` `landmarks["hand.L"/"hand.R"].world`, so verify prop alignment against it.
