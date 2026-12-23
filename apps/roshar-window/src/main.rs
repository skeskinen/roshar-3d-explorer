//! Interactive orbital-to-ground explorer for Simulated Roshar (`winit 0.30` + `wgpu 29`).
//!
//! Controls:
//! - `W/A/S/D` + `Space`/`E` (up) + `Ctrl`/`C`/`Q` (down): altitude-adaptive flight
//!   (~18 m/s on foot -> ~2,000 km/s in orbit) with smooth acceleration
//! - Speed modifiers (stackable with the persistent Speed Dial):
//!   - `Alt`: 0.2x walk / fine inspection
//!   - `Shift`: 4x fast boost
//!   - `F`: 16x hyper-cruise
//!   - `[` / `]` (or `-` / `=` or `Shift + Scroll`): persistent speed dial (`0.125x..64x`), `Backspace` resets `1.0x`
//! - Left/Right mouse drag (outside UI): look around
//! - Mouse scroll wheel: altitude-scaled zoom along view direction (or scroll Atlas drawer)
//! - `M`: toggle interactive World Atlas fast-travel drawer (`Up`/`Down` + `Enter` or click)
//! - Click anywhere on bottom-right Minimap: teleport directly there
//! - `1-9, 0`: quick-jump to top 10 canonical landmarks
//! - `G`: toggle between scenic ground altitude and regional/orbital overview
//! - `H`: cycle weather (Clear -> Approaching Highstorm -> Highstorm Impact)
//! - `F1`: toggle Explorer HUD (clean screenshot mode)
//! - `P`: print current camera pose + `FrameStats`

#[path = "../../camera.rs"]
mod camera;
mod font8x8;
mod ui;

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Instant};

use anyhow::{Context, Result, anyhow};
use clap::Parser;
use glam::{DVec2, DVec3};
use roshar_gen::camera_ground_z as sample_ground;
use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack, codec::decode_world};
use roshar_render::{
    DEPTH_CLEAR, DEPTH_FORMAT, FrameStats, Renderer, SAMPLE_COUNT, View, Weather,
    lod::TerrainConfig,
};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowAttributes, WindowId},
};

use crate::ui::{
    DestKind, ExplorerHud, HudAction, HudSnapshot, current_nation_biome, format_dist, look_at,
};

#[derive(Parser, Debug)]
#[command(
    name = "roshar-window",
    about = "Interactive explorer for Simulated Roshar"
)]
struct Cli {
    /// Path to compiled Roshar world pack.
    #[arg(long, default_value = "world/build/roshar.world")]
    world: PathBuf,

    /// Terrain tiles kept in video memory, about 0.27 MB each (450 suits phones and integrated GPUs).
    #[arg(long, default_value_t = 900)]
    terrain_slots: usize,

    #[command(flatten)]
    camera: camera::Camera,

    /// Initial window width.
    #[arg(long, default_value_t = 1280)]
    width: u32,

    /// Initial window height.
    #[arg(long, default_value_t = 720)]
    height: u32,
}

struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    format: wgpu::TextureFormat,
    msaa_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    renderer: Renderer,
    hud: ExplorerHud,
}

impl GpuState {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WeatherMode {
    Clear,
    Highstorm,
    HighstormImpact,
}

impl WeatherMode {
    fn next(self) -> Self {
        match self {
            Self::Clear => Self::Highstorm,
            Self::Highstorm => Self::HighstormImpact,
            Self::HighstormImpact => Self::Clear,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Highstorm => "HIGHSTORM (Approaching)",
            Self::HighstormImpact => "HIGHSTORM IMPACT",
        }
    }

    fn to_weather(self) -> Weather {
        match self {
            Self::Clear => Weather::default(),
            Self::Highstorm => Weather::highstorm(),
            Self::HighstormImpact => Weather::highstorm_impact(),
        }
    }
}

const EYE_HEIGHT: f64 = 1.7;

struct App {
    world: Arc<WorldPack>,
    terrain: TerrainConfig,
    initial_size: PhysicalSize<u32>,
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,

    view: View,
    velocity: DVec3,
    speed_dial: f64,
    last_speed_mps: f64,
    last_modifier_tag: &'static str,
    active_dest: Option<usize>,

    weather_mode: WeatherMode,
    keys: HashSet<KeyCode>,
    dragging: bool,
    cursor_px: Option<(f32, f32)>,

