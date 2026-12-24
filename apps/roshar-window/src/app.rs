//! The window, or the page's canvas: events in, pictures out.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use anyhow::{Result, anyhow, bail};
use roshar_pack::WorldPack;
use roshar_render::{DEPTH_CLEAR, DEPTH_FORMAT, Renderer, SAMPLE_COUNT, lod::TerrainConfig};
use roshar_ui::{Explorer, HudRenderer, Key, Realm, hud::format_dist, realm::location};
use web_time::Instant;
use winit::{
    application::ApplicationHandler,
    event::{
        DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, Touch, TouchPhase,
        WindowEvent,
    },
    event_loop::ActiveEventLoop,
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

use crate::{
    Cli,
    platform::{self, Clipboard, Crew, Speaker},
    settings::Settings,
};

struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    format: wgpu::TextureFormat,
    msaa_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    renderer: Renderer,
    hud: HudRenderer,
}

impl GpuState {
    /// Everything on the graphics side. Works on its own, since a browser hands out devices only later.
    async fn new(
        window: Arc<Window>,
        world: Arc<WorldPack>,
        terrain: TerrainConfig,
        crew: Crew,
    ) -> Result<Self> {
        let descriptor =
            wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone())).with_env();
        let instance = wgpu::util::new_instance_with_webgpu_detection(descriptor).await;
        let surface = instance.create_surface(window.clone())?;
        let adapter = (instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .await?;

        let info = adapter.get_info();
        platform::log(&format!(
            "roshar-window: GPU {} ({:?}, {:?})",
            info.name, info.backend, info.device_type
        ));

        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        let (device, queue) = (adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("roshar-window device"),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        }))
        .await?;

        device.set_device_lost_callback(|reason, text| {
            platform::fail(&format!("The graphics stopped ({reason:?}): {text}"));
        });

        let size = window.inner_size();
        let w = size.width.max(1);
        let h = size.height.max(1);
        let mut config = surface
            .get_default_config(&adapter, w, h)
            .ok_or_else(|| anyhow!("surface unsupported by adapter"))?;
        // WebGL can't show a surface as another format than its own, but offers this one itself.
        let formats = surface.get_capabilities(&adapter).formats;
        let format = config.format.add_srgb_suffix();
        if formats.contains(&format) {
            config.format = format;
        } else {
            config.view_formats = vec![format];
        }
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);

        let (msaa_view, depth_view) = create_attachments(&device, w, h, format);
        let (gpu, given) = ((&device, &queue), world.clone());
        let renderer = match crew.maps(&world).await {
            Some(maps) => Renderer::with_maps(gpu.0, gpu.1, format, given, terrain, maps),
            None => Renderer::with_terrain(gpu.0, gpu.1, format, given, terrain),
        };
        let hud = HudRenderer::new(&device, &queue, format, &world);
        Ok(Self {
            surface,
            device,
            queue,
            config,
            format,
            msaa_view,
            depth_view,
            renderer,
            hud,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.config.width == w && self.config.height == h {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        let (msaa_view, depth_view) = create_attachments(&self.device, w, h, self.format);
        self.msaa_view = msaa_view;
        self.depth_view = depth_view;
    }
}

/// Our name for a physical key, if the explorer uses it.
fn map_key(code: KeyCode) -> Option<Key> {
    let name = format!("{code:?}");
    if let Some(c) = name
        .strip_prefix("Key")
        .or_else(|| name.strip_prefix("Digit"))
    {
        return c.chars().next().map(|c| Key::Char(c.to_ascii_lowercase()));
    }
    Some(match code {
        KeyCode::BracketLeft => Key::Char('['),
        KeyCode::BracketRight => Key::Char(']'),
        KeyCode::Minus => Key::Char('-'),
        KeyCode::Equal => Key::Char('='),
        KeyCode::Space => Key::Space,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Key::Shift,
        KeyCode::ControlLeft | KeyCode::ControlRight => Key::Ctrl,
        KeyCode::AltLeft | KeyCode::AltRight => Key::Alt,
        KeyCode::Enter => Key::Enter,
        KeyCode::Escape => Key::Escape,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Tab => Key::Tab,
        KeyCode::ArrowUp => Key::Up,
        KeyCode::ArrowDown => Key::Down,
        KeyCode::ArrowLeft => Key::Left,
        KeyCode::ArrowRight => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::F1 => Key::F1,
        KeyCode::F2 => Key::F2,
        KeyCode::F3 => Key::F3,
        KeyCode::Slash | KeyCode::NumpadDivide => Key::Char('/'),
        _ => return None,
    })
}

pub struct App {
    explorer: Explorer,
    settings: Settings,
    clipboard: Clipboard,
    speaker: Speaker,
    crew: Crew,
    terrain: TerrainConfig,
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,
    /// Where the graphics arrive once they are ready.
    coming: Rc<RefCell<Option<Result<GpuState>>>>,
    /// Fingers on the screen, in the order in which they came.
    fingers: Vec<(u64, (f64, f64))>,

    last_frame: Instant,
    start_time: Instant,
    last_title_update: Instant,
    fps_smooth: f32,
}

impl App {
    pub fn new(world: Arc<WorldPack>, cli: &Cli, settings: Settings, crew: Crew) -> Result<Self> {
        let terrain = TerrainConfig {
            slots: cli.terrain_slots,
            ..TerrainConfig::default()
        };
        let now = Instant::now();
        let aspect = cli.width as f32 / cli.height.max(1) as f32;
        let view = cli.camera.view(aspect, 0.0);
        let size = (cli.width, cli.height);
        let mut explorer = Explorer::start(world, view, size, Realm::of(cli.shadesmar));
        explorer.page = platform::page();
        explorer.volume = settings.volume();
        explorer.hud.filter.hidden = settings.hidden_tags(&explorer.world);
        if let Some(id) = &cli.open
            && !explorer.open(id, view.is_some())
        {
            bail!("there is no entry '{id}' in world/lore");
        }
        if let Some(id) = &cli.scene
            && !explorer.open_scene(id, view.is_some())
        {
            bail!("there is no scene '{id}' in world/scenes");
        }
        // Who follows a link wants to see where it leads.
        let asked = view.is_some() || cli.open.is_some() || cli.scene.is_some();
        if cli.welcome || !(settings.welcomed || asked) {
            explorer.hud.open_welcome();
        }
        Ok(Self {
            explorer,
            settings,
            clipboard: Clipboard::default(),
            speaker: Speaker::new(&crew),
            crew,
            terrain,
            window: None,
            gpu: None,
            coming: Rc::default(),
            fingers: Vec::new(),
            last_frame: now,
            start_time: now,
            last_title_update: now,
            fps_smooth: 60.0,
        })
    }

    /// Take over the graphics if they are ready.
    fn receive_gpu(&mut self) -> Result<()> {
        let Some(gpu) = self.coming.borrow_mut().take() else {
            return Ok(());
        };
        let gpu = self.gpu.insert(gpu?);
        if let Some(window) = &self.window {
            let size = window.inner_size();
            gpu.resize(size.width, size.height);
        }
        self.fit();
        platform::ready();
        Ok(())
    }

    /// Fit the view and the interface to the size of the window.
    fn fit(&mut self) {
        if let Some((gpu, window)) = self.gpu.as_ref().zip(self.window.as_ref()) {
            let size = (gpu.config.width, gpu.config.height);
            self.explorer.resize(size.0, size.1);
            self.explorer.hud.scale = scale_for(size, window.scale_factor() as f32);
        }
    }

    /// A finger does what the left button of a mouse does; two turn, and move forward when spread.
    fn touch(&mut self, touch: Touch) {
        let at = (touch.location.x, touch.location.y);
        let before = self.fingers.clone();
        let known = before.iter().position(|f| f.0 == touch.id);
        let explorer = &mut self.explorer;
        match (touch.phase, known) {
            (TouchPhase::Started, _) => {
                self.fingers.push((touch.id, at));
                if self.fingers.len() == 1 {
                    explorer.pointer_moved(Some((at.0 as f32, at.1 as f32)));
                    explorer.pointer_pressed(true);
                }
            }
            (TouchPhase::Moved, Some(i)) => {
                self.fingers[i].1 = at;
                let share = 1.0 / self.fingers.len() as f64;
                let from = before[i].1;
                if i == 0 {
                    explorer.pointer_moved(Some((at.0 as f32, at.1 as f32)));
                }
                explorer.pointer_dragged((from.0 - at.0) * share, (from.1 - at.1) * share);
                if let ([(_, a), (_, b), ..], [(_, c), (_, d), ..]) =
                    (&before[..], &self.fingers[..])
                {
                    let apart =
                        |a: &(f64, f64), b: &(f64, f64)| (a.0 - b.0).hypot(a.1 - b.1).max(1.0);
                    explorer.wheel((apart(c, d) / apart(a, b)).ln() * 6.0);
                }
            }
            (TouchPhase::Ended | TouchPhase::Cancelled, Some(i)) => {
                self.fingers.remove(i);
                if self.fingers.is_empty() {
                    explorer.pointer_released();
                    explorer.pointer_moved(None);
                }
            }
            (_, None) => {}
        }
    }

    fn render_frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f64().clamp(0.001, 0.1);
        self.last_frame = now;
        let inst_fps = (1.0 / dt as f32).clamp(1.0, 500.0);
        self.fps_smooth = self.fps_smooth * 0.90 + inst_fps * 0.10;

        let explorer = &mut self.explorer;
        for url in explorer.open_urls.drain(..) {
            platform::open_url(&url);
        }
        if let Some(text) = explorer.copied.take() {
            self.clipboard.set(&text);
        }
        let settings = Settings::of(explorer);
        if settings != self.settings {
            settings.save();
            self.settings = settings;
        }
        explorer.view.time = self.start_time.elapsed().as_secs_f32();
        let alt_agl = explorer.update_camera(dt);

        // Refresh window title ~4x/sec with live location & altitude
        if now.duration_since(self.last_title_update).as_millis() >= 250 {
            self.last_title_update = now;
            if let Some(win) = &self.window {
                let (nation, _) = location(
                    &explorer.world,
                    explorer.view.eye.truncate(),
                    explorer.realm.is_there(),
                );
                win.set_title(&format!(
                    "Simulated Roshar — {} | ALT {} | {} | {:.0} FPS",
                    nation,
                    format_dist(alt_agl),
                    explorer.weather_mode.label(),
                    self.fps_smooth,
                ));
            }
        }

        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };

        self.crew.serve(&mut gpu.renderer);
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                return;
            }
            _ => return,
        };

        let surface_view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(gpu.format),
            ..Default::default()
        });

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("roshar frame encoder"),
            });

        gpu.renderer.set_world(&explorer.world);
        gpu.renderer.set_weather(explorer.weather());
        gpu.renderer.set_realm(explorer.realm.share);
        if let Some((mid, there)) = explorer.wants_place()
            && let Some(place) = gpu.renderer.obstacles(mid, there)
        {
            explorer.give_place(place);
        }
        gpu.renderer.set_walker(explorer.walker());
        explorer.last_stats = gpu.renderer.prepare(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &explorer.view,
            gpu.config.width,
            gpu.config.height,
        );

        let share = explorer.volume.share();
        let (levels, shots) = if share > 0.0 {
            let nearby = (gpu.renderer).nearby(&explorer.view, explorer.heard_until());
            explorer.listen(&nearby, dt)
        } else {
            Default::default()
        };
        self.speaker.play(&levels, shots, share);

        explorer.layout(Some(self.fps_smooth));
        gpu.hud.prepare(&gpu.queue, &explorer.hud);

        // Pass 1: 3D MSAA scene resolved to swapchain
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("roshar main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &gpu.msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&surface_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &gpu.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(DEPTH_CLEAR),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gpu.renderer.draw(&mut pass);
        }

        // Pass 2: Crisp 1x Explorer HUD, World Atlas & Minimap overlay
        gpu.hud.draw(&mut encoder, &surface_view);

        gpu.queue.submit(Some(encoder.finish()));
        frame.present();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = platform::attributes(self.explorer.size)
            .with_title("Simulated Roshar — Orbital to Ground Explorer");
        match event_loop.create_window(attrs) {
            Ok(win) => {
                let win = Arc::new(win);
                platform::show(&win);
                let coming = self.coming.clone();
                let gpu = GpuState::new(
                    win.clone(),
                    self.explorer.world.clone(),
                    self.terrain,
                    self.crew.clone(),
                );
                platform::run(async move {
                    *coming.borrow_mut() = Some(gpu.await);
                });
                self.window = Some(win);
            }
            Err(err) => {
                platform::fail(&format!("The window could not be made: {err:#}"));
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if matches!(
            event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Touch(_)
        ) {
            self.speaker.wake();
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.resize(size.width, size.height);
                    self.fit();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => self.fit(),
            WindowEvent::CursorMoved { position, .. } => {
                self.explorer
                    .pointer_moved(Some((position.x as f32, position.y as f32)));
            }
            WindowEvent::CursorLeft { .. } => {
                self.explorer.pointer_moved(None);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if matches!(button, MouseButton::Left | MouseButton::Right) {
                    if state == ElementState::Pressed {
                        self.explorer.pointer_pressed(button == MouseButton::Left);
                    } else {
                        self.explorer.pointer_released();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.explorer.wheel(match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(pos) => pos.y / 60.0,
                });
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed
                    && let Some(text) = &event.text
                {
                    self.explorer.text_typed(text);
                }
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let Some(key) = map_key(code) else {
                    return;
                };
                if event.state == ElementState::Released {
                    self.explorer.key_released(key);
                } else if self.explorer.key_pressed(key, event.repeat)
                    && !cfg!(target_arch = "wasm32")
                {
                    event_loop.exit();
                }
            }
            WindowEvent::Touch(touch) => self.touch(touch),
            WindowEvent::RedrawRequested => {
                if let Err(err) = self.receive_gpu() {
                    platform::fail(&format!("The graphics could not be started: {err:#}"));
                    event_loop.exit();
                    return;
                }
                self.render_frame();
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            self.explorer.pointer_dragged(dx, dy);
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }
}

/// Physical pixels per unit of the interface: what the system says, but less in windows too small for that,
/// such as a phone's.
fn scale_for((width, height): (u32, u32), factor: f32) -> f32 {
    let room = (width as f32 / 760.0).min(height as f32 / 450.0);
    room.clamp(factor * 0.6, factor)
}

fn create_attachments(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> (wgpu::TextureView, wgpu::TextureView) {
    let size = wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    };
    let msaa = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("roshar msaa color"),
        size,
        mip_level_count: 1,
        sample_count: SAMPLE_COUNT,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("roshar depth"),
        size,
        mip_level_count: 1,
        sample_count: SAMPLE_COUNT,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    (
        msaa.create_view(&Default::default()),
        depth.create_view(&Default::default()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_the_window_reach_the_explorer() {
        assert_eq!(map_key(KeyCode::KeyM), Some(Key::Char('m')));
        assert_eq!(map_key(KeyCode::Digit0), Some(Key::Char('0')));
        assert_eq!(map_key(KeyCode::ShiftRight), Some(Key::Shift));
        assert_eq!(map_key(KeyCode::F5), None);
    }

    #[test]
    fn the_interface_shrinks_in_small_windows_only() {
        assert_eq!(scale_for((1920, 1080), 1.0), 1.0);
        assert_eq!(scale_for((3840, 2160), 2.0), 2.0);
        assert_eq!(scale_for((1520, 1080), 3.0), 2.0);
        assert!((scale_for((900, 1950), 3.0) - 1.8).abs() < 1e-6);
    }
}
