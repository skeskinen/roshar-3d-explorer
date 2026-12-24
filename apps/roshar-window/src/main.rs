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
//! - `V`: on foot and back into the air, `N`: sound on, low or off
//! - `F1`: toggle Explorer HUD (clean screenshot mode)
//! - `T`: timeline (arrow keys, `Home`, `End`), `K`: calendar, `L`: layers, `R`: measure
//! - `P`: print current camera pose + `FrameStats`, and copy a command that shows this view
//! - On a touch screen: drag to look, spread two fingers to move forward
//!
//! The same program runs in a browser; `tools/web/build.py` makes the page.

mod app;
#[path = "../../camera.rs"]
mod camera;
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
#[cfg_attr(not(target_arch = "wasm32"), path = "native.rs")]
mod platform;
mod settings;
#[cfg(not(target_arch = "wasm32"))]
mod speaker;

use std::{path::PathBuf, sync::Arc};

use anyhow::{Result, anyhow};
use clap::Parser;
use roshar_pack::{WorldPack, codec::decode_world};
use winit::event_loop::{ControlFlow, EventLoop};

use app::App;
use settings::Settings;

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
    #[arg(long, default_value_t = if cfg!(target_arch = "wasm32") { 450 } else { 900 })]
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

fn read_world(bytes: &[u8]) -> Result<Arc<WorldPack>> {
    let world = Arc::new(decode_world(bytes).map_err(|e| anyhow!("failed to decode it: {e}"))?);
    roshar_gen::prepare_world(&world).map_err(|e| anyhow!("{e}"))?;
    platform::log(&format!(
        "Loaded Roshar world pack: {} regions, {} nations, {} settlements, {} landmarks, {} spots",
        world.regions.len(),
        world.nations.len(),
        world.settlements.len(),
        world.landmarks.len(),
        world.spots.len(),
    ));
    Ok(world)
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<()> {
    use anyhow::Context;

    let cli = Cli::parse();
    let world = std::fs::read(&cli.world)
        .map_err(Into::into)
        .and_then(|bytes| read_world(&bytes))
        .with_context(|| format!("the world pack at {}", cli.world.display()))?;
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(world, &cli, Settings::load(), platform::Crew)?;
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use winit::platform::web::EventLoopExtWebSys;

    async fn start() -> Result<()> {
        // A bad address still shows the world.
        let cli = Cli::try_parse_from(platform::arguments()).unwrap_or_else(|err| {
            platform::log(&err.to_string());
            Cli::parse_from(["roshar-window"])
        });
        let bytes = platform::fetch("roshar.world").await?;
        let crew = platform::Crew::hire(&bytes);
        let world = read_world(&bytes)?;
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Poll);
        event_loop.spawn_app(App::new(world, &cli, Settings::load(), crew)?);
        Ok(())
    }
    console_error_panic_hook::set_once();
    if platform::is_worker() {
        platform::work();
        return;
    }
    platform::run(async {
        if let Err(err) = start().await {
            platform::fail(&format!("{err:#}"));
        }
    });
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
}