    last_frame: Instant,
    start_time: Instant,
    last_title_update: Instant,
    fps_smooth: f32,
    last_stats: FrameStats,
}

impl App {
    fn new(world: Arc<WorldPack>, cli: &Cli) -> Self {
        let terrain = TerrainConfig {
            slots: cli.terrain_slots,
            ..TerrainConfig::default()
        };
        let (width, height) = (cli.width, cli.height);
        let now = Instant::now();
        let aspect = width as f32 / height.max(1) as f32;
        let (view, active_dest) = if let Some(mut view) = cli.camera.view(aspect, 0.0) {
            view.eye = safe_eye(&world, view.eye.truncate(), view.eye.z, EYE_HEIGHT);
            (view, None)
        } else {
            (
                destination_view(&world, DestKind::Orbital, aspect, 0.0),
                Some(0),
            )
        };
        Self {
            world,
            terrain,
            initial_size: PhysicalSize::new(width, height),
            window: None,
            gpu: None,
            view,
            velocity: DVec3::ZERO,
            speed_dial: 1.0,
            last_speed_mps: 0.0,
            last_modifier_tag: "",
            active_dest,
            weather_mode: WeatherMode::Clear,
            keys: HashSet::new(),
            dragging: false,
            cursor_px: None,
            last_frame: now,
            start_time: now,
            last_title_update: now,
            fps_smooth: 60.0,
            last_stats: FrameStats::default(),
        }
    }

