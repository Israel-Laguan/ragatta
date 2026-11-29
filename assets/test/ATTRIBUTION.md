# Test fixtures

Small rigged glTF models used only by the render tests, so CI can exercise the renderer without the large, gitignored `input/` models.

Source: [KhronosGroup/glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets), pinned at commit `e124e8d8d7330a5372bc2b4d00d39a4a9d7997ea`, `Models/<name>/glTF-Binary/<name>.glb`.

| File | Author | Licence | SHA-256 |
|---|---|---|---|
| RiggedFigure.glb | (c) 2017 Cesium | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/legalcode) | `d6be85417d3e256861ee733eea6916093a7af7c79c16366181fd8abcaeb38cf5` |
| CesiumMan.glb | (c) 2017 Cesium | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/legalcode) | `b7001eaeea8254bd44773bcd247e78696d94169388fbb2a1800fc69434e777d9` |

CesiumMan also shows a Cesium logo texture (Cesium trademark, non-copyrightable logo per the upstream README). The files are unmodified.

`test-library.json` and `scene.json` are ours. TEST-RIGGEDFIGURE has a Rigify-style bone map and a seated pose (verified side-on). TEST-CESIUMMAN is used for textured renders only: its axis mapping is not tuned, so it has no pose.
