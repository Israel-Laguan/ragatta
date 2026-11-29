import package::cel_math::{luma, band};

@group(0) @binding(0) var t_color: texture_2d<f32>;
@group(0) @binding(1) var s_color: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@location(0) p: vec2<f32>) -> VOut {
    var o: VOut;
    o.pos = vec4<f32>(p, 0.0, 1.0);
    o.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return o;
}

// Luminance-edge outline. (The scene depth is not available to post effects in kiss3d 0.47: see docs.)
@if(outline)
fn outline_amount(frag: vec2<f32>) -> f32 {
    let dims = vec2<i32>(textureDimensions(t_color));
    let c = vec2<i32>(frag);
    let l0 = luma(textureLoad(t_color, c, 0).rgb);
    var e = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        var o = vec2<i32>(1, 0);
        if (i == 1) { o = vec2<i32>(-1, 0); }
        if (i == 2) { o = vec2<i32>(0, 1); }
        if (i == 3) { o = vec2<i32>(0, -1); }
        let n = clamp(c + o, vec2<i32>(0), dims - vec2<i32>(1));
        e = max(e, abs(l0 - luma(textureLoad(t_color, n, 0).rgb)));
    }
    return select(0.0, 1.0, e > 0.08);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let c = textureSample(t_color, s_color, in.uv);
    let l = luma(c.rgb);
    var rgb = c.rgb * band(l);
    @if(outline) {
        rgb = mix(rgb, vec3<f32>(0.04, 0.03, 0.03), outline_amount(in.pos.xy));
    }
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
