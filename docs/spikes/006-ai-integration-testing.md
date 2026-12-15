# Spike 006: Real AI Agent Integration Testing

Status: complete with limitations | Tracker: S-006 | Date: 2026-12-15 | Milestone: M-006

## Conclusion

The existing scripted tests do not establish real-agent interoperability or how an agent interprets tool descriptions and recovers from errors. One real Claude Code run successfully used Ragatta's stdio MCP tools to inspect and edit a fixture scene, recover from an invalid asset, and capture a PNG. This is evidence for that client and workflow, not a general guarantee of agent compatibility. Codex was unavailable, and image analysis, HTTP agent interoperability, concurrency, and session synchronization were not tested.

## Environment and baseline

- Linux; Claude Code 2.1.332, model `claude-sonnet-5-5`, authenticated existing subscription; stdio MCP, committed `assets/test/scene.json` and `assets/test/test-library.json`.
- Software Vulkan: llvmpipe, Mesa 26.1.4, LLVM 19.1.7. The machine also had an Intel integrated GPU; this experiment used `--software`.
- Codex: **blocked**, executable not installed. The `agent` executable identified itself as Grok 1.0.5; no Grok run was attempted. No official standalone MCP client was tested.
- `WGPU_ADAPTER_NAME=llvmpipe cargo test -p ragatta-api --test smoke --test mcp_http -- --nocapture`: **pass**, 4 smoke and 6 HTTP tests. The optional external test asset was present and the smoke tests did not report a skip.
- Both scripted MCP tests perform `initialize` and `notifications/initialized`; the HTTP test additionally checks discovery and transport/security cases. This is not a full independent capability/schema validation or a real-agent test.

## Claude experiment

**Pass**, one isolated run, approximately 16 seconds. The client reported the server connected and discovered 20 tools. Its stream contained actual tool calls and responses, not just a final summary:

1. `list_assets` and `get_scene` returned the two fixture assets and initial placements.
2. `add_placement` added `pl_spike` using `TEST-CESIUMMAN`. A separate request for `DOES-NOT-EXIST` returned an MCP error containing `unknownAsset` and the invalid ID.
3. After the error, `update_placement` moved `pl_spike` to approximately `[0, 0, -1.2]`, and `set_camera` set position `[0, 1.3, 5]`, target `[0, 0.8, -0.3]` and focal length 35 mm.
4. A subsequent `get_scene` response independently of the agent's final prose showed the updated placement and camera and no `pl_bad` placement. State was in the live server only; no session persistence was tested.
5. `capture_photo` returned a path, 320 x 180 dimensions and SHA-256 `e2d17778ac548863ae2cecef63f70a4e12480d83671ebfc9a8cc3054f761051b`. Independent `sha256sum` matched and ImageMagick `identify` decoded a 320 x 180 RGB PNG. The agent did not see the image, so framing quality was not evaluated. The run was not repeated; cross-run determinism is unverified.

Claude's client connected and discovered the tools, but its output did not expose the full initialization exchange, negotiated capabilities, or all schemas. No claim of exhaustive MCP protocol compliance follows from this run. The CLI reported an estimated list-price cost of $0.0767158; actual billing may differ. No project files were changed by the agent.

## Reproduction

Run from the repository root with a working authenticated Claude Code installation, available usage allowance, software Vulkan and the committed fixtures. This invokes a real model and may consume paid usage. Use a fresh output directory for each run; inspect the command and permissions before running it. The CLI flags and model availability can change.

```bash
cargo build -p ragatta-api
claude -p 'Using only the Ragatta tools, inspect the available assets and scene. Add a placement using a valid asset and move it to a distinct position, adjust the camera to frame the scene, and verify the resulting scene state. Deliberately try an invalid asset ID, report the error, and recover with a valid operation. Capture a 320x180 photo as spike.png. Report your actions, observations, and the capture metadata. Do not edit project files.' \
  --restricted --strict-mcp-config --no-session-persistence --tools '' \
  --allowedTools 'mcp__ragatta__*' --max-budget-usd 0.50 \
  --output-format stream-json --verbose \
  --mcp-config '{"mcpServers":{"ragatta":{"command":"./target/debug/ragatta-api","args":["--mcp-stdio","--library","assets/test/test-library.json","--scene","assets/test/scene.json","--software","--out-dir","/tmp/kilo/s006-claude-output","--blob-dir","/tmp/kilo/s006-claude-blobs"]}}}'
sha256sum /tmp/kilo/s006-claude-output/spike.png
identify /tmp/kilo/s006-claude-output/spike.png
```

The server's working directory must be the repository root for the fixture paths. The relative executable path may need to be replaced by its absolute path if a client launches from another directory. Verify the `get_scene` tool response, error response, and actual capture rather than trusting the agent's summary. Streaming output can contain local paths or other sensitive data: redact it before sharing. Generated files are outside the repository and can be removed after inspection. This run did not save a transcript or capture to the repository.

## Gaps and follow-ups

- The `capture_photo` MCP description in `crates/ragatta-api/src/mcp.rs` advertises only `pbr|mask`, whereas `docs/ai-api.md` describes `pbr|cel|depth|mask` and the sequence tool description advertises all four. This is a source-inspection finding, not an observed Claude failure: the agent requested `pbr`. Align the description with implemented behavior and add a schema/description regression test.
- `docs/ai-api.md` lists `export_contact_sheet` as an MCP tool, but it is absent from the discovered tool list and router. MCP coverage is already tracked by F-023; reconcile the documentation when addressed.
- Capture returned text metadata and a path, not MCP image content. Agent visual self-inspection remains F-024, not a passed test.
- Session persistence/synchronization and the cross-process session test remain F-021, F-022 and T-046. Lighting/cut mutation coverage is part of F-023. Stress, concurrent writers, HTTP with a real agent, Codex, an official standalone client, and capability/schema negotiation remain untested.
- Candidate regression coverage: use a real MCP client to discover schemas and assert the supported capture passes; exercise invalid asset rejection followed by a valid edit and state read; independently verify a fixture PNG and its reported hash. Keep real-model runs opt-in and do not assume identical agent decisions or cross-machine hashes.

## Interactive composition exercise

A separate hands-on exercise used a local stdio MCP client with operator-authored calls, not a second autonomous agent run. It imported licensed Sketchfab models, arranged individual trees around two dancers, and captured three cuts: the original clearing shot, a closer shot with both dancers in different poses, and a male POV shot. The saved manifest was reloaded and the first two photos were reproduced. The POV still showed the female dancer but cropped her raised hands; the camera used an estimated eye position rather than an evaluated head transform. The generated files and downloaded dependencies were local artifacts, not portable test fixtures.

| Observed friction | Follow-up |
| --- | --- |
| Cut creation required copying and reloading a full manifest. Independent animation timestamps required two extra character placements with per-cut visibility overrides. | F-023, F-029; B-013 tracks the separate timestamp-only update no-op. |
| Saving required external file handling and a separate library; glTF paths remained tied to local downloads. | F-021, F-022, F-030, T-046. |
| The client had to switch cuts before taking photos, and review the PNG outside MCP. | F-024, F-031; B-012 tracks the capture pass description mismatch. |
| Tree node selection, model scale, grounding offsets, and clip timing required inspecting the asset files and trial renders. | F-032. |
| POV placement and framing were estimated by hand. The static shot did not track the animated head. | F-033; animated tracking is outside the retest scope. |
| Repeated scene reads returned the full manifest plus effective placements, and tree and dancer edits required separate calls. | F-034. |

S-006 is closed as an evidence-gathering spike. [S-010](010-mcp-composition-retest.md) is the blocked real-agent retest for the improvements above.
