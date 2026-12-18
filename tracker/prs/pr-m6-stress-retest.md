# PR plan for m6-stress-retest

Planned after m6-characters, m6-sockets, m6-preview. Estimated 6–12 files and 200–350 changed lines including tests, docs and tracker updates. **Bundle before opening.** See [sizing and completion rules](README.md#sizing-and-completion).

Use [S-011](../../docs/spikes/011-json-packs-crowds-stress.md) and spikes/s011-matrix-stress. Require S-014, S-013, S-015, T-057, T-060 and T-062 plus T-068 and T-069 with demonstrated pose JSON and modular character support. Keep S-012 blocked while any capability is missing.

## Implementation order

1. **S-012** Exercise Editor, Theater and Human Pose operations through MCP. Recheck the B-019 correction, cut sheets, sampled freeze and hand attachment across the crossing, bump, POV and frozen group shots.

## Acceptance and limits

Compare the four compositions to the local references using frame reports, occlusion, pose and socket alignment. Record unavailable fixtures and workarounds explicitly. Open follow-ups for missing capabilities. Keep generated scenes, reference frames and local renders out of Git.

**From m6-preview:** T-060 is delivered, so it is no longer a missing capability. Record `visibleFraction`, `headClipped`, `headTopMargin`, `torsoHeightFraction` and each `unavailable` reason from `frame_report` as the occlusion and framing evidence, and use the `capture_still` `overlay` flag for the review images.
