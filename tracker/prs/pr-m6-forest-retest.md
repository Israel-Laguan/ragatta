# PR plan for m6-forest-retest

Planned after m6-framing, m6-assets, [#14](https://github.com/Israel-Laguan/ragatta/pull/14), and m6-cuts. Estimated 5–10 files and 150–300 changed lines including tests, docs and tracker updates. **Bundle before opening.** See [sizing and completion rules](README.md#sizing-and-completion).

Use [the S-010 procedure](../../docs/spikes/010-mcp-composition-retest.md). Keep blocked until F-021 through F-024, F-029 through F-034, T-046, B-012 and B-013 are all done. Check item status separately from branch merges.

## Implementation order

1. **S-010** Run the three forest shots through a real agent with isolated fixtures. Exercise invalid edits, independent samples, POV, inline preview, save/reopen, revision protection and portable export.

## Acceptance and limits

Record client and transport, tool calls, retries, limitations and PNG dimensions and each file’s recomputed SHA-256 against its own reported hash. Compare workflow friction with S-006. Use only authorized clients and assets. Exclude credentials and raw paid-run artifacts. Scripted T-046 evidence alone cannot pass this spike. File gaps before closing.

From m6-preview: previews can include `frame_report` and the `capture_still` `overlay` flag. Record their use and any gaps like other tool calls.
