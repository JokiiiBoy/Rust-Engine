# Rust Engine

A small, modular 3D game engine written in Rust.

![Demo scene](docs/screenshot.png)

## Features

| Area | What you get |
|---|---|
| **Rendering** | [wgpu](https://wgpu.rs) forward renderer (Vulkan / Metal / DX12 / GL). Metallic-roughness PBR (GGX), directional sun with 2048² PCF shadow map (texel-snapped, so no shimmering), up to 16 point lights, hemispheric ambient + sky reflections, 4× MSAA, ACES tonemapping, procedural sky with sun disc. Automatic GPU instancing: one draw call per mesh. |
| **ECS** | Entities & components via [hecs](https://github.com/Ralith/hecs). Any Rust struct can be a component. |
| **Physics** | Fixed 120 Hz timestep, sphere and box colliders, sort-and-sweep broadphase, sequential-impulse solver with restitution and friction, positional correction (stable stacks), raycasts, contact reporting. Dynamic, static and kinematic bodies. |
| **Meshes** | Cube, sphere, cylinder and plane primitives, plus Wavefront OBJ loading (normals generated if missing). |
| **Camera / Input / Time** | Perspective camera, WASD + mouse fly-camera, screen-to-world rays, keyboard & mouse state (`down` / `pressed` / `released`), frame timing and FPS. |
| **Headless** | `Renderer::new_headless` + `render_to_image` render to a PNG with no window, for tests, CI and thumbnails. |

## Quick start

```bash
cargo run --release --example demo         # interactive demo
cargo run --release --example screenshot   # renders screenshot.png headlessly
cargo test                                 # unit + GPU integration tests
```

**Demo controls:** hold right mouse + move to look · WASD fly · Space/E up · Q/Ctrl down · Shift sprint · scroll changes speed · **left click** shoots a ball · **F** drops a crate where you look · **R** resets · **P** pauses physics · **L** toggles shadows · **Esc** quits.

On Linux you need the usual windowing libs (`libxkbcommon-x11`, plus X11 or Wayland) and a Vulkan or GL driver.

## Writing a game

```rust
use rust_engine::prelude::*;

struct MyGame { fly: FlyCamera }

impl Game for MyGame {
    fn init(&mut self, ctx: &mut Context) {
        let cube = ctx.renderer.add_mesh(&Mesh::cube());
        let ball = ctx.renderer.add_mesh(&Mesh::sphere(32, 16));

        // Static floor: a scaled cube with a collider and no rigid body.
        ctx.world.spawn((
            Transform::from_xyz(0.0, -0.5, 0.0).with_scale(Vec3::new(20.0, 1.0, 20.0)),
            MeshRenderer::new(cube, Material::color(0.6, 0.6, 0.6)),
            Collider::cube(),
        ));
        // A bouncy ball.
        ctx.world.spawn((
            Transform::from_xyz(0.0, 5.0, 0.0),
            MeshRenderer::new(ball, Material::color(0.9, 0.2, 0.2).with_roughness(0.3)),
            Collider::sphere(),
            RigidBody::dynamic(1.0).with_restitution(0.7),
        ));
        // A light.
        ctx.world.spawn((Transform::from_xyz(2.0, 3.0, 2.0), PointLight::default()));

        ctx.camera.position = Vec3::new(0.0, 3.0, 8.0);
        ctx.camera.look_at(Vec3::ZERO);
    }

    fn update(&mut self, ctx: &mut Context) {
        let looking = self.fly.update(&mut ctx.camera, &ctx.input, ctx.time.delta());
        ctx.set_cursor_grabbed(looking);
        if ctx.input.key_pressed(KeyCode::Escape) {
            ctx.exit();
        }
    }
}

fn main() -> anyhow::Result<()> {
    rust_engine::run(EngineConfig::default(), MyGame { fly: FlyCamera::default() })
}
```

Each frame the engine: ticks `Time` → calls `Game::update` → steps `Physics` → renders every entity with a `Transform` + `MeshRenderer` → clears per-frame input.

## Architecture

```
src/
├── app.rs          winit event loop, Game trait, Context, window/surface management
├── renderer/
│   ├── mod.rs      wgpu device, pipelines, instancing, shadow + main + sky passes, readback
│   └── shader.wgsl PBR, shadows, point lights, sky, tonemapping
├── physics.rs      rigid bodies, colliders, broadphase, impulse solver, raycasts
├── mesh.rs         Vertex/Mesh, primitives, OBJ loading, normal generation
├── components.rs   MeshRenderer, Material, PointLight, Lighting
├── camera.rs       Camera, FlyCamera controller
├── transform.rs    Transform (translation / rotation / scale)
├── input.rs        keyboard & mouse state
└── time.rs         delta time, elapsed, FPS
```

Built-in primitives are unit sized (cube spans ±0.5, sphere radius 0.5), matching the default `Collider::cube()` / `Collider::sphere()`. Colliders scale with the entity's `Transform::scale`.

## Current limitations

- Box colliders are axis-aligned (rotation is ignored) and bodies don't rotate from collisions.
- Opaque geometry only (no transparency), no textures yet, a single shadow-casting light.
- No audio or UI/text rendering.

Natural next steps: textures and glTF loading, oriented-box collision with angular dynamics, cascaded shadow maps, an egui debug overlay, and audio.

## License

MIT
