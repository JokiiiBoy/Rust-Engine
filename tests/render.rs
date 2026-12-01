//! GPU integration test. Skips (passes) when no adapter is available.

use rust_engine::prelude::*;

#[test]
fn renders_lit_cube_over_sky() {
    let mut renderer = match Renderer::new_headless(160, 120) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("skipping: {e}");
            return;
        }
    };
    let cube = renderer.add_mesh(&Mesh::cube());
    let mut world = World::new();
    world.spawn((Transform::IDENTITY, MeshRenderer::new(cube, Material::color(1.0, 0.0, 0.0).unlit())));

    let mut camera = Camera { position: Vec3::new(0.0, 0.0, 3.0), ..Default::default() };
    camera.look_at(Vec3::ZERO);
    let img = renderer.render_to_image(&world, &camera, &Lighting::default());
    assert_eq!(img.dimensions(), (160, 120));

    let center = img.get_pixel(80, 60).0;
    assert!(center[0] > 240 && center[1] < 10 && center[2] < 10, "center = {center:?}");

    let corner = img.get_pixel(2, 2).0; // sky: bluish, bright
    assert!(corner[2] > corner[0] && corner[2] > 100, "corner = {corner:?}");

    let stats = renderer.stats();
    assert_eq!(stats.instances, 1);
    assert_eq!(stats.triangles, 12);
}

#[test]
fn vertex_colors_tint_the_material() {
    let Ok(mut renderer) = Renderer::new_headless(64, 64) else { return };
    let mut mesh = Mesh::default();
    mesh.add_box(Vec3::ZERO, Vec3::ONE, Quat::IDENTITY, Vec4::new(0.0, 1.0, 0.0, 1.0));
    let handle = renderer.add_mesh(&mesh);
    let mut world = World::new();
    world.spawn((Transform::IDENTITY, MeshRenderer::new(handle, Material::color(1.0, 1.0, 1.0).unlit())));
    let mut camera = Camera { position: Vec3::new(0.0, 0.0, 3.0), ..Default::default() };
    camera.look_at(Vec3::ZERO);
    let px = renderer.render_to_image(&world, &camera, &Lighting::default()).get_pixel(32, 32).0;
    assert!(px[1] > 240 && px[0] < 10 && px[2] < 10, "{px:?}");
}
