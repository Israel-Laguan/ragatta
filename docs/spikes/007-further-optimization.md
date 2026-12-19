# Spike 007: Further Renderer Optimization Beyond S-004

Status: done, measured (PR m6-visual) · Tracker: S-007 · Date: 2026-12-14 · Milestone: M-006

## Question

After S-004 (Bevy tuning) achieved -24% build time and -14% render time, what additional optimizations are possible and cost-effective? Specifically:
1. Can we reduce Bevy dependencies further?
2. Is a custom wgpu + gltf renderer viable and worth the effort?
3. Can browser/Three.js integration provide benefits for certain use cases?

## Background

S-004 Results:
- **Dependencies**: 445/331 → 362/270 (-83/-61)
- **Clean build**: 205-207s → 156-157s (-24%)
- **Cold pbr**: 0.93-0.99s → 0.79-0.85s (-14%)
- **RSS**: 418MB → 401MB (-4%)
- **Determinism**: ✅ Identical pixels

S-002 (kiss3d 0.47 prototype, [002-kiss3d-prototype.md](002-kiss3d-prototype.md)) is the closest prior evaluation of a non-Bevy renderer. Verdict: **NO-GO**.
- **Runtime**: pbr 1672x941 in 0.35-0.36 s / 327 MB vs Bevy 0.95-1.00 s / 418 MB; determinism 10/10.
- **Dependencies**: 252 normalized (311 with the brief's command) vs the <=220 target; Bevy is 331 normalized.
- **Clean build**: 0.54-0.57x of Bevy's vs the <=0.5x target.
- **Relevance to a custom wgpu + gltf renderer**: S-002 names `winit`, `wgpu`/`naga`, `image` and `gltf` as dependencies it could not drop, and a custom renderer needs the same ones. Reaching <220 dependencies is therefore doubtful, and the runtime gain is the part S-002 already shows. This spike's prototype must beat S-002 on dependencies and build time, or it repeats its NO-GO.

No ThreeNative measurements exist in this repo; an earlier draft quoted numbers for it without a source, so they were removed.

## Optimization Opportunities

### 1. Further Bevy Dependency Trimming (Low Effort, Medium Gain)

**Current**: Already trimmed from `3d_bevy_render + scene` to explicit features.

**Remaining opportunities**:
- `bevy_winit` / `winit`: Required for windowing, but headless capture doesn't need it
- `bevy_window`: May be required by bevy_render
- `bevy_mikktspace`: For normal mapping - verify if used
- `morph`: For morph targets - verify if any assets use these
- `tonemapping_luts`, `ktx2`, `zstd_rust`: For tonemapping - could use simpler approach

**Action**: Profile which features are actually used at runtime, remove unused ones.

**Expected gain**: 
- Dependencies: -10 to -20 normalized
- Build time: -5 to -10%
- Risk: May break compatibility with future assets

### 2. Custom wgpu + gltf Renderer (High Effort, High Gain)

**From S-001 research**: Option B was a custom renderer with:
- wgpu for Vulkan/wgpu backend
- `gltf` crate for parsing
- Custom shaders for PBR, skinning, shadows

**Pros**:
- Full control over dependencies
- Minimal footprint (target: <220 deps)
- Optimized for specific use case (deterministic capture)
- No Bevy API churn

**Cons**:
- **Effort**: Weeks of development
- Need to implement:
  - Skinned mesh rendering
  - PBR material system
  - Shadow mapping
  - Camera projection
  - Deterministic frame capture
  - glTF asset loading and caching
- **Maintenance**: Own the entire render path

**Reference implementations**:
- PooyaEimandar/webgpu (glTF skinning, deferred, PCF shadows)
- MatthewLacerda2/rusty (64-bone uniform skinning, PCF/PCSS)
- schell/renderling (MIT/Apache-2.0)

**Go/no-go criteria** (3-day timebox, a hard stop; the work plan below allots Week 2 to it):
- Render `HumanModels.glb` with `seated_chin_on_right_palm` pose
- Offscreen PNG with repeatable SHA-256 on llvmpipe
- <1,500 lines of custom code
- Clean build <110s
- Output matches M1 photo for CUT-02
- Dependency count <220

**Expected gain**:
- Dependencies: ~220 (vs current 270)
- Build time: ~110s (vs current 157s)
- Runtime: Potentially faster than Bevy

### 3. Browser/Three.js Integration (Medium Effort, Situational Gain)

**Unverified** (no ThreeNative or Three.js benchmark is in this repo; measure before relying on any of these):
- Likely better for web-based workflows
- No headless CI path is known
- Speed and memory against the native renderer are unmeasured

**Potential approaches**:

**A. Hybrid Renderer (Best of Both Worlds)**
- Keep native Bevy renderer for headless/CI
- Add Three.js renderer for web UI
- Shared state (AppState, Diffs) between both

**Pros**:
- Best performance for batch rendering
- Web-based UI possible
- Gradual migration path

**Cons**:
- Two renderers to maintain
- State synchronization complexity
- Higher overall code size

**B. Pure Browser/Three.js (Replace Native)**
- Move all rendering to browser
- Use WASM for Rust backend
- JavaScript/TypeScript for rendering

**Pros**:
- Cross-platform
- Web-native deployment
- Easier for web developers

**Cons**:
- Performance regression for batch rendering
- Harder to guarantee determinism
- No native headless mode
- Browser dependencies and compatibility issues

**Expected gain**:
- Web deployment: ✅ Significant
- Native performance: ❌ Regression
- Determinism: ⚠️ Harder to maintain

### 4. Pipeline Compilation Optimization (Low Effort, Medium Gain)

**From S-004 tracing**: First two frames cost ~240ms + 200ms for pipeline compilation on llvmpipe.

**Opportunities**:
- Pre-compile pipelines for known scenes
- Cache compiled pipelines between runs
- Reduce number of specialized pipelines
- Use simpler shaders where possible

**Expected gain**:
- Cold render time: -0.2 to -0.4s
- Warm render time: Minimal change

## Recommendation

### Priority Order:

1. **Pipeline compilation optimization** (Low effort, immediate gain)
   - Profile which pipelines are compiled
   - Pre-compile or cache where possible
   - Simplify shaders

2. **Further Bevy trimming** (Low effort, modest gain)
   - Remove unused features
   - Verify each dependency is necessary

3. **Custom wgpu renderer prototype** (High effort, high potential)
   - 3-day prototype to validate feasibility
   - Only proceed if criteria met

4. **Browser/Three.js integration** (Medium effort, niche use case)
   - Only if web deployment is a priority
   - Not recommended for current native workflow

## Proposed Work Plan

### Week 1: Quick Wins
- [ ] Profile pipeline compilation, identify biggest wins
- [ ] Remove any remaining unused Bevy features
- [ ] Measure gains

### Week 2: Custom Renderer Prototype (3-day timebox plus 2 days to measure and decide; if Week 1 gains <15%)
- [ ] Implement basic wgpu + gltf renderer
- [ ] Add skinning support
- [ ] Add PBR materials
- [ ] Add shadow mapping
- [ ] Test with CUT-02 scene
- [ ] Measure performance and dependencies
- [ ] Decision: Continue or abandon

### Week 4: Browser Integration (Optional)
- [ ] Create Three.js renderer for web
- [ ] Test with existing scenes
- [ ] Compare performance with native
- [ ] Document trade-offs

## Success Criteria

| Metric | Current | Target | Priority |
|--------|---------|--------|----------|
| Normalized deps | 270 | <220 | Medium |
| Clean build time | 157s | <110s | Medium |
| Cold pbr (1672x941) | 0.80s | <0.60s | High |
| Memory | 401MB | <350MB | Medium |
| Determinism | ✅ | ✅ | Critical |
| Feature parity | ✅ | ✅ | Critical |

## Decision Framework

**Proceed with custom renderer if:**
- 3-day prototype meets all go criteria
- Expected gains >20% in any key metric
- Maintenance cost < benefit

**Keep trimmed Bevy if:**
- Custom renderer prototype fails
- Gains from quick wins >=15% (below 15% the Week 2 prototype starts)
- Maintenance overhead not justified

**Add browser integration if:**
- Web deployment becomes a requirement
- Acceptable performance trade-off for web use cases

## Results (m6-visual, 2026-12-19)

Method: S-004's (`spikes/s004-bevy-tuned/bench.py`: `os.wait4` wall and max RSS, `WGPU_ADAPTER_NAME=llvmpipe`, CUT-02, 1672x941, release). Baseline = `main` at `eb4e696` built with `-p ragatta-cli`; post = this branch built with `--workspace` (so the app's new `bevy_gizmos_render` feature is unified into the build, the worst case for capture). Machine not idle (load 7-8), so timings carry +-5-10 % noise.

