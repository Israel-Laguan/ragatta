# PR plans

One file per planned or open PR: which tracker items it carries and an estimate of the files it touches.
Items stay the source of truth in `items.json` (edit them with `tracker.py` only); these files group them.

**Sizing rule:** aim for 25-60 files per PR. Mechanical files (tracker, lockfiles, generated or renamed files) may push past 60.
Below 25, fold in the next items rather than opening a small PR.

| PR | Branch | Items | Status |
|---|---|---|---|
| #1 | m-002-cli-optimizations | T-023 | merged 2026-11-29 |
| #2 | tracker-m002-merged | M-002 attribution, CI | merged 2026-11-29 |
| #3 | tracker-pr2-done | rendering, performance | merged 2026-11-29 |
| #4 | m4-frame-sequences | M-004 frame sequences, beats, B-010 | merged 2026-11-29 |
| #5 | m4-mcp-http-particles-psi-gpu | F-005, S-005, F-009, B-003, T-011, B-011 | merged 2026-11-30 |
| [#6](pr-m4-boxes-character.md) | m4-boxes-character | F-010, T-041, T-042, T-034, T-039, T-040 | merged 2026-11-30 |
| [#7](pr-m3-app-shell.md) | m3-app-shell | M-004 close-out, all of M-003 (F-011..F-016) | open |
| [—](pr-m5-scene-groups.md) | m5-scene-groups | M-005: T-044, F-017, F-018, T-045, F-019, F-020 | planned (after #7) |
