# Spike 016: Stable Cel Two-Tone Shading

Status: done · Date: 2026-12-19 · Milestone: M-006

## Question

Why do flat surfaces whose lit sRGB luma lands near `SHADE_THRESHOLD` (`0.30` in `crates/ragatta-runtime/src/studio/cel.rs`) speckle between the lit and shade tones, and how should we stabilize `CelOutline`?

## Findings

1. **Root cause**: Bevy's `Camera3d` enables `DebandDither::Enabled` by default in tonemapping. That adds `±1` 8-bit luma jitter per pixel, so a flat surface near `0.30` luma (such as sprite `#CA2C22` at luma `~0.299`) crosses `SHADE_THRESHOLD` stochastically across adjacent pixels.
2. **Options compared**:
   - **(a) Disable `DebandDither` for the cel PBR input pass**: removes the `±1` dither noise at the source with zero blur or region bleeding and keeps crisp shadow boundaries.
   - **(b) Hysteresis / dead-band around `0.30`**: requires spatial state and can still drift near the band edges.
   - **(c) Per-mask-region median luma**: eliminates two-tone shading within a single character/prop (loses self-shadowing).
   - **(d) Small luma blur before thresholding**: softens intentional sharp cel shadow edges.
3. **Recommendation & cost**: Implement **(a)** (`DebandDither::Disabled` on the cel PBR input pass). Because cel output pixels near `0.30` will change, existing cel golden hashes in `ragatta-runtime` cel tests must be rebaselined when that task lands.
