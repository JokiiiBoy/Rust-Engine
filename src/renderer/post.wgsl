// Retro post-processing: the scene is rendered at low resolution and drawn
// here with nearest filtering (chunky pixels), reduced to a limited number of
// color levels with ordered dithering, plus optional vignette and scanlines.

struct Post {
    params: vec4<f32>, // x = color levels (0 = off), y = dither, z = vignette, w = scanlines
    size: vec4<f32>,   // xy = scene size in pixels, zw = output size
    flags: vec4<f32>,  // x = palette on
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var scene_sampler: sampler;
@group(0) @binding(3) var palette_lut: texture_3d<f32>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_post(@builtin(vertex_index) idx: u32) -> Out {
    let p = vec2<f32>(f32((idx << 1u) & 2u), f32(idx & 2u));
    var out: Out;
    out.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(p.x, 1.0 - p.y);
    return out;
}

var<private> BAYER: array<f32, 16> = array<f32, 16>(
    0.0, 8.0, 2.0, 10.0,
    12.0, 4.0, 14.0, 6.0,
    3.0, 11.0, 1.0, 9.0,
    15.0, 7.0, 13.0, 5.0,
);

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_post(in: Out) -> @location(0) vec4<f32> {
    let lin = textureSample(scene, scene_sampler, in.uv).rgb;
    var c = to_srgb(clamp(lin, vec3<f32>(0.0), vec3<f32>(1.0)));
    let levels = post.params.x;
    let px = vec2<i32>(floor(in.uv * post.size.xy));
    let threshold = BAYER[(px.y & 3) * 4 + (px.x & 3)] / 16.0 - 0.5;
    if levels > 1.0 {
        c = floor(c * (levels - 1.0) + 0.5 + threshold * post.params.y) / (levels - 1.0);
    }
    // Snap to the palette through a 32^3 lookup table.
    let dithered = clamp(c + threshold * post.params.y / 16.0, vec3<f32>(0.0), vec3<f32>(1.0));
    let snapped = textureSampleLevel(palette_lut, scene_sampler, dithered, 0.0).rgb;
    c = select(c, snapped, post.flags.x > 0.5);
    let d = (in.uv - 0.5) * 1.5;
    c *= 1.0 - post.params.z * dot(d, d);
    if post.params.w > 0.0 {
        let row = floor(in.uv.y * post.size.w);
        c *= 1.0 - post.params.w * 0.35 * (row % 2.0);
    }
    return vec4<f32>(to_linear(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0))), 1.0);
}
