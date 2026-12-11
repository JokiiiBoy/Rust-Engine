// rust_engine forward renderer: PBR shading, shadow-mapped sun, point lights,
// hemispheric ambient, procedural sky, ACES tonemapping.

struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    position: vec4<f32>,
};

struct PointLight {
    position: vec4<f32>, // w = range
    color: vec4<f32>,    // rgb * intensity
};

const MAX_POINT_LIGHTS: u32 = 32u;

struct Lights {
    cascades: array<mat4x4<f32>, 4>,
    cascade_extent: vec4<f32>, // half-size of each cascade in meters
    sun_direction: vec4<f32>, // xyz = direction light travels, w = shadows on
    sun_color: vec4<f32>,
    ambient_sky: vec4<f32>,
    ambient_ground: vec4<f32>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    fog: vec4<f32>,           // rgb = color, w = density (0 = off)
    sky: vec4<f32>,           // x = cloud texture layer (0 = none), y = scroll speed, z = time, w = scale
    atmos: vec4<f32>,         // x = point light scattering, y = mist density, z = mist height, w = mist base
    sky_sun: vec4<f32>,       // xyz = toward the sun (physical sky), w = physical sky on
    sky_params: vec4<f32>,    // x = haze, y = stars, z = brightness, w = clouds
    air: vec4<f32>,           // x = aerial perspective density per meter
    counts: vec4<u32>,        // x = point light count, y = soft shadows, z = shadow cascades
    points: array<PointLight, 32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<uniform> lights: Lights;
@group(0) @binding(2) var shadow_map: texture_depth_2d_array;
// Shadow pass only: the matrix of the cascade being drawn.
struct ShadowPass {
    matrix: mat4x4<f32>,
    time: vec4<f32>, // x = seconds (for wind)
};
@group(0) @binding(6) var<uniform> shadow_cascade: ShadowPass;
@group(0) @binding(4) var textures: texture_2d_array<f32>;
@group(0) @binding(5) var texture_sampler: sampler;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(13) color: vec4<f32>,
};

struct InstanceIn {
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
    @location(7) n0: vec3<f32>,
    @location(8) n1: vec3<f32>,
    @location(9) n2: vec3<f32>,
    @location(10) color: vec4<f32>,
    @location(11) material: vec4<f32>, // roughness, metallic, emissive, unlit
    @location(12) extra: vec4<f32>,    // grid strength, grid cell size
    @location(14) detail: vec4<f32>,   // x = pattern, y = strength, z = scale, w = triplanar texture
    @location(15) wind: vec4<f32>,     // x = sway strength (0 = still), y = alpha cutout, z = translucency, w = cull distance
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) material: vec4<f32>,
    @location(4) extra: vec4<f32>,
    @location(5) uv: vec2<f32>,
    @location(6) local_pos: vec3<f32>,
    @location(7) local_normal: vec3<f32>,
    @location(8) detail: vec4<f32>,
    @location(9) wind: vec4<f32>,
    // Mesh-to-world normal matrix, for bumpy triplanar textures.
    @location(10) nm0: vec3<f32>,
    @location(11) nm1: vec3<f32>,
    @location(12) nm2: vec3<f32>,
};

// Wind: plants lean with the breeze and sway, more toward their tips (by
// height above the mesh origin), in gusts that roll across the land.
fn wind_offset(strength: f32, height: f32, base: vec3<f32>, t: f32) -> vec3<f32> {
    if strength <= 0.0 {
        return vec3<f32>(0.0);
    }
    let h = max(height, 0.0) * 0.5;
    let gust = 0.55 + 0.45 * sin(t * 0.55 - base.x * 0.06 - base.z * 0.03);
    let sway = sin(t * 1.7 + base.x * 0.41 + base.z * 0.27) * 0.65 + sin(t * 3.9 + base.x * 1.3 - base.z * 0.9) * 0.35;
    let dir = vec3<f32>(0.87, 0.0, 0.5);
    let side = vec3<f32>(-0.5, 0.0, 0.87) * sin(t * 2.3 + base.z * 0.7) * 0.3;
    return (dir * (0.5 * gust + 0.5 * sway * gust) + side * gust) * strength * h * h;
}

@vertex
fn vs_main(v: VertexIn, i: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(i.m0, i.m1, i.m2, i.m3);
    let normal_matrix = mat3x3<f32>(i.n0, i.n1, i.n2);
    // Near its cull distance (wind.w) the mesh sinks into the ground.
    var local = v.position;
    if i.wind.w > 0.0 {
        let d = distance(camera.position.xyz, i.m3.xyz);
        local.y *= 1.0 - smoothstep(i.wind.w * 0.7, i.wind.w, d);
    }
    var world = model * vec4<f32>(local, 1.0);
    world = vec4<f32>(world.xyz + wind_offset(i.wind.x, local.y, i.m3.xyz, lights.sky.z), 1.0);
    var out: VertexOut;
    out.clip = camera.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normal_matrix * v.normal;
    out.color = i.color * v.color;
    out.material = i.material;
    out.extra = i.extra;
    out.uv = v.uv;
    out.local_pos = v.position;
    out.local_normal = v.normal;
    out.detail = i.detail;
    out.wind = i.wind;
    out.nm0 = i.n0;
    out.nm1 = i.n1;
    out.nm2 = i.n2;
    return out;
}

fn shadow_clip(v: VertexIn, i: InstanceIn) -> vec4<f32> {
    let model = mat4x4<f32>(i.m0, i.m1, i.m2, i.m3);
    let world = model * vec4<f32>(v.position, 1.0);
    return shadow_cascade.matrix * vec4<f32>(world.xyz + wind_offset(i.wind.x, v.position.y, i.m3.xyz, shadow_cascade.time.x), 1.0);
}

@vertex
fn vs_shadow(v: VertexIn, i: InstanceIn) -> @builtin(position) vec4<f32> {
    return shadow_clip(v, i);
}

struct ShadowCutoutOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: i32,
    @location(2) @interpolate(flat) cutout: f32,
};

// Cut-out foliage in the shadow pass: the texture's alpha decides what casts.
@vertex
fn vs_shadow_cutout(v: VertexIn, i: InstanceIn) -> ShadowCutoutOut {
    var out: ShadowCutoutOut;
    out.clip = shadow_clip(v, i);
    out.uv = v.uv * abs(i.extra.w);
    out.layer = i32(i.extra.z + 0.5);
    out.cutout = i.wind.y;
    return out;
}

@fragment
fn fs_shadow_cutout(in: ShadowCutoutOut) {
    // A slightly blurred mip, so sparse needles still cast a soft canopy shadow.
    let a = textureSampleLevel(textures, texture_sampler, in.uv, in.layer, 1.0).a;
    if a < in.cutout * 0.8 {
        discard;
    }
}

const PI: f32 = 3.14159265;

