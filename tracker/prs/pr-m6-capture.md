# PR plan for m6-capture

Bundled after m6-ai-api with B-013 and B-020 from m6-cuts. See [sizing and completion rules](README.md#sizing-and-completion).

Extend ragatta-api capture handlers and tests using the existing core frame evaluator and session watcher.

## Implementation order

1. **F-024** Return a small MCP image by default. Keep the full PNG path and hash stable. Path-only requests skip reading image bytes. Use the owner-confirmed 512 px longest edge, `path_only` flag and direct base64 0.23 dependency. The approval is recorded in F-024 tracker evidence.

2. **F-031** Capture a cut anchor or explicit frame from evaluated state. Validate selection, range and dependencies. Return the cut, frame, dimensions, path and hash without switching the active cut.

3. **T-046** Run a scripted MCP edit and an independent watcher process against a temporary sessions directory. Poll with a deadline and compare final state and llvmpipe hashes across two cold runs.

4. **B-013** Seek a selected base clip with a timestamp-only patch. Reject invalid seeks atomically and document seconds and wrapping.

5. **B-020** Warn when a placement path replaces an anchor position. Cover the S-011 AGENT-3SHOT conflict, including group composition after the path.

## Acceptance and limits

Check preview dimensions and path-only output, compare the still with the same sequence frame and verify failed requests leave live state unchanged. Keep output outside .ragatta, use no paid clients and obtain approval before adding CI minutes. Sequence image streaming is excluded.
