# PR plan for m6-cuts

Planned after [#14](https://github.com/Israel-Laguan/ragatta/pull/14). B-013 and B-020 shipped there. Recalculate size for the remaining items. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

Extend core cut evaluation, placement edits and the API service over the existing cut and group operations.

## Implementation order

1. **F-029** List, inspect, clone and patch cuts. Support independent per-anchor animation samples with base fallback.

2. **F-034** Provide compact scene summaries and scoped reads. Apply typed multi-placement edits through one Batch.

## Acceptance and limits

Check old manifests, two cuts sharing placements, independent samples and invalid timestamps. A failed batch must leave every placement unchanged and a successful batch must undo once. Preserve existing precedence. Defer shared paths and camera tracking to m6-motion.
