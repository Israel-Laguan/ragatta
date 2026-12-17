# PR plan for m6-framing

Planned after m6-cuts, m6-preview. Estimated 19–28 files and 650–900 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

Use evaluated frame reports in core camera and transform helpers exposed through ragatta-api.

## Implementation order

1. **F-033** Frame a selection with margins and screen targets. Compute static eye-level POV from an evaluated head or eye and identify any fallback.

2. **T-056** Face a point or another placement using body yaw on the base placement or a cut override.

3. **T-058** Apply group or selection movement, pose and visibility to a cut in one operation. Preserve group-local transforms.

## Acceptance and limits

Check projected margins, target order, missing eye data, coincident targets and atomic undo. Confirm a cut edit leaves the base and other cuts intact. Defer continuous tracking and independent head aiming.
