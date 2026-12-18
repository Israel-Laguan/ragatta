# PR plan for m6-fx

Planned after [#20](https://github.com/Israel-Laguan/ragatta/pull/20), m6-sockets. Estimated 16–24 files and 550–850 changed lines including tests, docs and tracker updates. **Bundle before opening.** See [sizing and completion rules](README.md#sizing-and-completion).

Update runtime material and sprite projection with core placement and cut controls.

## Implementation order

1. **T-066** Support textured camera-facing alpha sprites, cut visibility and attachment to a bone socket.

2. **B-021** Define replacement color behavior for textured slots. Compare the requested color on dark and light textures and preserve unedited materials.

3. **B-015** Conditional only. Compare hidden-to-visible warm rendering with fresh rendering using warm_reveal and an isolated repro. Change runtime behavior only for a confirmed mismatch.

## Acceptance and limits

Check camera rotation, transparency, per-cut toggles, socket motion and normal capture passes. Retain guard coverage if B-015 remains unconfirmed and leave it in backlog until milestone review. Re-estimate any confirmed fix before including it. Exclude a particle engine rewrite.