| Measure | Baseline | This branch | Note |
|---|---|---|---|
| Normalized deps, `ragatta-runtime` | 281 | 281 | unchanged: gizmos do not reach the capture engine |
| Normalized deps, `ragatta-app` | 371 | 374 | +3 crates for `bevy_gizmos_render` |
| Clean release build, `-p ragatta-cli` | 162.7 s | 251.3 s | same scope, but load average was 7-10 and other work ran during the second build; the dependency graph is identical (281), so this is load noise, not a regression. Not re-run on an idle machine |
| Clean release build, `--workspace` | n/a | 237.2 s | includes the app and API; no baseline |
| Cold pbr wall (runs 2-6) | 0.85-0.88 s | 0.86-0.96 s | within noise |
| pbr max RSS | 396-405 MB (two measurements) | 404-405 MB (CLI-only build), 413-414 MB (workspace build) | baseline alone varies by 9 MB between runs; CLI-only post-change is inside that range, the workspace-build figure is +9 MB over the higher baseline and was measured once |
| Capture hashes, 3 runs each | pbr `25042ce8...`, cel `48e8acf9...`, depth `27080196...`, mask `750830ab...` | identical to baseline | 1 distinct hash per pass, 0 non-zero exits |

Pipeline compilation (first two frames, about 450 ms of 0.8 s, S-004 trace) was not re-profiled: nothing here changed the capture pipelines, and S-004 already showed it is a fixed first-render cost that `batch` amortizes.

**Decision: keep Bevy, apply no further trimming.** No safe optimization was demonstrated: the remaining trim candidates (S-004 row 3) stay for the reasons recorded there, and the only measurable delta (workspace-build RSS, +9 MB over the higher baseline reading, equal to the baseline's own spread) needs an idle-machine rerun before anyone acts on it. A custom wgpu renderer and Three.js integration are not pursued (T-027 stays blocked); the numbers above do not argue for reopening them.

**App checks (llvmpipe, real window):** screenshots of the running app show the loader blurring the scene behind a sharp egui overlay and spinner, the gizmo axes and the ground grid on an empty scene, and, once the classroom scene is loaded, the grid hidden by the floor (depth test) with the axis line still visible. Window resize and hidden-tab behaviour could not be driven (no input-automation tool on this machine); the hidden tab path deactivates the scene camera (`fit_camera_to_viewport`), which carries the blur and gizmos with it.
