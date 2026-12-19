# PR plan for m6-retests

Bundled with [m6-motion-followup](pr-m6-motion.md) on 2026-12-19 under the owner's single-branch line-cap waiver. T-070 and the automated regressions landed in the working tree. [Test evidence](../../docs/spikes/012-motion-retests.md) records the limits of the isolated fixtures, the original yaw discrepancy, and pending real-agent and manual checks. This Codex session lacks direct Ragatta MCP access for S-010. Any authorized client with direct access may run its acceptance procedure. S-012 does not require T-068’s expanded film-pose matching gate.

Merges the former m6-forest-retest (S-010) and m6-stress-retest (S-012) plans. Both retests share one regression and manual QA pass over the M-006 tools.

**Prerequisites.** Planned after [#18](https://github.com/Israel-Laguan/ragatta/pull/18), m6-assets, [#14](https://github.com/Israel-Laguan/ragatta/pull/14), m6-cuts, m6-preview, m6-characters, m6-motion (T-068) and [#20](https://github.com/Israel-Laguan/ragatta/pull/20), m6-sockets.

**Original estimate.** 16–28 files and 600–950 changed lines, including regression tests, docs and tracker updates. **Bundle if below 25 files**, with the next compatible planned item in dependency order. See [sizing and completion rules](README.md#sizing-and-completion).

**Gates.** Check item status separately from branch merges.
- S-010 stays blocked until F-021 through F-024, F-029 through F-034, T-046, T-070, B-012 and B-013 are all done.
- S-012 stays blocked until S-013, S-014, S-015, T-057, T-060, T-062 and T-069 are done. T-068 is closed against its original retargeting and MCP persistence scope, with pose JSON and modular characters demonstrated.

S-010 can run through any authorized client as soon as its gate passes. Record its evidence then and open the PR once S-012 is also complete.

## Implementation order

1. **S-010.** Follow [the S-010 procedure](../../docs/spikes/010-mcp-composition-retest.md). Run the three forest shots through a real agent with isolated fixtures. Exercise:
   - invalid edits and independent samples;
   - POV and inline preview;
   - save/reopen, revision protection and portable export.
2. **S-012.** Follow [S-011](../../docs/spikes/011-json-packs-crowds-stress.md) with `spikes/s011-matrix-stress`. Exercise the Editor, Theater and Human Pose operations through MCP. Recheck:
   - the B-019 correction;
   - cut sheets and the sampled freeze;
   - hand attachment across the crossing, bump, POV and frozen group shots.
3. **Regression tests.** Automate what the retests reveal, as listed below.
4. **Manual QA.** Run the checklist below and record the results with the spike evidence.

## Regression tests (automated)

Add these to the workspace tests. Mark a test `#[ignore]` with a documented command when it needs a GPU or local-only assets, as `mcp_session_watcher_cold_runs` is.

- **POV on a real rig (F-033).**
  - Map `head`, `eye.L` and `eye.R` on an S-015 modular character.
  - `frame_cut` with `pov_placement_id` returns `eyeSource: "eyes"`, and the camera sits within 1 cm of the eye midpoint from `frame_report`.
  - With the eyes unmapped, it falls back to `"head"`.
  - With neither mapped, it returns 400 and leaves the scene and history unchanged.
- **Head clearance on scaled rigs (F-033).** Use rigs at scale 0.6 and 1.4.
  - A mesh-sourced head top reports `headClipped: false` after `frame_cut`.
  - A bone-sourced one reports `headClearance: "unverified"`.
  - Record how far the bone estimate is off at each scale. This decides whether bone clearance can become a guard.
- **Clip residency (T-060 fix from #18).** Alternate the visible clip-playing characters across two cuts through `frame_report`, `render_sequence` and `export_contact_sheet`. Each character's silhouette pixels must match at the same frame no matter what rendered before it.
- **Bulk edits at crowd scale (T-058).**
  - Rebuild the S-011 freeze: 245 walkers × 2 anchors, and hide the 50-person waiting crowd. Use `apply_cut_overrides` with `group_id`: four calls instead of 590 per-placement overrides.
  - `state_at` must match the per-placement scene on every frame.
  - Each call is one undo step.
  - Record the time per call.
- **Facing (T-056).** Replay S-011's hand-computed yaws: "Morpheus faces camera" (a `camera` target in cut scope) and "Neo turns to the agent" (a placement target). Each must match the recorded value within 0.5°. Also cover an asset with a known `forwardAxis`.
- **Screen order (F-033).** Frame the four S-011 film reference shots with `frame_cut` screen targets.
  - Assert left/right order and torso fraction from the frame report.
  - Record render rounds per shot against the S-011 baseline of 3–6 manual iterations.

## Manual QA checklist

The checked items below record the actor shown in each item. They are operator or automated checks unless explicitly labeled **real agent**; operator results do not satisfy real-agent acceptance. Retest 2 evidence: [012](../../docs/spikes/012-motion-retests.md#retest-2-operator-qa-2026-12-19). S-010 save/reopen/export evidence: [010](../../docs/spikes/010-mcp-composition-retest.md#clean-real-agent-acceptance-run-retest-2-2026-12-19).

Run this with a real agent and record the client and transport for every item. After each failed call, confirm that `get_scene` and the undo history are unchanged.

- [x] **API regression/operator checks:** Call `frame_cut`, `face_placement` and `apply_cut_overrides` over stdio MCP, Streamable HTTP and REST, including these errors:
  - `frame` without `anchor`;
  - a POV placement with no eyes or head;
  - a facing target straight above;
  - a bulk edit with one unknown id.
- [x] **Operator:** Check each `frame_cut` result visually with `capture_still` and `overlay: true`. Targets should sit on the requested thirds or centre, silhouettes inside the margins, and the head top unclipped. Compare every reported `marginViolations` with what the image shows.
- [ ] Undo and redo every edit above in ragatta-app as well as through the API. *API side passed in retest 2; the ragatta-app viewport and cuts-panel checks are still pending because no desktop automation was available.*
  - After `frame_cut`, the live viewport camera stays where it was, and the cuts panel shows the new anchor camera.
  - After `apply_cut_overrides`, one undo restores every placement.
- [x] **Operator:** Save, reopen and export a session after `frame_cut` and bulk edits. The anchor cameras and overrides must round-trip, and revision protection must still reject a stale save. *Retest 2: a `frame_cut` end camera and a 2-placement bulk override in session `qa-rt` both round-tripped through a fresh-process strict open. The 420×180 overlay recapture was byte-identical, the stale save returned 409 and the export had no unresolved dependencies. The S-010 session also passed.*
- [x] **Operator:** Add a placement with the id `bulk` and set a single override on it over REST (`PUT /api/v1/cuts/{id}/overrides/bulk` with no selection).
- [x] **Operator:** Repeat the forest and Matrix shots after switching cuts many times in one session. Watch for characters that vanish from masks or stills (the clip residency regression).
- [x] **Operator:** Check margins and screen targets at non-default sizes: very wide (21:9), portrait and a small 160×90 preview (420×180, 180×320, 160×90).

## Acceptance and limits

**For every run, record:**
- client and transport;
- tool calls, retries and limitations;
- PNG dimensions, plus each file's SHA-256 recomputed and compared with its reported hash.

**Rules for the run:**
- Use only authorized clients and assets.
- Keep credentials, raw paid-run artifacts, generated scenes, reference frames and local renders out of Git.
- Scripted T-046 evidence alone cannot pass S-010.

**S-010.** Compare workflow friction with S-006. Record any use of `frame_report` and the `capture_still` `overlay` flag, and any gaps they leave.

**S-012.** Compare the four compositions with the local references using frame reports, occlusion, pose and socket alignment. Record from `frame_report`:
- `visibleFraction`;
- `headClipped`, `headTopMargin` and `headTopSource`;
- `torsoHeightFraction`;
- each `unavailable` reason.

Use `overlay` for the review images.

**Follow-ups filed by retest 2:** T-081 (scale recommendation), B-022 (socket node names), T-082 (fixture bone maps), T-083 (overlay filtering), T-084 (S-012 compositions vs film).

**Gaps.** Record unavailable fixtures and workarounds explicitly. File a follow-up item in M-006 for every missing capability or failed check, linked to the retest, before closing either spike.
