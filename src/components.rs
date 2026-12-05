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
    pub fn unlit(mut self) -> Self {
        self.unlit = true;
        self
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
}

impl MeshRenderer {
    pub fn new(mesh: MeshHandle, material: Material) -> Self {
        Self { mesh, material, visible: true, cast_shadows: true, aura: false }
    }
    /// An aura seen through walls in this (sRGB) color; `strength` 0..1.
    pub fn aura(mesh: MeshHandle, r: f32, g: f32, b: f32, strength: f32) -> Self {
        let mut material = Material::color(r, g, b);
        material.base_color.w = strength;
        Self { mesh, material, visible: true, cast_shadows: false, aura: true }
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
        }
    }
}
