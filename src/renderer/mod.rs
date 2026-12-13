//! wgpu forward renderer.

use crate::camera::Camera;
use crate::components::{Detail, Lighting, MeshRenderer, PointLight, TextureMapping};
use crate::mesh::{Mesh, Vertex};
use crate::transform::Transform;
use crate::ui::{Ui, UiVertex};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use hecs::World;
use wgpu::util::DeviceExt;

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const SHADOW_MAP_SIZE: u32 = 2048;

/// Settings fixed when the renderer is created.
#[derive(Debug, Clone, Copy)]
pub struct RendererConfig {
    /// 4x multisampling (smooth edges). Turn off for a crisp retro look.
    pub msaa: bool,
    /// Sun shadow map resolution. Lower values give chunkier shadows.
    pub shadow_map_size: u32,
    /// Width and height of every texture layer (textures are resampled to it).
    pub texture_size: u32,
    /// Maximum number of textures.
    pub max_textures: u32,
    /// Nearest-neighbour texture filtering (pixel art) instead of smooth.
    pub pixel_art_textures: bool,
    /// Shadow cascades allocated (1-4). With more than one, the sun's shadow
    /// map is split into nested areas around the camera: sharp shadows up
    /// close and shadows far into the distance. See [`Lighting::shadow_cascades`].
    pub shadow_cascades: u32,
}

impl Default for RendererConfig {
    fn default() -> Self {
        Self { msaa: true, shadow_map_size: SHADOW_MAP_SIZE, texture_size: 128, max_textures: 64, pixel_art_textures: false, shadow_cascades: 1 }
    }
}

/// Post-processing (retro effects, bloom and color grading), changeable at
/// any time through [`Renderer::post`].
/// All effects are off by default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostSettings {
    /// Render the scene at 1/N resolution and upscale with hard pixel edges.
    pub pixel_size: u32,
    /// Quantize each color channel to this many levels (0 = off). 16-32 looks
    /// like old 15/16-bit color.
    pub color_levels: u32,
    /// Ordered (Bayer) dithering strength when quantizing, 0..1.
    pub dither: f32,
    /// Darken the screen corners, 0..1.
    pub vignette: f32,
    /// CRT-style scanline darkening, 0..1.
    pub scanlines: f32,
    /// Snap every pixel to the palette set with [`Renderer::set_palette`]
    /// (e.g. a 256-color palette for a classic 90s look).
    pub palette: bool,
    /// Glow around bright pixels (lights, flames, emissive surfaces), 0..2.
    pub bloom: f32,
    /// Brightness (0..1) above which pixels start to glow.
    pub bloom_threshold: f32,
    /// Glow radius as a fraction of the screen height (e.g. 0.015).
    pub bloom_radius: f32,
    /// Color grading: overall brightness multiplier (1 = unchanged).
    pub exposure: f32,
    /// Contrast around mid-grey (1 = unchanged).
    pub contrast: f32,
    /// Color saturation (1 = unchanged, 0 = greyscale).
    pub saturation: f32,
    /// Color multiplier applied after grading ([1, 1, 1] = unchanged).
    pub tint: [f32; 3],
    /// Animated film grain strength, 0..1.
    pub grain: f32,
    /// Screen-space ambient occlusion: darkens creases, corners and the
    /// ground under objects, 0..1 (0 = off).
    pub ao: f32,
    /// How far (in meters) occluders are searched for around each point.
    pub ao_radius: f32,
    /// Distance from the camera at which the occlusion has faded out.
    pub ao_distance: f32,
    /// Light shafts (god rays) streaming from the sun or moon past whatever
    /// blocks it, 0..2 (0 = off).
    pub sun_shafts: f32,
    /// Depth of field: blur radius for things far out of focus, as a
    /// fraction of the screen height (e.g. 0.006; 0 = off).
    pub dof: f32,
    /// Distance in meters that is in focus; 0 or less focuses on whatever
    /// is in the middle of the screen.
    pub dof_focus: f32,
    /// How far (meters) from the focus distance things reach full blur.
    pub dof_range: f32,
    /// Chromatic aberration toward the screen edges, 0..1 (0 = off).
    pub chromatic: f32,
    /// Screen-space reflections on water ([`crate::components::Material::water`]):
    /// the shore, trees and buildings mirrored in it, 0..1 (0 = sky only).
    pub reflections: f32,
}

impl Default for PostSettings {
    fn default() -> Self {
        Self {
            pixel_size: 1,
            color_levels: 0,
            dither: 0.0,
            vignette: 0.0,
            scanlines: 0.0,
            palette: false,
            bloom: 0.0,
            bloom_threshold: 0.75,
            bloom_radius: 0.015,
            exposure: 1.0,
            contrast: 1.0,
            saturation: 1.0,
            tint: [1.0, 1.0, 1.0],
            grain: 0.0,
            ao: 0.0,
            ao_radius: 0.6,
            ao_distance: 35.0,
            sun_shafts: 0.0,
            dof: 0.0,
            dof_focus: 0.0,
            dof_range: 12.0,
            chromatic: 0.0,
            reflections: 0.0,
        }
    }
}

impl PostSettings {
    pub fn is_active(&self) -> bool {
        self.pixel_size > 1
            || self.color_levels > 1
            || self.vignette > 0.0
            || self.scanlines > 0.0
            || self.palette
            || self.bloom > 0.0
            || self.grain > 0.0
            || self.ao > 0.0
            || self.sun_shafts > 0.0
            || self.dof > 0.0
            || self.chromatic > 0.0
            || self.reflections > 0.0
            || self.exposure != 1.0
            || self.contrast != 1.0
            || self.saturation != 1.0
            || self.tint != [1.0, 1.0, 1.0]
    }
}

/// Resolution of the palette lookup table per channel.
const LUT_SIZE: u32 = 32;

fn identity_lut() -> Vec<u8> {
    let n = LUT_SIZE as usize;
    let mut v = Vec::with_capacity(n * n * n * 4);
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                let f = |x: usize| ((x as f32 + 0.5) / n as f32 * 255.0) as u8;
                v.extend_from_slice(&[f(r), f(g), f(b), 255]);
            }
        }
    }
    v
}

/// Handle to a texture uploaded with [`Renderer::add_texture`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureHandle(pub(crate) u32);

struct PostTargets {
    size: (u32, u32),
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,
    bind_group: wgpu::BindGroup,
}
pub const MAX_POINT_LIGHTS: usize = 32;
/// Most shadow cascades the renderer supports.
pub const MAX_CASCADES: usize = 4;
/// Bytes between per-cascade matrices in the shadow pass uniform.
const CASCADE_STRIDE: u64 = 256;
/// Post uniform: 8 vec4s of settings, the inverse and forward
/// view-projection, then 4 more vec4s (shafts, shaft color, depth of field).
const POST_UNIFORM_FLOATS: usize = 80;

