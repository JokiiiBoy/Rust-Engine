//! # rust_engine
//!
//! A small, modular 3D game engine.
//!
//! * **Rendering** – wgpu forward renderer with physically based shading,
//!   shadow-mapped directional light, point lights, MSAA, ACES tonemapping
//!   and a procedural sky. Works on Vulkan, Metal, DX12 and GL.
//! * **ECS** – entities and components via [`hecs`].
//! * **Physics** – fixed-timestep rigid bodies with sphere and box colliders,
//!   impulse-based collision response, friction and raycasts.
//! * **Input / Time / Camera** – keyboard & mouse state, frame timing,
//!   perspective camera with a fly-camera controller.
//! * **Collision** – Quake-style convex brushes with swept-box traces, the
//!   basis for FPS character controllers.
//! * **UI / Audio / Networking** – 2D overlay with bitmap text, panned 3D
//!   sound playback, and serde-over-UDP messaging with lag simulation.
//! * **Headless rendering** – render a scene straight to an image (tests,
//!   screenshots, CI).
//!
//! Implement [`Game`] and hand it to [`run`]:
//!
//! ```no_run
//! use rust_engine::prelude::*;
//!
//! struct MyGame;
//! impl Game for MyGame {
//!     fn init(&mut self, ctx: &mut Context) {
//!         let cube = ctx.renderer.add_mesh(&Mesh::cube());
//!         ctx.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0),
//!                          MeshRenderer::new(cube, Material::color(0.8, 0.2, 0.2))));
//!         ctx.camera.position = Vec3::new(0.0, 2.0, 5.0);
//!         ctx.camera.look_at(Vec3::ZERO);
//!     }
//!     fn update(&mut self, _ctx: &mut Context) {}
//! }
//!
//! fn main() -> anyhow::Result<()> {
//!     rust_engine::run(EngineConfig::default(), MyGame)
//! }
//! ```

pub mod app;
pub mod audio;
pub mod camera;
pub mod collision;
pub mod components;
pub mod input;
pub mod mesh;
pub mod net;
pub mod physics;
pub mod renderer;
pub mod sdf;
pub mod time;
pub mod transform;
pub mod ui;

pub use app::{run, Context, EngineConfig, Game};

pub use glam;
pub use bincode;
pub use hecs;
pub use serde;
pub use winit;

/// Everything you usually need, in one import.
pub mod prelude {
    pub use crate::app::{run, Context, EngineConfig, Game};
    pub use crate::audio::{Audio, Sound};
    pub use crate::collision::{Axis, Brush, CollisionWorld, Plane, RaySegment, Trace};
    pub use crate::ui::{FontId, ImageId, Ui};
    pub use crate::camera::{Camera, FlyCamera};
    pub use crate::components::{Detail, Lighting, Material, MeshRenderer, PhysicalSky, PointLight, TextureMapping};
    pub use crate::sdf::{Sculpt, Shape};
    pub use crate::input::{Input, KeyCode, MouseButton};
    pub use crate::mesh::{srgb, Mesh, Vertex};
    pub use crate::physics::{BodyType, Collider, Physics, RayHit, RigidBody};
    pub use crate::renderer::{MeshHandle, PostSettings, Renderer, RendererConfig, TextureHandle};
    pub use crate::time::Time;
    pub use crate::transform::Transform;
    pub use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
    pub use hecs::{Entity, World};
}
