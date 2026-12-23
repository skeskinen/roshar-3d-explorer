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
//! - `F3` (or the US `/` key): search; click a name on the map to read about it
//! - `G`: toggle between scenic ground altitude and regional/orbital overview
//! - `X`: to Shadesmar and back
//! - `H`: cycle weather (Clear -> Approaching Highstorm -> Highstorm Impact)
//! - `F1`: toggle Explorer HUD (clean screenshot mode)
//! - `T`: timeline (arrow keys, `Home`, `End`), `K`: calendar, `L`: layers, `R`: measure
//! - `P`: print current camera pose + `FrameStats`, and copy a command that shows this view

#[path = "../../camera.rs"]
mod camera;
mod settings;

use std::{path::PathBuf, sync::Arc, time::Instant};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use roshar_pack::{WorldPack, codec::decode_world};
use roshar_render::{DEPTH_CLEAR, DEPTH_FORMAT, Renderer, SAMPLE_COUNT, lod::TerrainConfig};
use roshar_ui::{Explorer, HudRenderer, Key, Realm, hud::format_dist, realm::location};
use settings::Settings;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowAttributes, WindowId},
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

    /// Start in Shadesmar.
    #[arg(long)]
    shadesmar: bool,

    /// Open an entry, such as `places/kholinar` or `events/boots`. The view moves there, unless it is
    /// given with --eye.
    #[arg(long, value_name = "ID")]
    open: Option<String>,

    /// Like --open, for an event with a scene in `world/scenes`: the place as it was then.
    #[arg(long, value_name = "ID", conflicts_with_all = ["open", "shadesmar"])]
    scene: Option<String>,

    /// Show the welcome again.
    #[arg(long)]
    welcome: bool,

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
    hud: HudRenderer,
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

/// Open a web page in the user's browser.
fn open_url(url: &str) {
    let (program, args): (_, &[&str]) = if cfg!(target_os = "windows") {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    if let Err(err) = std::process::Command::new(program)
        .args(args)
        .arg(url)
        .spawn()
    {
        eprintln!("Could not open {url}: {err}");
    }
}

struct App {
    explorer: Explorer,
    settings: Settings,
    /// Kept for as long as the program runs: on Linux the text goes with it.
    clipboard: Option<arboard::Clipboard>,
    terrain: TerrainConfig,
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,

    last_frame: Instant,
    start_time: Instant,
    last_title_update: Instant,
    fps_smooth: f32,
}

impl App {
    fn new(world: Arc<WorldPack>, cli: &Cli, settings: Settings) -> Result<Self> {
        let terrain = TerrainConfig {
            slots: cli.terrain_slots,
            ..TerrainConfig::default()
        };
        let now = Instant::now();
        let aspect = cli.width as f32 / cli.height.max(1) as f32;
        let view = cli.camera.view(aspect, 0.0);
        let size = (cli.width, cli.height);
        let mut explorer = Explorer::start(world, view, size, Realm::of(cli.shadesmar));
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
        if cli.welcome || !settings.welcomed {
            explorer.hud.open_welcome();
        }
        Ok(Self {
            explorer,
            settings,
            clipboard: None,
            terrain,
            window: None,
            gpu: None,
            last_frame: now,
            start_time: now,
            last_title_update: now,
            fps_smooth: 60.0,
        })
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
        let world = &self.explorer.world;
        let mut renderer =
            Renderer::with_terrain(&device, &queue, format, world.clone(), self.terrain);
        renderer.set_world(&self.explorer.world);
        renderer.set_weather(self.explorer.weather());
        let hud = HudRenderer::new(&device, &queue, format, world);

        self.explorer.resize(w, h);
        self.explorer.hud.scale = window.scale_factor() as f32;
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

    fn render_frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f64().clamp(0.001, 0.1);
        self.last_frame = now;
        let inst_fps = (1.0 / dt as f32).clamp(1.0, 500.0);
        self.fps_smooth = self.fps_smooth * 0.90 + inst_fps * 0.10;

        let explorer = &mut self.explorer;
        for url in explorer.open_urls.drain(..) {
            open_url(&url);
        }
        if let Some(text) = explorer.copied.take() {
            if self.clipboard.is_none() {
                self.clipboard = arboard::Clipboard::new().ok();
            }
            let copied = self.clipboard.as_mut().map(|c| c.set_text(text));
            if !matches!(copied, Some(Ok(()))) {
                eprintln!("The clipboard can't be reached; the command is printed above.");
            }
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
        explorer.last_stats = gpu.renderer.prepare(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &explorer.view,
            gpu.config.width,
            gpu.config.height,
        );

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
        let attrs = WindowAttributes::default()
            .with_title("Simulated Roshar — Orbital to Ground Explorer")
            .with_inner_size(PhysicalSize::new(
                self.explorer.size.0,
                self.explorer.size.1,
            ));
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
                    self.explorer.resize(size.width, size.height);
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.explorer.hud.scale = scale_factor as f32;
            }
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
                } else if self.explorer.key_pressed(key, event.repeat) {
                    event_loop.exit();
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
    let mut app = App::new(world, &cli, Settings::load())?;
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_arguments_match_the_coordinates_on_screen() {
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
        ])
        .unwrap();
        let view = cli.camera.view(2556. / 692., 0.0).unwrap();
        assert_eq!(view.eye.to_array(), [2_534_102.4, 1_036_738.3, 892.9]);
        assert_eq!(view.yaw, 39.6f32.to_radians());
        assert_eq!(view.pitch, (-41.5f32).to_radians());
        assert_eq!(view.fov, 62.0f32.to_radians());
        assert_eq!(view.aspect, 2556. / 692.);
    }

    #[test]
    fn keys_of_the_window_reach_the_explorer() {
        assert_eq!(map_key(KeyCode::KeyM), Some(Key::Char('m')));
        assert_eq!(map_key(KeyCode::Digit0), Some(Key::Char('0')));
        assert_eq!(map_key(KeyCode::ShiftRight), Some(Key::Shift));
        assert_eq!(map_key(KeyCode::F5), None);
    }
}