fn distribution_ggx(n_dot_h: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

fn geometry_smith(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = r * r / 8.0;
    let gv = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let gl = n_dot_l / (n_dot_l * (1.0 - k) + k);
    return gv * gl;
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (1.0 - f0) * pow(1.0 - cos_theta, 5.0);
}

// Outgoing radiance for one light of unit intensity (caller multiplies color).
fn brdf(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, albedo: vec3<f32>, roughness: f32, metallic: f32) -> vec3<f32> {
    let h = normalize(v + l);
    let n_dot_l = max(dot(n, l), 0.0);
    let n_dot_v = max(dot(n, v), 1e-4);
    let n_dot_h = max(dot(n, h), 0.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
    let d = distribution_ggx(n_dot_h, roughness);
    let g = geometry_smith(n_dot_v, n_dot_l, roughness);
    let specular = d * g * f / (4.0 * n_dot_v * n_dot_l + 1e-4);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    return (kd * albedo / PI + specular) * n_dot_l;
}

fn cascade_extent(i: u32) -> f32 {
    return lights.cascade_extent[i];
}

// Per-pixel rotation for the shadow taps (interleaved gradient noise),
// set in fs_main; the scattered taps blend into a smooth penumbra.
var<private> shadow_spin: f32 = 0.0;

// Point k of n on a sunflower (Vogel) disk of radius 1, rotated by `spin`.
fn vogel(k: i32, n: i32, spin: f32) -> vec2<f32> {
    let r = sqrt((f32(k) + 0.5) / f32(n));
    let a = f32(k) * 2.39996323 + spin;
    return vec2<f32>(cos(a), sin(a)) * r;
}

// Shadow from one cascade; uv/ref already projected.
fn sample_cascade(i: u32, uv: vec2<f32>, depth_ref: f32) -> f32 {
    if lights.counts.y == 0u {
        // Hard, pixel-edged shadows (old-school look).
        return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, i32(i), depth_ref);
    }
    let size = vec2<f32>(textureDimensions(shadow_map));
    let texel = 1.0 / size.x;
    let extent = cascade_extent(i);
    // Meters per depth unit (the cascades are orthographic).
    let m = lights.cascades[i];
    let depth_m = 1.0 / max(length(vec3<f32>(m[0][2], m[1][2], m[2][2])), 1e-6);
    // Contact hardening: find the average blocker depth nearby, then blur
    // by how far the light travelled past it (sharp at the foot of a post,
    // soft at the far end of a tree's shadow).
    let search = clamp(0.5 / (2.0 * extent), 2.0 * texel, 10.0 * texel);
    var blockers = 0.0;
    var blocker_sum = 0.0;
    for (var k = 0; k < 8; k++) {
        let p = uv + vogel(k, 8, shadow_spin) * search;
        let d = textureLoad(shadow_map, vec2<i32>(clamp(p, vec2<f32>(0.0), vec2<f32>(0.9999)) * size), i32(i), 0);
        if d < depth_ref {
            blockers += 1.0;
            blocker_sum += d;
        }
    }
    if blockers < 0.5 {
        return 1.0;
    }
    let gap = max(depth_ref - blocker_sum / blockers, 0.0) * depth_m;
    // Penumbra in meters: a little wider than the real sun's, plus a minimum
    // of about one texel so edges never alias.
    let penumbra = gap * 0.018 / (2.0 * extent);
    let radius = clamp(penumbra, 1.2 * texel, 9.0 * texel);
    // Deep inside a shadow (every search tap blocked, over a wider area
    // than the filter) the answer is already known.
    if blockers > 7.5 && radius < search * 0.8 {
        return 0.0;
    }
    // Fewer taps in the far cascades, where a texel covers more ground.
    let taps = select(8, 16, i == 0u);
    var sum = 0.0;
    for (var k = 0; k < taps; k++) {
        sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vogel(k, taps, shadow_spin + 1.3) * radius, i32(i), depth_ref);
    }
    return sum / f32(taps);
}

// Projects into cascade i: xy = shadow-map uv, z = compare depth, w = how far
// inside the cascade (0 at its edge, 0.5 in the middle; < 0 outside).
fn cascade_coords(i: u32, world_pos: vec3<f32>, n: vec3<f32>, slope: f32) -> vec4<f32> {
    // Normal offset against acne, sized to this cascade's texels.
    let texel = 2.0 * cascade_extent(i) / f32(textureDimensions(shadow_map).x);
    let offset_pos = world_pos + n * texel * (0.7 + 2.0 * slope);
    let p = lights.cascades[i] * vec4<f32>(offset_pos, 1.0);
    let ndc = p.xyz / p.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, -ndc.y * 0.5 + 0.5);
    let inside = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    return vec4<f32>(uv, ndc.z - 0.0015, select(inside, -1.0, ndc.z > 1.0));
}

fn sun_shadow(world_pos: vec3<f32>, n: vec3<f32>, l: vec3<f32>) -> f32 {
    if lights.sun_direction.w < 0.5 {
        return 1.0;
    }
    let slope = 1.0 - max(dot(n, l), 0.0);
    let count = max(lights.counts.z, 1u);
    // The smallest cascade that holds the point; near its edge, fade into
    // the next one so the switch doesn't show.
    for (var i = 0u; i < count; i++) {
        let c = cascade_coords(i, world_pos, n, slope);
        if c.w <= 0.002 {
            continue;
        }
        let s = sample_cascade(i, c.xy, c.z);
        let band = 0.08;
        if c.w < band && i + 1u < count {
            let c2 = cascade_coords(i + 1u, world_pos, n, slope);
            if c2.w > 0.002 {
                return mix(sample_cascade(i + 1u, c2.xy, c2.z), s, c.w / band);
            }
        }
        if c.w < band && i + 1u == count {
            // Fade out at the outer edge of the shadowed area.
            return mix(1.0, s, c.w / band);
        }
        return s;
    }
    return 1.0;
}

// Exponential-squared distance fog.
fn fog_factor(dist: f32) -> f32 {
    let d = dist * lights.fog.w;
    return 1.0 - exp(-d * d);
}

fn noise_hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = noise_hash(i);
    let b = noise_hash(i + vec2<f32>(1.0, 0.0));
    let c = noise_hash(i + vec2<f32>(0.0, 1.0));
    let d = noise_hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Ground mist: fog whose density falls off exponentially with height above
// `atmos.w`, integrated analytically along the view ray, with slowly drifting
// patches. Returns the fraction of the ray's light replaced by mist.
fn mist_factor(origin: vec3<f32>, to: vec3<f32>) -> f32 {
    let density = lights.atmos.y;
    if density <= 0.0 {
        return 0.0;
    }
    let h = max(lights.atmos.z, 0.05);
    let len = distance(origin, to);
    let y0 = (origin.y - lights.atmos.w) / h;
    let y1 = (to.y - lights.atmos.w) / h;
    let dy = y1 - y0;
    var depth = exp(-y0) * len;
    if abs(dy) > 1e-3 {
        depth = (exp(-y0) - exp(-y1)) / dy * len;
    }
    let t = lights.sky.z * 0.04;
    let drift = value_noise(to.xz * 0.09 + vec2<f32>(t, t * 0.7)) * 0.7 + value_noise(to.xz * 0.23 - vec2<f32>(t * 1.3, t * 0.4)) * 0.3;
    return 1.0 - exp(-density * depth * (0.45 + drift * 1.1));
}

