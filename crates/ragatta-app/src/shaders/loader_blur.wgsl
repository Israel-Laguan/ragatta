// Loader blur: a 9x9 box blur of the scene colour, radius in pixels from the uniform. Samples are clamped to the view.
@group(0) @binding(0) var screen: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
struct Blur { radius_px: f32 }
@group(0) @binding(2) var<uniform> blur: Blur;

struct V { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }

@fragment
fn fragment(in: V) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(screen));
    let half_px = vec2<f32>(0.5) / size;
    var sum = vec4<f32>(0.0);
    for (var y = -4; y <= 4; y++) {
        for (var x = -4; x <= 4; x++) {
            let off = vec2<f32>(f32(x), f32(y)) * (blur.radius_px / 4.0) / size;
            sum += textureSampleLevel(screen, samp, clamp(in.uv + off, half_px, vec2<f32>(1.0) - half_px), 0.0);
        }
    }
    return sum / 81.0;
}
