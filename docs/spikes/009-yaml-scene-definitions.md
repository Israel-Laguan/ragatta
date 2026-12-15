# Spike 009: YAML Scene Definitions

Status: pending · Tracker: S-009 · Date: 2026-12-14 · Milestone: M-006

## Question

Should Ragatta support **YAML-based scene definitions** as an alternative to the current JSON format, to provide a more human-readable and maintainable way to define scenes programmatically?

## Background

Current scene definition system:
- **Format**: JSON (see `docs/schemas/scene-manifest.example.json`)
- **Strengths**: Machine-readable, widely supported, easy to validate
- **Weaknesses**: Verbose, hard to read, hard to write manually, no comments

Example of current JSON (partial):
```json
{
  "schemaVersion": 1,
  "id": "example-scene",
  "name": "Classroom Scene",
  "placements": {
    "pl_room": {
      "id": "pl_room",
      "assetId": "ENV-CLASSROOM-LOWPOLY",
      "name": "Classroom Set (floor + back wall)",
      "transform": {
        "pos": [0, 0, 0],
        "rot": [0, 0, 0],
        "scale": [1, 1, 1]
      },
      "visible": true,
      "materialOverrides": {},
      "activeTags": []
    }
  },
  "lights": {
    "sun_key": {
      "id": "sun_key",
      "kind": "directional",
      "colorHex": "#EBF3FA",
      "intensity": 2.4,
      "pos": [-14.0, 7.5, 1.5],
      "target": [-1.5, 0.8, -1.6],
      "castShadow": true
    }
  },
  "cuts": [...]
}
```

## Why YAML?

### Advantages:

1. **Human-readable**: More natural syntax for humans
2. **Comments**: Can document scenes inline
3. **Less verbose**: No required quotes, braces, commas
4. **Multi-line strings**: Better for descriptions
5. **Anchors and aliases**: Reuse common configurations
6. **Supports merging**: Combine scene fragments

### Example YAML equivalent:
```yaml
# Classroom scene with two characters
# Author: anthony
# Date: 2026-12-14

# Keys are the existing camelCase ones and every placement carries its `id`:
# the YAML must deserialize into the same SceneDoc as the JSON.
schemaVersion: 1
id: example-scene
name: Classroom Scene

# Shared transforms
defaults: &defaults
  transform: &default-transform
    pos: [0, 0, 0]
    rot: [0, 0, 0]
    scale: [1, 1, 1]
  visible: true

# Environment
placements:
  pl_room:
    <<: *defaults
    id: pl_room
    assetId: ENV-CLASSROOM-LOWPOLY
    name: Classroom Set (floor + back wall)

  pl_subject:
    <<: *defaults
    id: pl_subject
    assetId: CHAR-STUDENT-B
    name: Window Subject
    transform:
      <<: *default-transform
      pos: [-2.35, 0, -1.6]
      rot: [0, -0.35, 0]
      scale: [0.5, 0.5, 0.5]
    poseOrAnim: seated_chin_on_right_palm
    activeTags:
      - face_cross
      - collar_prop

# Lighting
lights:
  sun_key:
    id: sun_key
    kind: directional
    colorHex: "#EBF3FA"
    intensity: 2.4
    pos: [-14.0, 7.5, 1.5]
    target: [-1.5, 0.8, -1.6]
    castShadow: true

# Camera cuts
cuts:
  - id: CUT-01
    name: Wide shot
    order: 1
    durationFrames: 48
    deterministicSeed: 1
    start:
      camera:
        pos: [-2.55, 1.24, 3.05]
        target: [-2.6, 1.12, -2.5]
        focalLengthMm: 35
        rollDeg: 0
      placements: {}
    end:
      camera:
        pos: [-2.55, 1.24, 3.05]
        target: [-2.6, 1.12, -2.5]
        focalLengthMm: 35
        rollDeg: 0
      placements: {}
```

## Use Cases

### 1. Programmatic Scene Generation
```yaml
# Generate a grid of chairs
placements:
  {{ for i in range(5) }}
  chair_{{ i }}:
    asset_id: ENV-CHAIR
    transform:
      pos: [{{ i * 2.0 }}, 0, 0]
      rot: [0, 0, 0]
      scale: [1, 1, 1]
  {{ endfor }}
```

### 2. Scene Templates
```yaml
# Import and extend a template
imports:
  - classroom-base.yaml

# Override specific placements
placements:
  pl_room:
    material_overrides:
      floor: "#wood-texture"
```

### 3. Configuration as Code
```yaml
# Use environment variables
placements:
  main_character:
    asset_id: ${CHARACTER_ASSET}
    transform:
      pos: ${CHARACTER_POSITION}
```

### 4. Version Control Friendly
```yaml
# Easy to diff and merge
cuts:
  - id: CUT-01
    name: Wide shot
    # ... rest of definition
  - id: CUT-02
    name: Close-up  # Added in v2
    # ... new definition
```

## Implementation Options

### Option A: Native YAML Support (Recommended)
**Approach**: Add `serde_yaml` alongside `serde_json`, support both formats transparently.

**Pros**:
- Minimal code changes
- Both formats work side-by-side
- Users can choose their preference
- No migration needed

**Cons**:
- Two serialization libraries
- Need to handle both in code
- Slightly larger binary

