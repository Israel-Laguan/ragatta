# PR plan: m6-ai-api (planned)

Finish the AI control plane: complete MCP/REST coverage of the remaining Diffs (`F-023`), return captures to agents as MCP image content (`F-024`), prove the session-watch loop end to end (`T-046`), and fix the MCP `capture_photo` description/schema gap (`B-012`) surfaced by the now-complete `S-006` real-agent spike. This is the last functional M-006 PR apart from the visual/optimization spikes in `m6-visual`.

Branch: off `main` after `m6-sessions` lands. It needs the session tools and bus events from that PR for `T-046`. PR #8 (`m5-scene-groups`) must be merged first. The current working tree marks `S-006` **done** with a Claude Code stdio run and adds `B-012` to the backlog; do not re-run the paid real-agent experiment here — use its findings as input.

`tracker/items.json` is the source of truth for item status; edit it only with `tracker/tracker.py`. This plan file and `tracker/prs/README.md` are hand-maintained.

## Context and working assumptions

- `F-023` is parity work, not a new data model. Most target Diffs already exist in `ragatta-core`: `UpsertLight`/`RemoveLight`, `UpsertCut`/`RemoveCut`, `UpsertPose`/`UpsertBoneTag`, `SetRenderPass`, `Undo`/`Redo`, `Batch`, and `export_contact_sheet` on REST. The gap is the transport adapters and tests.
- Clone placement should reuse `AddPlacement` with copied fields plus `Batch` where one undo step is required. **Gate:** only add a new core `Diff::ClonePlacement` if that cannot preserve source metadata and atomicity; adding it expands the estimate and needs a check against the line cap.
- `F-024` sends a small capture back as MCP image content with a path-only option. Do not change the deterministic headless capture result: the image content may be a downscaled/encoded copy of the same bytes, while the returned path/sha256 still refer to the full deterministic file. **Gate:** owner confirms the default image size and the path-only option name before implementation.
- MCP image content needs base64. Check whether `rmcp` already exposes an image-content constructor/encoder; if a direct `base64` dependency is required, that is a **gate** and adds `crates/ragatta-api/Cargo.toml` + `Cargo.lock` lines.
- `T-046` is a scripted MCP client that edits a session while a second process watches the file and reloads it; assert final `AppState` and an llvmpipe capture hash. Working assumption: two `Service` instances/binary processes against a temp sessions dir, using the engine feature and llvmpipe in CI, with no credentials or network.
- `S-006` is complete: the recorded run used Claude Code over stdio on the committed fixtures and verified an invalid-asset recovery plus PNG/hash. Its remaining findings are `B-012` (description mismatch), `F-023` (lighting/cut coverage, contact-sheet tool) and `F-024` (image content). Codex, HTTP-with-agent, concurrency, image analysis and protocol-schema negotiation remain documented gaps, not work for this PR.
- `B-012` is narrow: align the `capture_photo` MCP tool description with the passes actually implemented and add a schema/description regression test. If implementation proves `cel`/`depth` are not actually accepted for a single photo, fix the implementation or the docs in the same PR and report the deviation.
- Estimates are from the current crate layout, not from a design. Shared files are counted once. Changed lines means additions + deletions, including tests, docs, tracker and lockfiles.

## Items and order

| Order | Item | Goal | Main paths | Est. files | Est. changed lines | Gate | Disk |
|---|---|---|---|---:|---:|---|---|
| 1 | F-023 | Lights, cuts, poses/bone tags, render pass, clone, undo/redo and contact sheet via MCP + REST | `crates/ragatta-api/src/service.rs`, new `crates/ragatta-api/src/service/{editing,cuts,assets}.rs`, `crates/ragatta-api/src/{mcp.rs,rest.rs}`, `core/src/diff.rs` only if clone needs a Diff, `crates/ragatta-api/tests/{service,smoke,mcp_http}.rs`, new `crates/ragatta-api/tests/diff_coverage.rs`, `docs/ai-api.md` | ~16–20 | ~480–550 | No new core Diff unless clone atomicity requires it | Incremental; API library tests avoid Bevy where possible |
| 2 | F-024 | Capture images in MCP responses, small by default, path-only option | `crates/ragatta-api/src/{mcp.rs,service.rs}`, new `crates/ragatta-api/src/service/image.rs`, `crates/ragatta-api/Cargo.toml`, `Cargo.lock`, `crates/ragatta-api/tests/{mcp_http,smoke}.rs`, `docs/ai-api.md` | ~7–9 | ~140–180 | Image size/default and path-only flag accepted; any `base64` dep approved | Incremental |
| 3 | T-046 | Scripted MCP edit + outside file reload E2E; state and llvmpipe hash checked | new `crates/ragatta-api/tests/session_mcp_e2e.rs`, `crates/ragatta-api/Cargo.toml` test target if needed, `crates/ragatta-api/tests/fixtures/*`, `ci.yml` only if the test needs a separate job, `docs/{ai-api,app}.md` | ~5–7 | ~160–200 | Second-process/watch timing is deterministic enough for CI; no new CI minutes without approval | llvmpipe capture; check disk before first build |
| 4 | B-012 | Align `capture_photo` MCP description with supported passes; add regression coverage | `crates/ragatta-api/src/mcp.rs`, `crates/ragatta-api/tests/mcp_http.rs`, `crates/ragatta-api/tests/diff_coverage.rs`, `docs/ai-api.md`, `docs/spikes/006-ai-integration-testing.md` note only | ~4–6 | ~60–90 | Verify actual implemented passes before changing description or docs | Incremental |

