//! Render the demo scene without a window and save it as a PNG.
//!
//! cargo run --example screenshot -- [output.png] [seconds-of-physics]

mod common;
use common::*;
use rust_engine::prelude::*;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "screenshot.png".into());
    let seconds: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.2);

    let mut renderer = Renderer::new_headless(1280, 720)?;
    let meshes = load_meshes(&mut renderer);
    let mut world = World::new();
    build_scene(&mut world, &meshes, 7);

    let mut physics = Physics::default();
    let dt = 1.0 / 60.0;
    for frame in 0..(seconds / dt) as u32 {
        physics.update(&mut world, dt);
        animate_lights(&mut world, frame as f32 * dt);
    }

    let mut camera = Camera { position: Vec3::new(12.0, 8.0, 19.0), ..Default::default() };
    camera.look_at(Vec3::new(0.0, 1.0, 0.0));

    let start = std::time::Instant::now();
    let image = renderer.render_to_image(&world, &camera, &Lighting::default());
    let s = renderer.stats();
    println!(
        "rendered {} instances, {} draw calls, {} triangles, {} point lights, {}x MSAA in {:?}",
        s.instances,
        s.draw_calls,
        s.triangles,
        s.point_lights,
        renderer.sample_count(),
        start.elapsed()
    );
    image.save(&out)?;
    println!("saved {out}");
    Ok(())
}