**Implementation**:
```rust
// In ragatta-core
// LoadError (today: Io, Json) gains a `Yaml { path: String, source: String }` variant for this.
pub fn load_scene(path: &Path) -> Result<SceneDoc, LoadError> {
    let content = std::fs::read_to_string(path)?;
    
    // Try JSON first, then YAML
    if path.extension() == Some("json".as_ref()) {
        serde_json::from_str(&content).map_err(|e| e.into())
    } else if path.extension() == Some("yaml".as_ref()) || path.extension() == Some("yml".as_ref()) {
        serde_yaml::from_str(&content).map_err(|e| e.into())
    } else {
        // Try both; when both fail, report both errors rather than hiding the JSON one.
        serde_json::from_str(&content).or_else(|json| {
            serde_yaml::from_str(&content).map_err(|yaml| LoadError::Yaml { path: path.display().to_string(), source: format!("not JSON ({json}); not YAML ({yaml})") })
        })
    }
}
```

### Option B: YAML-to-JSON Preprocessing
**Approach**: Convert YAML to JSON before loading, keep core JSON-only.

**Pros**:
- Core stays JSON-only
- Single serialization path
- Easy to implement

**Cons**:
- Extra processing step
- Error messages less clear
- Harder to debug

### Option C: YAML-Only with JSON Import
**Approach**: Make YAML the primary format, support JSON as legacy.

**Pros**:
- Cleaner long-term
- YAML is more user-friendly

**Cons**:
- **Breaking change** for existing users
- Migration required
- Not recommended

## Proposed Implementation Plan

### Phase 1: Core YAML Support (3-5 days)
**Estimate**: 3-5 days

**Tasks**:
1. Add the `serde_yaml` dependency (Decision Point 1)
2. Implement YAML deserialization for `SceneDoc`
3. Add file extension detection (`.yaml`, `.yml`)
4. Update scene loading to support both formats
5. Add validation for YAML-specific features (anchors, aliases)
6. Write tests for YAML loading

**Success criteria**:
- Existing JSON scenes still work
- YAML scenes load with same behavior
- Both formats produce identical `SceneDoc`
- All tests pass

### Phase 2: YAML-Specific Features (5-7 days)
**Estimate**: 5-7 days

**Tasks**:
1. **Comments**: Preserve comments when loading/saving
   - Use `serde_yaml` with comment preservation
   - Or implement custom comment handling

2. **Anchors and aliases**: Full support for YAML reuse
   - Validate anchor/alias syntax
   - Provide good error messages

3. **Multi-document YAML**: Support multiple scenes in one file
   - Use `---` separators
   - Provide index/name-based selection

4. **Templates/Imports**: Support for scene composition
   - `imports:` directive
   - Merge strategies (override, extend, replace)
   - Circular dependency detection

5. **Environment variables**: Support for `${VAR}` syntax
   - Use `shellexpand` or custom implementation
   - Security considerations (what variables to allow)

**Success criteria**:
- All YAML features work as expected
- Error messages are clear and helpful
- Performance is acceptable

### Phase 3: Tooling and Documentation (3-5 days)
**Estimate**: 3-5 days

**Tasks**:
1. **CLI support**: `-f` flag to specify format (json/yaml)
2. **Conversion tool**: `ragatta convert scene.json scene.yaml`
3. **Schema documentation**: YAML examples in docs
4. **VS Code syntax highlighting**: YAML schema for Ragatta scenes
5. **Validation tool**: `ragatta validate scene.yaml`

**Success criteria**:
- Full tooling support for YAML
- Documentation is comprehensive
- Users can easily adopt YAML

## Comparison with Alternatives

| Feature | JSON | YAML | TOML | Custom DSL |
|---------|------|------|------|------------|
| Human-readable | ❌ | ✅ | ✅ | ✅ |
| Comments | ❌ | ✅ | ✅ | ✅ |
| Multi-line strings | ❌ | ✅ | ❌ | ✅ |
| Anchors/aliases | ❌ | ✅ | ❌ | ⚠️ |
| Wide tooling support | ✅ | ✅ | ✅ | ❌ |
| Standard library | ✅ | ⚠️ (serde) | ⚠️ (serde) | ❌ |
| Verbosity | ❌ | ✅ | ✅ | ✅ |
| Adoption effort | N/A | Low | Medium | High |

**YAML wins** for human-readability and features while maintaining good tooling support.

## Migration Strategy

### For Existing Users:
1. **No breaking changes**: JSON continues to work indefinitely
2. **Gradual adoption**: Users can migrate scenes at their own pace
3. **Conversion tool**: Easy migration path
4. **Documentation**: Examples in both formats

### Timeline:
- **Phase 1**: YAML support added (backward compatible)
- **Phase 2**: YAML features enhanced
- **Phase 3**: Documentation updated
- **Phase 4**: New examples in YAML
- **Future**: JSON remains supported, YAML recommended for new scenes

## Success Criteria

| Metric | Target | Priority |
|--------|--------|----------|
| Load time (YAML vs JSON) | <1.5× slower | High |
| Binary size increase | <500KB | Medium |
| Parse error clarity | Human-readable messages | High |
| Feature parity | 100% | Critical |
| User satisfaction | >80% prefer YAML for manual editing | High |
| Migration effort | Zero for existing users | Critical |

## Decision Points

1. **YAML library**: Use `serde_yaml` or `yaml-rust`?
   - **Recommendation**: `serde_yaml` (better serde integration, maintained)

2. **Comment preservation**: Required or nice-to-have?
   - **Recommendation**: Nice-to-have for v1, required for v2

3. **Templates/Imports**: In v1 or v2?
   - **Recommendation**: V2 (complex feature, needs design work)

4. **Environment variables**: In v1 or v2?
   - **Recommendation**: V2 (security considerations need careful design)

## Out of Scope

- Binary scene format (consider for performance, not readability)
- Visual scene editor (already planned, separate from format)
- Version control integration (Git LFS, etc.)
- Real-time collaboration format
- Network protocol for scene streaming
