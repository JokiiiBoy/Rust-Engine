// Post-processing: the scene (optionally rendered at low resolution and
// drawn with nearest filtering for chunky pixels) gets bloom and color
// grading, then optional retro effects: a limited number of color levels with
// ordered dithering, a palette, vignette, scanlines and film grain.

struct Post {
    params: vec4<f32>, // x = color levels (0 = off), y = dither, z = vignette, w = scanlines
    size: vec4<f32>,   // xy = scene size in pixels, zw = output size
    flags: vec4<f32>,  // x = palette on
    grade: vec4<f32>,  // x = exposure, y = contrast, z = saturation, w = grain
    bloom: vec4<f32>,  // x = strength, y = threshold, z = radius (fraction of height), w = time
    tint: vec4<f32>,   // xyz = color multiplier
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var scene_sampler: sampler;
@group(0) @binding(3) var palette_lut: texture_3d<f32>;
@group(0) @binding(4) var linear_sampler: sampler;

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

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

// Bright parts of the scene around `uv`, blurred: two rings of taps.
fn bloom_at(uv: vec2<f32>) -> vec3<f32> {
    let aspect = post.size.w / max(post.size.z, 1.0);
    let radius = post.bloom.z;
    let threshold = post.bloom.y;
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    for (var ring = 1; ring <= 3; ring = ring + 1) {
        let r = radius * f32(ring) / 3.0;
        let w = 1.0 / f32(ring);
        for (var k = 0; k < 12; k = k + 1) {
            let a = (f32(k) + f32(ring) * 0.5) / 12.0 * 6.2831853;
            let off = vec2<f32>(cos(a) * aspect, sin(a)) * r;
            let s = textureSampleLevel(scene, linear_sampler, uv + off, 0.0).rgb;
            let bright = max(s - vec3<f32>(threshold), vec3<f32>(0.0)) / max(1.0 - threshold, 0.05);
            sum = sum + bright * w;
            weight = weight + w;
        }
    }
    return sum / weight;
}

@fragment
fn fs_post(in: Out) -> @location(0) vec4<f32> {
    var lin = textureSample(scene, scene_sampler, in.uv).rgb;
    if post.bloom.x > 0.0 {
        lin = lin + bloom_at(in.uv) * post.bloom.x;
    }
    var c = to_srgb(clamp(lin, vec3<f32>(0.0), vec3<f32>(1.0)));
    // Grading: exposure, contrast around mid-grey, saturation, tint.
    c = c * post.grade.x;
    c = (c - 0.5) * post.grade.y + 0.5;
    let luma = dot(c, vec3<f32>(0.299, 0.587, 0.114));
    c = mix(vec3<f32>(luma), c, post.grade.z) * post.tint.xyz;
    if post.grade.w > 0.0 {
        let n = hash(floor(in.uv * post.size.zw) + vec2<f32>(post.bloom.w * 61.0, post.bloom.w * 17.0)) - 0.5;
        c = c + n * post.grade.w * 0.12;
    }
    c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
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
