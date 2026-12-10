use crate::renderer::{MeshHandle, TextureHandle};

/// How a material's texture is mapped onto a mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureMapping {
    /// Use the mesh's UVs (multiplied by `texture_scale`).
    #[default]
    Mesh,
    /// Project in world space along the dominant axis, repeating every
    /// `texture_scale` meters. Ideal for level geometry.
    World,
    /// Blend three projections in mesh space, repeating every
    /// `texture_scale` mesh units. For meshes without UVs (sculpts), and it
    /// stays put on moving objects.
    Triplanar,
}

/// Fine procedural surface relief, shaded as bumps (no extra geometry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Detail {
    #[default]
    None,
    /// Irregular bumps: stone, plaster, snow, leather.
    Noise,
    /// Woven cloth.
    Fabric,
    /// Wood grain running along the mesh's Y axis.
    Wood,
    /// Fur or hair strands along Y.
    Fur,
    /// Hammered, dented metal.
    Hammered,
    /// Chosen per vertex by the vertex color's alpha
    /// ([`crate::mesh::with_detail`]), so one mesh can mix cloth, fur and
    /// leather.
    PerVertex,
    /// Moving water: rolling waves in world space, sky reflections with
    /// Fresnel and sun glints. Strength scales the waves, scale their size
    /// (see [`Material::water`]).
    Water,
    /// Layered terrain: three textures in a row (the material's texture and
    /// the next two added), projected in world space and chosen per vertex
    /// by the vertex color's alpha: 0 = first, 0.5 = second, 1 = third.
    /// Where they meet, the higher (brighter) parts of each win, so rock
    /// breaks through soil. See [`Material::layered`].
    Layers,
}
use glam::{Vec3, Vec4};

/// Surface appearance, using a metallic/roughness PBR model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// Linear-space RGBA base color.
    pub base_color: Vec4,
    /// 0 = mirror-smooth, 1 = fully rough.
    pub roughness: f32,
    /// 0 = dielectric, 1 = metal.
    pub metallic: f32,
    /// Multiplier for self-illumination using the base color.
    pub emissive: f32,
    /// Skip lighting entirely and output the base color.
    pub unlit: bool,
    /// Strength (0..1) of a world-space grid pattern; great for prototyping levels.
    pub grid: f32,
    /// Grid cell size in world units.
    pub grid_size: f32,
    /// Texture multiplied with the base color (see [`crate::renderer::Renderer::add_texture`]).
    pub texture: Option<TextureHandle>,
    pub texture_mapping: TextureMapping,
    /// UV multiplier (mesh mapping) or tile size in meters (world mapping).
    pub texture_scale: f32,
    /// Surface relief pattern ([`Material::with_detail`]).
    pub detail: Detail,
    /// Relief depth (0 = flat, 1 = strong).
    pub detail_strength: f32,
    /// Pattern cells per meter (mesh units; world units for world-mapped
    /// textures).
    pub detail_scale: f32,
    /// Sway in the wind (0 = still): roughly meters of lean at 2 m above the
    /// mesh origin, growing with the square of height. ~1 for grass, ~0.05
    /// for trees.
    pub wind: f32,
    /// Alpha cutout (0 = off): pixels whose texture alpha is below this are
    /// cut away, in the shadows too. For leaves, needles and grass on flat
    /// cards. Uses the mesh UVs ([`Material::with_texture`]).
    pub cutout: f32,
    /// Sunlight shining through thin surfaces such as leaves and grass (0 =
    /// none, ~0.5-1 for foliage): they glow when lit from behind.
    pub translucency: f32,
    /// Relief from the texture (0 = flat): its bright parts stand out, dark
    /// cracks sink in, by this depth (mesh units for triplanar textures,
    /// meters for layered terrain). Works with triplanar and layered textures.
    pub texture_bump: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self { base_color: Vec4::new(0.8, 0.8, 0.8, 1.0), roughness: 0.6, metallic: 0.0, emissive: 0.0,
            unlit: false,
            grid: 0.0,
            grid_size: 1.0,
            texture: None,
            texture_mapping: TextureMapping::Mesh,
            texture_scale: 1.0,
            detail: Detail::None,
            detail_strength: 0.0,
            detail_scale: 1.0,
            wind: 0.0,
            cutout: 0.0,
            translucency: 0.0,
            texture_bump: 0.0,
        }
    }
}

