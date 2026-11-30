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
pub mod camera;
pub mod components;
pub mod input;
pub mod mesh;
pub mod physics;
pub mod renderer;
pub mod time;
pub mod transform;

pub use app::{run, Context, EngineConfig, Game};

pub use glam;
pub use hecs;
pub use winit;

/// Everything you usually need, in one import.
pub mod prelude {
    pub use crate::app::{run, Context, EngineConfig, Game};
    pub use crate::camera::{Camera, FlyCamera};
    pub use crate::components::{Lighting, Material, MeshRenderer, PointLight};
    pub use crate::input::{Input, KeyCode, MouseButton};
    pub use crate::mesh::{Mesh, Vertex};
    pub use crate::physics::{BodyType, Collider, Physics, RayHit, RigidBody};
    pub use crate::renderer::{MeshHandle, Renderer};
    pub use crate::time::Time;
    pub use crate::transform::Transform;
    pub use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
    pub use hecs::{Entity, World};
}
