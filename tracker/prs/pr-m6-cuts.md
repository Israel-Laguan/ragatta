# PR plan for m6-cuts

Planned after m6-ai-api. Estimated 19–28 files and 700–950 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

Extend core cut evaluation, placement edits and the API service over the existing cut and group operations.

## Implementation order

1. **F-029** List, inspect, clone and patch cuts. Support independent per-anchor animation samples with base fallback.

2. **B-013** Apply a timestamp-only edit to the selected clip or report that none is selected. Document time units and wrapping.

3. **B-020** Warn when a placement_path takes precedence over an anchor transform. Document the evaluation order.

4. **F-034** Provide compact scene summaries and scoped reads. Apply typed multi-placement edits through one Batch.

## Acceptance and limits

Check old manifests, two cuts sharing placements, independent samples, path conflicts and invalid timestamps. A failed batch must leave every placement unchanged and a successful batch must undo once. Preserve existing precedence. Defer shared paths and camera tracking to m6-motion.

In `B-020`, cover the S-013 spike repro where cut `placement_path` beats overrode a `crowd` group's `+2.2 m` Z offset, and warn in `ragatta-cli photo` when a scene defines cuts but `--cut` is omitted.