impl Material {
    /// A material with the given sRGB color (0..1), converted to linear.
    pub fn color(r: f32, g: f32, b: f32) -> Self {
        fn lin(c: f32) -> f32 {
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        }
        Self { base_color: Vec4::new(lin(r), lin(g), lin(b), 1.0), ..Default::default() }
    }
    pub fn with_roughness(mut self, r: f32) -> Self {
        self.roughness = r;
        self
    }
    pub fn with_metallic(mut self, m: f32) -> Self {
        self.metallic = m;
        self
    }
    pub fn with_emissive(mut self, e: f32) -> Self {
        self.emissive = e;
        self
    }
    pub fn with_grid(mut self, strength: f32, cell_size: f32) -> Self {
        self.grid = strength;
        self.grid_size = cell_size;
        self
    }
    /// Cut away pixels whose texture alpha is below `threshold` (~0.5), for
    /// foliage on flat cards. Needs a texture with alpha ([`Material::with_texture`]).
    pub fn with_cutout(mut self, threshold: f32) -> Self {
        self.cutout = threshold;
        self
    }
    /// Relief from the texture's brightness, `depth` deep (see
    /// [`Material::texture_bump`]).
    pub fn with_texture_bump(mut self, depth: f32) -> Self {
        self.texture_bump = depth;
        self
    }
    /// Layered terrain from three textures added one after another
    /// (`first` and the next two), tiling every `tile_size` meters, picked
    /// per vertex by the vertex color's alpha (see [`Detail::Layers`]).
    pub fn layered(first: TextureHandle, tile_size: f32) -> Self {
        Self {
            base_color: Vec4::ONE,
            roughness: 0.9,
            texture: Some(first),
            texture_mapping: TextureMapping::World,
            texture_scale: tile_size,
            detail: Detail::Layers,
            ..Default::default()
        }
    }
    /// Let sunlight through from behind, for leaves and grass (0-1).
    pub fn with_translucency(mut self, amount: f32) -> Self {
        self.translucency = amount;
        self
    }
    /// Texture using the mesh's UVs.
    pub fn with_texture(mut self, texture: TextureHandle) -> Self {
        self.texture = Some(texture);
        self.texture_mapping = TextureMapping::Mesh;
        self
    }
    /// Texture projected in world space, repeating every `tile_size` meters.
    pub fn with_world_texture(mut self, texture: TextureHandle, tile_size: f32) -> Self {
        self.texture = Some(texture);
        self.texture_mapping = TextureMapping::World;
        self.texture_scale = tile_size;
        self
    }
    /// Texture projected three ways in mesh space (for sculpted meshes),
    /// repeating every `tile_size` units.
    pub fn with_triplanar_texture(mut self, texture: TextureHandle, tile_size: f32) -> Self {
        self.texture = Some(texture);
        self.texture_mapping = TextureMapping::Triplanar;
        self.texture_scale = tile_size;
        self
    }
    /// Fine surface relief: `strength` 0..1, `scale` pattern cells per meter.
    pub fn with_detail(mut self, detail: Detail, strength: f32, scale: f32) -> Self {
        self.detail = detail;
        self.detail_strength = strength;
        self.detail_scale = scale;
        self
    }
    /// Sway in the wind (see [`Material::wind`]).
    pub fn with_wind(mut self, strength: f32) -> Self {
        self.wind = strength;
        self
    }
    pub fn unlit(mut self) -> Self {
        self.unlit = true;
        self
    }
    /// Animated water with the given deep-water sRGB color. Put it on a flat,
    /// upward-facing mesh (a plane or a heightfield).
    pub fn water(r: f32, g: f32, b: f32) -> Self {
        Self { roughness: 0.04, ..Self::color(r, g, b) }.with_detail(Detail::Water, 1.0, 1.0)
    }
    /// Water that knows how deep it is: `texture`'s red channel (linear,
    /// 0..1 = 0..`max_depth` meters) is the depth below the surface, laid
    /// over the world `size` meters wide, centered on the origin (wrapped:
    /// pixel u maps to x = u * size for u < 0.5, (u - 1) * size above).
    /// Shallow water shows its lit, sandy bottom with caustics, the color
    /// deepens with depth (reds absorbed first), and foam laps the shore.
    pub fn with_water_depth(mut self, texture: TextureHandle, size: f32, max_depth: f32) -> Self {
        self.texture = Some(texture);
        self.texture_mapping = TextureMapping::World;
        self.texture_scale = size;
        self.texture_bump = max_depth;
        self
    }
}

/// A physically based sky: sunlight scattered by air (blue sky, red
/// sunsets) and haze, a sun disc, and a moon and stars at night. Usually set
/// through [`Lighting::set_time_of_day`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalSky {
    /// Direction toward the sun (may be below the horizon at night).
    pub sun: Vec3,
    /// Haze and dust (0 = crystal clear, 1 = very hazy): a wider, whiter
    /// glow around the sun.
    pub haze: f32,
    /// Star brightness at night (0 = none).
    pub stars: f32,
    /// Overall sky brightness.
    pub brightness: f32,
    /// Cloud cover, 0 (clear) to 1 (overcast): a drifting layer lit by the
    /// sun, with glowing edges near it.
    pub clouds: f32,
    /// Aerial perspective (0 = off): air between the camera and distant
    /// land, per meter (~0.004). Far hills fade into the haze and take on
    /// the sky's color; the air thins out with altitude.
    pub aerial: f32,
}

