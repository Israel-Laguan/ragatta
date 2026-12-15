# S-006: Real Agent Integration Spike

## Goal and scope

Evaluate Ragatta's MCP usability with real AI agents, beyond the existing scripted tests. Run Codex and a second available MCP-capable agent when possible; report unavailable clients, credentials, network, cost or renderer prerequisites as blockers, not successes. This spike produces evidence and follow-up work, not product fixes or a new permanent harness.

Existing stdio and HTTP tests already perform initialization and initialized notification; they do not establish real-agent interoperability. Sessions, MCP image content, and some scene editing operations remain backlog features. Do not build or assume them for this spike.

## Execution

1. Inspect the current MCP schemas, fixture assets and spike document, then check available agent CLIs, authentication, network access, software Vulkan and disk space without exposing credentials. Record agent/client versions, model, transport, OS and renderer. Use only already-authorized accounts and resources; do not install tools, create accounts or incur unapproved spending. If prerequisites are absent, record the exact blocker and continue with feasible checks.
2. Establish a baseline using the existing API smoke and HTTP tests when prerequisites permit. Verify an actual MCP client initialization, server information, tool discovery and representative schemas, using an available official client if practical. Distinguish scripted/client checks from real-agent results.
3. For each available agent, configure a local stdio MCP server using the committed `assets/test/` scene and library, software rendering, and a dedicated temporary output directory. Keep stdout protocol-clean and isolate state between runs. Use a consistent natural-language task: inspect the scene and assets, perform supported placement and camera changes, verify state, capture at least one image, and recover from a deliberately invalid asset or parameter. Do not prescribe the tool-call sequence; record the prompt and actual calls so agent interpretation and recovery are observable. Exercise HTTP only if a client supports it; keep it loopback-only.
4. Independently inspect resulting state and capture files: verify expected mutations, valid image dimensions and file existence, and compare returned hashes with actual file contents. If repeating the same fixed scene and renderer, record hash differences rather than assuming nondeterministic agent choices or different machines should match. Capture timeouts, protocol failures, actionable error messages, incorrect schemas and attempts to use unsupported operations. Do not claim visual analysis from path-only capture responses; explicitly record the F-024 dependency. Avoid concurrent writes to shared scene state; session synchronization and stress testing are separate follow-ups unless safely demonstrable without those features.
5. Update `docs/spikes/006-ai-integration-testing.md` with a concise reproducible procedure and findings per client: observed behavior, evidence, environment, pass/fail/blocked/not-run status, limitations, and actionable gaps with reproduction steps. Correct its inaccurate initialization claim, and distinguish current functionality from backlog features. Redact credentials, private prompts and sensitive paths from transcripts. Use the tracker workflow to record appropriately scoped follow-up issues and update S-006 status only consistent with actual results; if no real agent ran, leave the central question unresolved and S-006 blocked or pending rather than complete.

## Validation and completion

- Confirm at least one actual agent run is evidenced before concluding anything about real-agent behavior; identify each unavailable requested client separately.
- Review logs and output artifacts against independent state/image checks, not just agent self-reports. Document cleanup and ensure no secrets or generated captures are committed.
- List relevant existing test commands and their outcomes, including skipped tests and reasons. Record candidate deterministic regression tests for reproducible defects, but defer implementation and product changes to follow-ups.
- No migrations, deployment changes, remote exposure, or CI credentials are required. Performance, full concurrency, session sync and image-content workflows are out of scope except as explicitly documented limitations or follow-ups.
