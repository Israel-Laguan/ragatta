// Tiny helper module, imported by cel.wesl through wesl's module system.
fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Two-tone band: shade below the threshold, lit above it.
fn band(l: f32) -> f32 {
    return select(0.55, 1.0, l > 0.42);
}