    fn init_gpu(&mut self, window: Arc<Window>) -> Result<()> {
        let descriptor =
            wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone())).with_env();
        let instance = wgpu::Instance::new(descriptor);
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))?;

        let info = adapter.get_info();
        eprintln!(
            "roshar-window: GPU {} ({:?}, {:?})",
            info.name, info.backend, info.device_type
        );

        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("roshar-window device"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                ..Default::default()
            }))?;

        let size = window.inner_size();
        let w = size.width.max(1);
        let h = size.height.max(1);
        let mut config = surface
            .get_default_config(&adapter, w, h)
            .ok_or_else(|| anyhow!("surface unsupported by adapter"))?;
        let format = config.format.add_srgb_suffix();
        config.view_formats = vec![format];
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);

        let (msaa_view, depth_view) = create_attachments(&device, w, h, format);
        let mut renderer =
            Renderer::with_terrain(&device, &queue, format, self.world.clone(), self.terrain);
        renderer.set_weather(self.weather_mode.to_weather());
        let hud = ExplorerHud::new(&device, &queue, format, &self.world);

        self.view.aspect = w as f32 / h as f32;
        self.gpu = Some(GpuState {
            surface,
            device,
            queue,
            config,
            format,
            msaa_view,
            depth_view,
            renderer,
            hud,
        });
        Ok(())
    }

    fn altitude_above_terrain(&self) -> f64 {
        (self.view.eye.z - sample_ground(&self.world, self.view.eye.truncate())).max(EYE_HEIGHT)
    }

    fn active_speed_modifier(&self) -> (f64, &'static str) {
        let alt = self.keys.contains(&KeyCode::AltLeft) || self.keys.contains(&KeyCode::AltRight);
        let shift =
            self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight);
        let hyper = self.keys.contains(&KeyCode::KeyF);

        if hyper && shift {
            (32.0, "32x WARP")
        } else if hyper {
            (16.0, "16x HYPER")
        } else if shift {
            (4.0, "4x BOOST")
        } else if alt {
            (0.20, "0.2x WALK")
        } else {
            (1.0, "")
        }
    }

    fn adjust_speed_dial(&mut self, factor: f64) {
        self.speed_dial = (self.speed_dial * factor).clamp(0.125, 64.0);
    }

    fn update_camera(&mut self, dt: f64) -> f64 {
        self.view.time = self.start_time.elapsed().as_secs_f32();

        let start = self.view.eye.truncate();
        let ground = sample_ground(&self.world, start);
        let alt = (self.view.eye.z - ground).max(EYE_HEIGHT);
        // Generous height-adaptive speed: ~20 m/s on foot -> ~115 m/s over cities -> ~2,000 km/s in orbit.
        let base_speed = (18.0 + alt * 0.95).clamp(18.0, 2_000_000.0);
        let (mod_mult, mod_tag) = self.active_speed_modifier();
        let target_speed = (base_speed * mod_mult * self.speed_dial).clamp(2.5, 8_000_000.0);
        self.last_speed_mps = target_speed;
        self.last_modifier_tag = mod_tag;

        let fwd = self.view.forward().as_dvec3();
        let right = self.view.right().as_dvec3();
        let up = DVec3::Z;

        let mut dir = DVec3::ZERO;
        if self.keys.contains(&KeyCode::KeyW) {
            dir += fwd;
        }
        if self.keys.contains(&KeyCode::KeyS) {
            dir -= fwd;
        }
        if self.keys.contains(&KeyCode::KeyD) {
            dir += right;
        }
        if self.keys.contains(&KeyCode::KeyA) {
            dir -= right;
        }
        if self.keys.contains(&KeyCode::Space) || self.keys.contains(&KeyCode::KeyE) {
            dir += up;
        }
        if self.keys.contains(&KeyCode::ControlLeft)
            || self.keys.contains(&KeyCode::ControlRight)
            || self.keys.contains(&KeyCode::KeyC)
            || self.keys.contains(&KeyCode::KeyQ)
        {
            dir -= up;
        }

        let target_vel = if dir.length_squared() > 1e-6 {
            self.active_dest = None;
            dir.normalize() * target_speed
        } else {
            DVec3::ZERO
        };

        // Responsive exponential smoothing so flight starts & stops feel fluid instead of jerky.
        let smooth = 1.0 - (-14.0 * dt).exp();
        self.velocity = self.velocity.lerp(target_vel, smooth);
        let moved = self.velocity.length_squared() > 1e-4;
        if moved {
            self.view.eye += self.velocity * dt;
        }

        // A wheel step or map jump can change the eye even at zero velocity.
        // Reuse the actual surface height, never the clamped altitude.
        let xy = self.view.eye.truncate();
        let ground = if xy == start {
            ground
        } else {
            sample_ground(&self.world, xy)
        };
        let min_z = ground + EYE_HEIGHT;
        if self.view.eye.z < min_z {
            self.view.eye.z = min_z;
            if self.velocity.z < 0.0 {
                self.velocity.z = 0.0;
            }
        }
        self.view.eye.z = self.view.eye.z.min(5_500_000.0);
        (self.view.eye.z - ground).max(EYE_HEIGHT)
    }

    fn apply_action(&mut self, action: HudAction) {
        match action {
            HudAction::TeleportDestination(idx) => {
                if let Some(kind) = self
                    .gpu
                    .as_ref()
                    .and_then(|g| g.hud.destinations.get(idx))
                    .map(|d| d.kind)
                {
                    let name = self
                        .gpu
                        .as_ref()
                        .and_then(|g| g.hud.destinations.get(idx))
                        .map(|d| d.name)
                        .unwrap_or("Landmark");
                    self.view =
                        destination_view(&self.world, kind, self.view.aspect, self.view.time);
                    self.velocity = DVec3::ZERO;
                    self.active_dest = Some(idx);
                    if let Some(gpu) = self.gpu.as_mut() {
                        gpu.hud.selected_dest = idx;
                    }
                    println!(
                        "Teleported to {name}: ({:.0}, {:.0}, {:.0})",
                        self.view.eye.x, self.view.eye.y, self.view.eye.z
                    );
                }
            }
            HudAction::TeleportWorldXY(xy) => {
                let gz = sample_ground(&self.world, xy);
                let cur_alt = self.altitude_above_terrain();
                // Keep a comfortable scenic altitude when clicking the minimap (450 m..25 km).
                let new_alt = cur_alt.clamp(450.0, 25_000.0);
                let eye = DVec3::new(xy.x - new_alt * 0.65, xy.y - new_alt * 0.65, gz + new_alt);
                let target = DVec3::new(xy.x, xy.y, gz + 25.0);
                self.view = look_at(eye, target, 55.0, self.view.aspect, self.view.time);
                self.velocity = DVec3::ZERO;
                self.active_dest = None;
                let (nation, biome) = current_nation_biome(&self.world, xy);
                println!(
                    "Map jump -> {nation} ({biome}) at ({:.0}, {:.0})",
                    xy.x, xy.y
                );
            }
            HudAction::ToggleAtlas => {
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.hud.atlas_open = !gpu.hud.atlas_open;
                }
            }
            HudAction::CycleWeather => {
                self.weather_mode = self.weather_mode.next();
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.renderer.set_weather(self.weather_mode.to_weather());
                }
                println!("Weather: {}", self.weather_mode.label());
            }
            HudAction::SpeedDown => self.adjust_speed_dial(1.0 / 1.5),
            HudAction::SpeedUp => self.adjust_speed_dial(1.5),
            HudAction::ToggleOrbitGround => {
                let xy = self.view.eye.truncate();
                let gz = sample_ground(&self.world, xy);
                let alt = self.altitude_above_terrain();
                if alt > 40_000.0 {
                    // Drop down to scenic 240 m exploration height right here!
                    self.view.eye.z = gz + 240.0;
                    self.view.pitch = -18.0_f32.to_radians();
                } else {
                    // Pull straight up to regional overview (~450 km) looking down at Roshar!
                    self.view.eye.z = gz + 450_000.0;
                    self.view.pitch = -62.0_f32.to_radians();
                }
                self.velocity = DVec3::ZERO;
            }
            HudAction::ToggleHud => {
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.hud.visible = !gpu.hud.visible;
                }
            }
        }
    }

    fn render_frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f64().clamp(0.001, 0.1);
        self.last_frame = now;
        let inst_fps = (1.0 / dt as f32).clamp(1.0, 500.0);
        self.fps_smooth = self.fps_smooth * 0.90 + inst_fps * 0.10;

        let alt_agl = self.update_camera(dt);

        // Refresh window title ~4x/sec with live location & altitude
        if now.duration_since(self.last_title_update).as_millis() >= 250 {
            self.last_title_update = now;
            if let Some(win) = &self.window {
                let (nation, _) = current_nation_biome(&self.world, self.view.eye.truncate());
                win.set_title(&format!(
                    "Simulated Roshar — {} | ALT {} | {} | {:.0} FPS",
                    nation,
                    format_dist(alt_agl),
                    self.weather_mode.label(),
                    self.fps_smooth,
                ));
            }
        }

        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };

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

        self.last_stats = gpu.renderer.prepare(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &self.view,
            gpu.config.width,
            gpu.config.height,
        );

        let snap = HudSnapshot {
            view: &self.view,
            alt_agl,
            speed_mps: self.last_speed_mps,
            speed_dial: self.speed_dial,
            modifier_tag: self.last_modifier_tag,
            weather_label: self.weather_mode.label(),
            stats: self.last_stats,
            fps: self.fps_smooth,
            cursor_px: self.cursor_px,
            active_dest: self.active_dest,
        };
        gpu.hud.prepare(
            &gpu.queue,
            &self.world,
            gpu.config.width,
            gpu.config.height,
            &snap,
        );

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
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("roshar hud pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gpu.hud.draw(&mut pass);
        }

        gpu.queue.submit(Some(encoder.finish()));
        frame.present();
    }

    fn print_status(&self) {
        let alt = self.altitude_above_terrain();
        let s = self.last_stats;
        let size = self
            .window
            .as_ref()
            .map_or(self.initial_size, |w| w.inner_size());
        let (nation, biome) = current_nation_biome(&self.world, self.view.eye.truncate());
        println!(
            "Location: {nation} ({biome})\n\
             Camera:   --eye {:.1},{:.1},{:.1} --yaw {:.1} --pitch {:.1} --fov {:.1} --width {} --height {} | alt={:.1} m | speed_dial={:.2}x | weather={}\n\
             Stats:    lod0={} detail={} max_lod={} tris={} solids={} flora={} cached={}",
            self.view.eye.x,
            self.view.eye.y,
            self.view.eye.z,
            self.view.yaw.to_degrees(),
            self.view.pitch.to_degrees(),
            self.view.fov.to_degrees(),
            size.width,
            size.height,
            alt,
            self.speed_dial,
            self.weather_mode.label(),
            s.lod0_regions_drawn,
            s.detail_nodes_drawn,
            s.max_lod_active,
            s.terrain_triangles,
            s.solid_instances,
            s.flora_instances,
            s.cached_zones,
        );
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = WindowAttributes::default()
            .with_title("Simulated Roshar — Orbital to Ground Explorer")
            .with_inner_size(self.initial_size);
        match event_loop.create_window(attrs) {
            Ok(win) => {
                let win = Arc::new(win);
                if let Err(err) = self.init_gpu(win.clone()) {
                    eprintln!("roshar-window GPU init failed: {err:#}");
                    event_loop.exit();
                    return;
                }
                self.window = Some(win);
            }
            Err(err) => {
                eprintln!("roshar-window failed to create window: {err:#}");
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
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.resize(size.width, size.height);
                    self.view.aspect = size.width.max(1) as f32 / size.height.max(1) as f32;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_px = Some((position.x as f32, position.y as f32));
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_px = None;
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed {
                    if button == MouseButton::Left
                        && let Some((px, py)) = self.cursor_px
                        && let Some(action) =
                            self.gpu.as_ref().and_then(|g| g.hud.handle_click(px, py))
                    {
                        self.apply_action(action);
                        return;
                    }
                    let over_ui = self
                        .cursor_px
                        .zip(self.gpu.as_ref())
                        .is_some_and(|((px, py), g)| g.hud.wants_pointer(px, py));
                    if !over_ui && matches!(button, MouseButton::Left | MouseButton::Right) {
                        self.dragging = true;
                    }
                } else if matches!(button, MouseButton::Left | MouseButton::Right) {
                    self.dragging = false;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scroll = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(pos) => pos.y / 60.0,
                };
                // Scroll inside World Atlas drawer when hovering it
                if let Some((px, py)) = self.cursor_px
                    && let Some(gpu) = self.gpu.as_mut()
                    && gpu.hud.atlas_open
                    && gpu.hud.wants_pointer(px, py)
                {
                    gpu.hud.scroll_atlas(scroll as f32);
                    return;
                }
                // Shift + Scroll adjusts persistent speed dial smoothly!
                if self.keys.contains(&KeyCode::ShiftLeft)
                    || self.keys.contains(&KeyCode::ShiftRight)
                {
                    if scroll > 0.0 {
                        self.adjust_speed_dial(1.25);
                    } else if scroll < 0.0 {
                        self.adjust_speed_dial(1.0 / 1.25);
                    }
                    return;
                }
                let alt = self.altitude_above_terrain();
                let step = (alt * 0.28 * self.speed_dial.sqrt()).clamp(4.0, 650_000.0);
                self.view.eye += self.view.forward().as_dvec3() * (scroll * step);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let pressed = event.state == ElementState::Pressed;
                if pressed {
                    self.keys.insert(code);
                } else {
                    self.keys.remove(&code);
                }

                if pressed && !event.repeat {
                    match code {
                        KeyCode::Escape => {
                            if self.gpu.as_ref().is_some_and(|g| g.hud.atlas_open) {
                                self.apply_action(HudAction::ToggleAtlas);
                            } else {
                                event_loop.exit();
                            }
                        }
                        KeyCode::KeyM | KeyCode::Tab => self.apply_action(HudAction::ToggleAtlas),
                        KeyCode::F1 => self.apply_action(HudAction::ToggleHud),
                        KeyCode::KeyH => self.apply_action(HudAction::CycleWeather),
                        KeyCode::KeyG => self.apply_action(HudAction::ToggleOrbitGround),
                        KeyCode::BracketLeft | KeyCode::Minus => {
                            self.apply_action(HudAction::SpeedDown)
                        }
                        KeyCode::BracketRight | KeyCode::Equal => {
                            self.apply_action(HudAction::SpeedUp)
                        }
                        KeyCode::Backspace => {
                            self.speed_dial = 1.0;
                            println!("Speed dial reset to 1.0x");
                        }
                        KeyCode::ArrowUp => {
                            if let Some(gpu) = self.gpu.as_mut()
                                && gpu.hud.atlas_open
                            {
                                gpu.hud.move_selection(-1);
                            }
                        }
                        KeyCode::ArrowDown => {
                            if let Some(gpu) = self.gpu.as_mut()
                                && gpu.hud.atlas_open
                            {
                                gpu.hud.move_selection(1);
                            }
                        }
                        KeyCode::Enter => {
                            if let Some(idx) = self
                                .gpu
                                .as_ref()
                                .filter(|g| g.hud.atlas_open)
                                .map(|g| g.hud.selected_dest)
                            {
                                self.apply_action(HudAction::TeleportDestination(idx));
                            }
                        }
                        KeyCode::KeyP => self.print_status(),
                        KeyCode::Digit1 => self.apply_action(HudAction::TeleportDestination(0)),
                        KeyCode::Digit2 => self.apply_action(HudAction::TeleportDestination(1)),
                        KeyCode::Digit3 => self.apply_action(HudAction::TeleportDestination(2)),
                        KeyCode::Digit4 => self.apply_action(HudAction::TeleportDestination(3)),
                        KeyCode::Digit5 => self.apply_action(HudAction::TeleportDestination(4)),
                        KeyCode::Digit6 => self.apply_action(HudAction::TeleportDestination(5)),
                        KeyCode::Digit7 => self.apply_action(HudAction::TeleportDestination(6)),
                        KeyCode::Digit8 => self.apply_action(HudAction::TeleportDestination(7)),
                        KeyCode::Digit9 => self.apply_action(HudAction::TeleportDestination(8)),
                        KeyCode::Digit0 => self.apply_action(HudAction::TeleportDestination(9)),
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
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
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && self.dragging
        {
            let sens = 0.0032_f32;
            self.view.yaw -= dx as f32 * sens;
            self.view.pitch = (self.view.pitch - dy as f32 * sens)
                .clamp(-89.5_f32.to_radians(), 89.5_f32.to_radians());
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }
}

fn find_site(world: &WorldPack, needle: &str) -> Option<DVec2> {
    let lower = needle.to_ascii_lowercase();
    world
        .spots
        .iter()
        .find(|s| s.name.to_ascii_lowercase().contains(&lower))
        .map(|s| s.center)
        .or_else(|| {
            world
                .settlements
                .iter()
                .find(|s| s.name.to_ascii_lowercase().contains(&lower))
                .map(|s| s.pos)
        })
        .or_else(|| {
            world
                .landmarks
                .iter()
                .find(|l| l.name.to_ascii_lowercase().contains(&lower))
                .map(|l| l.pos.truncate())
        })
        .or_else(|| {
            world
                .nations
                .iter()
                .find(|n| {
                    n.name.to_ascii_lowercase().contains(&lower)
                        || n.slug.to_ascii_lowercase().contains(&lower)
                })
                .map(|n| n.center)
        })
}

fn safe_eye(world: &WorldPack, xy: DVec2, z: f64, clearance: f64) -> DVec3 {
    let gz = sample_ground(world, xy);
    DVec3::new(xy.x, xy.y, z.max(gz + clearance))
}

fn destination_view(world: &WorldPack, kind: DestKind, aspect: f32, time: f32) -> View {
    match kind {
        DestKind::Orbital => View {
            eye: DVec3::new(WORLD_WIDTH_M * 0.50, WORLD_HEIGHT_M * 0.14, 3_200_000.0),
            yaw: 90.0_f32.to_radians(),
            pitch: -72.0_f32.to_radians(),
            fov: 62.0_f32.to_radians(),
            aspect,
            time,
        },
        DestKind::RegionalEast => {
            let target = DVec3::new(4_180_000.0, 1_150_000.0, 180.0);
            let eye = DVec3::new(4_150_000.0, 520_000.0, 460_000.0);
            look_at(eye, target, 55.0, aspect, time)
        }
        DestKind::Urithiru => {
            // West-facing 10 semicircular stepped tiers & U-shaped 10-Oathgate plateau
            let p = find_site(world, "urithiru").unwrap_or(DVec2::new(2_420_736.0, 1_257_472.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-1_820.0, -1_140.0), gz + 540.0, 140.0);
            look_at(
                eye,
                DVec3::new(p.x - 20.0, p.y, gz + 220.0),
                50.0,
                aspect,
                time,
            )
        }
        DestKind::Yeddaw => {
            let p = find_site(world, "yeddaw").unwrap_or(DVec2::new(1_765_376.0, 1_044_480.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-430.0, -390.0), gz + 175.0, 80.0);
            look_at(eye, DVec3::new(p.x, p.y, gz - 4.0), 56.0, aspect, time)
        }
        DestKind::Azimir => {
            let p = find_site(world, "azimir").unwrap_or(DVec2::new(1_937_408.0, 1_126_400.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(560.0, -520.0), gz + 215.0, 90.0);
            look_at(
                eye,
                DVec3::new(p.x + 80.0, p.y - 60.0, gz + 35.0),
                55.0,
                aspect,
                time,
            )
        }
        DestKind::Kharbranth => {
            let p = find_site(world, "kharbranth").unwrap_or(DVec2::new(3_083_650.0, 839_800.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-320.0, -560.0), 118.0, 45.0);
            look_at(
                eye,
                DVec3::new(p.x + 120.0, p.y + 220.0, gz + 48.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::ThaylenCity => {
            let p = find_site(world, "thaylen").unwrap_or(DVec2::new(3_157_150.0, 472_000.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-780.0, -140.0), 155.0, 60.0);
            look_at(
                eye,
                DVec3::new(p.x + 160.0, p.y, gz + 32.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Narak => {
            let p = find_site(world, "narak").unwrap_or(DVec2::new(4_501_504.0, 937_984.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-640.0, -620.0), gz + 360.0, 140.0);
            look_at(
                eye,
                DVec3::new(p.x + 20.0, p.y, gz + 12.0),
                55.0,
                aspect,
                time,
            )
        }
        DestKind::Purelake => {
            let p = find_site(world, "fu abra")
                .or_else(|| find_site(world, "purelake"))
                .unwrap_or(DVec2::new(2_281_472.0, 1_691_648.0));
            let eye = DVec3::new(p.x - 105.0, p.y - 95.0, 24.0);
            look_at(
                eye,
                DVec3::new(p.x + 10.0, p.y + 8.0, 3.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Shinovar => {
            let p = find_site(world, "ayabiza").unwrap_or(DVec2::new(1_008_904.0, 1_903_948.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(225.0, -235.0), gz + 54.0, 32.0);
            look_at(
                eye,
                DVec3::new(p.x - 15.0, p.y + 20.0, gz + 14.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Akinah => {
            let p = find_site(world, "akinah").unwrap_or(DVec2::new(419_060.0, 1_496_828.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(240.0, -1_520.0), 135.0, 45.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 6.0), 55.0, aspect, time)
        }
        DestKind::ReluNa => {
            let p = find_site(world, "relu-na")
                .or_else(|| find_site(world, "tai-na"))
                .unwrap_or(DVec2::new(2_666_496.0, 2_281_472.0));
            let gz = sample_ground(world, p);
            let eye = DVec3::new(p.x + 210.0, p.y - 520.0, 145.0);
            look_at(
                eye,
                DVec3::new(p.x, p.y, gz * 0.45 + 14.0),
                55.0,
                aspect,
                time,
            )
        }
        DestKind::Kholinar => {
            let p = find_site(world, "kholinar").unwrap_or(DVec2::new(4_108_288.0, 1_699_840.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-820.0, -1_020.0), gz + 330.0, 80.0);
            look_at(
                eye,
                DVec3::new(p.x + 20.0, p.y - 40.0, gz + 10.0),
                55.0,
                aspect,
                time,
            )
        }
        DestKind::AlethiWarcamps => {
            let p = find_site(world, "warcamp").unwrap_or(DVec2::new(4_362_240.0, 970_752.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-165.0, -130.0), gz + 58.0, 22.0);
            look_at(
                eye,
                DVec3::new(p.x + 25.0, p.y + 15.0, gz + 12.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Kasitor => {
            let p = find_site(world, "kasitor").unwrap_or(DVec2::new(1_272_050.0, 2_383_500.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-760.0, 580.0), 108.0, 35.0);
            look_at(
                eye,
                DVec3::new(p.x - 160.0, p.y + 135.0, gz + 20.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::Rathalas => {
            let p = find_site(world, "rathalas").unwrap_or(DVec2::new(4_138_000.0, 1_272_000.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-720.0, -35.0), gz + 85.0, 38.0);
            look_at(
                eye,
                DVec3::new(p.x + 120.0, p.y, gz + 20.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::NightwatcherValley => {
            let core = DVec2::new(2_347_008.0, 1_105_920.0);
            let dir_ne = DVec2::new(0.819152, 0.573576);
            let eye_xy = core + dir_ne * 1_850.0;
            let gz = sample_ground(world, eye_xy);
            let eye = DVec3::new(eye_xy.x, eye_xy.y, gz + 108.0);
            let target_xy = core - dir_ne * 250.0;
            let tz = sample_ground(world, target_xy);
            look_at(
                eye,
                DVec3::new(target_xy.x, target_xy.y, tz + 12.0),
                58.0,
                aspect,
                time,
            )
        }
        DestKind::FrostlandsCrypts => {
            let p =
                find_site(world, "shallow crypts").unwrap_or(DVec2::new(4_388_550.0, 443_600.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-240.0, -490.0), 82.0, 32.0);
            look_at(
                eye,
                DVec3::new(p.x + 40.0, p.y + 60.0, gz + 16.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::HorneaterPeaks => {
            let (p, tz, _) = roshar_gen::find_horneater_pool_vista(world);
            let gz = (tz as f64).max(sample_ground(world, p));
            let eye = safe_eye(world, p + DVec2::new(-165.0, -135.0), gz + 65.0, 28.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 6.0), 56.0, aspect, time)
        }
        DestKind::Vedenar => {
            let p = find_site(world, "vedenar").unwrap_or(DVec2::new(3_303_600.0, 1_096_000.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-460.0, -440.0), gz + 185.0, 65.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 18.0), 56.0, aspect, time)
        }
        DestKind::Hearthstone => {
            let p = find_site(world, "hearthstone").unwrap_or(DVec2::new(3_925_000.0, 1_915_000.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-230.0, -210.0), gz + 86.0, 28.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 12.0), 56.0, aspect, time)
        }
        DestKind::MistedPass => {
            let p = DVec2::new(1_351_680.0, 1_662_976.0);
            let gz = sample_ground(world, p);
            let eye = safe_eye(
                world,
                p + DVec2::new(2_800.0, -1_200.0),
                gz + 1_150.0,
                260.0,
            );
            look_at(
                eye,
                DVec3::new(p.x - 1_500.0, p.y, gz - 120.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::RiverLait => {
            let (p, tz) = roshar_gen::find_river_lait_vista(world);
            let gz = (tz as f64).max(sample_ground(world, p));
            let eye = safe_eye(world, p + DVec2::new(-145.0, -105.0), gz + 48.0, 22.0);
            look_at(
                eye,
                DVec3::new(p.x + 15.0, p.y + 10.0, gz + 4.0),
                56.0,
                aspect,
                time,
            )
        }
        DestKind::ShepherdHut => {
            let p = roshar_gen::find_nearest_shepherd_hut(
                world,
                DVec2::new(3_950_000.0, 1_550_000.0),
                5_000.0,
            )
            .map(|h| h.0)
            .unwrap_or(DVec2::new(3_950_000.0, 1_550_000.0));
            let gz = sample_ground(world, p);
            let eye = safe_eye(world, p + DVec2::new(-32.0, -26.0), gz + 12.5, 6.0);
            look_at(eye, DVec3::new(p.x, p.y, gz + 2.5), 56.0, aspect, time)
        }
    }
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

fn main() -> Result<()> {
    let cli = Cli::parse();
    let bytes = std::fs::read(&cli.world)
        .with_context(|| format!("failed to read world pack at {}", cli.world.display()))?;
    let world = Arc::new(
        decode_world(&bytes)
            .map_err(|e| anyhow!("failed to decode {}: {e}", cli.world.display()))?,
    );
    roshar_gen::prepare_world(&world).map_err(|e| anyhow!("{}: {e}", cli.world.display()))?;
    eprintln!(
        "Loaded Roshar world pack: {} regions, {} nations, {} settlements, {} landmarks, {} spots",
        world.regions.len(),
        world.nations.len(),
        world.settlements.len(),
        world.landmarks.len(),
        world.spots.len(),
    );

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(world, &cli);
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_descend_into_valleys_and_recover_from_a_wheel_overshoot() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../world/build/roshar.world"
        );
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let world = Arc::new(decode_world(&bytes).unwrap());
        let cli = Cli::try_parse_from([
            "roshar-window",
            "--eye",
            "2534102.4,1036738.3,892.9",
            "--heading",
            "50.4",
            "--pitch",
            "-41.5",
            "--fov",
            "62",
            "--width",
            "2556",
            "--height",
            "692",
        ])
        .unwrap();
        let mut app = App::new(world, &cli);
        assert!(app.active_dest.is_none());
        assert_eq!(app.view.eye, DVec3::new(2_534_102.4, 1_036_738.3, 892.9));
        assert_eq!(app.view.yaw, 39.6f32.to_radians());
        assert_eq!(app.view.pitch, (-41.5f32).to_radians());
        assert_eq!(app.view.fov, 62.0f32.to_radians());
        assert_eq!(app.view.aspect, 2556. / 692.);
        // First the reported view southeast of Urithiru, then another
        // valley where the regional grid also puts the floor in midair.
        for xy in [
            DVec2::new(2_534_102.4, 1_036_738.3),
            DVec2::new(2_624_182.8, 1_118_038.6),
        ] {
            let z = roshar_gen::sample_height(&app.world, xy) as f64;
            let coarse = app.world.sample_macro_height(xy) as f64;
            assert!(coarse > z + 50.0, "test requires a deep valley");
            app.view.eye = xy.extend(coarse + 5.0);
            app.keys.insert(KeyCode::KeyC);
            for _ in 0..600 {
                app.update_camera(1.0 / 60.0);
            }
            assert!((app.view.eye.z - z - EYE_HEIGHT).abs() < 1e-6);
            assert_eq!(app.velocity.z, 0.0);

            app.keys.clear();
            app.view.eye.z = z - 10.0;
            let alt = app.update_camera(1.0 / 60.0);
            assert!((alt - EYE_HEIGHT).abs() < 1e-6);
            assert!((app.view.eye.z - z - EYE_HEIGHT).abs() < 1e-6);
        }
        app.view.eye = DVec3::new(-100.0, 0.0, -50.0);
        app.update_camera(1.0 / 60.0);
        assert_eq!(app.view.eye.z, EYE_HEIGHT);
    }
}
