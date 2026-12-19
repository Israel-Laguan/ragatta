# Spike 008: App/GUI UX/UI Improvements

Status: done (PR m6-visual) · Tracker: S-008 · Date: 2026-12-14 · Milestone: M-006

## Question

How can we improve the **usability, visual polish, and workflow efficiency** of the ragatta-app GUI to make it more intuitive and professional for users composing 3D scenes?

## Background

Current state of ragatta-app (from `docs/app.md` and `tracker/BOARD.md`):

**Implemented**:
- ✅ Dock-based layout (egui_dock)
- ✅ Viewport with live scene preview
- ✅ Outliner panel
- ✅ Transform inspector
- ✅ Pose/clip picker
- ✅ Lights panel
- ✅ Cuts and beats timeline
- ✅ Photo-Mode HUD (optics, pass, capture)
- ✅ Asset Studio panels (library, glTF import, clip/pose inspector)
- ✅ Multi-select (F-019, F-020)
- ✅ Groups (F-017, F-018)

**Known gaps** (from T-043):
- Depth-tested origin/axes and ground grid (needs bevy_gizmos feature)
- Real blur behind loader (post-process pass)
- General look pass on dock/HUD

**Pain points**:
- Visual polish lacking compared to professional tools
- Some workflows require too many clicks
- Missing quality-of-life features
- Inconsistent UI patterns

## Problem Areas

### 1. Visual Polish
- [x] No ground grid in viewport (T-043: gizmo grid, toggle)
- [x] No world origin axes (T-043: depth-tested gizmo axes + origin marker, toggle)
- [ ] Only PBR, cel, depth and mask passes; no wireframe mode
- [x] No post-processing (T-043: loader blur only; glow/DoF stay open)
- [ ] Flat, unthemed UI
- [ ] No icons
- [ ] Inconsistent spacing and alignment

### 2. Selection & Manipulation
- [ ] Multi-select implemented but could be more discoverable
- [ ] No transform gizmos (translate/rotate/scale)
- [ ] No snap-to-grid
- [ ] No alignment tools
- [x] No Ctrl+D shortcut for duplicate (done: Ctrl+D runs the outliner **Clone** batch, one undo step)

### 3. Camera Controls
- [ ] Orbit/fly controls exist but could be smoother
- [ ] No camera bookmarks
- [ ] No camera bookmarks (focal presets 24/35/50/85/135 mm already exist in the Photo panel)
- [ ] No field-of-view overlay
- [ ] No safe frame guides

### 4. Viewport Feedback
- [x] No selection highlighting (T-073: bounding box on selected placements; lights and groups not yet)
- [ ] No wireframe overlay mode
- [ ] No bounding box display
- [ ] No distance measurements
- [ ] No cursor position readout (partially in F-011)

### 5. Asset Workflow
- [ ] No thumbnail previews in library
- [ ] No drag-and-drop import
- [ ] No asset metadata display
- [ ] No tag or kind filter in the library (id/name filtering already exists)
- [ ] No recent assets list

### 6. Scene Composition
- [ ] No scene templates
- [ ] No quick placement tools
- [ ] No instance/stamp tools
- [ ] No array tools
- [ ] No symmetry tools

### 7. Lighting
- [ ] No light gizmos (show light position/direction)
- [ ] No shadow preview
- [ ] No IES profile support
- [ ] No HDRI environment support

### 8. Settings & Preferences
- [ ] No saved preferences
- [ ] No theme customization
- [ ] No layout presets
- [ ] No hotkey customization

## Proposed Improvements

### Phase 1: Visual Polish (High Impact, Low Effort)
**Estimate**: 3-5 days

**Tasks**:
1. **Ground grid and origin axes**
   - Add configurable ground grid (size, divisions, color)
   - Add world origin axes (X=red, Y=green, Z=blue)
   - Toggle via viewport settings
   - Depth-tested to not occlude objects

2. **Post-processing effects**
   - Add subtle bloom behind UI elements
   - Add depth-of-field preview
   - Add motion blur for camera movement

3. **UI theming**
   - Consistent color scheme
   - Better spacing and padding
   - Icon support for common actions
   - Dark/light theme toggle

4. **Viewport overlays**
   - Field-of-view safe area
   - Rule of thirds grid
   - Golden ratio guides
   - Center crosshair

**Success criteria**:
- App feels visually professional
- All overlays are togglable
- Performance impact <5%

### Phase 2: Workflow Efficiency (Medium Impact, Medium Effort)
**Estimate**: 5-7 days

**Tasks**:
1. **Transform gizmos**
   - Translate/rotate/scale gizmos
   - Local/world space toggle
   - Snap-to-grid functionality
   - Alignment tools

