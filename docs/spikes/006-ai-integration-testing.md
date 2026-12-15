# Spike 006: Real AI Agent Integration Testing

Status: pending · Tracker: S-006 · Date: 2026-12-14 · Milestone: M-006

## Question

Do the existing unit tests for MCP and REST API (see `crates/ragatta-api/tests/smoke.rs` and `mcp_http.rs`) adequately cover real-world AI agent usage, or are there integration gaps that only emerge when testing with actual AI agents like Codex or Agent?

## Background

Current testing:
- ✅ **REST API**: `rest_load_move_capture_deterministic()` - scene loading, camera movement, photo capture
- ✅ **MCP stdio**: `mcp_stdio_lists_tools_and_captures()` - tool listing, camera setting, photo capture
- ✅ **MCP over HTTP**: `http_handshake_and_tools_list()` - handshake, tool discovery
- ✅ **Groups**: Both REST and MCP group operations tested

However, these are **programmatic tests** that:
- Use predictable, scripted sequences
- Don't exercise error recovery paths an AI might trigger
- Don't test interoperability with real MCP clients or validate the negotiated capability schemas (the basic `initialize` flow is already covered over stdio and HTTP)
- Don't verify AI-specific use cases (multi-step workflows, tool chaining)

## What to Test

### 1. Full MCP Protocol Flow
- [ ] Client initialization with real MCP client
- [ ] Capabilities negotiation
- [ ] Server info exchange
- [ ] Tool discovery and schema validation
- [ ] Resource access patterns

### 2. Real AI Agent Scenarios
- [ ] **Scene composition**: AI places multiple assets, sets up lighting, creates cuts
- [ ] **Photo workflow**: AI moves camera, adjusts optics, captures multiple photos
- [ ] **Error handling**: AI sends malformed requests, invalid parameters
- [ ] **State management**: AI makes sequential changes, verifies state consistency
- [ ] **Image analysis**: AI receives captures, processes images, makes decisions

### 3. Performance with AI
- [ ] Latency for typical AI interaction patterns
- [ ] Throughput for batch operations
- [ ] Memory usage with concurrent AI sessions

## Proposed Approach

### Phase 1: Codex Integration Test (1-2 days)
Create a simple Codex agent script that:
1. Connects to Ragatta via MCP
2. Loads a scene
3. Places 3-5 assets
4. Sets up camera for 2-3 different shots
5. Captures photos
6. Verifies the results (image dimensions, file existence, SHA-256 consistency)

**Success criteria:**
- Codex can complete the workflow without manual intervention
- All captures produce valid images
- No protocol errors or timeouts
- Deterministic hashes match between runs

### Phase 2: Agent Integration Test (1 day)
Test with a local AI agent (e.g.,Claude Code, Cursor, or similar):
1. Agent reads scene description from prompt
2. Agent uses MCP tools to build the scene
3. Agent captures and verifies photos
4. Agent iterates based on feedback

**Success criteria:**
- Agent can interpret tool schemas correctly
- Agent can chain tool calls logically
- Agent receives and processes image content
- Agent can handle partial failures gracefully

### Phase 3: Stress Test (1 day)
- Multiple concurrent AI sessions
- Rapid sequence of operations
- Edge cases: empty scenes, invalid asset IDs, extreme camera positions

**Success criteria:**
- No crashes or memory leaks
- All operations complete within acceptable time
- Error messages are clear and actionable

## Test Environment

- **MCP Client**: Use official MCP client libraries
- **AI Agents**: 
  - Codex (via API)
  - Local LLM with MCP support (e.g., claude-code, cursor)
- **Scenes**: Use test fixtures (`assets/test/scene.json` with `assets/test/test-library.json` as the library)
- **Hardware**: llvmpipe for determinism, Intel GPU for performance

## Expected Outcomes

1. **Gap Identification**: List of issues found only with real AI agents
2. **Documentation**: Guide for AI agents using Ragatta
3. **Improvements**: Fixes for any discovered issues
4. **Regression Tests**: New automated tests based on real-world scenarios

## Notes

- Unit tests are valuable but limited to what developers anticipate
- Real AI agents have different usage patterns and error modes
- MCP protocol compliance is critical for interoperability
- Performance characteristics may differ between unit tests and AI workflows
