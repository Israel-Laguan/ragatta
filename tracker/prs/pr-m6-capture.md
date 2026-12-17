# PR plan for m6-capture

Planned after m6-ai-api. Estimated 20–29 files and 650–900 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

Extend ragatta-api capture handlers and tests using the existing core frame evaluator and session watcher.

## Implementation order

1. **F-024** Return a small MCP image by default. Keep the full PNG path and hash stable. Path-only requests skip reading image bytes. Confirm thumbnail size, flag name and any direct base64 dependency with the owner first.

2. **F-031** Capture a cut anchor or explicit frame from evaluated state. Validate selection, range and dependencies. Return the cut, frame, dimensions, path and hash without switching the active cut.

3. **T-046** Run a scripted MCP edit and an independent watcher process against a temporary sessions directory. Poll with a deadline and compare final state and llvmpipe hashes across two cold runs.

## Acceptance and limits

Check preview dimensions and path-only output, compare the still with the same sequence frame and verify failed requests leave live state unchanged. Keep output outside .ragatta, use no paid clients and obtain approval before adding CI minutes. Sequence image streaming is excluded.
