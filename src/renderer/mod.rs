//! wgpu forward renderer.

use crate::camera::Camera;
use crate::components::{Lighting, MeshRenderer, PointLight};
use crate::mesh::{Mesh, Vertex};
use crate::transform::Transform;
use crate::ui::{Ui, UiVertex};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use hecs::World;
use wgpu::util::DeviceExt;

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const SHADOW_MAP_SIZE: u32 = 2048;
pub const MAX_POINT_LIGHTS: usize = 16;

/// Handle to a mesh uploaded with [`Renderer::add_mesh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshHandle(pub(crate) u32);

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceRaw {
    model: [[f32; 4]; 4],
    normal: [[f32; 3]; 3],
    color: [f32; 4],
    material: [f32; 4],
    extra: [f32; 4],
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
    light_view_proj: [[f32; 4]; 4],
    sun_direction: [f32; 4],
    sun_color: [f32; 4],
    ambient_sky: [f32; 4],
    ambient_ground: [f32; 4],
    sky_zenith: [f32; 4],
    sky_horizon: [f32; 4],
    counts: [u32; 4],
    points: [PointLightRaw; MAX_POINT_LIGHTS],
}

/// Per-frame statistics.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderStats {
    pub draw_calls: u32,
    pub instances: u32,
    pub triangles: u64,
    pub point_lights: u32,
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
    sky_pipeline: wgpu::RenderPipeline,
    shadow_view: wgpu::TextureView,

    depth_view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,

    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    scratch: Vec<((bool, MeshHandle), InstanceRaw)>,

    ui_pipeline: wgpu::RenderPipeline,
    ui_bind_group: wgpu::BindGroup,
    ui_globals: wgpu::Buffer,
    ui_buffer: wgpu::Buffer,
    ui_capacity: usize,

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
        let color_ok = adapter.get_texture_format_features(color_format).flags.sample_count_supported(4);
        let depth_ok = adapter.get_texture_format_features(DEPTH_FORMAT).flags.sample_count_supported(4);
        let sample_count = if color_ok && depth_ok { 4 } else { 1 };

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

        let shadow_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow map"),
                size: wgpu::Extent3d { width: SHADOW_MAP_SIZE, height: SHADOW_MAP_SIZE, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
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
                        view_dimension: wgpu::TextureViewDimension::D2,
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
            ],
        });
        // The shadow pass only reads the lights uniform; the shadow map itself
        // is its render target, so it must not be bound.
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow layout"),
            entries: &[uniform_entry(1, wgpu::ShaderStages::VERTEX)],
        });

        let main_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("main bind group"),
            layout: &main_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: camera_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: lights_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&shadow_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&shadow_sampler) },
            ],
        });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow bind group"),
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry { binding: 1, resource: lights_buffer.as_entire_binding() }],
        });

        let vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 13 => Float32x4];
        let instance_attrs = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
            7 => Float32x3, 8 => Float32x3, 9 => Float32x3,
            10 => Float32x4, 11 => Float32x4, 12 => Float32x4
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
        let ui_globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui globals"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ui_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ui layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX),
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
            ],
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
            ],
        });
        let ui_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        let ui_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ui pipeline"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ui pipeline layout"),
                bind_group_layouts: &[&ui_layout],
                push_constant_ranges: &[],
            })),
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
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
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
        });
        let ui_capacity = 6 * 1024;
        let ui_buffer = Self::create_ui_buffer(&device, ui_capacity);

        let instance_capacity = 1024;
        let instance_buffer = Self::create_instance_buffer(&device, instance_capacity);
        let (depth_view, msaa_view) = Self::create_targets(&device, color_format, sample_count, width, height);

        Self {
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
            sky_pipeline,
            shadow_view,
            depth_view,
            msaa_view,
            instance_buffer,
            instance_capacity,
            scratch: Vec::new(),
            ui_pipeline,
            ui_bind_group,
            ui_globals,
            ui_buffer,
            ui_capacity,
            stats: RenderStats::default(),
        }
    }

    /// Create a renderer with no window, for offscreen rendering via
    /// [`Renderer::render_to_image`].
    pub fn new_headless(width: u32, height: u32) -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| anyhow::anyhow!("no GPU adapter available"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None))?;
        Ok(Self::new(&adapter, device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, width, height))
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instance buffer"),
            size: (capacity * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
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
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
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
        self.meshes.push(GpuMesh { vertices, indices, index_count: mesh.indices.len() as u32 });
        MeshHandle(self.meshes.len() as u32 - 1)
    }

    fn light_view_proj(camera: &Camera, lighting: &Lighting) -> Mat4 {
        let dir = lighting.sun_direction.normalize_or(Vec3::NEG_Y);
        let extent = lighting.shadow_extent.max(1.0);
        let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        // Center the shadow area in front of the camera, snapped to whole
        // shadow-map texels so shadows don't shimmer while moving.
        let center = camera.position + camera.forward() * extent * 0.5;
        let basis = Mat4::look_to_rh(Vec3::ZERO, dir, up);
        let texel = 2.0 * extent / SHADOW_MAP_SIZE as f32;
        let mut ls = basis.transform_point3(center);
        ls.x = (ls.x / texel).round() * texel;
        ls.y = (ls.y / texel).round() * texel;
        let center = basis.inverse().transform_point3(ls);
        let view = Mat4::look_to_rh(center - dir * extent * 2.0, dir, up);
        let proj = Mat4::orthographic_rh(-extent, extent, -extent, extent, 0.0, extent * 4.0);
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
        for (_, (t, r)) in world.query::<(&Transform, &MeshRenderer)>().iter() {
            if !r.visible || r.mesh.0 as usize >= self.meshes.len() {
                continue;
            }
            let m = &r.material;
            self.scratch.push((
                (!r.cast_shadows, r.mesh),
                InstanceRaw {
                    model: t.matrix().to_cols_array_2d(),
                    normal: t.normal_matrix().to_cols_array_2d(),
                    color: m.base_color.into(),
                    material: [m.roughness, m.metallic, m.emissive, m.unlit as u32 as f32],
                    extra: [m.grid, m.grid_size, 0.0, 0.0],
                },
            ));
        }
        self.scratch.sort_unstable_by_key(|(key, _)| *key);

        if self.scratch.len() > self.instance_capacity {
            self.instance_capacity = self.scratch.len().next_power_of_two();
            self.instance_buffer = Self::create_instance_buffer(&self.device, self.instance_capacity);
        }
        let raw: Vec<InstanceRaw> = self.scratch.iter().map(|(_, i)| *i).collect();
        if !raw.is_empty() {
            self.queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&raw));
        }
        // Batches of (no_shadow, mesh); shadow casters sort first.
        let mut batches: Vec<((bool, MeshHandle), std::ops::Range<u32>)> = Vec::new();
        for (i, (key, _)) in self.scratch.iter().enumerate() {
            match batches.last_mut() {
                Some((k, range)) if k == key => range.end = i as u32 + 1,
                _ => batches.push((*key, i as u32..i as u32 + 1)),
            }
        }

        // UI vertices
        let ui_count = ui.map_or(0, |u| u.vertices.len());
        if let Some(ui) = ui.filter(|u| !u.vertices.is_empty()) {
            if ui_count > self.ui_capacity {
                self.ui_capacity = ui_count.next_power_of_two();
                self.ui_buffer = Self::create_ui_buffer(&self.device, self.ui_capacity);
            }
            self.queue.write_buffer(&self.ui_buffer, 0, bytemuck::cast_slice(&ui.vertices));
            let globals = [self.size.0 as f32, self.size.1 as f32, 0.0, 0.0];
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
        for (_, (t, l)) in world.query::<(&Transform, &PointLight)>().iter() {
            if count == MAX_POINT_LIGHTS {
                break;
            }
            points[count] = PointLightRaw {
                position: t.translation.extend(l.range.max(0.01)).into(),
                color: (l.color * l.intensity).extend(1.0).into(),
            };
            count += 1;
        }
        let lights = LightsUniform {
            light_view_proj: Self::light_view_proj(camera, lighting).to_cols_array_2d(),
            sun_direction: lighting.sun_direction.normalize_or(Vec3::NEG_Y).extend(lighting.shadows as u32 as f32).into(),
            sun_color: (lighting.sun_color * lighting.sun_intensity).extend(1.0).into(),
            ambient_sky: lighting.ambient_sky.extend(lighting.ambient_intensity).into(),
            ambient_ground: lighting.ambient_ground.extend(1.0).into(),
            sky_zenith: lighting.sky_zenith.extend(1.0).into(),
            sky_horizon: lighting.sky_horizon.extend(1.0).into(),
            counts: [count as u32, 0, 0, 0],
            points,
        };
        self.queue.write_buffer(&self.lights_buffer, 0, bytemuck::bytes_of(&lights));

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });

        // ---- shadow pass ----
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if lighting.shadows {
                pass.set_pipeline(&self.shadow_pipeline);
                pass.set_bind_group(0, &self.shadow_bind_group, &[]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for ((no_shadow, mesh), range) in &batches {
                    if *no_shadow {
                        continue;
                    }
                    let m = &self.meshes[mesh.0 as usize];
                    pass.set_vertex_buffer(0, m.vertices.slice(..));
                    pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..m.index_count, 0, range.clone());
                }
            }
        }

        // ---- main pass ----
        let mut stats = RenderStats { point_lights: count as u32, instances: raw.len() as u32, ..Default::default() };
        {
            let (view, resolve_target) = match &self.msaa_view {
                Some(msaa) => (msaa, Some(target)),
                None => (target, None),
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
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.main_bind_group, &[]);
            pass.set_pipeline(&self.main_pipeline);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for ((_, mesh), range) in &batches {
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

            if ui_count > 0 {
                pass.set_pipeline(&self.ui_pipeline);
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