impl Default for PhysicalSky {
    fn default() -> Self {
        Self { sun: Vec3::new(0.3, 0.6, 0.3).normalize(), haze: 0.3, stars: 1.0, brightness: 1.0, clouds: 0.0, aerial: 0.0 }
    }
}

/// Makes an entity (which must also have a [`crate::Transform`]) visible.
#[derive(Debug, Clone, Copy)]
pub struct MeshRenderer {
    pub mesh: MeshHandle,
    pub material: Material,
    pub visible: bool,
    pub cast_shadows: bool,
    /// Draw as a glowing aura seen through walls: drawn after everything
    /// else, ignoring depth, in the material's base color (alpha = strength),
    /// bright at the silhouette edges. Auras cast no shadows.
    pub aura: bool,
    /// Don't draw beyond this distance from the camera (0 = always draw).
    /// Over the last 30% of the distance the mesh sinks into the ground
    /// (shrinks toward its origin's height), so small plants vanish
    /// smoothly instead of popping.
    pub cull_distance: f32,
}

impl MeshRenderer {
    pub fn new(mesh: MeshHandle, material: Material) -> Self {
        Self { mesh, material, visible: true, cast_shadows: true, aura: false, cull_distance: 0.0 }
    }
    /// Stop drawing beyond `meters` from the camera, fading out by sinking.
    pub fn with_cull_distance(mut self, meters: f32) -> Self {
        self.cull_distance = meters.max(0.0);
        self
    }
    /// An aura seen through walls in this (sRGB) color; `strength` 0..1.
    pub fn aura(mesh: MeshHandle, r: f32, g: f32, b: f32, strength: f32) -> Self {
        let mut material = Material::color(r, g, b);
        material.base_color.w = strength;
        Self { mesh, material, visible: true, cast_shadows: false, aura: true, cull_distance: 0.0 }
    }
    pub fn without_shadows(mut self) -> Self {
        self.cast_shadows = false;
        self
    }
}

/// An omnidirectional light at the entity's transform position.
#[derive(Debug, Clone, Copy)]
pub struct PointLight {
    /// Linear RGB color.
    pub color: Vec3,
    pub intensity: f32,
    /// Distance at which the light fades to zero.
    pub range: f32,
}

impl Default for PointLight {
    fn default() -> Self {
        Self { color: Vec3::ONE, intensity: 10.0, range: 10.0 }
    }
}

/// Global lighting: the sun, ambient light and sky colors.
#[derive(Debug, Clone, Copy)]
pub struct Lighting {
    /// Direction the sunlight travels (from the sun toward the scene).
    pub sun_direction: Vec3,
    pub sun_color: Vec3,
    pub sun_intensity: f32,
    /// Hemispheric ambient: color from above / below.
    pub ambient_sky: Vec3,
    pub ambient_ground: Vec3,
    pub ambient_intensity: f32,
    pub sky_zenith: Vec3,
    pub sky_horizon: Vec3,
    /// Half-size in world units of the area covered by the shadow map.
    pub shadow_extent: f32,
    /// Shadow cascades to use (1-4, up to `RendererConfig::shadow_cascades`).
    /// With several, `shadow_extent` is the largest and the others shrink
    /// toward the camera for crisp shadows nearby.
    pub shadow_cascades: u32,
    pub shadows: bool,
    /// Smooth (filtered) shadow edges; off gives hard pixelated edges.
    pub soft_shadows: bool,
    /// Distance fog color (linear RGB) and density (0 = no fog).
    pub fog_color: Vec3,
    pub fog_density: f32,
    /// Scrolling cloud texture for the sky (two parallax layers).
    pub sky_texture: Option<TextureHandle>,
    /// Cloud scroll speed (texture repeats per second).
    pub sky_scroll: f32,
    /// Cloud texture repeats across the sky.
    pub sky_scale: f32,
    /// Point lights glow through the fog: a halo around every lamp, scaled
    /// by this (0 = off; around 0.02-0.08 for a misty night).
    pub light_scatter: f32,
    /// Ground mist density per meter at `mist_base` (0 = off). Drifts slowly
    /// in patches and thins out with height.
    pub mist_density: f32,
    /// Height over which the mist thins out by a factor of e.
    pub mist_height: f32,
    /// World height where the mist is densest (usually the ground).
    pub mist_base: f32,
    /// Physically based sky in place of the zenith/horizon gradient (None =
    /// gradient). The gradient colors are still used for reflections and
    /// ambient light, so keep them in step ([`Lighting::set_time_of_day`]
    /// does both).
    pub physical_sky: Option<PhysicalSky>,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            sun_direction: Vec3::new(-0.4, -1.0, -0.3).normalize(),
            sun_color: Vec3::new(1.0, 0.96, 0.88),
            sun_intensity: 3.0,
            ambient_sky: Vec3::new(0.55, 0.65, 0.85),
            ambient_ground: Vec3::new(0.25, 0.22, 0.2),
            ambient_intensity: 0.35,
            sky_zenith: Vec3::new(0.12, 0.32, 0.75),
            sky_horizon: Vec3::new(0.7, 0.8, 0.92),
            shadow_extent: 30.0,
            shadow_cascades: 4,
            shadows: true,
            soft_shadows: true,
            fog_color: Vec3::new(0.7, 0.8, 0.92),
            fog_density: 0.0,
            sky_texture: None,
            sky_scroll: 0.02,
            sky_scale: 0.5,
            light_scatter: 0.0,
            mist_density: 0.0,
            mist_height: 1.5,
            mist_base: 0.0,
            physical_sky: None,
        }
    }
}