2. **Quick actions**
   - Ctrl+D shortcut for the existing Clone action
   - Delete selected (Delete/Backspace)
   - Hide/show selected
   - Focus on selected

3. **Camera improvements**
   - Camera bookmarks (focal presets exist)
   - Quick camera angles (front, back, left, right, top, bottom, isometric)
   - Frame selected (F key)
   - Frame all (Shift+F)

4. **Asset workflow**
   - Thumbnail generation for library assets
   - Drag-and-drop import from file browser
   - Asset tag/kind filters (id/name filtering exists)
   - Recent assets quick access

**Success criteria**:
- Common operations require 50% fewer clicks
- All actions have keyboard shortcuts
- Workflow feels fluid and responsive

### Phase 3: Advanced Features (High Impact, High Effort)
**Estimate**: 10+ days

**Tasks**:
1. **Transform tools**
   - Measure tool (distance between points, object dimensions)
   - Array tool (create grids of instances)
   - Symmetry tool (mirror across plane)
   - Align tools (align to selection, world, etc.)

2. **Scene organization**
   - Scene templates and presets
   - Layer system (visibility, selectability, renderability)
   - Group hierarchy (nesting)
   - Color coding for groups

3. **Lighting tools**
   - Light gizmos (visual representation of lights)
   - Shadow preview (show shadow cascades, coverage)
   - IES profile import
   - HDRI environment support

4. **Render preview**
   - Wireframe mode
   - Bounding box mode
   - Texture-only mode
   - Lighting-only mode
   - Multiple viewport splits

**Success criteria**:
- Professional-grade scene composition tools
- Parity with commercial DCC tools for core workflows
- Maintain performance and stability

## Implementation Approach

### Technical Considerations

1. **Bevy features needed**:
   - `bevy_gizmos` for ground grid, axes, and helpers
   - Custom shader for post-processing
   - Mesh generation for grid

2. **Performance**:
   - All overlays should be togglable
   - Gizmos should use instanced rendering
   - Minimize draw calls for helpers

3. **Code organization**:
   - New `ragatta-app-gizmos` crate for viewport helpers
   - New `ragatta-app-theme` crate for UI styling
   - Extend existing panels with new features

### Dependencies

**Existing**:
- `bevy_egui` + `egui_dock`
- `transform-gizmo-bevy` (may need to add)

**New**:
- `egui_extras` for better widgets
- `image` for thumbnail generation
- Custom gizmo implementation (if transform-gizmo-bevy is insufficient)

## Success Metrics

| Metric | Current | Target | Priority |
|--------|---------|--------|----------|
| Visual polish score (user survey) | ? | 4.5/5 | High |
| Common operations (clicks) | ? | -50% | High |
| Feature parity with Blender | ? | 70% | Medium |
| Performance impact | 0% | <5% | High |
| Code maintainability | ? | Same or better | High |

## Decision Points

1. **Gizmo implementation**: Use `transform-gizmo-bevy` or custom?
   - Pro `transform-gizmo-bevy`: Already exists, maintained
   - Con: May have dependencies we don't want
   - **Recommendation**: Try `transform-gizmo-bevy` first

2. **Post-processing**: Use Bevy's built-in or custom?
   - Pro Bevy: Integrated, maintained
   - Con: May not have all features we need
   - **Recommendation**: Start with Bevy's, extend as needed

3. **Thumbnail generation**: Server-side or on-demand?
   - Pro server-side: Consistent, pre-generated
   - Con: Storage overhead
   - **Recommendation**: On-demand with caching

## Out of Scope

- Full 3D modeling tools (not a modeling app)
- Animation editing (beyond pose selection)
- Real-time collaboration
- VR/AR support
- Mobile/tablet support

## Outcome (m6-visual)

Delivered with T-043, no new dependency: viewport toggles (Axes, Grid, Loader blur; session only, all on), shared overlay styling for the HUD readout and toggles, tooltips with shortcuts (Clone = Ctrl+D) and **Ctrl+D**. Ctrl+D is ignored while a scene loads or a text field has focus, and does not fly the camera right.

Follow-ups, in priority order (tracked in `tracker/items.json`, all need the owner's approval where they add a dependency):

1. ~~**P1** Selection highlight in the viewport~~ done in this PR as T-073 (orange bounding box gizmo around each selected placement).
2. **P1** Transform gizmos (translate/rotate/scale). Needs `transform-gizmo-bevy` or hand-rolled gizmos: approval first.
3. **P2** Camera bookmarks (save/recall a camera as a cut anchor).
4. **P2** Library thumbnails and drag-and-drop import (`egui_extras` for images: approval first).
5. **P3** Snap-to-grid, align tools, scene templates, layers, HDRI, saved preferences and layout presets.
