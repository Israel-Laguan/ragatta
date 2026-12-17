# PR plans

One row per PR: which tracker items it carries. Items stay the source of truth in `items.json` (edit them with `tracker.py` only).
A plan file (items, order, file estimate) lives here only while its PR is planned or open; it is deleted when the PR is done (git history keeps it).

**Sizing rule:** aim for 25-100 files and at most 1000 changed lines per PR (additions + deletions, including mechanical files such as tracker, lockfiles and generated files). Below 25, fold in the next items rather than opening a small PR. Over 100 files or 1000 lines, split at an item boundary and report the exact size; do not exceed the cap.

| PR | Branch | Items | Status |
|---|---|---|---|
| #1 | m-002-cli-optimizations | T-023 | merged 2026-11-29 |
| #2 | tracker-m002-merged | M-002 attribution, CI | merged 2026-11-29 |
| #3 | tracker-pr2-done | rendering, performance | merged 2026-11-29 |
| #4 | m4-frame-sequences | M-004 frame sequences, beats, B-010 | merged 2026-11-29 |
| #5 | m4-mcp-http-particles-psi-gpu | F-005, S-005, F-009, B-003, T-011, B-011 | merged 2026-11-30 |
| #6 | m4-boxes-character | F-010, T-041, T-042, T-034, T-039, T-040 | merged 2026-11-30 |
| #7 | m3-app-shell | M-004 close-out, all of M-003 (F-011..F-016) | merged 2026-12-01 |
| #8 | m5-scene-groups | M-005: T-044, F-017, F-018, T-045, F-019, F-020 | ready |
| [—](pr-m6-sessions.md) | m6-sessions | F-021, F-022 (S-009 closed: JSON-only) | ready, no PR yet (owner waived the 1000-line cap for this PR) |
| [—](pr-m6-ai-api.md) | m6-ai-api | F-023, F-024, T-046, B-012 (from completed S-006) | planned (after m6-sessions) |
| [—](pr-m6-visual.md) | m6-visual | T-043, S-007, S-008; closes M-006 | planned (after #8; independent) |
| [—](pr-m6-stress-fixes.md) | s-009-yaml-scenes | S-009 decision, S-011 results (docs, spikes/s011-matrix-stress) | implemented on s-009-yaml-scenes (library.json is gitignored and generated) |
| [—](pr-m6-stress-fixes.md) | m6-stress-fixes | part A: B-016, B-014, B-017, T-051, T-049, T-050, T-048, T-054 (B-015 not reproduced, guard test only) | implemented on s-009-yaml-scenes, one commit per item, no PR yet |
| [—](pr-m6-stress-fixes.md) | m6-mcp-authoring | part B: T-053, T-052, B-018, B-019; then S-012 | implemented on s-009-yaml-scenes, no PR yet; S-012 not run as a spike |
| [—](pr-m7-reactive.md) | m7-reactive | F-025, F-026 | planned (after m6-ai-api) |
| [—](pr-m7-recovery.md) | m7-recovery | F-027, F-028; closes M-007 | planned (after m7-reactive) |