`F-023` first so the later E2E uses the full tool surface. `F-024` follows because the agent-workflow tests should see image content. `T-046` runs after sessions and tools are complete. `B-012` is small enough to fold into the `F-023` schema work, but it keeps its own tracker row because it came from the completed spike.

## Estimate

| Part | Files | Changed lines |
|---|---:|---:|
| Item-specific code, tests and docs (shared files counted once) | ~24–30 | ~820–900 |
| Mechanical: `items.json`, `BOARD.md`, `prs/README.md`, this plan file | 4 | ~80–100 |
| **Total** | **~26–34** | **~900–1000** |

If `F-023` alone pushes the PR over 1000 lines, stop and report at that boundary. Do not start M-007 work to reach 25 files; shared docs and tests should cover the gap to the lower bound.

## Gates before build or commit

1. Owner approves the MCP image default size and path-only option name; no silent change to deterministic capture files.
2. Confirm no new core `Diff` is needed for clone placement; if one is needed, re-estimate before coding.
3. Confirm `base64` is either already available through `rmcp` or approved as a direct dependency.
4. `T-046` must use a temp sessions dir and leave no `.ragatta/` state in the repo; capture hash must be stable on llvmpipe across two cold runs.
5. `B-012` must be verified against implementation, not just `docs/ai-api.md`: the tool description, router and capture behaviour must agree.
6. Do not repeat the `S-006` real-model run or add further transcripts, captures or usage/cost data to the repo/CI; the existing spike doc is the record.
7. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` before each commit.

## Risks and limits

- `crates/ragatta-api/src/service.rs` (~460 lines) and `crates/ragatta-api/src/mcp.rs` (~240 lines) are the hot spots. Put tool handlers in new service modules; keep MCP wrappers thin. The 500-line-per-file guideline is the owner's working rule, not a CI rule.
- Tool schema drift: every new MCP tool needs matching JSON schema, REST route, service method, docs row and test. A missing row in `docs/ai-api.md` counts as incomplete for `F-023`, and `B-012` exists because one such row drifted.
- `export_contact_sheet` already exists on REST; the MCP tool should call the same service method, not re-render cuts with separate logic.
- Returning image bytes can blow MCP message limits. The default is small; the path-only option must avoid reading the PNG at all. Never return unbounded base64 from `render_sequence`.
- The session-watch E2E is timing-sensitive. Prefer polling with a bounded deadline over fixed sleeps, and keep the fixture scene tiny to stay within the line and CI-time budget.
- `S-006` found a real-agent schema mismatch but only one client run. Treat it as evidence for that client/workflow, not a general compatibility guarantee; do not add a paid model call to CI.

## Out of scope

- Sessions UI/menu work (`F-021`, `F-022`) and YAML format work (`S-009`) — `m6-sessions`.
- Visual polish (`T-043`), UX overhaul (`S-008`), renderer optimization (`S-007`) and `T-027`.
- OperationStatus/pure `can_*` gates, bus subscribers, per-SideEffect projection, pressure UI, recovery menu and watchdog overlay (M-007 PRs).
- New MCP transports, TLS changes, remote binds or authentication changes beyond what the existing MCP code already supports.
- Re-running `S-006`, Codex/Agent experiments, HTTP-with-agent tests, concurrency stress tests or protocol-schema conformance projects.

## Definition of done

- Every remaining Diff in `F-023` has an MCP tool and REST endpoint (or an explicit tracker note for items intentionally excluded), documented in `docs/ai-api.md` and covered by tests.
- `capture_photo` can return MCP image content by default and path-only on request; deterministic path/sha256 behaviour is unchanged.
- `T-046` proves a scripted MCP edit, external file reload, final state and llvmpipe hash in an automated test.
- `B-012` is closed with matching tool description, router, documented pass list and regression test; no secrets or paid-run artifacts are committed.
- `F-023`, `F-024`, `T-046` and `B-012` statuses are updated with `tracker.py`; `M-006` remains open until the later `m6-visual` spike children land. Final diff is within 25–100 files and ≤1000 changed lines.