// Light from the point lights scattered toward the camera by the fog between
// the camera and `len` meters along `dir`: a glowing halo around every lamp.
// Integral of 1 / (r^2 + 0.25) along the ray, solved analytically per light.
fn light_scatter(origin: vec3<f32>, dir: vec3<f32>, len: f32) -> vec3<f32> {
    let strength = lights.atmos.x;
    if strength <= 0.0 {
        return vec3<f32>(0.0);
    }
    var sum = vec3<f32>(0.0);
    let count = min(lights.counts.x, MAX_POINT_LIGHTS);
    for (var i = 0u; i < count; i++) {
        let light = lights.points[i];
        let rel = light.position.xyz - origin;
        let b = dot(rel, dir);
        let h2 = max(dot(rel, rel) - b * b, 0.0) + 0.25;
        let h = sqrt(h2);
        let range = light.position.w;
        // Mist swallows the scattered light within a few meters: the halo is
        // a glow around the lamp, not a wash over everything in its range.
        let q = h / range;
        let window = clamp(1.0 - q * q * q * q, 0.0, 1.0) * exp(-8.0 * q * q);
        let integral = (atan((len - b) / h) + atan(b / h)) / h;
        // A lamp carried by the viewer would just wash out the whole screen.
        let near = smoothstep(2.0, 8.0, length(rel));
        sum += light.color.rgb * integral * window * window * near;
    }
    let s = sum * strength;
    return vec3<f32>(1.0) - exp(-s);
}

// The fog's color looking along `dir`: with the physical sky, haze toward
// the sun glows with its light (golden at sunset).
fn fog_color(dir: vec3<f32>) -> vec3<f32> {
    if lights.sky_sun.w < 0.5 {
        return lights.fog.rgb;
    }
    let sun = normalize(lights.sky_sun.xyz);
    let up = smoothstep(-0.08, 0.05, sun.y);
    let toward = max(dot(dir, sun), 0.0);
    let glow = (pow(toward, 5.0) * 0.35 + pow(toward, 40.0) * 0.45) * up;
    return lights.fog.rgb + lights.sun_color.rgb * glow * (0.4 + 0.6 * (1.0 - smoothstep(0.0, 0.4, sun.y)));
}

// Aerial perspective: the fraction of a distant surface's light replaced by
// light scattered in the air in between. Exponential in distance, with the
// air thinning out with altitude (scale height 180 m above y = 0).
fn aerial_factor(eye: vec3<f32>, to: vec3<f32>, dist: f32) -> f32 {
    let h0 = max(eye.y, 0.0) / 180.0;
    let h1 = max(to.y, 0.0) / 180.0;
    var density = exp(-h0);
    if abs(h1 - h0) > 1e-3 {
        density = (exp(-h0) - exp(-h1)) / (h1 - h0);
    }
    return 1.0 - exp(-dist * lights.air.x * density);
}

// Distance fog, ground mist and lamp halos applied to a tonemapped color.
fn atmosphere(color: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    let eye = camera.position.xyz;
    let dist = distance(eye, world_pos);
    let dir = (world_pos - eye) / max(dist, 1e-4);
    var fogged = 1.0 - (1.0 - fog_factor(dist)) * (1.0 - mist_factor(eye, world_pos));
    if lights.sky_sun.w > 0.5 && lights.air.x > 0.0 {
        fogged = 1.0 - (1.0 - fogged) * (1.0 - aerial_factor(eye, world_pos, dist));
    }
    let halo = light_scatter(eye, dir, dist);
    return mix(color, fog_color(dir), fogged) + halo;
}

// Split-sum environment BRDF (analytic fit): the share of reflected
// environment light for a given f0, roughness and view angle.
fn env_brdf(f0: vec3<f32>, roughness: f32, n_dot_v: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    // Multiple scattering: rough metals lose less energy than one bounce says.
    let single = f0 * ab.x + ab.y;
    let energy = 1.0 + f0 * (1.0 / max(ab.x + ab.y, 0.05) - 1.0);
    return single * energy;
}

// ---- Physical sky: single scattering by air (Rayleigh) and haze (Mie) ----

const EARTH_R: f32 = 6360.0; // km
const ATMOS_R: f32 = 6420.0;
const BETA_R: vec3<f32> = vec3<f32>(5.8e-3, 13.5e-3, 33.1e-3); // per km
const H_R: f32 = 8.0;
const H_M: f32 = 1.2;

// Distance along the ray from `o` (km, planet centered) to the top of the atmosphere.
fn atmos_exit(o: vec3<f32>, d: vec3<f32>) -> f32 {
    let b = dot(o, d);
    let c = dot(o, o) - ATMOS_R * ATMOS_R;
    return -b + sqrt(max(b * b - c, 0.0));
}

// Scattered sunlight arriving along `dir` (unit sun irradiance), using
// `steps` samples along the view ray and 3 toward the sun.
fn scatter_sky(dir_in: vec3<f32>, steps: i32) -> vec3<f32> {
    let sun = normalize(lights.sky_sun.xyz);
    let haze = lights.sky_params.x;
    let beta_m = vec3<f32>(4e-3 + 26e-3 * haze);
    let g = 0.72 + 0.14 * haze;
    // Below the horizon: look at the horizon line (ground is drawn separately).
    let dir = normalize(vec3<f32>(dir_in.x, max(dir_in.y, 0.0), dir_in.z));
    let origin = vec3<f32>(0.0, EARTH_R + 0.3, 0.0);
    let len = atmos_exit(origin, dir);
    let step = len / f32(steps);
    var opt_r = 0.0;
    var opt_m = 0.0;
    var sum_r = vec3<f32>(0.0);
    var sum_m = vec3<f32>(0.0);
    for (var i = 0; i < steps; i++) {
        let p = origin + dir * (f32(i) + 0.5) * step;
        let h = length(p) - EARTH_R;
        let hr = exp(-h / H_R) * step;
        let hm = exp(-h / H_M) * step;
        opt_r += hr;
        opt_m += hm;
        // Toward the sun.
        let up = p / length(p);
        let sun_len = atmos_exit(p, sun);
        let sun_step = sun_len / 3.0;
        var lr = 0.0;
        var lm = 0.0;
        for (var j = 0; j < 3; j++) {
            let q = p + sun * (f32(j) + 0.5) * sun_step;
            let qh = max(length(q) - EARTH_R, 0.0);
            lr += exp(-qh / H_R) * sun_step;
            lm += exp(-qh / H_M) * sun_step;
        }
        // The planet's shadow, softened a little at the terminator.
        let lit = smoothstep(-0.12, 0.02, dot(up, sun) + 0.02);
        let tau = BETA_R * (opt_r + lr) + beta_m * 1.1 * (opt_m + lm);
        let att = exp(-tau) * lit;
        sum_r += att * hr;
        sum_m += att * hm;
    }
    let mu = dot(dir, sun);
    let phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let gg = g * g;
    let phase_m = 3.0 / (8.0 * PI) * ((1.0 - gg) * (1.0 + mu * mu)) / ((2.0 + gg) * pow(1.0 + gg - 2.0 * g * mu, 1.5));
    return (sum_r * BETA_R * phase_r + sum_m * beta_m * phase_m) * 22.0;
}

