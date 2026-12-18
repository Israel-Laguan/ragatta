# PR plan for m6-framing

Planned after m6-cuts (merged in #16) and m6-preview. Estimated 19–28 files and 650–900 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

**Measured (2026-12-18):** 26 files, 1,465 changed lines (+1,411 / −54), including the m6-preview closeout commit (20 lines) and a T-060 renderer fix found while checking framing against real renders. That is over the 1,000-line cap, so it needs an owner waiver before opening (pending). No deferred items were pulled in.

Use evaluated frame reports in core camera and transform helpers exposed through ragatta-api.

## Implementation order

1. **F-033** Frame a selection with margins and screen targets. Compute static eye-level POV from an evaluated head or eye and identify any fallback.

2. **T-056** Face a point or another placement using body yaw on the base placement or a cut override.

3. **T-058** Apply group or selection movement, pose and visibility to a cut in one operation. Preserve group-local transforms.

## Acceptance and limits

Check projected margins, target order, missing eye data, coincident targets and atomic undo. Confirm a cut edit leaves the base and other cuts intact. Defer continuous tracking and independent head aiming.

Use viewport-matched camera framing (`screen_u`, `screen_v`, `torso_height_frac` with a top-of-head clearance guard `headClipped == false`, as proven in `spikes/s013-pose-retarget/closed_loop.py`) for `F-033`, and distinguish camera-relative vs. world-space `facing` for `T-056`.

**From m6-preview (T-060, T-064):** use the shipped `frame_report` instead of re-deriving projection. Per placement it gives `screen`, `bounds`, `height`, `visibleFraction`, head/neck/hand `world` and `screen`, `headTopMargin`, `headClipped` (true below 0.04) and `torsoHeightFraction`, with `null` plus an `unavailable` reason for missing data (`missingBone`, `noSkeleton`, `behindCamera`, `noInFrameSilhouette`). Reuse `ragatta_capture::frame::project` for margins and screen targets; it matches the renderer's camera. The overlay flag on `capture_still` is available for checking framing visually. `headTopMargin` uses `headTopSource`: `mesh` (head meshes' top through their evaluated transforms) or `bone` (head bone + an unscaled, untilted 0.2 m). The `bone` estimate can understate the head top on scaled rigs, so do not use `headClipped == false` as a clearance guard for `bone`-sourced heads until a scaled or mesh-based check exists.
