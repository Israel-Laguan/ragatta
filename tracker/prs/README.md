# PR plans

One row per PR: which tracker items it carries. Items stay the source of truth in `items.json` (edit them with `tracker.py` only).
A plan file (items, order, file estimate) lives here only while its PR is planned or open; stage deletion and the PR link in the final closeout commit so they land on main with the merge.

**Sizing rule:** aim for 25-100 files and at most 1000 changed lines per PR (additions + deletions, including mechanical files such as tracker, lockfiles and generated files). Below 25, fold in the next items rather than opening a small PR. Over 100 files or 1000 lines, split at an item boundary and report the exact size; exceeding the line cap requires an explicit owner waiver recorded in the plan.

| PR | Branch | Items | Status |
|---|---|---|---|
| #1 | m-002-cli-optimizations | T-023 | merged 2026-11-29 |
| #2 | tracker-m002-merged | M-002 attribution, CI | merged 2026-11-29 |
| #3 | tracker-pr2-done | rendering, performance | merged 2026-11-29 |
| #4 | m4-frame-sequences | M-004 frame sequences, beats, B-010 | merged 2026-11-29 |
| #5 | m4-mcp-http-particles-psi-gpu | F-005, S-005, F-009, B-003, T-011, B-011 | merged 2026-11-30 |
| #6 | m4-boxes-character | F-010, T-041, T-042, T-034, T-039, T-040 | merged 2026-11-30 |
| #7 | m3-app-shell | M-004 close-out, all of M-003 (F-011..F-016) | merged 2026-12-01 |
| #8 | m5-scene-groups | M-005: T-044, F-017, F-018, T-045, F-019, F-020 | merged 2026-12-15 |
| #9 | s-009-yaml-scenes | S-009 decision, S-011 results, B-016, B-014, B-017, T-051, T-049, T-050, T-048, T-054, T-053, T-052, B-018, B-019 (B-015 not reproduced, guard test only) | merged 2026-12-16 |
| [#10](https://github.com/Israel-Laguan/ragatta/pull/10) | m6-sessions | F-021, F-022 | merged 2026-12-16. 35 files, 2,537 changed lines (+2,330 / −207). Owner waived the line cap for #10 only. |
| [#11](https://github.com/Israel-Laguan/ragatta/pull/11) | m6-authoring | S-014, S-013, S-015 | merged 2026-12-17. T-068 and T-069 remain open for S-012. |
| [#12](https://github.com/Israel-Laguan/ragatta/pull/12) | m6-authoring-deepen | S-013, S-014, S-015 follow-up | merged 2026-12-17 |
| [#13](https://github.com/Israel-Laguan/ragatta/pull/13) | m6-ai-api | F-023, B-012 | merged 2026-12-17 |
| [#14](https://github.com/Israel-Laguan/ragatta/pull/14) | m6-capture | F-024, F-031, T-046, B-013, B-020 | merged 2026-12-17. 25 files, 1,016 changed lines (+905 / −111), 16 over the 1,000-line cap after final review fixes. |
| [#15](https://github.com/Israel-Laguan/ragatta/pull/15) | m6-assets | F-032, F-030 | merged 2026-12-17. 33 files, 1,935 changed lines (+1,785 / −150); owner-authorized single-PR size waiver. |
| [#16](https://github.com/Israel-Laguan/ragatta/pull/16) | m6-cuts | F-029, F-034 | merged 2026-12-18. 27 files, 1,176 changed lines (+1,066 / −110); owner-authorized line-cap waiver. |
| [#17](https://github.com/Israel-Laguan/ragatta/pull/17) | m6-preview | T-060, T-064 | merged 2026-12-18. 25 files, 1,042 changed lines (+982 / −60). Owner waived the line cap. |
| [#18](https://github.com/Israel-Laguan/ragatta/pull/18) | m6-framing | F-033, T-056, T-058, T-060 renderer fix | merged 2026-12-18. 29 files, 1,756 changed lines (+1,665 / −91). Owner's merge recorded as acceptance of the over-cap size (waiver documented retrospectively). |
| [#19](https://github.com/Israel-Laguan/ragatta/pull/19) | m6-poses | T-059, T-065, T-063; #18 closeout | merged 2026-12-18. 39 files, 1,022 changed lines (+896 / −126), 22 over the line cap after review fixes. Owner's merge recorded as acceptance of the over-cap size (waiver documented retrospectively). |
| [#20](https://github.com/Israel-Laguan/ragatta/pull/20) | m6-sockets | T-057, T-062 | merged 2026-12-18. 24 files, 1,358 changed lines (+1,276 / −82). Owner's merge recorded as acceptance of the over-cap size (waiver documented retrospectively). |
| [#21](https://github.com/Israel-Laguan/ragatta/pull/21) | m6-fx | T-066, B-021 (B-015 stays in backlog) | merged 2026-12-19. 25 files, 993 changed lines (+800 / −193). |
| [#22](https://github.com/Israel-Laguan/ragatta/pull/22) | m6-characters | T-069 (T-068 moved to m6-motion) | merged 2026-12-19. 29 files, about 1,250 changed lines (+1,170 / −80) after review fixes; 1,016 at first review. Owner waived the 16-line overage; the review fixes (about 200 lines, mostly tests) are not covered by that waiver. |
| [#23](https://github.com/Israel-Laguan/ragatta/pull/23) | m6-motion | T-055, T-061, T-068 | merged 2026-12-19: 38 files, about 1,940 changed lines (+1,565 / −374). Owner waiver granted 2026-12-19 for one bundled PR over the line cap. T-055 and T-061 done; T-068 calibration built but not converged, so T-068 stays open and S-012 blocked. |
| [#25](https://github.com/Israel-Laguan/ragatta/pull/25) | m6-visual | S-008, T-043, S-007, T-067, T-073 | open: 22 files, about 612 changed lines (+413 / −199). |

## Planned PRs

Estimates include tests, docs and mechanical changes. Each row owns its listed items. Dependencies refer to merged work or earlier items in the same bundle. Independent work can proceed in parallel.

| Plan | Branch | Items in order | Dependencies and estimates |
|---|---|---|---|
| [Motion](pr-m6-motion.md) and [retests](pr-m6-retests.md) | m6-motion-followup | T-068, T-070, combined motion and retest regressions, S-010 and S-012 | Owner approved one combined branch over 1,000 changed lines on 2026-12-19. T-070 done. This Codex session lacks direct Ragatta MCP access for S-010. Any authorized client with access may proceed. T-068 is complete against its original retargeting and MCP persistence scope. S-012 remains blocked on its scene retest and direct-agent prerequisites. See the motion plan for measured size. |
| [Plan](pr-m7-reactive.md) | m7-reactive | F-025, F-026 | After M-006 closes. 28–36 files, 850–1,000 lines. |
| [Plan](pr-m7-recovery.md) | m7-recovery | F-027, F-028 | After m7-reactive. 25–32 files, 700–950 lines. Closes M-007. |
| [Plan](pr-m8-canonical-rig.md) | m8-canonical-rig | T-090, T-091, T-092, T-093, T-094, F-036, S-018 | M-008 independent of M-007; likely split at T-092\|T-093 into m8-canonical-rig and m8-rebake. |
| [Plan](pr-m9-teatrino-prep.md) | m9-teatrino-prep | T-095, T-072, T-071, F-035, T-096, T-097, F-037, T-098 | M-009 after M-008 closes; expect split after T-095 migration. |

## Sizing and completion

- Bundle small groups with compatible adjacent items in dependency order. Recalculate unique files and additions plus deletions before opening. If the bundle exceeds either cap, split at an item boundary and report the measured size. Keep a group planned if no compatible bundle fits.
- For code changes, run Cargo formatting checks, workspace Clippy across all targets with warnings denied, and workspace tests before committing. Update API documentation and transport tests with each changed tool. Use recorded spike evidence unless a retest specifically requires an authorized run.
- Update item statuses and record evidence through `tracker.py`. Mark delivered items done when ready for merge. In the closeout commit replace the plan link with the PR number and remove the completed plan. Preserve any unfinished items in the planned list.
- Keep S-010 and S-012 blocked until their respective gates pass. If research leaves a required capability missing, add an implementation item to M-006 and link it to the dependent retest.
- Close M-006 only after all required children and both retests are complete. At closeout, a reproduced B-015 blocks closure. If still unconfirmed, record the review and run `python3 tracker/tracker.py milestone B-015 -` to retain it in backlog. T-043 remains an independent task bundled with visual work.
- Start M-007 only after M-006 closes.
- M-008 may run in parallel with M-007; M-009 starts after M-008 closes; `il_teatrino` is seeded only after M-009's seed plan.
