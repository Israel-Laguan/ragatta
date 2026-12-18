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

## Planned PRs

Estimates include tests, docs and mechanical changes. Each row owns its listed items. Dependencies refer to merged work or earlier items in the same bundle. Independent work can proceed in parallel.

| Plan | Branch | Items in order | Dependencies and estimates |
|---|---|---|---|
| [Plan](pr-m6-cuts.md) | m6-cuts | F-029, F-034 | Planned after #14. Implemented at 19 files, 835 changed lines (+753 / −82), including tracker updates. Under 25 files, but m6-preview would push the combined change beyond the 1,000-line cap; no smaller compatible adjacent item is planned. |
| [Plan](pr-m6-preview.md) | m6-preview | T-060, T-064 | Planned after m6-assets and #14. 15–23 files, 500–750 lines. Bundle before opening. |
| [Plan](pr-m6-framing.md) | m6-framing | F-033, T-056, T-058 | Planned after m6-cuts, m6-preview. 19–28 files, 650–900 lines. Bundle if below 25 files. |
| [Plan](pr-m6-poses.md) | m6-poses | T-059, T-065, T-063 | Planned after m6-assets, m6-authoring. 18–27 files, 600–850 lines. Bundle if below 25 files. |
| [Plan](pr-m6-sockets.md) | m6-sockets | T-057, T-062 | Planned after m6-poses, m6-preview. 19–28 files, 700–950 lines. Bundle if below 25 files. |
| [Plan](pr-m6-fx.md) | m6-fx | T-066, B-021, B-015 (conditional) | Planned after m6-sockets. 16–24 files, 550–850 lines. Bundle before opening. |
| [Plan](pr-m6-forest-retest.md) | m6-forest-retest | S-010 | Planned after m6-framing, m6-assets, #14 and m6-cuts. 5–10 files, 150–300 lines. Bundle before opening. |
| [Plan](pr-m6-characters.md) | m6-characters | T-068, T-069 | After m6-poses and m6-sockets. 30–45 files, 850–1,000 lines. |
| [Plan](pr-m6-stress-retest.md) | m6-stress-retest | S-012 | Planned after m6-characters, m6-sockets, m6-preview. 6–12 files, 200–350 lines. Bundle before opening. |
| [Plan](pr-m6-motion.md) | m6-motion | T-055, T-061 | Planned after m6-cuts, m6-framing. 15–23 files, 500–800 lines. Bundle before opening. |
| [Plan](pr-m6-visual.md) | m6-visual | S-008, T-043, S-007, T-067 | Independent after #10. 26–31 files, 840–960 lines. |
| [Plan](pr-m7-reactive.md) | m7-reactive | F-025, F-026 | After M-006 closes. 28–36 files, 850–1,000 lines. |
| [Plan](pr-m7-recovery.md) | m7-recovery | F-027, F-028 | After m7-reactive. 25–32 files, 700–950 lines. Closes M-007. |

## Sizing and completion

- Bundle small groups with compatible adjacent items in dependency order. Recalculate unique files and additions plus deletions before opening. If the bundle exceeds either cap, split at an item boundary and report the measured size. Keep a group planned if no compatible bundle fits.
- For code changes, run Cargo formatting checks, workspace Clippy across all targets with warnings denied, and workspace tests before committing. Update API documentation and transport tests with each changed tool. Use recorded spike evidence unless a retest specifically requires an authorized run.
- Update item statuses and record evidence through `tracker.py`. Mark delivered items done when ready for merge. In the closeout commit replace the plan link with the PR number and remove the completed plan. Preserve any unfinished items in the planned list.
- Keep S-010 and S-012 blocked until their respective gates pass. If research leaves a required capability missing, add an implementation item to M-006 and link it to the dependent retest.
- Close M-006 only after all required children and both retests are complete. At closeout, a reproduced B-015 blocks closure. If still unconfirmed, record the review and run `python3 tracker/tracker.py milestone B-015 -` to retain it in backlog. T-043 remains an independent task bundled with visual work.
- Start M-007 only after M-006 closes.
