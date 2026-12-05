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
    light_view_proj: mat4x4<f32>,
    sun_direction: vec4<f32>, // xyz = direction light travels, w = shadows on
    sun_color: vec4<f32>,
    ambient_sky: vec4<f32>,
    ambient_ground: vec4<f32>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    fog: vec4<f32>,           // rgb = color, w = density (0 = off)
    sky: vec4<f32>,           // x = cloud texture layer (0 = none), y = scroll speed, z = time, w = scale
    atmos: vec4<f32>,         // x = point light scattering, y = mist density, z = mist height, w = mist base
    counts: vec4<u32>,        // x = point light count, y = soft shadows
    points: array<PointLight, 32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<uniform> lights: Lights;
@group(0) @binding(2) var shadow_map: texture_depth_2d;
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
};

@vertex
fn vs_main(v: VertexIn, i: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(i.m0, i.m1, i.m2, i.m3);
    let normal_matrix = mat3x3<f32>(i.n0, i.n1, i.n2);
    let world = model * vec4<f32>(v.position, 1.0);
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
    return out;
}

@vertex
fn vs_shadow(v: VertexIn, i: InstanceIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(i.m0, i.m1, i.m2, i.m3);
    return lights.light_view_proj * model * vec4<f32>(v.position, 1.0);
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

fn sun_shadow(world_pos: vec3<f32>, n: vec3<f32>, l: vec3<f32>) -> f32 {
    if lights.sun_direction.w < 0.5 {
        return 1.0;
    }
    // Normal-offset to fight acne on surfaces at grazing angles.
    let slope = 1.0 - max(dot(n, l), 0.0);
    let offset_pos = world_pos + n * (0.02 + 0.06 * slope);
    let p = lights.light_view_proj * vec4<f32>(offset_pos, 1.0);
    let ndc = p.xyz / p.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, -ndc.y * 0.5 + 0.5);
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z > 1.0 {
        return 1.0;
    }
    let bias = ndc.z - 0.0015;
    if lights.counts.y == 0u {
        // Hard, pixel-edged shadows (old-school look).
        return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, bias);
    }
    let texel = 1.0 / f32(textureDimensions(shadow_map).x);
    var sum = 0.0;
    for (var x = -1; x <= 1; x++) {
        for (var y = -1; y <= 1; y++) {
            sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2<f32>(f32(x), f32(y)) * texel, bias);
        }
    }
    return sum / 9.0;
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
        let window = clamp(1.0 - pow(h / range, 4.0), 0.0, 1.0);
        let integral = (atan((len - b) / h) + atan(b / h)) / h;
        // A lamp carried by the viewer would just wash out the whole screen.
        let near = smoothstep(1.5, 4.0, length(rel));
        sum += light.color.rgb * integral * window * window * near;
    }
    let s = sum * strength;
    return vec3<f32>(1.0) - exp(-s);
}

// Distance fog, ground mist and lamp halos applied to a tonemapped color.
fn atmosphere(color: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    let eye = camera.position.xyz;
    let dist = distance(eye, world_pos);
    let fogged = 1.0 - (1.0 - fog_factor(dist)) * (1.0 - mist_factor(eye, world_pos));
    let halo = light_scatter(eye, (world_pos - eye) / max(dist, 1e-4), dist);
    return mix(color, lights.fog.rgb, fogged) + halo;
}

fn fresnel_schlick_roughness(cos_theta: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    return f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - cos_theta, 5.0);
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
    if kind < 0.5 {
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

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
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
    let kind = select(in.detail.x, select(picked, 0.0, picked > 5.5), in.detail.x > 5.5);
    let height = detail_height(kind, pattern_pos);
    let dpx = dpdx(in.world_pos);
    let dpy = dpdy(in.world_pos);
    let lpx = dpdx(in.local_pos);
    let lpy = dpdy(in.local_pos);
    // Mesh-to-world size, so the relief keeps its depth on scaled meshes.
    let to_world = select(length(dpx) / max(length(lpx), 1e-8), 1.0, world_mapped);
    let bump_h = height * in.detail.y * 0.35 / max(in.detail.z, 1e-3) * to_world;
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
    if in.detail.w > 0.5 {
        // Triplanar in mesh space (sculpted meshes have no UVs).
        let layer = i32(in.extra.z + 0.5);
        let ts = 1.0 / max(abs(scale), 1e-3);
        var w = pow(abs(normalize(in.local_normal)), vec3<f32>(4.0));
        w = w / max(w.x + w.y + w.z, 1e-4);
        let tx = textureSampleGrad(textures, texture_sampler, in.local_pos.zy * ts, layer, lpx.zy * ts, lpy.zy * ts);
        let ty = textureSampleGrad(textures, texture_sampler, in.local_pos.xz * ts, layer, lpx.xz * ts, lpy.xz * ts);
        let tz = textureSampleGrad(textures, texture_sampler, in.local_pos.xy * ts, layer, lpx.xy * ts, lpy.xy * ts);
        texel = tx * w.x + ty * w.y + tz * w.z;
    }
    var albedo = in.color.rgb * texel.rgb;
    albedo = albedo * (1.0 - in.extra.x * (grid.x * 0.45 + grid.y * 0.08));
    // Detail: crevices a little darker, raised parts a little lighter.
    albedo = albedo * (1.0 + (height - 0.5) * min(in.detail.y, 1.0) * 0.4 * f32(kind > 0.5));
    if in.material.w > 0.5 {
        return vec4<f32>(atmosphere(albedo, in.world_pos), 1.0);
    }
    var n = normalize(in.normal);
    if kind > 0.5 && in.detail.y > 0.0 {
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
    color += brdf(n, v, l, albedo, roughness, metallic) * lights.sun_color.rgb * sun_shadow(in.world_pos, n, l);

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
    let n_dot_v = max(dot(n, v), 1e-4);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f_amb = fresnel_schlick_roughness(n_dot_v, f0, roughness);
    let hemi = mix(lights.ambient_ground.rgb, lights.ambient_sky.rgb, n.y * 0.5 + 0.5);
    let r = reflect(-v, n);
    let env = mix(sky_color(r), hemi, roughness * roughness);
    let kd = (vec3<f32>(1.0) - f_amb) * (1.0 - metallic);
    color += kd * hemi * albedo * lights.ambient_sky.w + f_amb * env;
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
