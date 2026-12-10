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
    shafts: vec4<f32>,      // xy = sun on screen (uv), z = strength, w = visibility
    shaft_color: vec4<f32>, // rgb
    dof: vec4<f32>,         // x = max blur (fraction of height), y = focus distance (<= 0: auto), z = range, w = chromatic aberration
    spare: vec4<f32>,       // x = water reflections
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

// The scene color, with the red and blue channels pulled apart toward the
// edges when chromatic aberration is on.
fn fetch(uv: vec2<f32>) -> vec3<f32> {
    if post.dof.w <= 0.0 {
        return textureSampleLevel(scene, scene_sampler, uv, 0.0).rgb;
    }
    let off = (uv - 0.5) * post.dof.w * 0.012;
    let r = textureSampleLevel(scene, linear_sampler, uv + off, 0.0).r;
    let g = textureSampleLevel(scene, linear_sampler, uv, 0.0).g;
    let b = textureSampleLevel(scene, linear_sampler, uv - off, 0.0).b;
    return vec3<f32>(r, g, b);
}

fn view_distance(uv: vec2<f32>) -> f32 {
    let d = depth_at(uv);
    if d >= 1.0 {
        return 1e4;
    }
    return distance(post.eye.xyz, world_at(uv, d));
}

// Blur radius (in uv units of height) for a point at `dist`.
fn circle_of_confusion(dist: f32, focus: f32) -> f32 {
    return clamp(abs(dist - focus) / post.dof.z, 0.0, 1.0) * post.dof.x;
}

// Depth of field: gathers a disc of samples whose own blur covers this pixel.
fn depth_of_field(uv: vec2<f32>) -> vec3<f32> {
    var focus = post.dof.y;
    if focus <= 0.0 {
        // Autofocus on the middle of the screen (a small cross, so thin
        // things don't make it jump).
        focus = min(min(view_distance(vec2<f32>(0.5, 0.5)), view_distance(vec2<f32>(0.5, 0.47))), view_distance(vec2<f32>(0.5, 0.53)));
        focus = min(focus, 200.0);
    }
    let aspect = post.size.w / max(post.size.z, 1.0);
    let own = circle_of_confusion(view_distance(uv), focus);
    let px = 1.0 / post.size.y;
    var sum = fetch(uv);
    var weight = 1.0;
    let max_r = post.dof.x;
    let n = 40;
    for (var i = 0; i < n; i++) {
        let f = (f32(i) + 0.5) / f32(n);
        let r = sqrt(f) * max_r;
        let a = f32(i) * 2.3999632;
        let off = vec2<f32>(cos(a) * aspect, sin(a)) * r;
        let suv = uv + off;
        let c = circle_of_confusion(view_distance(suv), focus);
        // A sample counts if its own blur reaches here; behind-focus samples
        // can't spill onto sharp foreground.
        let reach = clamp((c - r) / (px * 2.0) + 1.0, 0.0, 1.0);
        let w = reach * select(1.0, clamp(c / max(own, 1e-5), 0.0, 1.0), c < own);
        sum += fetch(suv) * w;
        weight += w;
    }
    return sum / weight;
}

// Light shafts: march from the pixel toward the sun, collecting the open sky
// near the sun's disc; anything in front blocks it, leaving dark streaks.
fn sun_shafts(uv: vec2<f32>) -> vec3<f32> {
    let sun = post.shafts.xy;
    let aspect = post.size.z / max(post.size.w, 1.0);
    let n = 48;
    let delta = (sun - uv) / f32(n) * 0.9;
    let jitter = hash(uv * post.size.xy + post.bloom.w);
    var coord = uv + delta * jitter;
    var sum = 0.0;
    var decay = 1.0;
    for (var i = 0; i < n; i++) {
        coord += delta;
        if all(coord >= vec2<f32>(0.0)) && all(coord <= vec2<f32>(1.0)) {
            let open = select(0.0, 1.0, depth_at(coord) >= 1.0);
            let r = length((coord - sun) * vec2<f32>(aspect, 1.0));
            sum += open * exp(-r * 4.0) * decay;
        }
        decay *= 0.965;
    }
    return post.shaft_color.rgb * sum / f32(n) * post.shafts.z * post.shafts.w * 2.2;
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), u.x), mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

