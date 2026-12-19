# M6 character implementation

After [#19](https://github.com/Israel-Laguan/ragatta/pull/19) and [#20](https://github.com/Israel-Laguan/ragatta/pull/20), m6-sockets, before S-012. Estimate 30–45 files and
850–1,000 changed lines. Split at the task boundary if needed.

1. T-068 (open: split from T-069, which is done on m6-characters) — Convert [canonical VRM 1.0 poses](../../docs/spikes/013-pose.md)
   through calibrated rig profiles (`fit_ik.py` pattern: coarse-to-fine `root_yaw`, `±15°` `spine[1]` bound, auto-detected knee-bend sign, `resetToBindPose` handling, and `±yaw` occlusion/VLM disambiguation). Verify with 17-joint closed-loop `--diff` (`PCK@0.15th`, `sw/th`, `headClipped == false`), missing joints, twist limits, moving/frozen clip layering, and persistence after reload.
2. T-069 — Implement [slot assembly](../../docs/spikes/015-characters.md)
   using the `rebind_skinned_mesh` + `SkinnedMeshInverseBindposes` validation pattern in `crates/ragatta-runtime/tests/modular_skinning.rs` (plus Option A single-glTF visibility fast path), preferring clean Y-up T-pose rigs over `-90°` `Rig` parent rigs (`SUIT`). Verify skin compatibility, independent swaps, sockets and reload via MCP. Require author, source, version and license evidence for each mesh and texture. Reject unknown terms.

Require demonstrated support for both tasks before the stress retest.

From m6-preview (T-060): the closed-loop `headClipped == false` and torso checks can read `frame_report` (`headClipped`, `headTopMargin`, `torsoHeightFraction`) instead of the spike script. Canonical nodes must be resolvable: map them in `boneMap` when the rig's node names differ (unmapped names are used as written); unresolved values report `missingBone`. Torso height uses `upper_arm.L/R` and `thigh.L/R`, falling back to `chest`/`neck` and `pelvis`/`spine`.