fn hash_dir(p: vec3<f32>) -> f32 {
    return hash31(p);
}

// Stars, a moon and the sun disc over the scattered sky; `color` is in HDR.
fn sky_bodies(dir: vec3<f32>, color: vec3<f32>, with_stars: bool) -> vec3<f32> {
    let sun = normalize(lights.sky_sun.xyz);
    var c = color;
    let night = smoothstep(0.02, -0.16, sun.y);
    if with_stars && dir.y > 0.0 && night > 0.0 && lights.sky_params.y > 0.0 {
        // Stars: one per cell of a fine grid on the sky dome, some brighter.
        let cell = floor(dir * 260.0);
        let h = hash_dir(cell);
        let center = (cell + 0.5 + (vec3<f32>(hash_dir(cell + 7.1), hash_dir(cell + 3.3), hash_dir(cell + 5.7)) - 0.5) * 0.6) / 260.0;
        let d = length(dir - normalize(center)) * 260.0;
        let twinkle = 0.75 + 0.25 * sin(lights.sky.z * (2.0 + h * 5.0) + h * 40.0);
        let star = smoothstep(0.35, 0.0, d) * step(0.985, h) * (0.4 + 3.0 * pow((h - 0.985) / 0.015, 3.0)) * twinkle;
        let tint = mix(vec3<f32>(0.75, 0.85, 1.0), vec3<f32>(1.0, 0.85, 0.7), hash_dir(cell + 1.9));
        c += tint * star * night * lights.sky_params.y * smoothstep(0.0, 0.15, dir.y);
    }
    // The moon, opposite the sun.
    let moon_dir = normalize(-sun + vec3<f32>(0.0, 0.25, 0.0));
    let m = dot(dir, moon_dir);
    if moon_dir.y > -0.05 {
        let disc = smoothstep(0.99985, 0.99992, m);
        // Craters: a few darker patches across the disc.
        let spot = noise3(dir * 900.0) * 0.35 + 0.65;
        c += vec3<f32>(0.9, 0.92, 1.0) * disc * spot * 1.6 * night + vec3<f32>(0.25, 0.3, 0.45) * pow(max(m, 0.0), 600.0) * 0.6 * night;
    }
    // The sun disc, reddened like the sunlight, limb-darkened.
    let s = dot(dir, sun);
    let disc = smoothstep(0.99990, 0.99995, s);
    let limb = 0.6 + 0.4 * smoothstep(0.99990, 1.0, s);
    c += lights.sun_color.rgb * disc * limb * 30.0 * smoothstep(-0.02, 0.02, sun.y) * smoothstep(-0.01, 0.0, dir.y);
    return c;
}

fn cloud_density(p: vec2<f32>, octaves: i32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < octaves; i++) {
        sum += noise3(vec3<f32>(q, f32(i) * 7.3)) * amp;
        q = q * 2.03 + vec2<f32>(17.1, 9.4);
        amp *= 0.5;
    }
    return sum;
}

// A layer of clouds over the sky (HDR in, HDR out): lit by the sun from
// above, darker where they're thick, glowing at the edges near the sun.
fn add_clouds(dir: vec3<f32>, sky: vec3<f32>, octaves: i32, opacity: f32) -> vec3<f32> {
    let cover = lights.sky_params.w;
    if cover <= 0.0 || dir.y <= 0.0 {
        return sky;
    }
    let sun = normalize(lights.sky_sun.xyz);
    let t = lights.sky.z;
    // Where the ray meets a cloud deck 1.2 km up (flat-earth approximation,
    // bent near the horizon).
    let p = dir.xz / (dir.y + 0.06) * 1.2 + vec2<f32>(t * 0.004, t * 0.0015);
    let base = cloud_density(p * 0.9, octaves);
    let d = smoothstep(1.0 - cover - 0.05, 1.0 - cover + 0.35, base);
    if d <= 0.001 {
        return sky;
    }
    // Self shadowing: how much cloud lies toward the sun.
    let toward = cloud_density(p * 0.9 + sun.xz * 0.12, max(octaves - 2, 2));
    let thick = smoothstep(1.0 - cover - 0.05, 1.0 - cover + 0.5, toward);
    let day = smoothstep(-0.1, 0.06, sun.y);
    let night = 1.0 - day;
    let sunlit = lights.sun_color.rgb * mix(1.0, 3.2, day) * (0.12 + 0.88 * exp(-thick * 1.8)) * (0.25 + 0.75 * day);
    let edge = pow(max(dot(dir, sun), 0.0), 8.0) * (1.0 - d) * 4.0 * day;
    // Undersides take the sky's blue-grey, not the sun's warmth.
    let ambient = lights.ambient_sky.rgb * (0.75 + 0.6 * day) + vec3<f32>(0.01, 0.012, 0.02) * night;
    let lit = ambient * (1.1 - 0.35 * d) + sunlit * (0.5 + edge);
    let horizon = smoothstep(0.0, 0.18, dir.y);
    return mix(sky, lit * lights.sky_params.z, d * horizon * 0.96 * opacity);
}

// Sunlight let through the cloud deck at a world position (1 = clear):
// the deck seen from there toward the sun, drifting with the clouds. World
// distances are scaled up a little so shadows sweep across a small map.
fn cloud_shadow(world_pos: vec3<f32>) -> f32 {
    let cover = lights.sky_params.w;
    if cover <= 0.0 || lights.sky_sun.w < 0.5 {
        return 1.0;
    }
    let sun = normalize(lights.sky_sun.xyz);
    if sun.y <= 0.02 {
        return 1.0;
    }
    let t = lights.sky.z;
    let p = world_pos.xz * 0.007 + sun.xz / (sun.y + 0.06) * 1.2 + vec2<f32>(t * 0.004, t * 0.0015);
    let base = cloud_density(p * 0.9, 3);
    let d = smoothstep(1.0 - cover - 0.05, 1.0 - cover + 0.35, base);
    return 1.0 - 0.78 * d;
}

// Physical sky radiance in a direction (HDR, before tonemapping).
fn physical_sky(dir: vec3<f32>, steps: i32) -> vec3<f32> {
    var c = scatter_sky(dir, steps) * lights.sky_params.z;
    // With the sun high, the long path near the horizon comes out a pale,
    // milky white (the few samples along it would tint it yellow).
    let high_sun = smoothstep(0.15, 0.45, normalize(lights.sky_sun.xyz).y);
    let band = 1.0 - smoothstep(0.0, 0.12, abs(dir.y));
    let lum = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = mix(c, lum * vec3<f32>(0.93, 1.0, 1.1), band * high_sun * 0.85);
    // Below the horizon: fade into a dim ground haze.
    let ground = lights.ambient_ground.rgb * 0.25 * (0.2 + c.g);
    c = mix(c, ground + c * 0.35, smoothstep(0.0, -0.08, dir.y));
    // A faint airglow so night skies aren't pure black.
    c += vec3<f32>(0.004, 0.006, 0.012) * lights.sky_params.y;
    return c;
}

