# PR plan for m6-ai-api

Planned after m6-authoring. Estimated 18–26 files and 700–950 changed lines including tests, docs and tracker updates. **Bundle if below 25 files.** See [sizing and completion rules](README.md#sizing-and-completion).

Align ragatta-api service methods, MCP schemas, REST routes and docs/ai-api.md with the authoring decisions. PR #9 shipped upsert_pose and set_cut_override. set_camera already accepts render_pass. Test those paths before adding any new wrappers.

## Implementation order

1. **F-023** Expose light and cut upsert/removal, bone tags, placement cloning, undo/redo and the remaining render-pass controls. Define cut-local lighting against the current scene lights and light beats. Reuse AddPlacement and Batch for atomic cloning. Implement export_contact_sheet in both transports via one service using evaluated anchors and ragatta_capture::sheet. The REST route in the docs is absent from the router.

2. **B-012** Correct capture_photo discovery to advertise pbr, cel, depth and mask. Exercise all four and an invalid pass through the router.

## Acceptance and limits

Verify equivalent service, REST, stdio and HTTP behavior, isolated cut lighting, one-step clone undo, and matching HTML/PNG sheets. Re-estimate before introducing a new core Diff or expanding the scene model. Document intentional omissions. Leave inline images and cross-process sync to m6-capture. Use the recorded S-006 findings without repeating paid runs.

Sample before, inside and after a light beat. Expect the static cut value outside the beat and the beat value inside. Verify the base and sibling cut remain unchanged.
