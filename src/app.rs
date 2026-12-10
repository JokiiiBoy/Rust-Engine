//! Window, event loop and the [`Game`] trait.

use crate::audio::Audio;
use crate::camera::Camera;
use crate::components::Lighting;
use crate::input::Input;
use crate::physics::Physics;
use crate::renderer::Renderer;
use crate::time::Time;
use crate::ui::Ui;
use glam::Vec2;
use hecs::World;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

/// Window and engine settings.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub vsync: bool,
    /// Show FPS and stats in the window title.
    pub show_stats: bool,
    pub fullscreen: bool,
    pub renderer: crate::renderer::RendererConfig,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self { title: "Rust Engine".into(), width: 1280, height: 720, vsync: true, show_stats: true, fullscreen: false, renderer: Default::default() }
    }
}

/// Your game. The engine calls `init` once, then `update` every frame
/// before stepping physics and rendering.
pub trait Game: 'static {
    fn init(&mut self, ctx: &mut Context);
    fn update(&mut self, ctx: &mut Context);
}

/// All engine state, handed to your [`Game`] every frame.
pub struct Context {
    pub world: World,
    pub renderer: Renderer,
    pub input: Input,
    pub time: Time,
    pub camera: Camera,
    pub lighting: Lighting,
    pub physics: Physics,
    /// 2D overlay for this frame; cleared after rendering.
    pub ui: Ui,
    pub audio: Audio,
    window: Arc<Window>,
    cursor_grabbed: bool,
    exit: bool,
}

impl Context {
    pub fn window(&self) -> &Window {
        &self.window
    }

    /// Stop the engine after this frame.
    pub fn exit(&mut self) {
        self.exit = true;
    }

    /// Hide and lock the cursor (for mouse-look) or release it.
    pub fn set_cursor_grabbed(&mut self, grabbed: bool) {
        if grabbed == self.cursor_grabbed {
            return;
        }
        self.cursor_grabbed = grabbed;
        if grabbed {
            let _ = self
                .window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined));
        } else {
            let _ = self.window.set_cursor_grab(CursorGrabMode::None);
        }
        self.window.set_cursor_visible(!grabbed);
    }

    pub fn is_cursor_grabbed(&self) -> bool {
        self.cursor_grabbed
    }

    pub fn set_fullscreen(&mut self, on: bool) {
        self.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
    }

    pub fn is_fullscreen(&self) -> bool {
        self.window.fullscreen().is_some()
    }

    pub fn set_title(&self, title: &str) {
        self.window.set_title(title);
    }

    /// Window size in physical pixels.
    pub fn screen_size(&self) -> Vec2 {
        let (w, h) = self.renderer.size();
        Vec2::new(w as f32, h as f32)
    }
}

struct Running {
    ctx: Context,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
}

struct App<G: Game> {
    config: EngineConfig,
    game: G,
    running: Option<Running>,
    error: Option<anyhow::Error>,
}

