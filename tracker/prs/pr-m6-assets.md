# PR plan for m6-assets

Planned after m6-authoring. Estimated 22–31 files and 750–1,000 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

Connect glTF inspection in capture/runtime with ragatta-api and the session store from #10.

## Implementation order

1. **F-032** Expose selectable nodes, mesh and armature relationships, bounds, height, axis when known, clip durations and attribution. Validate source nodes and snap to ground using transformed bounds.

2. **F-030** Validate dependencies before strict open, preserve cut selection with first-cut fallback, protect atomic saves with explicit revisions and separate portable export from session save.

## Acceptance and limits

Test empty parent nodes, transformed pivots, missing metadata, stale saves and missing files without losing the active session. Reopen exports in a clean directory or list unresolved dependencies. Restrict writes to configured roots and retain attribution. Exclude asset discovery services and silent asset downloads.
