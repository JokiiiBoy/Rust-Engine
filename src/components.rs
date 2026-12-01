use crate::renderer::MeshHandle;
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
}

impl Default for Material {
    fn default() -> Self {
        Self { base_color: Vec4::new(0.8, 0.8, 0.8, 1.0), roughness: 0.6, metallic: 0.0, emissive: 0.0, unlit: false, grid: 0.0, grid_size: 1.0 }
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
}

impl MeshRenderer {
    pub fn new(mesh: MeshHandle, material: Material) -> Self {
        Self { mesh, material, visible: true, cast_shadows: true }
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
        }
    }
}