// Sky gradient (no sun disc); also used as a cheap environment map.
fn sky_color(dir: vec3<f32>) -> vec3<f32> {
    if dir.y >= 0.0 {
        return mix(lights.sky_horizon.rgb, lights.sky_zenith.rgb, pow(dir.y, 0.6));
    }
    return mix(lights.sky_horizon.rgb, lights.ambient_ground.rgb * 0.5, pow(-dir.y, 0.4));
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

// World-space "prototype texture": anti-aliased grid lines plus a faint checker.
fn grid_pattern(p: vec3<f32>, n: vec3<f32>, cell: f32) -> vec2<f32> {
    let an = abs(n);
    var uv = p.xy;
    if an.x > an.y && an.x > an.z {
        uv = p.zy;
    } else if an.y > an.z {
        uv = p.xz;
    }
    uv = uv / cell;
    let fw = max(fwidth(uv), vec2<f32>(1e-4));
    let g = abs(fract(uv - 0.5) - 0.5) / fw;
    let minor = 1.0 - min(min(g.x, g.y), 1.0);
    let uv4 = uv * 0.25;
    let fw4 = max(fwidth(uv4), vec2<f32>(1e-4));
    let g4 = abs(fract(uv4 - 0.5) - 0.5) / (fw4 * 1.5);
    let major = 1.0 - min(min(g4.x, g4.y), 1.0);
    let c = floor(uv4);
    let checker = abs(c.x + c.y) % 2.0;
    return vec2<f32>(max(minor * 0.45, major), checker);
}

fn hash31(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let n000 = hash31(i);
    let n100 = hash31(i + vec3<f32>(1.0, 0.0, 0.0));
    let n010 = hash31(i + vec3<f32>(0.0, 1.0, 0.0));
    let n110 = hash31(i + vec3<f32>(1.0, 1.0, 0.0));
    let n001 = hash31(i + vec3<f32>(0.0, 0.0, 1.0));
    let n101 = hash31(i + vec3<f32>(1.0, 0.0, 1.0));
    let n011 = hash31(i + vec3<f32>(0.0, 1.0, 1.0));
    let n111 = hash31(i + vec3<f32>(1.0, 1.0, 1.0));
    return mix(mix(mix(n000, n100, u.x), mix(n010, n110, u.x), u.y), mix(mix(n001, n101, u.x), mix(n011, n111, u.x), u.y), u.z);
}

fn fbm3(p: vec3<f32>) -> f32 {
    return noise3(p) * 0.55 + noise3(p * 2.07 + 13.1) * 0.3 + noise3(p * 4.13 + 27.7) * 0.15;
}

// Surface detail height (0..1) for a pattern at position p (in pattern cells):
// 1 noise (stone, snow, plaster), 2 woven fabric, 3 wood grain along Y,
// 4 fur and hair strands along Y, 5 hammered metal.
fn detail_height(kind: f32, p: vec3<f32>) -> f32 {
    if kind < 0.5 || kind > 6.5 {
        return 0.5;
    } else if kind < 1.5 {
        return fbm3(p);
    } else if kind < 2.5 {
        // A fine weave (three threads per cell) over soft, uneven fibres.
        let f = p * 3.0;
        let w = sin(f.x * 6.2831853) * sin(f.y * 6.2831853) + sin(f.z * 6.2831853) * sin(f.y * 6.2831853 + 1.57);
        return 0.5 + 0.12 * w + 0.35 * (fbm3(p * 0.6) - 0.5);
    } else if kind < 3.5 {
        let n = fbm3(p * vec3<f32>(0.35, 0.03, 0.35));
        return 0.5 + 0.5 * sin((p.x * 0.9 + p.z * 0.4 + n * 5.0) * 6.2831853 * 0.5);
    } else if kind < 4.5 {
        return noise3(p * vec3<f32>(1.0, 0.08, 1.0)) * 0.7 + noise3(p * vec3<f32>(2.3, 0.15, 2.3)) * 0.3;
    }
    let c = noise3(p * 0.5);
    return 1.0 - pow(abs(c * 2.0 - 1.0), 0.5);
}

// Wave slopes (d height / dx, d height / dz) at p: a handful of directional
// waves of different lengths drifting in the wind, plus fine ripples.
// `footprint` is the pixel's size in meters: waves shorter than a few pixels
// are faded out so distant water doesn't shimmer.
fn water_slope(p: vec2<f32>, t: f32, scale: f32, footprint: f32) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    var amp = 0.06;
    var freq = 0.55 / scale;
    var a = 0.6;
    for (var i = 0; i < 6; i++) {
        let d = vec2<f32>(cos(a), sin(a));
        let speed = sqrt(9.8 / freq) * 0.35;
        let phase = dot(d, p) * freq + t * speed * freq;
        // Sharper crests than a plain sine.
        let w = exp(sin(phase) - 1.0);
        let keep = clamp(1.6 - footprint * freq * 1.6, 0.0, 1.0);
        slope += d * (w * cos(phase) * amp * freq) * keep;
        amp *= 0.68;
        freq *= 1.75;
        a += 2.39;
    }
    let r = p * 3.1 / scale;
    let e = 0.05;
    let n0 = noise3(vec3<f32>(r, t * 0.6));
    let nx = noise3(vec3<f32>(r + vec2<f32>(e, 0.0), t * 0.6));
    let nz = noise3(vec3<f32>(r + vec2<f32>(0.0, e), t * 0.6));
    slope += vec2<f32>(nx - n0, nz - n0) / e * 0.012 * clamp(1.6 - footprint * 3.1 / scale * 3.0, 0.0, 1.0);
    return slope;
}

fn sky_env(dir: vec3<f32>) -> vec3<f32> {
    if lights.sky_sun.w > 0.5 {
        // Softer, greyer clouds in reflections (a ripple-blurred mirror).
        let c = add_clouds(dir, sky_bodies(dir, physical_sky(dir, 6), false), 3, 0.5);
        let grey = dot(c, vec3<f32>(0.3, 0.5, 0.2));
        return mix(vec3<f32>(grey), c, 0.7);
    }
    return sky_color(dir);
}