/// Handle to a mesh uploaded with [`Renderer::add_mesh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshHandle(pub(crate) u32);

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    /// Bounding sphere in mesh space (center, radius), for culling.
    bounds: (Vec3, f32),
    /// A simpler stand-in drawn beyond this distance (see [`Renderer::set_lod`]).
    lod: Option<(MeshHandle, f32)>,
}

/// Six (or fewer) planes, normals pointing inward, for sphere culling.
struct Frustum {
    planes: [glam::Vec4; 6],
    count: usize,
}

impl Frustum {
    /// Planes of a wgpu clip-space volume (depth 0..1). Without `near`, the
    /// volume is open toward the camera (shadow casters between the sun and
    /// the cascade still count).
    fn new(m: Mat4, near: bool) -> Self {
        let (r0, r1, r2, r3) = (m.row(0), m.row(1), m.row(2), m.row(3));
        let mut planes = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - r2, r2];
        for p in &mut planes {
            *p /= p.truncate().length().max(1e-12);
        }
        Self { planes, count: if near { 6 } else { 5 } }
    }

    fn contains(&self, center: Vec3, radius: f32) -> bool {
        self.planes[..self.count].iter().all(|p| p.truncate().dot(center) + p.w >= -radius)
    }
}

/// One instance before culling: where it is and how far it may be seen.
struct Candidate {
    key: BatchKey,
    raw: InstanceRaw,
    center: Vec3,
    radius: f32,
    cull_distance: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceRaw {
    model: [[f32; 4]; 4],
    normal: [[f32; 3]; 3],
    color: [f32; 4],
    material: [f32; 4],
    extra: [f32; 4],
    detail: [f32; 4],
    wind: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    position: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PointLightRaw {
    position: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LightsUniform {
    cascades: [[[f32; 4]; 4]; MAX_CASCADES],
    cascade_extent: [f32; 4],
    sun_direction: [f32; 4],
    sun_color: [f32; 4],
    ambient_sky: [f32; 4],
    ambient_ground: [f32; 4],
    sky_zenith: [f32; 4],
    sky_horizon: [f32; 4],
    fog: [f32; 4],
    sky: [f32; 4],
    atmos: [f32; 4],
    sky_sun: [f32; 4],
    sky_params: [f32; 4],
    air: [f32; 4],
    counts: [u32; 4],
    points: [PointLightRaw; MAX_POINT_LIGHTS],
}

/// Draw batch key: (aura, casts no shadow, alpha cutout, mesh).
type BatchKey = (bool, bool, bool, MeshHandle);

/// Per-frame statistics.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderStats {
    pub draw_calls: u32,
    pub instances: u32,
    pub triangles: u64,
    pub point_lights: u32,
    /// Instances drawn into the shadow maps, summed over the cascades.
    pub shadow_instances: u32,
}

/// Owns the GPU device, pipelines and uploaded meshes, and draws an ECS world.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
    size: (u32, u32),

    meshes: Vec<GpuMesh>,

    camera_buffer: wgpu::Buffer,
    lights_buffer: wgpu::Buffer,
    main_bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,
    main_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    shadow_cutout_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    aura_pipeline: wgpu::RenderPipeline,
    shadow_layers: Vec<wgpu::TextureView>,
    cascade_buffer: wgpu::Buffer,

    depth_view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,

    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    scratch: Vec<Candidate>,

    ui_pipeline: wgpu::RenderPipeline,
    ui_bind_group: wgpu::BindGroup,
    ui_layout: wgpu::BindGroupLayout,
    ui_nearest: wgpu::Sampler,
    ui_linear: wgpu::Sampler,
    /// The `Ui::atlas_version` last uploaded (0: the built-in bitmap atlas).
    ui_atlas_version: u64,
    ui_atlas: Option<wgpu::Texture>,
    ui_globals: wgpu::Buffer,
    ui_buffer: wgpu::Buffer,
    ui_capacity: usize,
    ui_post_pipeline: wgpu::RenderPipeline,

    config: RendererConfig,
    textures: wgpu::Texture,
    texture_count: u32,

    /// Retro post-processing settings; change them any time.
    pub post: PostSettings,
    /// Redraw the third and fourth shadow cascades on alternate frames
    /// (default on): they cover distant ground, where a frame's lag doesn't
    /// show, and they're the most expensive. A cascade is always redrawn
    /// at once when its size or the sun's direction changes noticeably.
    pub stagger_far_cascades: bool,
    /// Scales every LOD switch distance and every cull distance (default 1).
    /// Below 1 trades detail for speed: simpler meshes sooner and small
    /// plants dropped nearer the camera. Good for a performance mode.
    pub detail_distance: f32,
    /// Frames rendered, and the last matrix, sun direction and extent each
    /// cascade was drawn with (for staggering).
    frame_index: u64,
    cascade_cache: [Option<(Mat4, Vec3, f32)>; MAX_CASCADES],
    post_pipeline: wgpu::RenderPipeline,
    post_layout: wgpu::BindGroupLayout,
    post_uniform: wgpu::Buffer,
    post_sampler: wgpu::Sampler,
    post_linear_sampler: wgpu::Sampler,
    post_targets: Option<PostTargets>,
    palette_lut: wgpu::Texture,
    palette_view: wgpu::TextureView,
    start: std::time::Instant,

    stats: RenderStats,
}

impl Renderer {
    /// Create a renderer drawing into targets of `color_format`.
    pub fn new(
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        color_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        Self::with_config(adapter, device, queue, color_format, width, height, RendererConfig::default())
    }

