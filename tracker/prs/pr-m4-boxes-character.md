# PR plan: m4-boxes-character (planned)

Closes the remaining M-004 work: box-built classroom and a replacement walking character.

| Item | Est. files | Gate |
|---|---|---|
| F-010 builtin:box primitive | 3 actual (studio.rs, model.rs, tests/builtin_box.rs) | done 2026-11-30 |
| T-041 ENV-BOX library entry | 3 actual (library.json, core.rs and api smoke.rs counts) | done 2026-11-30 |
| T-042 seated-pose calibration | 0 actual (numbers in the tracker note) | done 2026-11-30 |
| T-034 box-built classroom example | 2 actual (example manifest, core.rs count) | done 2026-11-30 |
| T-039 replace CHAR-SKETCHFAB-A | 4 actual (library.json, NOTICE, clip_playback.rs, plan-m4.md) | done 2026-11-30 |
| T-040 MCP TLS as an opt-in `tls` feature | 6 actual (main.rs, api Cargo.toml, Cargo.lock, tests/mcp_http.rs, ci.yml, ai-api.md) | done 2026-11-30 |

**Estimate:** 10-24 code/doc files + 3 mechanical (`tracker/items.json`, `tracker/BOARD.md`, this file) = 13-27.
With T-040: 18-34. The estimates are greps of current references, not counts from a real diff.

**Order:** F-010 -> T-042 -> T-041 -> T-034 -> T-039 (-> T-040).
**Before each commit:** `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