// Water: reflections of the sky with Fresnel, sun glints and a deep body color.
// rgb = color, a = how much of it is reflection (for screen-space reflections).
fn shade_water(p: vec3<f32>, deep: vec3<f32>, strength: f32, scale: f32, footprint: f32, depth: f32) -> vec4<f32> {
    let t = lights.sky.z;
    let slope = water_slope(p.xz, t, max(scale, 0.05), footprint) * strength;
    let n = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    let v = normalize(camera.position.xyz - p);
    let n_dot_v = max(dot(n, v), 0.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - n_dot_v, 5.0);
    var r = reflect(-v, n);
    r.y = abs(r.y);
    let reflection = sky_env(r);
    let l = normalize(-lights.sun_direction.xyz);
    let shadow = sun_shadow(p, vec3<f32>(0.0, 1.0, 0.0), l) * cloud_shadow(p);
    // Light scattered inside the water, brighter on wave faces toward the sun.
    let hemi = mix(lights.ambient_ground.rgb, lights.ambient_sky.rgb, 0.8) * lights.ambient_sky.w;
    let sss = pow(max(dot(v, -l), 0.0), 4.0) * max(slope.x * l.x + slope.y * l.z, 0.0) * 6.0;
    var body = deep * (hemi * 1.4 + lights.sun_color.rgb * (max(l.y, 0.0) * 0.18 + sss) * shadow);
    var spec = brdf(n, v, l, vec3<f32>(0.0), 0.06, 0.0) * lights.sun_color.rgb * shadow;
    var fres = fresnel;
    if depth >= 0.0 {
        // Light goes down to the bottom and back up; red is absorbed first,
        // so shallow water is clear and sandy, deep water blue-green.
        let path = depth * (1.0 + 1.0 / max(n_dot_v, 0.25));
        // Lake water: murky, so the bottom fades within a meter or two.
        let through = exp(-path * vec3<f32>(1.1, 0.62, 0.75));
        let sun_in = lights.sun_color.rgb * max(l.y, 0.0) * shadow;
        // Only where the bottom still shows (deep water skips all this).
        let seen = max(through.g, through.b);
        if seen > 0.02 {
            // Caustics: light focused by the waves into a moving net on the
            // sand, fading with depth and with distance.
            var caustic = 1.0;
            let near = clamp(1.6 - footprint * 4.0, 0.0, 1.0) * exp(-depth * 0.8);
            if near > 0.01 {
                let q = p.xz * 1.4 + slope * 2.0;
                let c = abs(noise3(vec3<f32>(q, t * 0.6)) - 0.5);
                caustic = 0.8 + 0.9 * pow(1.0 - c * 2.0, 8.0) * near;
            }
            // Silt darkens the bottom as it deepens.
            let bottom = vec3<f32>(0.42, 0.38, 0.29) * exp(-depth * 0.35) * (hemi + sun_in * caustic * 0.8);
            body = mix(body, bottom, through);
        }
        // Foam where the water meets the shore, in lapping, broken bands.
        let edge = 1.0 - smoothstep(0.0, 0.2, depth);
        if edge > 0.0 {
            let lap = sin(depth * 30.0 - t * 1.6 + p.x * 0.35 + p.z * 0.25) * 0.5 + 0.5;
            let breakup = noise3(vec3<f32>(p.xz * 2.5, t * 0.3));
            let foam = clamp(edge * smoothstep(0.4, 0.8, breakup * 0.7 + lap * 0.45 + edge * 0.25), 0.0, 1.0) * clamp(1.5 - footprint * 3.0, 0.0, 1.0);
            body = mix(body, vec3<f32>(0.7) * (hemi + sun_in), foam * 0.75);
            spec *= 1.0 - foam;
            fres *= 1.0 - foam * 0.8;
        }
    }
    let ldr_reflection = select(reflection, aces(reflection), lights.sky_sun.w > 0.5);
    return vec4<f32>(aces(body * (1.0 - fres) + spec) + ldr_reflection * fres, fres);
}