fn project(q: vec3<f32>) -> vec3<f32> {
    let clip = post.view_proj * vec4<f32>(q, 1.0);
    if clip.w <= 0.0 {
        return vec3<f32>(-1.0, -1.0, -1.0);
    }
    return vec3<f32>(clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5, clip.w);
}

// True when the scene at q's screen position is in front of q (the ray has
// gone behind something), within `thickness` meters.
fn ray_hit(q: vec3<f32>, thickness: f32) -> bool {
    let s = project(q);
    if s.z < 0.0 || any(s.xy < vec2<f32>(0.0)) || any(s.xy > vec2<f32>(1.0)) {
        return false;
    }
    let d = depth_at(s.xy);
    if d >= 1.0 {
        return false;
    }
    let eye = post.eye.xyz;
    let behind = distance(eye, q) - distance(eye, world_at(s.xy, d));
    return behind > 0.0 && behind < thickness;
}

// Screen-space reflections for water pixels (marked by the main pass in the
// scene's alpha): march the mirrored view ray through the depth buffer and
// mix in what it hits.
fn water_reflections(uv: vec2<f32>, base: vec3<f32>) -> vec3<f32> {
    let refl = 1.0 - textureSampleLevel(scene, scene_sampler, uv, 0.0).a;
    if refl < 0.004 {
        return base;
    }
    let d = depth_at(uv);
    if d >= 1.0 {
        return base;
    }
    let eye = post.eye.xyz;
    let p = world_at(uv, d);
    let v = normalize(p - eye);
    // Ripples bend the reflection a little.
    let t = post.bloom.w;
    let wob = vec2<f32>(vnoise(p.xz * 1.9 + vec2<f32>(t * 0.7, t * 0.3)), vnoise(p.xz * 1.9 - vec2<f32>(t * 0.4, t * 0.6) + 31.7)) - 0.5;
    let n = normalize(vec3<f32>(wob.x * 0.07, 1.0, wob.y * 0.07));
    let r = reflect(v, n);
    if r.y <= 0.0 {
        return base;
    }
    var dist = 0.15;
    var prev = 0.0;
    let steps = 72;
    for (var i = 0; i < steps; i++) {
        let q = p + r * dist;
        let s = project(q);
        if s.z < 0.0 || any(s.xy < vec2<f32>(0.0)) || any(s.xy > vec2<f32>(1.0)) {
            break;
        }
        let thickness = 0.4 + dist * 0.07;
        if ray_hit(q, thickness) {
            // Narrow it down between the last miss and this hit.
            var lo = prev;
            var hi = dist;
            for (var k = 0; k < 6; k++) {
                let mid = (lo + hi) * 0.5;
                if ray_hit(p + r * mid, thickness) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let hit = project(p + r * hi).xy;
            let col = textureSampleLevel(scene, linear_sampler, hit, 0.0).rgb;
            let e = min(min(hit.x, 1.0 - hit.x), min(hit.y, 1.0 - hit.y));
            let fade = smoothstep(0.0, 0.07, e) * (1.0 - smoothstep(0.65, 1.0, f32(i) / f32(steps)));
            return mix(base, col, refl * fade * post.spare.x);
        }
        prev = dist;
        dist = dist * 1.085 + 0.05;
    }
    return base;
}

@fragment
fn fs_post(in: Out) -> @location(0) vec4<f32> {
    var lin = fetch(in.uv);
    if post.dof.x > 0.0 {
        lin = depth_of_field(in.uv);
    }
    if post.spare.x > 0.0 {
        lin = water_reflections(in.uv, lin);
    }
    if post.ao.x > 0.0 {
        lin = lin * ambient_occlusion(in.uv);
    }
    if post.bloom.x > 0.0 {
        lin = lin + bloom_at(in.uv) * post.bloom.x;
    }
    if post.shafts.z > 0.0 && post.shafts.w > 0.0 {
        lin = lin + sun_shafts(in.uv);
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
