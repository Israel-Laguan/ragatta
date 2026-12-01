# PR #6: m4-boxes-character (merged 2026-11-30)

Closes the remaining M-004 work: box-built classroom, a replacement walking character and opt-in MCP HTTPS.

| Item | Files | Status |
|---|---|---|
| F-010 builtin:box primitive | 3 actual (studio.rs, model.rs, tests/builtin_box.rs) | done 2026-11-30 |
| T-041 ENV-BOX library entry | 3 actual (library.json, core.rs and api smoke.rs counts) | done 2026-11-30 |
| T-042 seated-pose calibration | 0 actual (numbers in the tracker note) | done 2026-11-30 |
| T-034 box-built classroom example | 2 actual (example manifest, core.rs count) | done 2026-11-30 |
| T-039 replace CHAR-SKETCHFAB-A | 4 actual (library.json, NOTICE, clip_playback.rs, plan-m4.md) | done 2026-11-30 |
| T-040 MCP TLS as an opt-in `tls` feature | 6 actual (main.rs, api Cargo.toml, Cargo.lock, tests/mcp_http.rs, ci.yml, ai-api.md) | done 2026-11-30 |

**Actual:** 21 files against `main`: 16 code/doc/CI files (the items above, `core.rs` shared by T-041 and T-034) plus 5 tracker files (`items.json`, `BOARD.md`, `tracker.py`, `prs/README.md`, this file).
The plan estimated 13-27 without T-040 and 18-34 with it (T-040 estimated at 5-7). That is below the 25-file minimum, which is accepted here: these are all the remaining M-004 items, so there was nothing left in the milestone to fold in.

**Order:** F-010 -> T-042 -> T-041 -> T-034 -> T-039 (-> T-040).
**Before each commit:** `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