    /// Create a renderer with explicit [`RendererConfig`] settings.
    pub fn with_config(
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        color_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        config: RendererConfig,
    ) -> Self {
        let color_ok = adapter.get_texture_format_features(color_format).flags.sample_count_supported(4);
        let depth_ok = adapter.get_texture_format_features(DEPTH_FORMAT).flags.sample_count_supported(4);
        let sample_count = if config.msaa && color_ok && depth_ok { 4 } else { 1 };
        let shadow_size = config.shadow_map_size.clamp(64, 8192);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("engine shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera uniform"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lights uniform"),
            size: std::mem::size_of::<LightsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let cascade_count = config.shadow_cascades.clamp(1, MAX_CASCADES as u32);
        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow map"),
            size: wgpu::Extent3d { width: shadow_size, height: shadow_size, depth_or_array_layers: cascade_count },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let shadow_layers: Vec<wgpu::TextureView> = (0..cascade_count)
            .map(|layer| {
                shadow_texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let cascade_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow cascade matrices"),
            size: CASCADE_STRIDE * MAX_CASCADES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let uniform_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let main_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("main layout"),
            entries: &[
                uniform_entry(0, vf),
                uniform_entry(1, vf),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        // ---- material textures: one array, layer 0 is plain white ----
        let texture_size = config.texture_size.clamp(4, 2048).next_power_of_two();
        let max_textures = config.max_textures.clamp(1, 256);
        let config = RendererConfig { texture_size, max_textures, shadow_map_size: shadow_size, shadow_cascades: cascade_count, ..config };
        let mip_levels = texture_size.ilog2() + 1;
        let textures = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("material textures"),
            size: wgpu::Extent3d { width: texture_size, height: texture_size, depth_or_array_layers: max_textures },
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let texture_view = textures.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let filter = if config.pixel_art_textures { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
        let texture_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("material sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: filter,
            ..Default::default()
        });
        // The shadow pass reads its cascade's matrix and the material
        // textures (for cut-out foliage); the shadow map itself is its render
        // target, so it must not be bound.
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(80),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let main_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("main bind group"),
            layout: &main_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: camera_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: lights_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&shadow_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&shadow_sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&texture_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&texture_sampler) },
            ],
        });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow bind group"),
            layout: &shadow_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &cascade_buffer, offset: 0, size: wgpu::BufferSize::new(80) }),
                },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&texture_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&texture_sampler) },
            ],
        });

        let vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 13 => Float32x4];
        let instance_attrs = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
            7 => Float32x3, 8 => Float32x3, 9 => Float32x3,
            10 => Float32x4, 11 => Float32x4, 12 => Float32x4, 14 => Float32x4, 15 => Float32x4
        ];
        let buffers = [
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &vertex_attrs,
            },
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<InstanceRaw>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &instance_attrs,
            },
        ];

        let main_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("main pipeline layout"),
            bind_group_layouts: &[&main_layout],
            push_constant_ranges: &[],
        });
        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow pipeline layout"),
            bind_group_layouts: &[&shadow_layout],
            push_constant_ranges: &[],
        });

        let color_target = [Some(wgpu::ColorTargetState {
            format: color_format,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let multisample = wgpu::MultisampleState { count: sample_count, ..Default::default() };

        let main_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("main pipeline"),
            layout: Some(&main_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &buffers,
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &color_target,
                compilation_options: Default::default(),
            }),
            multiview: None,
            cache: None,
        });

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow pipeline"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                buffers: &buffers,
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
            }),
            multisample: Default::default(),
            fragment: None,
            multiview: None,
            cache: None,
        });

        // Cut-out foliage casts shadows through its texture's alpha.
        let shadow_cutout_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow cutout pipeline"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow_cutout"),
                buffers: &buffers,
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_shadow_cutout"),
                targets: &[],
                compilation_options: Default::default(),
            }),
            multiview: None,
            cache: None,
        });

        let aura_target = [Some(wgpu::ColorTargetState {
            format: color_format,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let aura_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aura pipeline"),
            layout: Some(&main_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &buffers,
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_aura"),
                targets: &aura_target,
                compilation_options: Default::default(),
            }),
            multiview: None,
            cache: None,
        });

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky pipeline"),
            layout: Some(&main_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky"),
                targets: &color_target,
                compilation_options: Default::default(),
            }),
            multiview: None,
            cache: None,
        });

        // ---- UI overlay ----
        let ui_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ui.wgsl").into()),
        });
        let atlas = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("font atlas"),
                size: wgpu::Extent3d { width: crate::ui::ATLAS_W, height: crate::ui::ATLAS_H, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &crate::ui::build_atlas(),
        );
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("font sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let post_linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post linear sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let ui_globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui globals"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ui_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ui layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let ui_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui linear sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let ui_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui bind group"),
            layout: &ui_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ui_globals.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&atlas_sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&ui_linear) },
            ],
        });
        let ui_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        let ui_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ui pipeline layout"),
            bind_group_layouts: &[&ui_layout],
            push_constant_ranges: &[],
        });
        // Two variants: inside the main pass (MSAA + depth attachment) and on
        // top of the post-processing pass (single sample, no depth).
        let make_ui_pipeline = |samples: u32, with_depth: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ui pipeline"),
                layout: Some(&ui_pl),
                vertex: wgpu::VertexState {
                    module: &ui_shader,
                    entry_point: Some("vs_ui"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<UiVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &ui_attrs,
                    }],
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: with_depth.then(|| wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::Always,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &ui_shader,
                    entry_point: Some("fs_ui"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview: None,
                cache: None,
            })
        };
        let ui_pipeline = make_ui_pipeline(sample_count, true);
        let ui_post_pipeline = make_ui_pipeline(1, false);

        // ---- retro post-processing ----
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("post.wgsl")
                    .replace("DEPTH_TEXTURE", if sample_count > 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" })
                    .into(),
            ),
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: sample_count > 1,
                    },
                    count: None,
                },
            ],
        });
        let palette_lut = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("palette lut"),
            size: wgpu::Extent3d { width: LUT_SIZE, height: LUT_SIZE, depth_or_array_layers: LUT_SIZE },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let palette_view = palette_lut.create_view(&Default::default());
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("post pipeline"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post pipeline layout"),
                bind_group_layouts: &[&post_layout],
                push_constant_ranges: &[],
            })),
            vertex: wgpu::VertexState { module: &post_shader, entry_point: Some("vs_post"), buffers: &[], compilation_options: Default::default() },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_post"),
                targets: &[Some(wgpu::ColorTargetState { format: color_format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview: None,
            cache: None,
        });
        let post_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post uniform"),
            size: POST_UNIFORM_FLOATS as u64 * 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let ui_capacity = 6 * 1024;
        let ui_buffer = Self::create_ui_buffer(&device, ui_capacity);

        let instance_capacity = 1024;
        let instance_buffer = Self::create_instance_buffer(&device, instance_capacity);
        let (depth_view, msaa_view) = Self::create_targets(&device, color_format, sample_count, width, height);

        let mut renderer = Self {
            device,
            queue,
            color_format,
            sample_count,
            size: (width.max(1), height.max(1)),
            meshes: Vec::new(),
            camera_buffer,
            lights_buffer,
            main_bind_group,
            shadow_bind_group,
            main_pipeline,
            shadow_pipeline,
            shadow_cutout_pipeline,
            sky_pipeline,
            aura_pipeline,
            shadow_layers,
            cascade_buffer,
            depth_view,
            msaa_view,
            instance_buffer,
            instance_capacity,
            scratch: Vec::new(),
            stagger_far_cascades: true,
            detail_distance: 1.0,
            frame_index: 0,
            cascade_cache: [None; MAX_CASCADES],
            ui_pipeline,
            ui_bind_group,
            ui_layout,
            ui_nearest: atlas_sampler,
            ui_linear,
            ui_atlas_version: 0,
            ui_atlas: None,
            ui_globals,
            ui_buffer,
            ui_capacity,
            ui_post_pipeline,
            config,
            textures,
            texture_count: 0,
            post: PostSettings::default(),
            post_pipeline,
            post_layout,
            post_uniform,
            post_sampler,
            post_linear_sampler,
            post_targets: None,
            palette_lut,
            palette_view,
            start: std::time::Instant::now(),
            stats: RenderStats::default(),
        };
        renderer.write_lut(&identity_lut());
        // Layer 0: plain white, used by untextured materials.
        let white = vec![255u8; (texture_size * texture_size * 4) as usize];
        renderer.add_texture(&white, texture_size, texture_size);
        renderer
    }

    /// Create a renderer with no window, for offscreen rendering via
    /// [`Renderer::render_to_image`].
    pub fn new_headless(width: u32, height: u32) -> anyhow::Result<Self> {
        Self::new_headless_with_config(width, height, RendererConfig::default())
    }

    /// Headless renderer with explicit settings.
    pub fn new_headless_with_config(width: u32, height: u32, config: RendererConfig) -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| anyhow::anyhow!("no GPU adapter available"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None))?;
        Ok(Self::with_config(&adapter, device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, width, height, config))
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instance buffer"),
            size: (capacity * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Send the Ui's font and image atlas to the GPU when it has changed.
    fn upload_ui_atlas(&mut self, ui: &Ui) {
        let Some(px) = ui.atlas.as_ref() else { return };
        if ui.atlas_version == self.ui_atlas_version {
            return;
        }
        let d = crate::ui::DYN_ATLAS;
        let size = wgpu::Extent3d { width: d, height: d, depth_or_array_layers: 1 };
        if self.ui_atlas.is_none() {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ui atlas"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.ui_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ui bind group"),
                layout: &self.ui_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.ui_globals.as_entire_binding() },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&tex.create_view(&Default::default())),
                    },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.ui_nearest) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.ui_linear) },
                ],
            });
            self.ui_atlas = Some(tex);
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: self.ui_atlas.as_ref().unwrap(),
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            px,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(d * 4), rows_per_image: Some(d) },
            size,
        );
        self.ui_atlas_version = ui.atlas_version;
    }

    fn create_ui_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui vertices"),
            size: (capacity * std::mem::size_of::<UiVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_targets(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
        width: u32,
        height: u32,
    ) -> (wgpu::TextureView, Option<wgpu::TextureView>) {
        let size = wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 };
        let make = |label, format, samples| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let depth = make("depth", DEPTH_FORMAT, sample_count);
        let msaa = (sample_count > 1).then(|| make("msaa color", format, sample_count));
        (depth, msaa)
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }
    pub fn color_format(&self) -> wgpu::TextureFormat {
        self.color_format
    }
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }
    pub fn size(&self) -> (u32, u32) {
        self.size
    }
    pub fn aspect_ratio(&self) -> f32 {
        self.size.0 as f32 / self.size.1 as f32
    }
    /// Statistics from the most recent frame.
    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    /// Resize the internal depth/MSAA targets. Called by the engine on window resize.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (w, h) = (width.max(1), height.max(1));
        if (w, h) == self.size {
            return;
        }
        self.size = (w, h);
        let (depth, msaa) = Self::create_targets(&self.device, self.color_format, self.sample_count, w, h);
        self.depth_view = depth;
        self.msaa_view = msaa;
    }

    /// Upload a mesh to the GPU.
    pub fn add_mesh(&mut self, mesh: &Mesh) -> MeshHandle {
        let vertices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh vertices"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let bounds = if mesh.vertices.is_empty() {
            (Vec3::ZERO, 0.0)
        } else {
            let (lo, hi) = mesh.bounds();
            let center = (lo + hi) * 0.5;
            let radius = mesh.vertices.iter().map(|v| Vec3::from(v.position).distance(center)).fold(0.0, f32::max);
            (center, radius)
        };
        self.meshes.push(GpuMesh { vertices, indices, index_count: mesh.indices.len() as u32, bounds, lod: None });
        MeshHandle(self.meshes.len() as u32 - 1)
    }

    /// Level of detail: draw `lod` (a simpler version of `mesh`, same origin
    /// and size) instead of `mesh` beyond `distance` meters from the camera,
    /// Every instance of `mesh` switches; `None` turns it off again. LOD
    /// meshes can have their own LOD. Shadow cascade `i` steps at least `i`
    /// levels down the chain (the nearest cascade follows the camera rule
    /// only), since each covers more ground with the same shadow map.
    pub fn set_lod(&mut self, mesh: MeshHandle, lod: Option<MeshHandle>, distance: f32) {
        let count = self.meshes.len();
        if let Some(m) = self.meshes.get_mut(mesh.0 as usize) {
            m.lod = lod.filter(|l| *l != mesh && (l.0 as usize) < count).map(|l| (l, distance.max(0.0)));
        }
    }

    /// The mesh to draw at squared distance `d2` from the camera, at least
    /// `min_steps` levels down its LOD chain.
    fn pick_lod(&self, mesh: MeshHandle, d2: f32, min_steps: usize) -> MeshHandle {
        let mut m = mesh;
        for step in 0..4 {
            match self.meshes[m.0 as usize].lod {
                Some((lod, d)) if step < min_steps || d2 > d * d * self.detail_distance * self.detail_distance => m = lod,
                _ => break,
            }
        }
        m
    }

    /// Upload an RGBA8 (sRGB) image as a material texture. It is resampled
    /// to the configured texture size; mipmaps are generated. Returns `None`
    /// when all texture slots are used.
    pub fn add_texture(&mut self, rgba: &[u8], width: u32, height: u32) -> Option<TextureHandle> {
        if self.texture_count >= self.config.max_textures || rgba.len() < (width * height * 4) as usize || width == 0 || height == 0 {
            return None;
        }
        let layer = self.texture_count;
        self.write_layer(layer, rgba, width, height);
        self.texture_count += 1;
        Some(TextureHandle(layer))
    }

    /// Replace the image of an existing texture (e.g. a mod re-skinning a
    /// built-in texture). Materials using the handle show the new image.
    pub fn replace_texture(&mut self, handle: TextureHandle, rgba: &[u8], width: u32, height: u32) -> bool {
        if handle.0 >= self.texture_count || rgba.len() < (width * height * 4) as usize || width == 0 || height == 0 {
            return false;
        }
        self.write_layer(handle.0, rgba, width, height);
        true
    }

    /// Resample to the layer size and upload with a full mip chain.
    fn write_layer(&mut self, layer: u32, rgba: &[u8], width: u32, height: u32) {
        let size = self.config.texture_size;
        // Resample to the layer size: bilinear (wrapping) when enlarging a
        // smooth texture, so it doesn't turn blocky; nearest otherwise.
        let mut level: Vec<u8> = Vec::with_capacity((size * size * 4) as usize);
        let smooth = !self.config.pixel_art_textures && (width < size || height < size);
        for y in 0..size {
            for x in 0..size {
                if smooth {
                    let fx = (x as f32 + 0.5) * width as f32 / size as f32 - 0.5;
                    let fy = (y as f32 + 0.5) * height as f32 / size as f32 - 0.5;
                    let (x0, y0) = (fx.floor(), fy.floor());
                    let (tx, ty) = (fx - x0, fy - y0);
                    let at = |xi: f32, yi: f32, c: usize| {
                        let xi = (xi as i64).rem_euclid(width as i64) as usize;
                        let yi = (yi as i64).rem_euclid(height as i64) as usize;
                        rgba[(yi * width as usize + xi) * 4 + c] as f32
                    };
                    for c in 0..4 {
                        let top = at(x0, y0, c) * (1.0 - tx) + at(x0 + 1.0, y0, c) * tx;
                        let bottom = at(x0, y0 + 1.0, c) * (1.0 - tx) + at(x0 + 1.0, y0 + 1.0, c) * tx;
                        level.push((top * (1.0 - ty) + bottom * ty).round() as u8);
                    }
                } else {
                    let (sx, sy) = (x * width / size, y * height / size);
                    let i = ((sy * width + sx) * 4) as usize;
                    level.extend_from_slice(&rgba[i..i + 4]);
                }
            }
        }
        let mut dim = size;
        let mut mip = 0;
        loop {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.textures,
                    mip_level: mip,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                    aspect: wgpu::TextureAspect::All,
                },
                &level,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(dim * 4), rows_per_image: Some(dim) },
                wgpu::Extent3d { width: dim, height: dim, depth_or_array_layers: 1 },
            );
            if dim == 1 {
                break;
            }
            // 2x2 box filter for the next mip level.
            let half = dim / 2;
            let mut next = Vec::with_capacity((half * half * 4) as usize);
            for y in 0..half {
                for x in 0..half {
                    for c in 0..4 {
                        let at = |xx: u32, yy: u32| level[((yy * dim + xx) * 4 + c) as usize] as u32;
                        let sum = at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1);
                        next.push((sum / 4) as u8);
                    }
                }
            }
            level = next;
            dim = half;
            mip += 1;
        }
    }

    /// Set the color palette used when [`PostSettings::palette`] is on. Every
    /// pixel snaps to the closest palette color (sRGB, up to any size).
    pub fn set_palette(&mut self, colors: &[[u8; 3]]) {
        if colors.is_empty() {
            return;
        }
        let n = LUT_SIZE as usize;
        let mut lut = Vec::with_capacity(n * n * n * 4);
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let c = [r, g, b].map(|v| ((v as f32 + 0.5) / n as f32 * 255.0) as i32);
                    let best = colors
                        .iter()
                        .min_by_key(|p| {
                            let d = [p[0] as i32 - c[0], p[1] as i32 - c[1], p[2] as i32 - c[2]];
                            2 * d[0] * d[0] + 4 * d[1] * d[1] + 3 * d[2] * d[2]
                        })
                        .unwrap();
                    lut.extend_from_slice(&[best[0], best[1], best[2], 255]);
                }
            }
        }
        self.write_lut(&lut);
    }

    fn write_lut(&self, data: &[u8]) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.palette_lut, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(LUT_SIZE * 4), rows_per_image: Some(LUT_SIZE) },
            wgpu::Extent3d { width: LUT_SIZE, height: LUT_SIZE, depth_or_array_layers: LUT_SIZE },
        );
    }

    /// Settings this renderer was created with.
    pub fn config(&self) -> RendererConfig {
        self.config
    }

    fn ensure_post_targets(&mut self) {
        let px = self.post.pixel_size.clamp(1, 16);
        let size = ((self.size.0 / px).max(1), (self.size.1 / px).max(1));
        if self.post_targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let extent = wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 };
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("low-res scene"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color.create_view(&Default::default());
        let (depth_view, msaa_view) = Self::create_targets(&self.device, self.color_format, self.sample_count, size.0, size.1);
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post bind group"),
            layout: &self.post_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.post_uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&color_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.post_sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.palette_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.post_linear_sampler) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&depth_view) },
            ],
        });
        self.post_targets = Some(PostTargets { size, color_view, depth_view, msaa_view, bind_group });
    }

    /// Half-sizes of the shadow cascades, smallest first.
    fn cascade_extents(lighting: &Lighting, count: usize) -> [f32; MAX_CASCADES] {
        let far = lighting.shadow_extent.max(1.0);
        let mut out = [far; MAX_CASCADES];
        if count > 1 {
            // Each cascade covers about twice the last (4 cascades: 1/10 of
            // the full extent, then 0.22, 0.46, 1).
            for (i, e) in out.iter_mut().enumerate().take(count) {
                *e = far * 0.1f32.powf((count - 1 - i) as f32 / (count - 1) as f32);
            }
        }
        out
    }

    fn light_view_proj(camera: &Camera, lighting: &Lighting, shadow_size: u32, extent: f32) -> Mat4 {
        let dir = lighting.sun_direction.normalize_or(Vec3::NEG_Y);
        let extent = extent.max(0.5);
        // Every cascade shares the depth range of the largest, so tall
        // casters outside a small cascade still throw their shadow into it.
        let depth = lighting.shadow_extent.max(extent);
        let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        // Center the shadow area in front of the camera, snapped to whole
        // shadow-map texels so shadows don't shimmer while moving.
        let center = camera.position + camera.forward() * extent * 0.5;
        let basis = Mat4::look_to_rh(Vec3::ZERO, dir, up);
        let texel = 2.0 * extent / shadow_size as f32;
        let mut ls = basis.transform_point3(center);
        ls.x = (ls.x / texel).round() * texel;
        ls.y = (ls.y / texel).round() * texel;
        let center = basis.inverse().transform_point3(ls);
        let view = Mat4::look_to_rh(center - dir * depth * 2.0, dir, up);
        let proj = Mat4::orthographic_rh(-extent, extent, -extent, extent, 0.0, depth * 4.0);
        proj * view
    }

    /// Render every entity with a [`Transform`] and [`MeshRenderer`] into `target`.
    pub fn render(&mut self, world: &World, camera: &Camera, lighting: &Lighting, target: &wgpu::TextureView) {
        self.render_frame(world, camera, lighting, None, target);
    }

    /// Render the world, then the 2D overlay in `ui` on top.
    pub fn render_frame(
        &mut self,
        world: &World,
        camera: &Camera,
        lighting: &Lighting,
        ui: Option<&Ui>,
        target: &wgpu::TextureView,
    ) {
        // ---- collect instances, batched by mesh ----
        self.scratch.clear();
        let detail = self.detail_distance.max(0.05);
        for (_, (t, r)) in world.query::<(&Transform, &MeshRenderer)>().iter() {
            if !r.visible || r.mesh.0 as usize >= self.meshes.len() {
                continue;
            }
            let m = &r.material;
            let cutout = if m.texture.is_some() { m.cutout.clamp(0.0, 1.0) } else { 0.0 };
            let model = t.matrix();
            let (local_center, local_radius) = self.meshes[r.mesh.0 as usize].bounds;
            let scale = model.x_axis.truncate().length().max(model.y_axis.truncate().length()).max(model.z_axis.truncate().length());
            // A little slack for wind sway.
            let radius = local_radius * scale * (1.0 + m.wind.clamp(0.0, 1.0) * 0.3) + 0.05;
            self.scratch.push(Candidate {
                key: (r.aura, !r.cast_shadows || r.aura, cutout > 0.0, r.mesh),
                center: model.transform_point3(local_center),
                radius,
                cull_distance: r.cull_distance * detail,
                raw: InstanceRaw {
                    model: model.to_cols_array_2d(),
                    normal: t.normal_matrix().to_cols_array_2d(),
                    color: m.base_color.into(),
                    material: [m.roughness, m.metallic, m.emissive, m.unlit as u32 as f32],
                    extra: [
                        m.grid,
                        m.grid_size,
                        m.texture.map_or(0.0, |t| t.0 as f32),
                        match m.texture_mapping {
                            TextureMapping::World => m.texture_scale.max(1e-3),
                            TextureMapping::Mesh | TextureMapping::Triplanar => -m.texture_scale.max(1e-3),
                        },
                    ],
                    detail: [
                        m.detail as u32 as f32,
                        match m.detail {
                            Detail::None => 0.0,
                            Detail::Layers => m.texture_bump.max(0.0),
                            _ => m.detail_strength.max(0.0),
                        },
                        m.detail_scale.max(1e-3),
                        // Triplanar flag, plus relief depth above 1.
                        // (Water with a depth map: minus its depth range.)
                        if m.texture_mapping == TextureMapping::Triplanar && m.texture.is_some() {
                            1.0 + m.texture_bump.max(0.0)
                        } else if m.detail == Detail::Water && m.texture.is_some() {
                            -m.texture_bump.max(0.01)
                        } else {
                            0.0
                        },
                    ],
                    wind: [m.wind.max(0.0), cutout, m.translucency.max(0.0), r.cull_distance.max(0.0) * detail],
                },
            });
        }
        self.scratch.sort_unstable_by_key(|c| c.key);

        // UI vertices
        let ui_count = ui.map_or(0, |u| u.vertices.len());
        if let Some(ui) = ui.filter(|u| !u.vertices.is_empty()) {
            if ui_count > self.ui_capacity {
                self.ui_capacity = ui_count.next_power_of_two();
                self.ui_buffer = Self::create_ui_buffer(&self.device, self.ui_capacity);
            }
            self.queue.write_buffer(&self.ui_buffer, 0, bytemuck::cast_slice(&ui.vertices));
            self.upload_ui_atlas(ui);
            // zw: the uv corner of the bitmap font, sampled without filtering.
            let (bx, by) = if ui.atlas.is_some() {
                let d = crate::ui::DYN_ATLAS as f32;
                (crate::ui::ATLAS_W as f32 / d, crate::ui::ATLAS_H as f32 / d)
            } else {
                (1.0, 1.0)
            };
            let globals = [self.size.0 as f32, self.size.1 as f32, bx, by];
            self.queue.write_buffer(&self.ui_globals, 0, bytemuck::cast_slice(&globals));
        }

        // ---- uniforms ----
        let view_proj = camera.view_proj(self.aspect_ratio());
        let cam = CameraUniform {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            position: camera.position.extend(1.0).into(),
        };
        self.queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&cam));

        let mut points = [PointLightRaw::zeroed(); MAX_POINT_LIGHTS];
        let mut count = 0;
        // With more lights than slots, keep the ones that matter most near the camera.
        let mut all: Vec<(f32, PointLightRaw)> = world
            .query::<(&Transform, &PointLight)>()
            .iter()
            .filter(|(_, (_, l))| l.intensity > 0.0)
            .map(|(_, (t, l))| {
                let score = t.translation.distance(camera.position) - l.range;
                let raw = PointLightRaw {
                    position: t.translation.extend(l.range.max(0.01)).into(),
                    color: (l.color * l.intensity).extend(1.0).into(),
                };
                (score, raw)
            })
            .collect();
        if all.len() > MAX_POINT_LIGHTS {
            all.select_nth_unstable_by(MAX_POINT_LIGHTS, |a, b| a.0.total_cmp(&b.0));
            all.truncate(MAX_POINT_LIGHTS);
        }
        for (_, raw) in all {
            points[count] = raw;
            count += 1;
        }
        let cascade_count = (lighting.shadow_cascades.max(1)).min(self.config.shadow_cascades) as usize;
        let extents = Self::cascade_extents(lighting, cascade_count);
        let mut cascades = [[[0.0f32; 4]; 4]; MAX_CASCADES];
        let mut cascade_data = vec![0u8; CASCADE_STRIDE as usize * MAX_CASCADES];
        self.frame_index += 1;
        let sun = lighting.sun_direction.normalize_or(Vec3::NEG_Y);
        // Which cascades get redrawn this frame (see `stagger_far_cascades`).
        let mut redraw = [true; MAX_CASCADES];
        for i in 0..cascade_count {
            let m = match self.cascade_cache[i] {
                Some((m, dir, extent))
                    if self.stagger_far_cascades
                        && lighting.shadows
                        && i >= 2
                        && (self.frame_index + i as u64) % 2 == 1
                        && dir.dot(sun) > 0.99995
                        && (extent - extents[i]).abs() < 1e-3 =>
                {
                    redraw[i] = false;
                    m
                }
                _ => {
                    let m = Self::light_view_proj(camera, lighting, self.config.shadow_map_size, extents[i]);
                    self.cascade_cache[i] = Some((m, sun, extents[i]));
                    m
                }
            };
            cascades[i] = m.to_cols_array_2d();
            let at = i * CASCADE_STRIDE as usize;
            cascade_data[at..at + 64].copy_from_slice(bytemuck::cast_slice(&m.to_cols_array()));
            cascade_data[at + 64..at + 68].copy_from_slice(&self.start.elapsed().as_secs_f32().to_ne_bytes());
        }
        self.queue.write_buffer(&self.cascade_buffer, 0, &cascade_data);
        // Unused (cleared) cascades must be redrawn when they come back.
        for c in self.cascade_cache.iter_mut().skip(cascade_count) {
            *c = None;
        }
        if !lighting.shadows {
            self.cascade_cache = [None; MAX_CASCADES];
        }

        // ---- culling: one list of instances per pass (the camera, then each
        // shadow cascade), each in batch order, packed into one buffer ----
        let mut raw: Vec<InstanceRaw> = Vec::with_capacity(self.scratch.len());
        let mut pass_batches: Vec<Vec<(BatchKey, std::ops::Range<u32>)>> = Vec::with_capacity(1 + cascade_count);
        let eye = camera.position;
        let view_frustum = Frustum::new(view_proj, true);
        let any_lod = self.meshes.iter().any(|m| m.lod.is_some());
        // Keeps the instances that pass `keep`, swapped to their LOD mesh
        // (at least `min_steps` down), grouped into batches. With
        // `front_to_back` (the camera pass), instances within a batch and the
        // batches themselves go nearest first, so the depth test rejects
        // most hidden pixels (dense foliage) before they are shaded.
        let cull = |raw: &mut Vec<InstanceRaw>, keep: &dyn Fn(&Candidate) -> bool, min_steps: usize, front_to_back: bool| {
            // Squared distances are positive, so their bits sort like the floats.
            let mut picked: Vec<(BatchKey, u32, u32)> = self
                .scratch
                .iter()
                .enumerate()
                .filter(|(_, c)| keep(c))
                .map(|(i, c)| {
                    let d2 = c.center.distance_squared(eye);
                    let mesh = if any_lod { self.pick_lod(c.key.3, d2, min_steps) } else { c.key.3 };
                    ((c.key.0, c.key.1, c.key.2, mesh), if front_to_back { d2.to_bits() } else { 0 }, i as u32)
                })
                .collect();
            if any_lod || front_to_back {
                picked.sort_unstable_by_key(|p| (p.0, p.1, p.2));
            }
            let mut batches: Vec<(BatchKey, std::ops::Range<u32>)> = Vec::new();
            let mut nearest: Vec<u32> = Vec::new();
            for (key, d, idx) in picked {
                let i = raw.len() as u32;
                raw.push(self.scratch[idx as usize].raw);
                match batches.last_mut() {
                    Some((k, range)) if *k == key => range.end = i + 1,
                    _ => {
                        batches.push((key, i..i + 1));
                        nearest.push(d);
                    }
                }
            }
            if front_to_back {
                let mut order: Vec<usize> = (0..batches.len()).collect();
                order.sort_by_key(|&b| nearest[b]);
                batches = order.into_iter().map(|b| batches[b].clone()).collect();
            }
            batches
        };
        let in_range = |c: &Candidate| c.cull_distance <= 0.0 || c.center.distance_squared(eye) < (c.cull_distance + c.radius).powi(2);
        pass_batches.push(cull(&mut raw, &|c| in_range(c) && view_frustum.contains(c.center, c.radius), 0, true));
        if lighting.shadows {
            for (i, m) in cascades.iter().enumerate().take(cascade_count) {
                let frustum = Frustum::new(Mat4::from_cols_array_2d(m), false);
                // Casters smaller than about a texel can't show in this cascade.
                let min_radius = extents[i] * 2.0 / self.config.shadow_map_size as f32;
                if !redraw[i] {
                    pass_batches.push(Vec::new());
                    continue;
                }
                pass_batches.push(cull(&mut raw, &|c| !c.key.1 && c.radius > min_radius && in_range(c) && frustum.contains(c.center, c.radius), i, false));
            }
        }
        if raw.len() > self.instance_capacity {
            self.instance_capacity = raw.len().next_power_of_two();
            self.instance_buffer = Self::create_instance_buffer(&self.device, self.instance_capacity);
        }
        if !raw.is_empty() {
            self.queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&raw));
        }
        let batches = &pass_batches[0];
        let lights = LightsUniform {
            cascades,
            cascade_extent: extents,
            sun_direction: lighting.sun_direction.normalize_or(Vec3::NEG_Y).extend(lighting.shadows as u32 as f32).into(),
            sun_color: (lighting.sun_color * lighting.sun_intensity).extend(1.0).into(),
            ambient_sky: lighting.ambient_sky.extend(lighting.ambient_intensity).into(),
            ambient_ground: lighting.ambient_ground.extend(1.0).into(),
            sky_zenith: lighting.sky_zenith.extend(1.0).into(),
            sky_horizon: lighting.sky_horizon.extend(1.0).into(),
            fog: lighting.fog_color.extend(lighting.fog_density.max(0.0)).into(),
            sky: [
                lighting.sky_texture.map_or(0.0, |t| t.0 as f32),
                lighting.sky_scroll,
                self.start.elapsed().as_secs_f32(),
                lighting.sky_scale.max(0.01),
            ],
            atmos: [
                lighting.light_scatter.max(0.0),
                lighting.mist_density.max(0.0),
                lighting.mist_height.max(0.05),
                lighting.mist_base,
            ],
            sky_sun: match lighting.physical_sky {
                Some(p) => p.sun.normalize_or(Vec3::Y).extend(1.0).into(),
                None => [0.0, 1.0, 0.0, 0.0],
            },
            sky_params: lighting.physical_sky.map_or([0.0; 4], |p| [p.haze.clamp(0.0, 1.0), p.stars.max(0.0), p.brightness.max(0.0), p.clouds.clamp(0.0, 1.0)]),
            air: [lighting.physical_sky.map_or(0.0, |p| p.aerial.max(0.0)), 0.0, 0.0, 0.0],
            counts: [count as u32, lighting.soft_shadows as u32, cascade_count as u32, (self.post.is_active() && self.post.reflections > 0.0) as u32],
            points,
        };
        self.queue.write_buffer(&self.lights_buffer, 0, bytemuck::bytes_of(&lights));

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });

        // ---- shadow pass: one per cascade ----
        for (i, layer) in self.shadow_layers.iter().enumerate() {
            // A staggered cascade keeps last frame's map (and matrix).
            if i < cascade_count && !redraw[i] && lighting.shadows {
                continue;
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: layer,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let Some(batches) = pass_batches.get(i + 1) {
                pass.set_bind_group(0, &self.shadow_bind_group, &[(i as u64 * CASCADE_STRIDE) as u32]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                let mut current = None;
                for ((_, _, cutout, mesh), range) in batches {
                    if current != Some(*cutout) {
                        pass.set_pipeline(if *cutout { &self.shadow_cutout_pipeline } else { &self.shadow_pipeline });
                        current = Some(*cutout);
                    }
                    let m = &self.meshes[mesh.0 as usize];
                    pass.set_vertex_buffer(0, m.vertices.slice(..));
                    pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..m.index_count, 0, range.clone());
                }
            }
        }

        // ---- main pass (into the low-res target when post-processing) ----
        let post = self.post.is_active();
        if post {
            self.ensure_post_targets();
            let t = self.post_targets.as_ref().unwrap();
            let p = self.post;
            let mut data = [0.0f32; POST_UNIFORM_FLOATS];
            let head = [
                p.color_levels as f32,
                p.dither.clamp(0.0, 1.0),
                p.vignette.clamp(0.0, 1.0),
                p.scanlines.clamp(0.0, 1.0),
                t.size.0 as f32,
                t.size.1 as f32,
                self.size.0 as f32,
                self.size.1 as f32,
                p.palette as u32 as f32,
                0.0,
                0.0,
                0.0,
                p.exposure.max(0.0),
                p.contrast.max(0.0),
                p.saturation.max(0.0),
                p.grain.clamp(0.0, 1.0),
                p.bloom.max(0.0),
                p.bloom_threshold.clamp(0.0, 1.0),
                p.bloom_radius.clamp(0.0, 0.1),
                self.start.elapsed().as_secs_f32() % 1000.0,
                p.tint[0].max(0.0),
                p.tint[1].max(0.0),
                p.tint[2].max(0.0),
                0.0,
                p.ao.clamp(0.0, 1.0),
                p.ao_radius.max(0.01),
                p.ao_distance.max(0.1),
                lighting.fog_density.max(0.0),
                camera.position.x,
                camera.position.y,
                camera.position.z,
                0.0,
            ];
            data[..head.len()].copy_from_slice(&head);
            data[32..48].copy_from_slice(&view_proj.inverse().to_cols_array());
            data[48..64].copy_from_slice(&view_proj.to_cols_array());
            // Where the sun (or moon) is on screen, and how much of it shows.
            let toward = -lighting.sun_direction.normalize_or(Vec3::NEG_Y);
            let clip = view_proj * (camera.position + toward * 1000.0).extend(1.0);
            let (sun_uv, visible) = if clip.w > 0.0 {
                let ndc = clip.truncate() / clip.w;
                let uv = [ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5];
                let off = (uv[0] - 0.5).abs().max((uv[1] - 0.5).abs());
                let facing = toward.dot(camera.forward()).max(0.0);
                (uv, (1.0 - ((off - 0.5) / 0.6).clamp(0.0, 1.0)) * facing.sqrt() * (toward.y * 8.0 + 0.3).clamp(0.0, 1.0))
            } else {
                ([0.5, 0.5], 0.0)
            };
            let sc = lighting.sun_color * lighting.sun_intensity.min(4.0) / 3.0;
            data[64..80].copy_from_slice(&[
                sun_uv[0],
                sun_uv[1],
                p.sun_shafts.max(0.0),
                visible,
                sc.x,
                sc.y,
                sc.z,
                0.0,
                p.dof.clamp(0.0, 0.05),
                p.dof_focus,
                p.dof_range.max(0.05),
                p.chromatic.clamp(0.0, 1.0),
                p.reflections.clamp(0.0, 1.0),
                0.0,
                0.0,
                0.0,
            ]);
            self.queue.write_buffer(&self.post_uniform, 0, bytemuck::cast_slice(&data));
        } else {
            self.post_targets = None;
        }
        let mut stats = RenderStats { point_lights: count as u32, instances: batches.iter().map(|(_, r)| r.len() as u32).sum(), shadow_instances: pass_batches[1..].iter().flatten().map(|(_, r)| r.len() as u32).sum(), ..Default::default() };
        {
            let (scene_target, msaa_view, depth_view) = match &self.post_targets {
                Some(t) if post => (&t.color_view, t.msaa_view.as_ref(), &t.depth_view),
                _ => (target, self.msaa_view.as_ref(), &self.depth_view),
            };
            let (view, resolve_target) = match msaa_view {
                Some(msaa) => (msaa, Some(scene_target)),
                None => (scene_target, None),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: if resolve_target.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    // Kept for the ambient occlusion in the post pass.
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: if post && (self.post.ao > 0.0 || self.post.sun_shafts > 0.0 || self.post.dof > 0.0 || self.post.reflections > 0.0) { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.main_bind_group, &[]);
            pass.set_pipeline(&self.main_pipeline);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for ((aura, _, _, mesh), range) in batches {
                if *aura {
                    continue;
                }
                let m = &self.meshes[mesh.0 as usize];
                pass.set_vertex_buffer(0, m.vertices.slice(..));
                pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..m.index_count, 0, range.clone());
                stats.draw_calls += 1;
                stats.triangles += (m.index_count / 3) as u64 * range.len() as u64;
            }
            // Sky last: only fills pixels still at the far plane.
            pass.set_pipeline(&self.sky_pipeline);
            pass.draw(0..3, 0..1);
            stats.draw_calls += 1;

            // Auras over everything.
            if batches.iter().any(|((aura, _, _, _), _)| *aura) {
                pass.set_pipeline(&self.aura_pipeline);
                for ((aura, _, _, mesh), range) in batches {
                    if !*aura {
                        continue;
                    }
                    let m = &self.meshes[mesh.0 as usize];
                    pass.set_vertex_buffer(0, m.vertices.slice(..));
                    pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..m.index_count, 0, range.clone());
                    stats.draw_calls += 1;
                }
            }

            if ui_count > 0 && !post {
                pass.set_pipeline(&self.ui_pipeline);
                pass.set_bind_group(0, &self.ui_bind_group, &[]);
                pass.set_vertex_buffer(0, self.ui_buffer.slice(..));
                pass.draw(0..ui_count as u32, 0..1);
                stats.draw_calls += 1;
            }
        }

        // ---- post pass: upscale + retro effects, then the UI at full resolution ----
        if let (true, Some(t)) = (post, &self.post_targets) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.post_pipeline);
            pass.set_bind_group(0, &t.bind_group, &[]);
            pass.draw(0..3, 0..1);
            stats.draw_calls += 1;
            if ui_count > 0 {
                pass.set_pipeline(&self.ui_post_pipeline);
                pass.set_bind_group(0, &self.ui_bind_group, &[]);
                pass.set_vertex_buffer(0, self.ui_buffer.slice(..));
                pass.draw(0..ui_count as u32, 0..1);
                stats.draw_calls += 1;
            }
        }

        self.queue.submit([encoder.finish()]);
        self.stats = stats;
    }

    /// Render offscreen at the renderer's current size and read back the pixels.
    pub fn render_to_image(&mut self, world: &World, camera: &Camera, lighting: &Lighting) -> image::RgbaImage {
        self.render_to_image_with_ui(world, camera, lighting, None)
    }

    /// Like [`Renderer::render_to_image`], with a 2D overlay.
    pub fn render_to_image_with_ui(
        &mut self,
        world: &World,
        camera: &Camera,
        lighting: &Lighting,
        ui: Option<&Ui>,
    ) -> image::RgbaImage {
        let (width, height) = self.size;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.render_frame(world, camera, lighting, ui, &texture.create_view(&Default::default()));

        let unpadded = width * 4;
        let padded = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);

        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv().expect("map callback dropped").expect("failed to map readback buffer");

        let data = slice.get_mapped_range();
        let bgra = matches!(self.color_format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut pixels = Vec::with_capacity((unpadded * height) as usize);
        for row in data.chunks(padded as usize) {
            for px in row[..unpadded as usize].chunks_exact(4) {
                if bgra {
                    pixels.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                } else {
                    pixels.extend_from_slice(px);
                }
            }
        }
        drop(data);
        buffer.unmap();
        image::RgbaImage::from_raw(width, height, pixels).expect("pixel buffer size mismatch")
    }
}
