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
    ao: vec4<f32>,     // x = strength (0 = off), y = radius, z = fade distance, w = fog density
    eye: vec4<f32>,    // xyz = camera position
    inv_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var scene_sampler: sampler;
@group(0) @binding(3) var palette_lut: texture_3d<f32>;
@group(0) @binding(4) var linear_sampler: sampler;
// The type is filled in at load time (multisampled with MSAA on).
@group(0) @binding(5) var depth_tex: DEPTH_TEXTURE;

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

fn depth_at(uv: vec2<f32>) -> f32 {
    let dim = vec2<i32>(post.size.xy);
    let px = clamp(vec2<i32>(uv * post.size.xy), vec2<i32>(0), dim - 1);
    return textureLoad(depth_tex, px, 0);
}

fn world_at(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let p = post.inv_view_proj * ndc;
    return p.xyz / p.w;
}

// Screen-space ambient occlusion: samples a hemisphere around the surface
// point and counts how many samples end up behind the depth buffer.
fn ambient_occlusion(uv: vec2<f32>) -> f32 {
    let d = depth_at(uv);
    if d >= 1.0 {
        return 1.0;
    }
    let p = world_at(uv, d);
    let eye = post.eye.xyz;
    let dist = distance(eye, p);
    let fade = (1.0 - smoothstep(post.ao.z * 0.6, post.ao.z, dist)) * exp(-pow(dist * post.ao.w, 2.0));
    if fade <= 0.01 {
        return 1.0;
    }
    // Normal from the neighbours, taking the flatter side to avoid seams at edges.
    let texel = 1.0 / post.size.xy;
    let pr = world_at(uv + vec2<f32>(texel.x, 0.0), depth_at(uv + vec2<f32>(texel.x, 0.0)));
    let pl = world_at(uv - vec2<f32>(texel.x, 0.0), depth_at(uv - vec2<f32>(texel.x, 0.0)));
    let pd = world_at(uv + vec2<f32>(0.0, texel.y), depth_at(uv + vec2<f32>(0.0, texel.y)));
    let pu = world_at(uv - vec2<f32>(0.0, texel.y), depth_at(uv - vec2<f32>(0.0, texel.y)));
    let dx = select(p - pl, pr - p, distance(pr, p) < distance(pl, p));
    let dy = select(p - pu, pd - p, distance(pd, p) < distance(pu, p));
    var n = normalize(cross(dx, dy));
    if dot(n, eye - p) < 0.0 {
        n = -n;
    }
    let radius = post.ao.y;
    let px = vec2<i32>(floor(uv * post.size.xy));
    let spin = (BAYER[(px.y & 3) * 4 + (px.x & 3)] + hash(uv * 811.0) * 0.5) / 16.0 * 6.2831853;
    var occlusion = 0.0;
    let samples = 16;
    for (var i = 0; i < samples; i = i + 1) {
        let fi = (f32(i) + 0.5) / f32(samples);
        // Spiral over the sphere, rotated per pixel, flipped into the hemisphere.
        let z = 1.0 - 2.0 * fi;
        let r = sqrt(max(1.0 - z * z, 0.0));
        let a = f32(i) * 2.3999632 + spin;
        var dir = vec3<f32>(cos(a) * r, z, sin(a) * r);
        if dot(dir, n) < 0.0 {
            dir = -dir;
        }
        let scale = radius * mix(0.15, 1.0, fi * fi);
        let q = p + (dir + n * 0.1) * scale;
        let clip = post.view_proj * vec4<f32>(q, 1.0);
        if clip.w <= 0.0 {
            continue;
        }
        let suv = clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5;
        if any(suv < vec2<f32>(0.0)) || any(suv > vec2<f32>(1.0)) {
            continue;
        }
        let sd = depth_at(suv);
        let scene = world_at(suv, sd);
        if distance(eye, scene) < distance(eye, q) - 0.02 * scale {
            // Ignore occluders far in front (a pole in front of a wall).
            occlusion += smoothstep(0.0, 1.0, radius / max(distance(p, scene), 1e-3) * 0.5);
        }
    }
    let ao = 1.0 - occlusion / f32(samples);
    return mix(1.0, ao * ao, post.ao.x * fade);
}

@fragment
fn fs_post(in: Out) -> @location(0) vec4<f32> {
    var lin = textureSample(scene, scene_sampler, in.uv).rgb;
    if post.ao.x > 0.0 {
        lin = lin * ambient_occlusion(in.uv);
    }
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
