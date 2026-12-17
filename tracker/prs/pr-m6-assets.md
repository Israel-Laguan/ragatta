# PR plan for m6-assets

Implementation and review fixes are on `m6-assets`; F-032 and F-030 are in review. The combined branch diff against `main` is **31 files and 1,712 changed lines (+1,573 / −139)**, exceeding the [sizing rule](README.md#sizing-and-completion). The repository owner authorized one PR with an explicit size waiver; retain the F-032 then F-030 implementation order because F-030 depends on its glTF dependency inspection.

Build on [#10](https://github.com/Israel-Laguan/ragatta/pull/10) and [#14](https://github.com/Israel-Laguan/ragatta/pull/14).

## Implementation order

1. **F-032** Expose selectable nodes, mesh and armature relationships, source bounds and height, clip durations, attribution, and forward-axis availability. The current parser does not infer an axis because glTF does not standardize one. Report the existing `unitScale`; defer suggesting one until a target real-world height is explicit. Validate source nodes and snap to ground using transformed bounds.

2. **F-030** Validate dependencies before strict open, preserve cut selection with first-cut fallback, protect atomic saves with explicit revisions and separate portable export from session save.

## Acceptance and limits

Test empty parent nodes, transformed pivots, and explicit unavailable metadata. Verify ground snapping and session opening are undoable; strict-open failures, stale saves, and missing files must not replace or lose the active session. Verify cut-selection fallback, and reopen exports in a clean directory or list unresolved dependencies. Restrict writes to configured roots and retain attribution. Exclude asset discovery services and silent asset downloads.
