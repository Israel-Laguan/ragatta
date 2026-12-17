# S-015 · One skeleton per performer

Start with one MPFB base and one fixed armature exported from Blender.
Fit clothes to that base offline. Keep variant geometry, skin materials and
rigid accessories independently selectable. Use VRM humanoid names as a
crosswalk for calibration. Defer a second body until every slot passes a
bend test. This recommendation has not been tested with imported packs.

| Pipeline | License boundary and fit |
|---|---|
| [MPFB2 / MakeHuman](https://static.makehumancommunity.org/about/license.html) | Core assets are CC0. Keep tool code separate and check each community garment independently. Control over weights and export makes this the first prototype |
| [VRM 1.0](https://vrm.dev/en/vrm/how_to_make_vrm/convert_from_humanoid_model/) | Humanoid mapping and avatar permissions travel with the model. Check modification and redistribution for each avatar. Bone semantics alone cannot guarantee compatible bind poses |
| [Quaternius Universal Base Characters](https://quaternius.com/packs/universalbasecharacters) | CC0 base alternatives with different proportions. Pick a single body and refit clothing before sharing |
| [KayKit Adventurers](https://kaylousberg.itch.io/kaykit-adventurers) | CC0 stylized cast and props for rapid tests. Treat each character as a whole until mesh separation and bind compatibility are verified |

For CC0 packs, modification and redistribution are permitted under the
dedication. Keep source URL, version, author and license evidence for each
mesh and texture. Exclude unknown terms. The two [test models](../../assets/test/ATTRIBUTION.md)
retain CC BY 4.0 attribution. RiggedFigure has a calibrated limb map.
CesiumMan tests textures and provides an uncalibrated joint chain.

## Proposed assembly

[Costume example](costume.example.json) uses illustrative IDs outside
the current asset schema. T-069 owns assembly and per-placement selection.

- Bind tops and bottoms to the same evaluated joints as the body. Check
  hierarchy, rest transforms, scale and inverse bind matrices. Remap each
  primitive's JOINTS_0 through its own skin joint order, preserve normalized
  WEIGHTS_0 and reject incompatible binds before replacing the old outfit.
- Keep face geometry compatible with the head and neck seam. Separate skin,
  hair and fabric materials so recoloring a jacket cannot tint the face.
  Test clipping in seated and raised-arm poses and hide covered body regions.
- Attach rigid hair and eyewear to the head and props to the hand with local
  offsets (T-057). Evaluate sockets after animation and pose overrides.
  Bone-tag markers alone cannot carry a mesh.
- In Bevy, verify that swapped meshes reference the live joint entities.
  Swap one actor during a clip and compare the second actor, a frozen frame
  and a reloaded session. Require stable hand alignment and unchanged timing.