/// Light that gets through `air_mass` atmospheres along a ray (Rayleigh and
/// haze extinction), per RGB channel.
fn transmittance(air_mass: f32, haze: f32) -> Vec3 {
    let rayleigh = Vec3::new(0.0464, 0.108, 0.265);
    let mie = 0.025 + 0.05 * haze;
    let tau = (rayleigh + Vec3::splat(mie)) * air_mass;
    Vec3::new((-tau.x).exp(), (-tau.y).exp(), (-tau.z).exp())
}

impl Lighting {
    /// Lighting for a time of day (0-24 hours: 6 sunrise, 12 noon, 18
    /// sunset): the sun's path, its color reddening near the horizon,
    /// ambient and sky colors, fog color, and a physical sky. At night the
    /// moon lights the scene in a dim blue. Keeps fog density, mist, shadow
    /// and other settings.
    pub fn set_time_of_day(&mut self, hours: f32) {
        let t = hours.rem_euclid(24.0) / 24.0 * std::f32::consts::TAU;
        // Rises in the east (+X), highest at noon, tilted a little south.
        let sun = Vec3::new(t.sin(), -t.cos() * 0.92, 0.38).normalize();
        let haze = self.physical_sky.map_or(0.3, |p| p.haze);
        let mut sky = self.physical_sky.unwrap_or_default();
        sky.sun = sun;
        self.physical_sky = Some(sky);

        let elevation = sun.y.asin().to_degrees();
        // Kasten-Young air mass, clamped at the horizon.
        let air_mass = 1.0 / (sun.y.max(0.0) + 0.50572 * (elevation.max(0.0) + 6.07995).powf(-1.6364));
        let tint = transmittance(air_mass.min(38.0), haze);
        let day = smoothstep(-0.12, 0.08, sun.y);
        let golden = (1.0 - smoothstep(0.0, 0.35, sun.y)) * day;

        if sun.y > -0.04 {
            self.sun_direction = -sun;
            self.sun_color = tint / tint.max_element().max(1e-3);
            self.sun_intensity = 3.2 * smoothstep(-0.04, 0.12, sun.y) * (0.35 + 0.65 * tint.max_element());
        } else {
            // Moonlight from opposite the sun.
            let moon = (-sun + Vec3::new(0.0, 0.25, 0.0)).normalize();
            self.sun_direction = -moon;
            self.sun_color = Vec3::new(0.55, 0.68, 1.0);
            self.sun_intensity = 0.32 * smoothstep(-0.04, -0.2, sun.y);
        }
        let night_sky = Vec3::new(0.035, 0.05, 0.1);
        let day_sky = Vec3::new(0.5, 0.63, 0.88);
        let dusk = Vec3::new(0.85, 0.5, 0.35);
        self.ambient_sky = night_sky.lerp(day_sky, day).lerp(dusk, golden * 0.45);
        self.ambient_ground = Vec3::new(0.06, 0.06, 0.07).lerp(Vec3::new(0.3, 0.26, 0.22), day);
        self.ambient_intensity = 0.25 + 0.15 * day;
        self.sky_zenith = Vec3::new(0.005, 0.01, 0.03).lerp(Vec3::new(0.12, 0.3, 0.72), day).lerp(Vec3::new(0.2, 0.25, 0.5), golden * 0.5);
        self.sky_horizon = Vec3::new(0.02, 0.03, 0.06).lerp(Vec3::new(0.66, 0.76, 0.9), day).lerp(Vec3::new(1.0, 0.55, 0.3), golden * 0.8);
        self.fog_color = self.sky_horizon * 0.9;
    }

    /// Default lighting at a time of day (see [`Lighting::set_time_of_day`]).
    pub fn time_of_day(hours: f32) -> Self {
        let mut l = Self::default();
        l.set_time_of_day(hours);
        l
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