/// Open a window and run `game` until it exits or the window is closed.
pub fn run<G: Game>(config: EngineConfig, game: G) -> anyhow::Result<()> {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).try_init();
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App { config, game, running: None, error: None };
    event_loop.run_app(&mut app)?;
    match app.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl<G: Game> App<G> {
    fn start(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let window = Arc::new(event_loop.create_window(
            Window::default_attributes()
                .with_title(&self.config.title)
                .with_inner_size(LogicalSize::new(self.config.width, self.config.height))
                .with_fullscreen(self.config.fullscreen.then_some(Fullscreen::Borderless(None))),
        )?);
        let size = window.inner_size();

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| anyhow::anyhow!("no compatible GPU adapter found"))?;
        log::info!("using adapter: {:?}", adapter.get_info());
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: if self.config.vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync },
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &surface_config);

        let renderer = Renderer::with_config(
            &adapter,
            device,
            queue,
            format,
            surface_config.width,
            surface_config.height,
            self.config.renderer,
        );
        let mut ctx = Context {
            world: World::new(),
            renderer,
            input: Input::default(),
            time: Time::new(),
            camera: Camera::default(),
            lighting: Lighting::default(),
            physics: Physics::default(),
            ui: Ui::default(),
            audio: Audio::new(),
            window,
            cursor_grabbed: false,
            exit: false,
        };
        self.game.init(&mut ctx);
        ctx.time = Time::new(); // don't count init time as the first frame's delta
        self.running = Some(Running { ctx, surface, surface_config });
        Ok(())
    }

    fn frame(&mut self) {
        let Some(r) = self.running.as_mut() else { return };
        let ctx = &mut r.ctx;
        ctx.time.tick();
        let (w, h) = ctx.renderer.size();
        ctx.ui.set_size(Vec2::new(w as f32, h as f32));
        self.game.update(ctx);
        let dt = ctx.time.delta();
        ctx.physics.update(&mut ctx.world, dt);

        match r.surface.get_current_texture() {
            Ok(frame) => {
                let view = frame.texture.create_view(&Default::default());
                ctx.renderer.render_frame(&ctx.world, &ctx.camera, &ctx.lighting, Some(&ctx.ui), &view);
                ctx.window.pre_present_notify();
                frame.present();
            }
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                r.surface.configure(ctx.renderer.device(), &r.surface_config);
            }
            Err(wgpu::SurfaceError::Timeout) => {}
            Err(e) => {
                self.error = Some(anyhow::anyhow!("surface error: {e}"));
                ctx.exit = true;
            }
        }

        if self.config.show_stats && ctx.time.frame() % 30 == 0 {
            let s = ctx.renderer.stats();
            ctx.window.set_title(&format!(
                "{} | {:.0} fps | {} entities | {} draws | {} tris",
                self.config.title,
                ctx.time.fps(),
                ctx.world.len(),
                s.draw_calls,
                s.triangles
            ));
        }
        ctx.ui.clear();
        ctx.input.end_frame();
    }
}

impl<G: Game> ApplicationHandler for App<G> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_none() {
            if let Err(e) = self.start(event_loop) {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(r) = self.running.as_mut() else { return };
        let input = &mut r.ctx.input;
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    r.surface_config.width = size.width;
                    r.surface_config.height = size.height;
                    r.surface.configure(r.ctx.renderer.device(), &r.surface_config);
                    r.ctx.renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // F11 or Alt+Enter toggles fullscreen in every game. The key
                // isn't passed on, so Alt+Enter doesn't also press a button.
                if let PhysicalKey::Code(code) = event.physical_key {
                    let alt = input.key_down(KeyCode::AltLeft) || input.key_down(KeyCode::AltRight);
                    let enter = matches!(code, KeyCode::Enter | KeyCode::NumpadEnter);
                    if code == KeyCode::F11 || (alt && enter) {
                        if event.state == ElementState::Pressed && !event.repeat {
                            let on = r.ctx.window.fullscreen().is_none();
                            r.ctx.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
                        }
                        return;
                    }
                }
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => input.press_key(code),
                        ElementState::Released => input.release_key(code),
                    }
                }
                if event.state == ElementState::Pressed {
                    if let Some(text) = &event.text {
                        input.add_text(text);
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => match state {
                ElementState::Pressed => input.press_button(button),
                ElementState::Released => input.release_button(button),
            },
            WindowEvent::CursorMoved { position, .. } => {
                input.set_cursor_position(Vec2::new(position.x as f32, position.y as f32));
            }
            WindowEvent::MouseWheel { delta, .. } => input.add_scroll(match delta {
                MouseScrollDelta::LineDelta(_, y) => y,
                MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
            }),
            WindowEvent::Focused(false) => {
                input.clear();
                r.ctx.set_cursor_grabbed(false);
            }
            WindowEvent::RedrawRequested => {
                let minimized = r.surface_config.width == 0 || r.ctx.window.is_minimized() == Some(true);
                if !minimized {
                    self.frame();
                }
                if self.running.as_ref().is_some_and(|r| r.ctx.exit) {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let (Some(r), DeviceEvent::MouseMotion { delta }) = (self.running.as_mut(), event) {
            r.ctx.input.add_mouse_motion(Vec2::new(delta.0 as f32, delta.1 as f32));
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(r) = &self.running {
            r.ctx.window.request_redraw();
        }
    }
}