// Auras: seen through walls, a faint fill with a bright glowing silhouette.
@fragment
fn fs_aura(in: VertexOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let v = normalize(camera.position.xyz - in.world_pos);
    let rim = 1.0 - abs(dot(n, v));
    let edge = pow(rim, 2.5);
    let pulse = 0.85 + 0.15 * sin(lights.sky.z * 3.0);
    let a = (0.35 + 2.4 * edge) * in.color.a * pulse;
    return vec4<f32>(in.color.rgb * a * 1.6, 0.0);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// A texture projected three ways (triplanar) with blend weights `w`, and
// the gradient of its brightness, used as a height map: the change in
// height per unit along each axis. `gx`/`gy` are the screen derivatives of
// `p`. The gradient is measured over at least a pixel, so relief fades out
// smoothly with distance instead of sparkling.
struct TriSample {
    color: vec4<f32>,
    grad: vec3<f32>,
};

fn tri_sample(layer: i32, p: vec3<f32>, w: vec3<f32>, inv_tile: f32, gx: vec3<f32>, gy: vec3<f32>, with_grad: bool) -> TriSample {
    let size = f32(textureDimensions(textures).x);
    let e = max(1.5 / size, max(length(gx), length(gy)) * inv_tile);
    let k = inv_tile / e;
    var out: TriSample;
    out.color = vec4<f32>(0.0);
    out.grad = vec3<f32>(0.0);
    if w.x > 0.01 {
        let uv = p.zy * inv_tile;
        let dx = gx.zy * inv_tile;
        let dy = gy.zy * inv_tile;
        let c = textureSampleGrad(textures, texture_sampler, uv, layer, dx, dy);
        out.color += c * w.x;
        if with_grad {
            let h = luma(c.rgb);
            let hu = luma(textureSampleGrad(textures, texture_sampler, uv + vec2<f32>(e, 0.0), layer, dx, dy).rgb) - h;
            let hv = luma(textureSampleGrad(textures, texture_sampler, uv + vec2<f32>(0.0, e), layer, dx, dy).rgb) - h;
            out.grad += vec3<f32>(0.0, hv, hu) * (w.x * k);
        }
    }
    if w.y > 0.01 {
        let uv = p.xz * inv_tile;
        let dx = gx.xz * inv_tile;
        let dy = gy.xz * inv_tile;
        let c = textureSampleGrad(textures, texture_sampler, uv, layer, dx, dy);
        out.color += c * w.y;
        if with_grad {
            let h = luma(c.rgb);
            let hu = luma(textureSampleGrad(textures, texture_sampler, uv + vec2<f32>(e, 0.0), layer, dx, dy).rgb) - h;
            let hv = luma(textureSampleGrad(textures, texture_sampler, uv + vec2<f32>(0.0, e), layer, dx, dy).rgb) - h;
            out.grad += vec3<f32>(hu, 0.0, hv) * (w.y * k);
        }
    }
    if w.z > 0.01 {
        let uv = p.xy * inv_tile;
        let dx = gx.xy * inv_tile;
        let dy = gy.xy * inv_tile;
        let c = textureSampleGrad(textures, texture_sampler, uv, layer, dx, dy);
        out.color += c * w.z;
        if with_grad {
            let h = luma(c.rgb);
            let hu = luma(textureSampleGrad(textures, texture_sampler, uv + vec2<f32>(e, 0.0), layer, dx, dy).rgb) - h;
            let hv = luma(textureSampleGrad(textures, texture_sampler, uv + vec2<f32>(0.0, e), layer, dx, dy).rgb) - h;
            out.grad += vec3<f32>(hu, hv, 0.0) * (w.z * k);
        }
    }
    return out;
}

fn tri_weights(n: vec3<f32>) -> vec3<f32> {
    var w = pow(abs(n), vec3<f32>(4.0));
    w = w / max(w.x + w.y + w.z, 1e-4);
    // Drop tiny weights (saves samples) and renormalize.
    w = max(w - vec3<f32>(0.02), vec3<f32>(0.0));
    return w / max(w.x + w.y + w.z, 1e-4);
}

// Layered terrain: three textures (layer, layer + 1, layer + 2) projected in
// world space, chosen by `a` (vertex alpha: 0, 0.5, 1). Where they meet,
// the brighter (higher) parts of each texture win, so rock pokes up through
// soil instead of fading into it.
fn terrain_layers(layer: i32, p: vec3<f32>, n: vec3<f32>, a: f32, inv_tile: f32, gx: vec3<f32>, gy: vec3<f32>, with_grad: bool) -> TriSample {
    let w = tri_weights(n);
    let w0 = max(1.0 - a * 2.0, 0.0);
    let w1 = 1.0 - abs(a * 2.0 - 1.0);
    let w2 = max(a * 2.0 - 1.0, 0.0);
    var s0: TriSample;
    var s1: TriSample;
    var s2: TriSample;
    var h0 = -10.0;
    var h1 = -10.0;
    var h2 = -10.0;
    if w0 > 0.001 {
        s0 = tri_sample(layer, p, w, inv_tile, gx, gy, with_grad);
        h0 = w0 + luma(s0.color.rgb) * 0.6;
    }
    if w1 > 0.001 {
        s1 = tri_sample(layer + 1, p, w, inv_tile, gx, gy, with_grad);
        h1 = w1 + luma(s1.color.rgb) * 0.6;
    }
    if w2 > 0.001 {
        s2 = tri_sample(layer + 2, p, w, inv_tile, gx, gy, with_grad);
        h2 = w2 + luma(s2.color.rgb) * 0.6;
    }
    let best = max(h0, max(h1, h2)) - 0.18;
    let b0 = max(h0 - best, 0.0);
    let b1 = max(h1 - best, 0.0);
    let b2 = max(h2 - best, 0.0);
    let total = max(b0 + b1 + b2, 1e-4);
    var out: TriSample;
    out.color = (s0.color * b0 + s1.color * b1 + s2.color * b2) / total;
    out.grad = (s0.grad * b0 + s1.grad * b1 + s2.grad * b2) / total;
    return out;
}

// Tilt a normal by a height gradient (relief depth already applied).
fn bump_normal(n: vec3<f32>, grad: vec3<f32>) -> vec3<f32> {
    return normalize(n - (grad - n * dot(grad, n)));
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    shadow_spin = fract(52.9829189 * fract(dot(floor(in.clip.xy), vec2<f32>(0.06711056, 0.00583715)))) * 6.2831853;
    // Derivatives must be taken in uniform control flow, so do this first.
    let grid = grid_pattern(in.world_pos, in.normal, max(in.extra.y, 0.01));
    // Surface detail, bumped through screen-space derivatives (no tangents
    // needed): pattern in mesh space, or world space for world-mapped
    // level geometry. Also computed in uniform control flow.
    let world_mapped = in.extra.w > 0.0 && in.extra.z > 0.5;
    let pattern_pos = select(in.local_pos, in.world_pos, world_mapped) * max(in.detail.z, 1e-3);
    // Pattern 6 = per vertex: the vertex color's alpha picks it (see mesh::with_detail).
    let picked = round(in.color.a * 10.0);
    // Plain vertex colors (alpha 1) get no relief.
    let kind = select(in.detail.x, select(picked, 0.0, picked > 5.5), in.detail.x > 5.5 && in.detail.x < 6.5);
    let height = detail_height(kind, pattern_pos);
    let dpx = dpdx(in.world_pos);
    let dpy = dpdy(in.world_pos);
    let lpx = dpdx(in.local_pos);
    let lpy = dpdy(in.local_pos);
    // Mesh-to-world size, so the relief keeps its depth on scaled meshes.
    let to_world = select(length(dpx) / max(length(lpx), 1e-8), 1.0, world_mapped);
    let bump_h = height * in.detail.y * 0.35 / max(in.detail.z, 1e-3) * to_world;
    // Pixel size in meters (for water wave filtering).
    let footprint = max(length(dpx), length(dpy));
    let dhx = dpdx(bump_h);
    let dhy = dpdy(bump_h);
    // Texture: extra.z = layer (0 = plain white), extra.w = scale; positive
    // scale projects in world space (tile size in meters, for level geometry),
    // negative uses the mesh UVs times |scale|.
    let an = abs(in.normal);
    var wuv = vec2<f32>(in.world_pos.x, -in.world_pos.y);
    if an.x > an.y && an.x > an.z {
        wuv = vec2<f32>(in.world_pos.z, -in.world_pos.y);
    } else if an.y > an.z {
        wuv = in.world_pos.xz;
    }
    let scale = in.extra.w;
    let tex_uv = select(in.uv * abs(scale), wuv / max(scale, 1e-3), scale > 0.0);
    var texel = textureSample(textures, texture_sampler, tex_uv, i32(in.extra.z + 0.5));
    let tex_size = f32(textureDimensions(textures).x);
    let uv_lod = max(log2(max(length(dpdx(tex_uv)), length(dpdy(tex_uv))) * tex_size), 0.0);
    // A normal tilted by a bumpy texture (set below), in world space.
    var bumped_n = vec3<f32>(0.0);
    if in.detail.w > 0.5 {
        // Triplanar in mesh space (sculpted meshes have no UVs); detail.w - 1
        // is the relief depth in mesh units (0 = flat).
        let layer = i32(in.extra.z + 0.5);
        let ts = 1.0 / max(abs(scale), 1e-3);
        let ln = normalize(in.local_normal);
        let depth = in.detail.w - 1.0;
        let t = tri_sample(layer, in.local_pos, tri_weights(ln), ts, lpx, lpy, depth > 0.0);
        texel = t.color;
        if depth > 0.0 {
            let nm = mat3x3<f32>(in.nm0, in.nm1, in.nm2);
            bumped_n = normalize(nm * bump_normal(ln, t.grad * depth));
        }
    } else if kind > 7.5 && kind < 8.5 {
        // Layered terrain in world space; detail.y is the relief depth in meters.
        let ts = 1.0 / max(abs(scale), 1e-3);
        let t = terrain_layers(i32(in.extra.z + 0.5), in.world_pos, normalize(in.normal), in.color.a, ts, dpx, dpy, in.detail.y > 0.0);
        texel = vec4<f32>(t.color.rgb, 1.0);
        if in.detail.y > 0.0 {
            bumped_n = bump_normal(normalize(in.normal), t.grad * in.detail.y);
        }
    }
    // Alpha cutout. Mip maps average the alpha away with distance, so the
    // threshold drops as the texture shrinks, keeping distant leaves full.
    if in.wind.y > 0.0 && texel.a * (1.0 + uv_lod * 0.35) < in.wind.y {
        discard;
    }
    var albedo = in.color.rgb * texel.rgb;
    albedo = albedo * (1.0 - in.extra.x * (grid.x * 0.45 + grid.y * 0.08));
    // Detail: crevices a little darker, raised parts a little lighter.
    albedo = albedo * (1.0 + (height - 0.5) * min(in.detail.y, 1.0) * 0.4 * f32(kind > 0.5));
    if in.material.w > 0.5 {
        return vec4<f32>(atmosphere(albedo, in.world_pos), 1.0);
    }
    var n = normalize(in.normal);
    if dot(bumped_n, bumped_n) > 0.5 {
        n = bumped_n;
    }
    if kind > 6.5 && kind < 7.5 {
        // detail.w < 0: a depth map in the texture, |detail.w| meters deep at 1.
        let has_depth = in.detail.w < -0.005 && in.extra.z > 0.5;
        let w = shade_water(in.world_pos, select(albedo, in.color.rgb, has_depth), in.detail.y, in.detail.z, footprint, select(-1.0, texel.r * -in.detail.w, has_depth));
        // With screen-space reflections on, alpha tells the post pass how
        // reflective this pixel is (1 - reflectivity; everything else is 1).
        let a = select(1.0, 1.0 - clamp(w.a, 0.02, 0.98), lights.counts.w > 0u);
        return vec4<f32>(atmosphere(w.rgb, in.world_pos), a);
    }
    if kind > 0.5 && kind < 7.5 && in.detail.y > 0.0 {
        let r1 = cross(dpy, n);
        let r2 = cross(n, dpx);
        let det = dot(dpx, r1);
        let grad = sign(det) * (dhx * r1 + dhy * r2);
        let bumped = abs(det) * n - grad;
        if dot(bumped, bumped) > 1e-20 {
            n = normalize(bumped);
        }
    }
    let v = normalize(camera.position.xyz - in.world_pos);
    let roughness = clamp(in.material.x, 0.05, 1.0);
    let metallic = clamp(in.material.y, 0.0, 1.0);

    var color = vec3<f32>(0.0);

    // Sun
    let l = normalize(-lights.sun_direction.xyz);
    let sun_vis = sun_shadow(in.world_pos, n, l) * cloud_shadow(in.world_pos);
    color += brdf(n, v, l, albedo, roughness, metallic) * lights.sun_color.rgb * sun_vis;
    // Thin leaves and blades let light through: a soft glow on the side
    // away from the sun, brightest when looking toward it.
    if in.wind.z > 0.0 {
        let through = max(dot(-n, l), 0.0) * 0.35 + pow(max(dot(-v, l), 0.0), 4.0) * 1.2;
        // Light through a leaf comes out a deeper, warmer green.
        let tint = albedo * (albedo * 1.6 + vec3<f32>(0.25, 0.3, 0.0));
        color += tint * lights.sun_color.rgb * sun_vis * through * in.wind.z;
    }

    // Point lights with a smooth range falloff.
    let count = min(lights.counts.x, MAX_POINT_LIGHTS);
    for (var i = 0u; i < count; i++) {
        let light = lights.points[i];
        let to_light = light.position.xyz - in.world_pos;
        let dist = length(to_light);
        let range = light.position.w;
        let window = clamp(1.0 - pow(dist / range, 4.0), 0.0, 1.0);
        let attenuation = window * window / (dist * dist + 1.0);
        color += brdf(n, v, to_light / dist, albedo, roughness, metallic) * light.color.rgb * attenuation;
    }

    // Ambient: hemispheric diffuse + sky-gradient reflections.
    // Foliage cards share one rounded normal per crown, so half of them face
    // away from the camera; don't let those catch a grazing sky reflection.
    let n_dot_v = select(max(dot(n, v), 1e-4), max(abs(dot(n, v)), 0.5), in.wind.z > 0.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f_amb = env_brdf(f0, roughness, n_dot_v);
    let hemi = mix(lights.ambient_ground.rgb, lights.ambient_sky.rgb, n.y * 0.5 + 0.5);
    let r = reflect(-v, n);
    // Smooth surfaces mirror the real sky and clouds; rough ones a gradient.
    var sky_r = sky_color(r);
    if lights.sky_sun.w > 0.5 && roughness < 0.55 {
        sky_r = mix(sky_env(r), sky_r, smoothstep(0.25, 0.55, roughness));
    }
    let env = mix(sky_r, hemi, roughness * roughness);
    // Horizon occlusion: a bumped normal can reflect a ray into the surface
    // itself, which would show sky where there is ground.
    let horizon = clamp(1.0 + 1.3 * dot(r, normalize(in.normal)), 0.0, 1.0);
    let kd = (vec3<f32>(1.0) - f_amb) * (1.0 - metallic);
    color += kd * hemi * albedo * lights.ambient_sky.w + f_amb * env * horizon * horizon;
    color += albedo * in.material.z;

    return vec4<f32>(atmosphere(aces(color), in.world_pos), 1.0);
}

// ---- Sky: fullscreen triangle drawn at the far plane ----

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) idx: u32) -> SkyOut {
    let uv = vec2<f32>(f32((idx << 1u) & 2u), f32(idx & 2u));
    let pos = uv * 2.0 - 1.0;
    var out: SkyOut;
    out.clip = vec4<f32>(pos, 1.0, 1.0);
    out.ndc = pos;
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let far = camera.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w - camera.position.xyz);
    if lights.sky_sun.w > 0.5 {
        var c = aces(add_clouds(dir, sky_bodies(dir, physical_sky(dir, 12), true), 5, 1.0));
        let haze_p = pow(1.0 - abs(dir.y), 6.0) * min(lights.fog.w * 40.0, 1.0);
        let fc = fog_color(dir);
        c = mix(c, fc, haze_p);
        // Below the horizon (seen past the edge of the land from up high)
        // there's only distant haze, the color far land fades into.
        c = mix(c, fc, smoothstep(0.0, -0.04, dir.y));
        let far_p = camera.position.xyz + dir * 90.0;
        c = mix(c, fc, mist_factor(camera.position.xyz, far_p));
        c += light_scatter(camera.position.xyz, dir, 90.0);
        return vec4<f32>(c, 1.0);
    }
    var color = sky_color(dir);
    // Optional two-layer scrolling cloud texture (Quake-style sky dome).
    let flat_uv = dir.xz / (abs(dir.y) + 0.3);
    let t = lights.sky.z * lights.sky.y;
    let layer = i32(lights.sky.x + 0.5);
    let back = textureSample(textures, texture_sampler, flat_uv * lights.sky.w + vec2<f32>(t, t * 0.6), layer).rgb;
    let front = textureSample(textures, texture_sampler, flat_uv * lights.sky.w * 1.8 + vec2<f32>(t * 2.1, t * 1.4), layer).rgb;
    let lum = dot(front, vec3<f32>(0.3, 0.5, 0.2));
    let clouds = mix(back * 0.6, front, smoothstep(0.3, 0.55, lum));
    color = select(color, clouds, layer > 0);
    let sun = max(dot(dir, -normalize(lights.sun_direction.xyz)), 0.0);
    color += lights.sun_color.rgb * (pow(sun, 1500.0) * 4.0 + pow(sun, 12.0) * 0.08) * select(1.0, 0.0, layer > 0);
    // Haze the horizon into the fog color.
    let haze = pow(1.0 - abs(dir.y), 6.0) * min(lights.fog.w * 40.0, 1.0);
    color = mix(min(color, vec3<f32>(1.0)), lights.fog.rgb, haze);
    // Mist and lamp halos out to a distant backdrop.
    let far_pos = camera.position.xyz + dir * 90.0;
    color = mix(color, lights.fog.rgb, mist_factor(camera.position.xyz, far_pos));
    color += light_scatter(camera.position.xyz, dir, 90.0);
    return vec4<f32>(color, 1.0);
}
