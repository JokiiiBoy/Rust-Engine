# Rust Engine

A small, modular 3D game engine written in Rust. Free to use for any game (MIT license).

![Graphics demo at sunset](docs/graphics-sunset.jpg)

| | |
|---|---|
| ![Jungle temple](docs/jungle-temple.jpg) | ![The temple from the river](docs/jungle-river.jpg) |
| ![The strangler fig's corner](docs/jungle-corner.jpg) | ![The temple at night](docs/jungle-night.jpg) |
| ![Water lilies in the river pool](docs/jungle-lilies.jpg) | |
| ![Ruins at noon](docs/graphics-ruins.jpg) | ![Material gallery with depth of field](docs/graphics-gallery.jpg) |
| ![Woods by the lake](docs/graphics-woods.jpg) | ![Ruins at night](docs/graphics-night.jpg) |
| ![The valley from above](docs/graphics-valley.jpg) | ![A jetty on the lake](docs/graphics-jetty.jpg) |
| ![Physics demo](docs/screenshot.png) | |

## Features

| Area | What you get |
|---|---|
| **Rendering** | [wgpu](https://wgpu.rs) forward renderer (Vulkan / Metal / DX12 / GL). Metallic-roughness PBR (GGX), directional sun with 2048² PCF shadow map (texel-snapped, so no shimmering), up to 32 point lights, hemispheric ambient + sky reflections, 4× MSAA, ACES tonemapping, procedural sky with sun disc. Up to 32 point lights (the most relevant ones near the camera are picked automatically). Automatic GPU instancing: one draw call per mesh. |
| **ECS** | Entities & components via [hecs](https://github.com/Ralith/hecs). Any Rust struct can be a component. |
| **Physics** | Fixed 120 Hz timestep, sphere and box colliders, sort-and-sweep broadphase, sequential-impulse solver with restitution and friction, positional correction (stable stacks), raycasts, contact reporting. Dynamic, static and kinematic bodies. |
| **Meshes** | Cube, sphere, cylinder, tapered cylinder (frustum/cone), beveled box, plane and tapered-box primitives, arbitrary convex polygons, Wavefront OBJ loading from files or text (`Mesh::parse_obj`, with vertex colors or `.mtl` material colors), and per-vertex colors: build detailed multi-colored models from transformed primitives with `Mesh::append` / `add_box`, rendered in one draw call. |
| **Sculpting (SDF)** | Build organic models from signed-distance shapes: spheres, ellipsoids, round cones, rounded boxes, capped cones and tori, combined with smooth union, subtraction, intersection and color paint, each with its own blend radius and fbm noise displacement (`sdf::Sculpt`). A multithreaded surface-nets mesher turns the field into a smooth, watertight mesh with gradient normals and blended vertex colors (`Sculpt::mesh(cell)`). |
| **Surface detail** | Per-material procedural bump detail without tangents or normal maps: `Detail::Noise`, `Fabric`, `Wood`, `Fur`, `Hammered`, or `PerVertex` to pick the pattern per vertex (`mesh::with_detail`), so one mesh can carry cloth, leather, fur and metal (`Material::with_detail(kind, strength, scale)`). Triplanar texturing for sculpted meshes (`with_triplanar_texture`) and heightfield terrain (`Mesh::heightfield`). |
| **Camera / Input / Time** | Perspective camera, WASD + mouse fly-camera, screen-to-world rays, keyboard & mouse state (`down` / `pressed` / `released`), typed text for text fields, frame timing and FPS. Every game gets **F11** / **Alt+Enter** for borderless fullscreen (`EngineConfig::fullscreen` to start that way). |
| **Textures** | Texture array with generated mipmaps; per-material textures mapped by mesh UVs or projected in world space (for level geometry), smooth or pixel-art (nearest) filtering; smaller textures are scaled up bilinearly when smooth filtering is on; textures can be replaced at runtime (`replace_texture`, e.g. for mods). |
| **Bloom and grading** | Glow around lights, flames and emissive surfaces; exposure, contrast, saturation and tint grading; animated film grain (`renderer.post`). |
| **Retro look** | Optional low-resolution rendering with chunky upscaling, color quantization with ordered dithering, snapping to a custom palette (e.g. 256 colors) via a 3D lookup table, vignette and scanlines (`renderer.post`), scrolling two-layer cloud skies, distance fog, hard or soft shadows, MSAA on/off. |
| **Atmosphere** | Lamp halos: every point light glows through the fog, solved analytically along each view ray and fading within a few meters of the lamp, so lamps get a glow rather than a wash over everything in range (`Lighting::light_scatter`). Ground mist that thins with height and drifts in slow patches (`mist_density`, `mist_height`, `mist_base`). |
| **Ambient occlusion** | Screen-space AO from the depth buffer darkens creases, corners and the ground under objects, fading out with distance and fog (`PostSettings::ao`, `ao_radius`, `ao_distance`; works with MSAA on or off). |
| **Auras** | `MeshRenderer::aura(mesh, r, g, b, strength)` draws a glowing, pulsing silhouette that shows through walls (rim-lit, additive, drawn after everything else). Copy a character's part transforms onto aura entities to outline them behind cover. |
| **Collision** | Quake-style convex brushes (boxes, ramps, surf ridges, any plane set) with swept-box traces (the basis for FPS character controllers), ray segments through solids (bullet penetration) and brush→mesh generation. `Brush::with_corner_bevels(cut)` adds collision-only 45° planes on a box's vertical edges, so a sliding character glances off a wall's end instead of snagging on the corner. |
| **UI** | Immediate-mode 2D overlay: solid and gradient rectangles and 8×8 bitmap text (fixed-width or proportional), drawn on top of the 3D scene. |
| **Audio** | One-shot sounds with distance attenuation, stereo panning, inter-ear delay and distance muffling (plus a muffle amount for occlusion), and looping sounds with live volume for music and ambience (default `audio` feature; ALSA on Linux). |
| **Networking** | serde messages over non-blocking UDP (broadcast capable, for LAN discovery), with simulated latency, jitter and packet loss for testing. |
| **Cascaded shadows** | Up to 4 nested shadow maps around the camera (`RendererConfig::shadow_cascades`, `Lighting::shadow_cascades`): crisp shadows at your feet and shadows from distant hills, blended where the cascades meet and fading out at the far edge. Soft shadows harden on contact: sharp where an object meets the ground, blurrier further from it (blocker search plus a rotated Poisson-style filter), with the same softness in every cascade. Fully shadowed pixels skip the filter, and the far cascades use half the taps. The third and fourth cascades are redrawn every other frame, alternately, while the sun holds still (`Renderer::stagger_far_cascades`, on by default): they cover distant ground, where a frame's lag doesn't show, and they cost the most. |
| **Shallow water** | `Material::water(..).with_water_depth(depth_texture, size, max_depth)`: water that knows its depth from a texture. Light is absorbed on its way to the bottom and back (reds first), so the shallows show a lit, silty bottom with caustics that fades into the deep color, and foam laps along the shore in broken bands. Deep water skips the extra work. |
| **Reflections** | Image-based ambient light uses a split-sum environment BRDF with multiple-scattering compensation, so rough metals don't go dark and grazing angles don't glow; bumped surfaces get horizon occlusion so they don't reflect sky from inside the ground. |
| **Physical sky and time of day** | `Lighting::set_time_of_day(hours)` moves the sun along its path, reddens its light near the horizon, and sets ambient, sky and fog colors; at night a dim blue moonlight takes over. `Lighting::physical_sky` renders the sky from Rayleigh and haze scattering (blue noon, red and gold sunsets, twilight), with a limb-darkened sun disc, a moon and twinkling stars. `PhysicalSky::clouds` (0-1 coverage) adds drifting, self-shadowed clouds lit by the sun: white at noon, glowing at sunset, dark at night, and casting shadows that drift across the land and water. The fog picks up a glow toward the sun. |
| **Water** | `Material::water(r, g, b)` (`Detail::Water`): rolling, wind-driven waves with sharp crests and fine ripples, sky reflections with Fresnel, sun glints and glitter paths, light glowing through wave faces. Waves too small to see are filtered out, so distant water doesn't shimmer. `PostSettings::reflections` adds screen-space reflections, so ruins, trees and hills mirror in the water (the sky is used where the ray leaves the screen). |
| **Foliage** | `Material::with_cutout(0.5)` cuts away pixels by the texture's alpha, so leaves, pine boughs and grass can be drawn on flat cards with real gaps between them; their shadows are cut out the same way, and the threshold drops with distance so far trees don't thin out. `Material::with_translucency(amount)` lets sunlight shine through leaves and blades from behind. |
| **Culling** | Only what can be seen is drawn: every instance is tested against the camera's view and against each shadow cascade (shadow casters toward the sun still count), and casters smaller than a shadow-map texel are skipped in the large cascades. `MeshRenderer::with_cull_distance(meters)` stops drawing small things such as grass beyond a distance; near it they sink smoothly into the ground instead of popping. `Renderer::stats()` reports `instances` and `shadow_instances` actually drawn. The camera pass draws nearest first (batches and the instances within them), so the depth test rejects hidden pixels, such as foliage behind foliage, before they're shaded. |
| **Level of detail** | `Renderer::set_lod(mesh, Some(simpler_mesh), meters)`: every instance of `mesh` switches to the simpler version beyond that distance, and always in the far shadow cascades. LOD meshes can have their own LODs. A sculpt can be meshed twice at a fine and a coarse voxel size to get both. Shadow cascade `i` steps at least `i` levels down the chain, since each covers more ground with the same shadow map. `Renderer::detail_distance` (default 1) scales every LOD and cull distance at once, for a performance mode. |
| **Terrain tiles** | `Mesh::heightfield_tile(x0, z0, size, cells, skirt, height)`: one square of a heightfield in world coordinates with a skirt around its edge, so tiles of different resolutions (LODs) can sit side by side without cracks. Tiles out of view, or out of a shadow cascade, aren't drawn. |
| **Texture relief** | `Material::with_texture_bump(depth)` reads the texture's brightness as height and bends the lighting by it, so cracks, pores, bark fissures and pebbles catch the light; works with triplanar textures on sculpted meshes and terrain, with no normal maps or tangents. |
| **Layered terrain** | `Material::layered(first_texture, tile_size)` (`Detail::Layers`) blends three consecutive world-projected textures on a terrain, such as sand, soil and rock, chosen per vertex by alpha (0, 0.5, 1). Where they meet, the taller texture shows through first (stones poke out of the sand), instead of a soft fade. Rock faces are projected from the side, so cliffs don't stretch. |
| **Aerial perspective** | `PhysicalSky::aerial` (~0.002 per meter): the air between you and distant hills fades them into the haze and tints them with the sky's color, golden toward a low sun. The air thins out with altitude. |
| **Wind** | `Material::with_wind(strength)`: grass, reeds and treetops sway in gusts, and their shadows move with them. Sway grows with height above the model's base. Shiny materials also reflect the sky with its clouds. |
| **Light shafts, depth of field** | `PostSettings::sun_shafts`: god rays streaming from the sun or moon past trees and ruins. `PostSettings::dof` with `dof_focus` (or autofocus on the middle of the screen) and `dof_range`. `PostSettings::chromatic` for lens fringing toward the edges. |
| **Headless** | `Renderer::new_headless` + `render_to_image` render to a PNG with no window, for tests, CI and thumbnails. |

## Quick start

```bash
cargo run --release --example graphics     # graphics showcase: day/night lakeside ruins
cargo run --release --example jungle       # a jungle valley with an overgrown stepped temple
cargo run --release --example demo         # interactive physics demo
cargo run --release --example raid         # headless raid using the gameplay systems (prints a log)
cargo run --release --example screenshot   # renders screenshot.png headlessly
cargo test                                 # unit + GPU integration tests
```

**Graphics demo:** starts on a camera tour around the lake at late afternoon, while the clock runs through the day and night. Hold the right mouse button and use WASD to fly yourself (Space/Q up and down, Shift faster), **C** resumes the tour, **[** and **]** scrub the time of day, **T** pauses the clock, **1-8** toggle cascaded shadows, physical sky, light shafts, depth of field, ambient occlusion, bloom, water waves and fog, **9** water reflections, **0** clouds, **L** performance mode (two shadow cascades, no ambient occlusion, reflections or light shafts; or start with `--fast`), **H** hides the panel, **F11** or **Alt+Enter** switches fullscreen (or start with `--fullscreen`). Headless screenshots: `cargo run --release --example graphics -- --shot out.png --time 17.5 --view 0` (views 0-3, `--size 1920x1080`, `--dof`, `--off 90` to switch effects off by their keys). The scene has about 400 trees (pines with root flare, dead lower branch stubs and needle boughs; broadleaf trees that branch recursively into limbs with leaf clusters at every tip; all generated at startup) growing in clumps, and about 40,000 grass tufts tinted to match the meadow they stand in, with wild flowers and shoreline reeds, all moving in the wind, and fading out by distance (grass 75 m, flowers 45 m, reeds 90 m). Wet sand darkens the waterline. The ground, ruins, boulders and bark are textured with procedural 1024-pixel rock, weathered stone, bark, grassy soil and sand textures with relief, on ridged, lumpy terrain; the ruins have stone block joints, drum joints and moss, broken walls laid block by block in staggered courses, sunken flagstones and fallen fluted drums. The woods have fractured, layered boulders, rock outcrops on steep slopes, fallen logs, stumps, ferns and bushes; pebbles line the shore, and a plank jetty runs out into the lake. Every model and texture is generated in code; there are no asset files. Trees (three levels), rocks, ruins, logs and bushes have coarser LOD versions for distance and shadows, and the terrain is 64 tiles with three levels each (0.8, 2 and 5 m between vertices). The lake has a depth map for its shallows, caustics and shore foam. `--cam x,y,z,tx,ty,tz` takes a screenshot from any camera position, and `--bench 20` renders 20 more frames and prints the average frame time.

**Jungle demo:** a river valley in rainforest with a five-tier stepped temple in a clearing, on the same controls as the graphics demo (starts on a tour around the temple in the misty morning; **L** or `--fast` also draws simpler meshes sooner and drops small plants nearer). The temple is laid stone by stone, about 2,500 weathered blocks: staggered courses with cornices, paved terraces, a 40-step stair with balustrades and stepped side walls, and a shrine with a jambed doorway into a dark chamber, a corbelled roof and a roof comb with three openings. Blocks are jittered and chipped, cut from grey, ochre, blue-grey and dark beds of stone, mossy on top and damp low down; one corner has slumped into rubble and the back is breached, with fallen blocks and carved stelae around the base and an overgrown causeway down to the river. A strangler fig grows on the fourth tier and pours knotted roots over the terraces and creeping down the faces; vines hang from the cornices, and ferns and grass grow along the terraces. The forest has emergent trees on plank buttresses with umbrella crowns of separate glossy leaves, each tree its own shade of green, with lianas and leafy climbers, understory trees, curved ringed palms with drooping fronds, tree ferns, elephant ears and shrubs, over a leaf-litter floor with mud banks, mossy rock and fallen trunks grown with moss and bracket fungi. Water lilies with pink and white flowers float in the quiet water of the pool, and boulders sit in the shallows. Morning mist lifts toward midday and returns at dusk; at night braziers burn by the shrine door and fireflies drift over the water. Everything is generated in code (`examples/jungle.rs`, sharing noise, texture painters and LOD helpers with the graphics demo in `examples/common/procgen.rs`). Same screenshot options as the graphics demo (`--shot`, `--view 0-3`, `--time`, `--cam`, `--bench`).

**Demo controls:** hold right mouse + move to look · WASD fly · Space/E up · Q/Ctrl down · Shift sprint · scroll changes speed · **left click** shoots a ball · **F** drops a crate where you look · **R** resets · **P** pauses physics · **L** toggles shadows · **Esc** quits.

On Linux you need `pkg-config`, `libasound2-dev` (audio), `libxkbcommon-x11-0` (X11 or Wayland) and a Vulkan or GL driver (`mesa-vulkan-drivers`). Build without audio using `--no-default-features`.

## Modern look: sky, water, shadows

```rust
// When creating the window: allocate shadow cascades.
let config = EngineConfig {
    renderer: RendererConfig { shadow_cascades: 4, ..Default::default() },
    ..Default::default()
};
// Each frame (or when the clock changes):
ctx.lighting.shadow_extent = 110.0;       // the largest cascade's half-size
ctx.lighting.set_time_of_day(17.5);       // late afternoon: sun, sky, ambient, fog
ctx.lighting.fog_density = 0.003;
if let Some(sky) = ctx.lighting.physical_sky.as_mut() {
    sky.clouds = 0.42;   // cloud coverage
    sky.aerial = 0.0016; // distant hills fade into the haze
}
ctx.renderer.post = PostSettings {
    sun_shafts: 1.0,
    reflections: 0.9,                              // screen-space reflections on water
    dof: 0.007, dof_focus: 0.0, dof_range: 14.0,   // autofocus
    bloom: 0.5, ao: 0.7,
    ..Default::default()
};
let water = Material::water(0.04, 0.16, 0.2);     // on a flat plane
let grass = Material::default().with_wind(1.2);   // sways in the wind
// Leaves on cards: a texture with alpha, cut out, lit through from behind.
let leaves = Material::default().with_texture(leaf_tex).with_cutout(0.5).with_translucency(0.8);
```

## Old-school rendering

```rust
// When creating the window:
let config = EngineConfig {
    renderer: RendererConfig { msaa: false, pixel_art_textures: true, shadow_map_size: 1024, ..Default::default() },
    ..Default::default()
};
// At any time:
ctx.renderer.post = PostSettings { pixel_size: 3, color_levels: 24, dither: 0.6, vignette: 0.3, ..Default::default() };
// Or a modern look: glow and grading.
ctx.renderer.post = PostSettings { bloom: 0.8, bloom_threshold: 0.7, contrast: 1.1, saturation: 0.9, grain: 0.2, ..Default::default() };
ctx.lighting.fog_density = 0.012;
ctx.lighting.light_scatter = 0.04; // lamps glow in the fog
ctx.lighting.mist_density = 0.08; // knee-high ground mist
ctx.renderer.post.ao = 0.8; // ambient occlusion
ctx.lighting.soft_shadows = false;
ctx.renderer.set_palette(&my_256_colors);          // then PostSettings { palette: true, .. }
ctx.lighting.sky_texture = Some(cloud_texture);   // scrolling cloud sky
let brick = ctx.renderer.add_texture(&rgba_pixels, 64, 64).unwrap();
let wall = Material::color(1.0, 1.0, 1.0).with_world_texture(brick, 2.0);
```

## Sculpting models

```rust
use rust_engine::prelude::*;

let mut s = Sculpt::new();
let skin = Vec4::new(0.8, 0.6, 0.5, 1.0);
s.add(Shape::ellipsoid(Vec3::new(0.10, 0.12, 0.11)), skin);           // head
s.add(Shape::capsule(Vec3::new(0.0, -0.08, 0.0), Vec3::new(0.0, -0.2, 0.0), 0.05, 0.04), skin).blend(0.03); // neck
s.subtract(Shape::sphere(0.022)).at(Vec3::new(0.04, 0.02, -0.1)).blend(0.01); // eye socket
s.add(Shape::rounded_box(Vec3::new(0.3, 0.4, 0.18), 0.05), Vec4::new(0.3, 0.2, 0.15, 1.0)).at(Vec3::new(0.0, -0.45, 0.0))
    .noise(0.002, 12.0);              // coat
let mesh = s.mesh(0.006); // cell size in mesh units: smaller = finer
let coat = Material::color(1.0, 1.0, 1.0).with_detail(Detail::Fabric, 0.5, 40.0);
```

## Gameplay systems: survival and extraction

Engine-side building blocks for a raid-and-extract survival shooter: hazard zones, mutants, loot, gear you can lose, and gathering and building. They're plain Rust data with no rendering, seeded by `rng::Rng` and serde-serializable, so the same code runs a single-player game or an authoritative server that sends state to clients, and saves to disk with `save::save` / `save::load`. `cargo run --release --example raid` plays out a whole raid with all of them and prints what happens.

| Module | What it gives you |
|---|---|
| `inventory` | Grid inventories: items take `w x h` cells, rotate, stack, wear down, and can be containers with their own grid (rigs, backpacks, cases) that only take certain tags. `Loadout` equipment slots; `strip_on_death` takes everything except `keep_on_death` slots (the secure container). Weight and value roll up through nested containers. `Store` / `pay` take build, craft and extract costs from any inventory, all or nothing. |
| `loot` | Weighted loot tables with count and wear ranges and nested tables; `fill` rolls straight into a container grid, biggest items first. |
| `hazard` | Anomaly fields (sphere, box or cylinder, with falloff) on damage channels such as radiation, burn or shock; traps that charge when something walks in, then discharge with damage and a push or pull; anomalies that drift; steady pulls toward a center. `Detector` gives distance, direction and a beep interval for hazards or hidden points such as artifacts. `Surge`: a zone-wide storm on a random timer, with a warning phase, that hurts anyone not `sheltered` (something solid overhead and on most sides). |
| `health` | Body parts (`Body::humanoid`: head, thorax, stomach, arms, legs) with vital parts, damage that spreads from destroyed limbs, light and heavy bleeding, fractures, splints and surgery, `ChannelRule::Dose` for radiation that builds up and hurts past a threshold, resistances, survival needs (food, water), pain, and speed and aim-sway penalties. `humanoid_zone` maps a hit point to a part. |
| `ballistics` | Simulated bullets with drop and drag, buckshot spread, penetration through walls by material and thickness (using `CollisionWorld::ray_segments`), ricochets off grazing hits, damage that falls with speed, and armor classes 1-6 that wear down and turn stopped hits into blunt damage. `Scene` traces brushes (with a material per brush) and capsule `Hitbox`es together. |
| `nav` | Walkability grid from terrain slope and brush collision, area costs (keep AI out of anomalies), A* with no corner cutting and string-pulled paths, `PathFollower`, and runtime updates when walls are built or destroyed. |
| `ai` | `Senses` (view cone, distance, light and stance via visibility, line of sight, close-range awareness, hearing) feeding a `Memory` whose awareness builds up gradually, plus `Noise` events such as gunshots. `Brain` runs idle, wander, investigate, chase, attack, flee (when hurt or timid), and returning home past a leash distance, with pack alerts; it returns an `Intent` for your movement and attack code. |
| `building` | Snap-grid bases: foundations, floors, walls, doorways with doors, windows, stairs, roofs. Stability flows from foundations through walls and out across floors, weakening with height and overhang, and unsupported pieces collapse. Tiers with hit points, costs, upgrades, repair, upkeep and decay, building privilege, and `brushes()` for collision and bullets, each mapped back to its piece. |
| `gather` | Resource nodes that need the right tool, yield more with better tools, drop rare extras and respawn; a crafting queue with stations, refunds on cancel, and salvage. |
| `raid` | Raid timer with warnings, extraction points that are always open, open in some raids, open late, cost items or need a key item, with a hold-in-zone countdown that cancels when you step out. Spawns far from other players, missing-in-action at time-out, `settle` to strip gear after death, and `LootBox` containers searched item by item, optionally locked. |

## Using the engine from another project

```toml
[dependencies]
rust_engine = { git = "https://github.com/JokiiiBoy/Rust-Engine", branch = "main" }
```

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
├── collision.rs    convex brushes, swept-box traces
├── ui.rs           2D overlay (rects + bitmap text)
├── audio.rs        sound playback: 3D panning, muffling, loops
├── net.rs          UDP messaging with lag simulation
├── renderer/
│   ├── mod.rs      wgpu device, pipelines, instancing, shadow + main + sky passes, readback
│   ├── shader.wgsl PBR, shadows, point lights, sky, grid pattern, tonemapping
│   └── ui.wgsl     overlay shader
├── physics.rs      rigid bodies, colliders, broadphase, impulse solver, raycasts
├── sdf.rs          signed-distance sculpting + surface-nets mesher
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
- Opaque geometry only (no transparency), a single shadow-casting light. Water reflections are screen-space, so things outside the view don't reflect.

Natural next steps: glTF loading, oriented-box collision with angular dynamics, volumetric clouds.

## License

MIT
