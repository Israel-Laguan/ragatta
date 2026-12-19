# PR plan for m6-motion-followup

Follow-up to #23 (m6-motion, merged 2026-12-19: T-055 and T-061 done, T-068 calibration built but **not converged**). This plan fixes what review found wrong with the calibration loop and adds the missing combined regression. T-068 stays open and S-012 blocked until the gate below passes. See [sizing and completion rules](README.md#sizing-and-completion).

## Findings and required follow-up

| Priority | Finding | Required follow-up |
|---|---|---|
| P0 | **False calibration convergence**: fallback rotations and unmeasured facing count as zero residual | Exclude fallback rotations and unmeasured facing from residuals. Require a confident torso and the relevant limb measurements before reporting convergence. |
| P0 | **T-068 remains unconverged** | Add a detector-independent forward-kinematics check against rendered rig landmarks, and correct framing, before refining pose angles. |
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

## Gate for closing T-068 and unblocking S-012

Both rigs show meaningful measurements, residuals below 5°, acceptable framing (`headClipped == false`, sensible `torsoHeightFraction`), persistence after reload, and a successful visual review. T-055 and T-061 stay done.

## Estimate and limits

Not yet sized; size it before opening and split at an item boundary if it exceeds 25-100 files or 1,000 changed lines (a waiver is not assumed). The closed loop still needs rtmlib/ONNX models, `cv2` and `renders/matrix-ref`, none of which are committed.
