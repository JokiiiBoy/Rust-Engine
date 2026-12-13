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

/// 2x2 checker texture: red/blue.
fn checker() -> Vec<u8> {
    let mut px = Vec::new();
    for y in 0..2 {
        for x in 0..2 {
            px.extend_from_slice(if (x + y) % 2 == 0 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
    }
    px
}

#[test]
fn textures_map_by_uv_and_world_position() {
    let config = RendererConfig { pixel_art_textures: true, msaa: false, texture_size: 8, ..Default::default() };
    let Ok(mut renderer) = Renderer::new_headless_with_config(64, 64, config) else { return };
    let tex = renderer.add_texture(&checker(), 2, 2).unwrap();
    let plane = renderer.add_mesh(&Mesh::plane(2.0));
    let mut world = World::new();
    // World-projected: 1 m tiles, so a 2 m plane shows 2x2 checker cells.
    world.spawn((Transform::IDENTITY, MeshRenderer::new(plane, Material::color(1.0, 1.0, 1.0).unlit().with_world_texture(tex, 2.0))));
    let mut camera = Camera { position: Vec3::new(0.0, 2.0, 0.0001), ..Default::default() };
    camera.look_at(Vec3::ZERO);
    let img = renderer.render_to_image(&world, &camera, &Lighting::default());
    let a = img.get_pixel(24, 24).0;
    let b = img.get_pixel(40, 24).0;
    assert!(a != b, "expected two different checker cells, got {a:?} and {b:?}");
    for p in [a, b] {
        assert!((p[0] > 200 && p[2] < 50) || (p[2] > 200 && p[0] < 50), "{p:?}");
    }
}

#[test]
fn post_processing_pixelates_and_quantizes() {
    let Ok(mut renderer) = Renderer::new_headless(128, 96) else { return };
    let sphere = renderer.add_mesh(&Mesh::sphere(24, 12));
    let mut world = World::new();
    world.spawn((Transform::IDENTITY, MeshRenderer::new(sphere, Material::color(0.8, 0.5, 0.3))));
    let mut camera = Camera { position: Vec3::new(0.0, 0.5, 2.0), ..Default::default() };
    camera.look_at(Vec3::ZERO);
    let smooth = renderer.render_to_image(&world, &camera, &Lighting::default());
    renderer.post = PostSettings { pixel_size: 4, color_levels: 8, dither: 1.0, ..Default::default() };
    let retro = renderer.render_to_image(&world, &camera, &Lighting::default());
    let distinct = |img: &image::RgbaImage| {
        let mut set = std::collections::HashSet::new();
        for p in img.pixels() {
            set.insert(p.0);
        }
        set.len()
    };
    assert!(distinct(&retro) < distinct(&smooth) / 2, "{} vs {}", distinct(&retro), distinct(&smooth));
    // Chunky pixels: each 4x4 block is a single color.
    for by in 0..24 {
        for bx in 0..32 {
            let c = retro.get_pixel(bx * 4, by * 4).0;
            assert_eq!(c, retro.get_pixel(bx * 4 + 3, by * 4 + 3).0, "block {bx},{by} not uniform");
        }
    }
}

#[test]
fn fog_tints_distant_geometry() {
    let Ok(mut renderer) = Renderer::new_headless(32, 32) else { return };
    let cube = renderer.add_mesh(&Mesh::cube());
    let mut world = World::new();
    world.spawn((Transform::from_xyz(0.0, 0.0, -40.0).with_uniform_scale(10.0), MeshRenderer::new(cube, Material::color(0.0, 0.0, 0.0).unlit())));
    let camera = Camera::default();
    let fog = Lighting { fog_color: Vec3::new(1.0, 0.0, 1.0), fog_density: 0.05, ..Default::default() };
    let px = renderer.render_to_image(&world, &camera, &fog).get_pixel(16, 16).0;
    assert!(px[0] > 150 && px[2] > 150 && px[1] < 60, "{px:?}");
}

#[test]
fn palette_mode_only_outputs_palette_colors() {
    let Ok(mut renderer) = Renderer::new_headless(96, 64) else { return };
    let sphere = renderer.add_mesh(&Mesh::sphere(24, 12));
    let mut world = World::new();
    world.spawn((Transform::IDENTITY, MeshRenderer::new(sphere, Material::color(0.8, 0.5, 0.3))));
    let mut camera = Camera { position: Vec3::new(0.0, 0.5, 2.0), ..Default::default() };
    camera.look_at(Vec3::ZERO);
    let palette: Vec<[u8; 3]> = vec![[0, 0, 0], [255, 255, 255], [200, 100, 50], [90, 120, 200], [40, 30, 20]];
    renderer.set_palette(&palette);
    renderer.post = PostSettings { palette: true, ..Default::default() };
    let img = renderer.render_to_image(&world, &camera, &Lighting::default());
    for p in img.pixels() {
        let c = [p.0[0], p.0[1], p.0[2]];
        // Allow +-2 for sRGB round trips.
        assert!(palette.iter().any(|q| (0..3).all(|i| (q[i] as i32 - c[i] as i32).abs() <= 2)), "{c:?} not in palette");
    }
}

#[test]
fn textured_sky_draws_clouds() {
    let Ok(mut renderer) = Renderer::new_headless(32, 32) else { return };
    let red = [255u8, 0, 0, 255].repeat(16);
    let tex = renderer.add_texture(&red, 4, 4).unwrap();
    let world = World::new();
    let camera = Camera { pitch: 0.6, ..Default::default() };
    let sky = Lighting { sky_texture: Some(tex), ..Default::default() };
    let px = renderer.render_to_image(&world, &camera, &sky).get_pixel(16, 8).0;
    assert!(px[0] > 120 && px[1] < 40 && px[2] < 40, "{px:?}");
}

#[test]
fn bloom_glows_around_bright_objects_and_grading_desaturates() {
    let Ok(mut renderer) = Renderer::new_headless(96, 96) else { return };
    let cube = renderer.add_mesh(&Mesh::cube());
    let mut world = World::new();
    world.spawn((Transform::from_xyz(0.0, 0.0, 0.0).with_uniform_scale(0.3), MeshRenderer::new(cube, Material::color(1.0, 1.0, 1.0).unlit())));
    let mut camera = Camera { position: Vec3::new(0.0, 0.0, 3.0), ..Default::default() };
    camera.look_at(Vec3::ZERO);
    // Black sky so only the cube is bright.
    let dark = Lighting { sky_zenith: Vec3::ZERO, sky_horizon: Vec3::ZERO, fog_density: 0.0, ..Default::default() };
    let plain = renderer.render_to_image(&world, &camera, &dark);
    renderer.post = PostSettings { bloom: 1.5, bloom_threshold: 0.5, bloom_radius: 0.08, ..Default::default() };
    let glow = renderer.render_to_image(&world, &camera, &dark);
    // Just outside the cube's edge: dark without bloom, lit with it.
    let edge = (48 + 7, 48);
    let a = plain.get_pixel(edge.0, edge.1).0;
    let b = glow.get_pixel(edge.0, edge.1).0;
    assert!(b[0] > a[0] + 10, "bloom spreads light: {a:?} -> {b:?}");

    // Saturation 0: a red cube comes out grey.
    let mut world = World::new();
    world.spawn((Transform::IDENTITY, MeshRenderer::new(cube, Material::color(1.0, 0.0, 0.0).unlit())));
    renderer.post = PostSettings { saturation: 0.0, ..Default::default() };
    let p = renderer.render_to_image(&world, &camera, &dark).get_pixel(48, 48).0;
    assert!((p[0] as i32 - p[1] as i32).abs() < 4 && (p[1] as i32 - p[2] as i32).abs() < 4, "grey: {p:?}");
}

#[test]
fn point_lights_glow_through_the_fog() {
    let Ok(mut renderer) = Renderer::new_headless(48, 48) else { return };
    let cube = renderer.add_mesh(&Mesh::cube());
    let mut world = World::new();
    // A black backdrop with a lamp hanging between it and the camera.
    world.spawn((Transform::from_xyz(0.0, 0.0, -30.0).with_uniform_scale(40.0), MeshRenderer::new(cube, Material::color(0.0, 0.0, 0.0).unlit())));
    world.spawn((Transform::from_xyz(0.0, 0.0, -6.0), PointLight { color: Vec3::new(1.0, 0.5, 0.1), intensity: 20.0, range: 12.0 }));
    let camera = Camera::default();
    let clear = Lighting { light_scatter: 0.0, ..Default::default() };
    let hazy = Lighting { light_scatter: 0.08, ..Default::default() };
    let before = renderer.render_to_image(&world, &camera, &clear).get_pixel(24, 24).0;
    let after = renderer.render_to_image(&world, &camera, &hazy).get_pixel(24, 24).0;
    assert!(before[0] < 10, "{before:?}");
    assert!(after[0] > 120 && after[0] > after[2] + 60, "{after:?}");
    // The halo fades with the distance from the lamp on screen.
    let edge = renderer.render_to_image(&world, &camera, &hazy).get_pixel(2, 2).0;
    assert!(edge[0] + 40 < after[0], "{edge:?} vs {after:?}");
}

#[test]
fn ground_mist_is_thick_low_and_thin_high() {
    let Ok(mut renderer) = Renderer::new_headless(32, 64) else { return };
    let cube = renderer.add_mesh(&Mesh::cube());
    let mut world = World::new();
    // A tall black wall 20 m away; the mist sits on y = 0.
    world.spawn((Transform::from_xyz(0.0, 0.0, -20.0).with_scale(Vec3::new(40.0, 60.0, 1.0)), MeshRenderer::new(cube, Material::color(0.0, 0.0, 0.0).unlit())));
    let camera = Camera { position: Vec3::new(0.0, 0.5, 0.0), ..Default::default() };
    let mist = Lighting { fog_color: Vec3::new(1.0, 1.0, 1.0), mist_density: 0.4, mist_height: 1.0, mist_base: 0.0, ..Default::default() };
    let img = renderer.render_to_image(&world, &camera, &mist);
    let low = img.get_pixel(16, 60).0;
    let high = img.get_pixel(16, 4).0;
    assert!(low[0] > 120, "{low:?}");
    assert!(high[0] + 60 < low[0], "{high:?} vs {low:?}");
}

fn crease_scene(renderer: &mut Renderer) -> (World, Camera) {
    let cube = renderer.add_mesh(&Mesh::cube());
    let mut world = World::new();
    let white = Material::color(0.8, 0.8, 0.8);
    world.spawn((Transform::from_xyz(0.0, -0.5, 0.0).with_scale(Vec3::new(20.0, 1.0, 20.0)), MeshRenderer::new(cube, white)));
    world.spawn((Transform::from_xyz(0.0, 0.0, -3.0).with_scale(Vec3::new(20.0, 6.0, 1.0)), MeshRenderer::new(cube, white)));
    let mut camera = Camera { position: Vec3::new(0.0, 1.5, 2.0), ..Default::default() };
    camera.look_at(Vec3::new(0.0, 0.0, -2.5));
    (world, camera)
}

fn crease_brightness(msaa: bool, ao: f32) -> Option<(f32, f32)> {
    let config = RendererConfig { msaa, ..Default::default() };
    let mut renderer = Renderer::new_headless_with_config(64, 64, config).ok()?;
    let (world, camera) = crease_scene(&mut renderer);
    // Grading forces the post pass on, so both renders go through it.
    renderer.post = PostSettings { ao, ao_radius: 0.8, exposure: 1.001, ..Default::default() };
    let lighting = Lighting { shadows: false, ..Default::default() };
    let img = renderer.render_to_image(&world, &camera, &lighting);
    let luma = |x: u32, y: u32| img.get_pixel(x, y).0[..3].iter().map(|&c| c as f32).sum::<f32>();
    // Find the crease: the row where the floor meets the wall, darkest with AO.
    let crease = (8..56).map(|y| luma(32, y)).fold(f32::MAX, f32::min);
    let open = luma(32, 60);
    Some((crease, open))
}

#[test]
fn ambient_occlusion_darkens_creases() {
    for msaa in [false, true] {
        let (Some((plain, plain_open)), Some((shaded, shaded_open))) = (crease_brightness(msaa, 0.0), crease_brightness(msaa, 1.0)) else { return };
        assert!(shaded + 30.0 < plain, "msaa {msaa}: crease {shaded} vs {plain}");
        // Open floor near the camera is left almost alone.
        assert!((shaded_open - plain_open).abs() < 25.0, "msaa {msaa}: open floor {shaded_open} vs {plain_open}");
    }
}

#[test]
fn detail_bumps_vary_the_shading_of_a_flat_wall() {
    let Ok(mut renderer) = Renderer::new_headless(64, 64) else { return };
    let cube = renderer.add_mesh(&Mesh::cube());
    let camera = Camera { position: Vec3::new(0.0, 0.0, 2.0), ..Default::default() };
    let lighting = Lighting { shadows: false, sun_direction: Vec3::new(-0.6, -0.3, -0.7).normalize(), ..Default::default() };
    let spread = |renderer: &mut Renderer, mat: Material| {
        let mut world = World::new();
        world.spawn((Transform::from_xyz(0.0, 0.0, -1.0).with_scale(Vec3::new(6.0, 6.0, 1.0)), MeshRenderer::new(cube, mat)));
        let img = renderer.render_to_image(&world, &camera, &lighting);
        let lum: Vec<f32> = img.pixels().map(|p| p.0[0] as f32).collect();
        let mean = lum.iter().sum::<f32>() / lum.len() as f32;
        (lum.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / lum.len() as f32).sqrt()
    };
    let flat = spread(&mut renderer, Material::color(0.7, 0.7, 0.7));
    let bumpy = spread(&mut renderer, Material::color(0.7, 0.7, 0.7).with_detail(Detail::Noise, 1.0, 2.0));
    assert!(bumpy > flat + 4.0, "flat {flat}, bumpy {bumpy}");
}

#[test]
fn sculpted_mesh_renders_with_a_triplanar_texture() {
    let Ok(mut renderer) = Renderer::new_headless(48, 48) else { return };
    let mut s = Sculpt::new();
    s.add(Shape::sphere(0.5), Vec4::ONE);
    s.add(Shape::sphere(0.3), Vec4::ONE).at(Vec3::new(0.0, 0.5, 0.0)).blend(0.2);
    let mesh = renderer.add_mesh(&s.mesh(0.03));
    let red = [255u8, 30, 30, 255].repeat(16);
    let tex = renderer.add_texture(&red, 4, 4).unwrap();
    let mut world = World::new();
    world.spawn((Transform::IDENTITY, MeshRenderer::new(mesh, Material::color(1.0, 1.0, 1.0).with_triplanar_texture(tex, 0.5).unlit())));
    let camera = Camera { position: Vec3::new(0.0, 0.2, 2.5), ..Default::default() };
    let px = renderer.render_to_image(&world, &camera, &Lighting::default()).get_pixel(24, 24).0;
    assert!(px[0] > 200 && px[1] < 80, "{px:?}");
}

#[test]
fn ttf_text_renders_smooth_pixels() {
    let Ok(mut renderer) = Renderer::new_headless(256, 64) else { return };
    let world = World::new();
    let camera = Camera::default();
    let mut ui = Ui::default();
    ui.set_size(Vec2::new(256.0, 64.0));
    ui.rect(0.0, 0.0, 256.0, 64.0, [0.0, 0.0, 0.0, 1.0]);
    ui.font = Some(ui.load_font(include_bytes!("assets/BarlowCondensed-Medium.ttf")).unwrap());
    ui.text(8.0, 8.0, 40.0, [1.0, 1.0, 1.0, 1.0], "ZONE 47");
    let px: Vec<u8> = (0..4u32).flat_map(|_| [255u8, 0, 0, 255]).collect();
    let img_id = ui.add_image(&px, 2, 2).unwrap();
    ui.image(img_id, 230.0, 40.0, 20.0, 20.0, [1.0, 1.0, 1.0, 1.0]);
    let img = renderer.render_to_image_with_ui(&world, &camera, &Lighting::default(), Some(&ui));
    let lum = |p: [u8; 4]| (p[0] as f32 + p[1] as f32 + p[2] as f32) / (3.0 * 255.0);
    let bright = img.pixels().filter(|p| lum(p.0) > 0.5 && p.0[1] > 128).count();
    let soft = img.pixels().filter(|p| (0.1..0.9).contains(&lum(p.0)) && p.0[1] > 20).count();
    assert!(bright > 150, "bright = {bright}");
    assert!(soft > 30, "anti-aliased edge pixels = {soft}");
    let red = img.get_pixel(240, 50).0;
    assert!(red[0] > 200 && red[1] < 40, "image pixel = {red:?}");
}
