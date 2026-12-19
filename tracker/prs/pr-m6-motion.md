# PR plan for m6-motion-followup

Follow-up to #23. This branch fixes motion regressions and expands pose-reference calibration. The original T-068 scope covers canonical pose conversion, rig calibration, named-pose MCP application and persistence. Reference extraction and film-pose reproduction are separate research and tracked in S-017. See [sizing and completion rules](README.md#sizing-and-completion).

## Findings and required follow-up

| Priority | Finding | Required follow-up |
|---|---|---|
| P0 | **False calibration convergence**: fallback rotations and unmeasured facing count as zero residual | Exclude fallback rotations and unmeasured facing from residuals. Require a confident torso and the relevant limb measurements before reporting convergence. |
| P0 | **Initial calibration loop lacked independent evidence** | Add a detector-independent forward-kinematics check against rendered rig landmarks, and correct framing, before refining pose angles. Implemented below. |
| P1 | Stale detection cache | Key extracted detections by image content and extraction configuration; invalidate stale results when calibration is rerun. |
| P1 | Incorrect iteration evidence | Keep the winning iteration's mirror parameters and framing metrics. Handle empty detections without crashing. |
| P1 | No combined motion regression | Two independent follow cameras tracking the same curved shared path at start, midpoint and end, including editing, reload and random access. |

## Verified calibration evidence (2026-12-19)

| Rig | Reference | Measured joints | Maximum bone residual |
|---|---|---:|---:|
| RiggedFigure | shot-10 | 0 | Unmeasurable |
| RiggedFigure | f-048 | 7 | 75.25° |
| CesiumMan | shot-10 | 6 | 7.41° |
| CesiumMan | f-048 | 16 | 22.92° |

False-positive repro: with a single confident nose landmark, the current implementation returned zero facing and zero bone residuals, i.e. "converged". Baseline verification at #23: 13 motion tests and 10 portable pose tests pass; one timing benchmark is intentionally ignored.

## T-068 scope decision

The 5° detector-angle gate was added during implementation and tests a broader goal than T-068’s original title. T-068 is now closed against its original scope. Canonical pose conversion and rig calibration cover both bundled rigs. Named-pose application, frame reporting, strict save/reopen, and clip layering have MCP regression coverage. Iterative MCP calibration also persisted on both bundled rigs and the three optional human rigs. This closure makes no claim that RTMW3D reproduces the officer’s film pose. S-017 tracks detector and reference-pose work. S-012 remains blocked on its own scene retest and real-agent prerequisites.

## Implementation and sizing

**Owner waiver, 2026-12-19.** Motion alone was below 25 files. The owner approved including T-070 and [the retest work](pr-m6-retests.md) on this branch and waived the 1,000-line cap for this bundle only.

Measured against main including new files and tracker changes: 40 files, 2,157 changed lines (+1,906 / −251).

The combined path regression, confidence and cache fixes, renderer landmark checks and winning-iteration persistence are implemented. [Four calibration runs](../../docs/spikes/013-pose.md#motion-follow-up-2026-12-19) failed the expanded film-pose reproduction gate. [Two additional local rigs](../../docs/spikes/013-pose.md#human-proportions-on-two-local-rigs) improved framing. SUIT met both numerical thresholds but failed [visual review of the officer writing a ticket](../../docs/spikes/013-pose.md#officer-writing-a-ticket-f-048). [Rocketbox](../../docs/spikes/013-pose.md#microsoft-rocketbox-follow-up) passed `shot-10` and missed the `f-048` target at 8.48°. T-068 is closed against original scope. S-012 remains blocked on its independent retest and real-agent prerequisites. A [detector audit](../../docs/spikes/013-pose.md#t-068-detector-audit-2026-12-19) confirmed crop truncation, facing bias, and gaps in the angle gate. S-017 tracks that follow-up. T-070 passed, and S-010 awaits the authorized real-agent connection. See [retest evidence](../../docs/spikes/012-motion-retests.md) for T-078 through T-080. Keep both plans until their outstanding work is resolved.
