struct UiGlobals {
    screen: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: UiGlobals;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;
@group(0) @binding(3) var smooth_sampler: sampler;

struct VIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_ui(v: VIn) -> VOut {
    var out: VOut;
    out.clip = vec4<f32>(v.pos.x / globals.screen.x * 2.0 - 1.0, 1.0 - v.pos.y / globals.screen.y * 2.0, 0.0, 1.0);
    out.uv = v.uv;
    out.color = v.color;
    return out;
}

@fragment
fn fs_ui(in: VOut) -> @location(0) vec4<f32> {
    // The 8x8 bitmap font keeps hard pixels; fonts and images are filtered.
    let sharp = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0);
    let soft = textureSampleLevel(atlas, smooth_sampler, in.uv, 0.0);
    let bitmap = in.uv.x < globals.screen.z && in.uv.y < globals.screen.w;
    let t = select(soft, sharp, bitmap);
    // Colors are authored in sRGB; the target converts linear -> sRGB.
    return vec4<f32>(pow(in.color.rgb * t.rgb, vec3<f32>(2.2)), in.color.a * t.a);
}
