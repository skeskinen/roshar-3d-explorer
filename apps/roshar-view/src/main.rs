//! `roshar-view`: Headless offscreen wgpu verification renderer for Simulated Roshar.
//!
//! Renders single camera views or the complete verification preset suite
//! in a single GPU session, settling all quadtree LODs before each capture and
//! reporting per-shot `FrameStats`.

mod bench;
#[path = "../../camera.rs"]
mod camera;
mod gpu;
mod people;
mod presets;
mod sequence;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use anyhow::{Context, Result, bail};
use clap::Parser;
use image::RgbaImage;
use roshar_render::{FrameStats, Nearby, Weather, lod::TerrainConfig};
use roshar_sound::{Mixer, Voice, wav};
use roshar_ui::{
    Explorer, Realm, Step, WeatherMode, parse_steps,
    places::{PICTURE_SIZE, close_view},
    realm::is_in_shadesmar,
};

use crate::{
    gpu::HeadlessGpu,
    presets::{PRESET_NAMES, ShotSpec, all_presets, build_preset},
};

#[derive(Parser, Debug)]
#[command(
    name = "roshar-view",
    about = "Headless offscreen wgpu renderer for Simulated Roshar"
)]
struct Args {
    /// Path to compiled `WorldPack` binary (`.world`).
    #[arg(long, default_value = "world/build/roshar.world")]
    world: PathBuf,

    /// Named camera preset to render (see `--list-presets`).
    #[arg(long, conflicts_with_all = ["all_presets", "eye"])]
    preset: Option<String>,

    /// Render the entire verification suite in one GPU process launch.
    #[arg(long, conflicts_with = "eye")]
    all_presets: bool,

    /// Fly paced 60 Hz camera paths through the interactive streaming path and report timings.
    #[arg(long, conflicts_with_all = ["all_presets", "preset", "eye"])]
    bench_fly: bool,

    /// With --bench-fly, run selection, streaming and uploads without submitting drawing passes.
    #[arg(long, requires = "bench_fly")]
    prepare_only: bool,

    /// Measure main-pass GPU cost per render layer at 720p, 1080p and 4K.
    #[arg(long, conflicts_with_all = ["all_presets", "preset", "eye", "bench_fly"])]
    bench_layers: bool,

    /// Terrain tiles kept in video memory, about 0.27 MB each (900 desktop, 450 low tier).
    #[arg(long, default_value_t = 900)]
    terrain_slots: usize,

    /// Capture consecutive 60 Hz frames along a named camera path (`zoom`, `fly`, `turn`, `peaks`, `chasms`) and report
    /// how much each frame deviates from smooth motion. Frames go to `--out-dir` if given.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["all_presets", "preset", "eye", "bench_fly", "bench_layers"])]
    sequence: Option<String>,

    /// Number of frames of `--sequence` (at least three).
    #[arg(long, default_value_t = 240)]
    frames: usize,

    /// Fully load every `--sequence` frame, so only detail-level changes remain, not streaming.
    #[arg(long)]
    settled: bool,

    /// List available camera preset names and exit.
    #[arg(long)]
    list_presets: bool,

    #[command(flatten)]
    camera: camera::Camera,

    /// Several views in one launch, which loads the world only once: `X,Y,Z,YAW,PITCH` or the name of a
    /// preset. A height such as `+40` is above the ground. The pictures go to `--out-dir` as 1.png, 2.png and so on.
    #[arg(long, value_name = "VIEW", num_args = 1.., requires = "out_dir",
          conflicts_with_all = ["all_presets", "preset", "eye", "open", "scene", "bench_fly", "bench_layers", "sequence"])]
    views: Vec<String>,

    /// One figure at moments of a movement, side by side: `stand`, `walk`, `run`, `start`, `stop`, `turn`, `back`,
    /// `side`; or a `crowd`. Several go to `--out-dir` as 1.png, 2.png and so on.
    #[arg(long, value_name = "MOVEMENT", num_args = 1.., requires = "out_dir",
          conflicts_with_all = ["all_presets", "preset", "eye", "views", "open", "scene", "bench_fly", "bench_layers", "sequence"])]
    strip: Vec<String>,

    /// Draw the explorer's interface over the picture, as `roshar-window` shows it.
    #[arg(long, conflicts_with_all = ["bench_fly", "bench_layers", "sequence"])]
    ui: bool,

    /// Open an entry of the lore, such as `places/kholinar` or `events/boots`, as `roshar-window`
    /// does; implies --ui. The view moves there, unless it is given with --eye.
    #[arg(long, value_name = "ID", conflicts_with_all = ["bench_fly", "bench_layers", "sequence"])]
    open: Option<String>,

    /// Show the place of an event as it was then, if it has a scene in `world/scenes`. The view is that
    /// of the scene, unless it is given with --eye.
    #[arg(long, value_name = "ID",
          conflicts_with_all = ["open", "shadesmar", "all_presets", "bench_fly", "bench_layers", "sequence"])]
    scene: Option<String>,

    /// Show places that changed for good as they were on this date, such as 1173.8 or -3000. With the
    /// interface the timeline decides.
    #[arg(long, value_name = "DATE", allow_hyphen_values = true,
          conflicts_with_all = ["ui", "open", "scene", "welcome", "input"])]
    date: Option<String>,

    /// Show the welcome of the first start; implies --ui.
    #[arg(long, conflicts_with_all = ["bench_fly", "bench_layers", "sequence"])]
    welcome: bool,

    /// Input to replay before the picture is taken, in pixels and seconds; implies --ui.
    /// Steps: `key:m`, `hold:w:1.5`, `move:X,Y`, `click:X,Y`, `drag:X,Y:X,Y`, `wheel:-3`, `wait:1`,
    /// `type:thaylen_city`.
    #[arg(long, value_name = "STEPS", value_parser = parse_input,
          conflicts_with_all = ["bench_fly", "bench_layers", "sequence"])]
    input: Option<Script>,

    /// What is heard during `--input`, as a WAV file.
    #[arg(long, value_name = "FILE", requires = "input")]
    sound: Option<PathBuf>,

    /// With `--sound`, also pictures of what is seen meanwhile, 15 a second, for a film: 0001.png and so on.
    #[arg(long, value_name = "DIR", requires = "sound")]
    film: Option<PathBuf>,

    /// Size of the interface, as on a screen with this many physical pixels per pixel.
    #[arg(long, default_value_t = 1.0, value_parser = ui_scale)]
    ui_scale: f32,
    /// The interface as fingers get it. A phone is about 390x844 at a scale of 1.
    #[arg(long)]
    touch: bool,

    /// Wall clock seconds for water ripples, wind sway, and clouds.
    #[arg(long, default_value_t = 12.5)]
    time: f32,

    /// Enable approaching Highstorm weather.
    #[arg(long, conflicts_with = "highstorm_impact")]
    highstorm: bool,

    /// Enable full Highstorm stormwall impact weather.
    #[arg(long, conflicts_with = "highstorm")]
    highstorm_impact: bool,

    /// The Everstorm, out of the west.
    #[arg(long, conflicts_with_all = ["highstorm", "highstorm_impact"])]
    everstorm: bool,

    /// A clear night with stars and the three moons.
    #[arg(long, conflicts_with_all = ["highstorm", "highstorm_impact", "everstorm"])]
    night: bool,

    /// Show Shadesmar: 1 for all of it, less for a moment on the way there.
    #[arg(long, value_name = "SHARE", num_args = 0..=1, default_value_t = 0.0, default_missing_value = "1")]
    shadesmar: f32,

    /// Render the picture of every place that the place panel shows, into this directory
    /// (`world/pictures`). Other arguments for views and sizes are ignored.
    #[arg(long, value_name = "DIR")]
    pictures: Option<PathBuf>,

    /// With `--pictures`, only the places whose id contains one of these.
    #[arg(long, requires = "pictures", num_args = 1..)]
    only: Vec<String>,

    /// Output PNG path for single-shot mode (`--preset` or `--eye`).
    #[arg(long)]
    out: Option<PathBuf>,

    /// Output directory for `--all-presets` mode.
    #[arg(long)]
    out_dir: Option<PathBuf>,

    /// Output image width in pixels.
    #[arg(long, default_value_t = 1280)]
    width: u32,

    /// Output image height in pixels.
    #[arg(long, default_value_t = 720)]
    height: u32,
}

fn custom(view: roshar_render::View) -> ShotSpec {
    ShotSpec {
        name: "custom",
        filename: "roshar_shot.png",
        description: "Custom camera view",
        view,
        weather: Weather::default(),
        figures: Vec::new(),
    }
}

/// Replay the input and write down what is heard meanwhile.
fn record(
    explorer: &mut Explorer,
    gpu: &mut HeadlessGpu,
    steps: &[Step],
    file: &Path,
    film: Option<&Path>,
) -> Result<()> {
    /// Moments for each picture of the film.
    const PICTURE: usize = 4;
    const RATE: u32 = 48_000;
    /// Moments between looks at people, fires and the like. Pictures come together with them, or steps that
    /// happen in a picture would not be heard.
    const EVERY: usize = PICTURE;
    let mut mixer = Mixer::new(RATE);
    mixer.loud = explorer.volume.share();
    let (mut samples, mut moments) = (Vec::new(), 0usize);
    let mut nearby = Nearby::default();
    let mut last = Vec::new();
    let mut failed = Ok(());
    if let Some(dir) = film {
        std::fs::create_dir_all(dir)?;
    }
    explorer.run_with(steps, &mut |explorer, dt| {
        explorer.view.time += dt as f32;
        if moments.is_multiple_of(EVERY) {
            nearby = gpu.nearby(explorer);
        } else {
            nearby.lightning.clear();
            nearby.treads.clear();
            nearby.cries.clear();
            nearby.blows.clear();
        }
        let (levels, shots) = explorer.listen(&nearby, dt);
        mixer.set(levels);
        for shot in shots {
            println!(
                "{:7.2} s: {:?} {:.2}",
                moments as f64 * dt,
                shot.sort,
                shot.level.gain
            );
            mixer.play(&shot);
        }
        let loud = |v: &Voice| levels[*v].gain > 0.02;
        let heard: Vec<_> = Voice::ALL.into_iter().filter(loud).collect();
        if heard != last {
            println!("{:7.2} s: {heard:?}", moments as f64 * dt);
            last = heard;
        }
        if let Some(dir) = film
            && moments.is_multiple_of(PICTURE)
            && failed.is_ok()
        {
            let path = dir.join(format!("{:04}.png", moments / PICTURE + 1));
            let (w, h) = explorer.size;
            failed = (gpu.render_explorer(explorer, explorer.weather()))
                .and_then(|(pixels, _)| save_png(&path, w, h, pixels));
        }
        moments += 1;
        let have = samples.len();
        let frames = (moments as f64 * dt * RATE as f64).round() as usize;
        samples.resize(frames * 2, 0.0);
        mixer.fill(&mut samples[have..]);
    });
    failed?;
    std::fs::write(file, wav(RATE, &samples))?;
    println!(
        "Wrote {:.1} s of sound to {}",
        samples.len() as f64 / 2.0 / RATE as f64,
        file.display()
    );
    Ok(())
}

#[derive(Clone, Debug)]
struct Script(Vec<Step>);

fn parse_input(s: &str) -> Result<Script, String> {
    parse_steps(s).map(Script)
}

fn ui_scale(s: &str) -> Result<f32, String> {
    s.parse()
        .ok()
        .filter(|v| (0.5..=4.0).contains(v))
        .ok_or_else(|| "must be between 0.5 and 4".into())
}

fn save_png(path: &Path, width: u32, height: u32, pixels: Vec<u8>) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create output directory {}", parent.display()))?;
    }
    let img = RgbaImage::from_raw(width, height, pixels)
        .context("pixel buffer size mismatch for image dimensions")?;
    img.save(path)
        .with_context(|| format!("failed to save PNG to {}", path.display()))?;
    Ok(())
}

fn print_stats(spec: &ShotSpec, out_path: &Path, elapsed_ms: f64, stats: &FrameStats) {
    println!(
        "[{}] {} -> {} ({elapsed_ms:.1} ms)\n  \
         eye=({:.1}, {:.1}, {:.1}) yaw={:.1}° pitch={:.1}° fov={:.1}°\n  \
         FrameStats {{ lod0_regions_drawn: {}, detail_nodes_drawn: {}, max_lod_active: {}, \
         terrain_triangles: {}, solid_instances: {}, flora_instances: {}, figures: {} ({} triangles), particles: {}, cached_zones: {}/{}, \
         tiles: {}/{} exact, texel_px: {:.2} }}",
        spec.name,
        spec.description,
        out_path.display(),
        spec.view.eye.x,
        spec.view.eye.y,
        spec.view.eye.z,
        spec.view.yaw.to_degrees(),
        spec.view.pitch.to_degrees(),
        spec.view.fov.to_degrees(),
        stats.lod0_regions_drawn,
        stats.detail_nodes_drawn,
        stats.max_lod_active,
        stats.terrain_triangles,
        stats.solid_instances,
        stats.flora_instances,
        stats.figures,
        stats.figure_triangles,
        stats.particles,
        stats.cached_zones,
        stats.terrain_slots,
        stats.tiles_exact,
        stats.tiles_wanted,
        stats.texel_px,
    );
}

/// Write `<id>.jpg` for every place, rendered at twice the size and scaled down.
fn place_pictures(
    world: Arc<roshar_pack::WorldPack>,
    dir: &Path,
    only: &[String],
    terrain: TerrainConfig,
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut gpu = HeadlessGpu::new(Arc::clone(&world), terrain)?;
    let (w, h) = PICTURE_SIZE;
    for entry in &world.lore.entries {
        let Some(id) = entry.id.strip_prefix("places/") else {
            continue;
        };
        if !only.is_empty() && !only.iter().any(|only| id.contains(only.as_str())) {
            continue;
        }
        let Some(view) = close_view(&world, entry, w as f32 / h as f32, 12.5) else {
            continue;
        };
        gpu.set_realm(Realm::of(is_in_shadesmar(entry)).share);
        let (pixels, _) = gpu.render(&view, Weather::default(), w * 2, h * 2)?;
        let large = RgbaImage::from_raw(w * 2, h * 2, pixels).context("picture size")?;
        let small = image::imageops::resize(&large, w, h, image::imageops::FilterType::Triangle);
        let path = dir.join(format!("{id}.jpg"));
        let file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, 82)
            .encode_image(&image::DynamicImage::ImageRgba8(small).to_rgb8())
            .with_context(|| format!("failed to save {}", path.display()))?;
        println!("{}", path.display());
    }
    Ok(())
}

fn main() -> Result<()> {
    let args = Args::parse();

    if args.list_presets {
        for (i, name) in PRESET_NAMES.iter().enumerate() {
            println!("{:02}_{name}.png  ({name})", i + 1);
        }
        return Ok(());
    }

    if args.width < 16 || args.height < 16 || args.width > 8192 || args.height > 8192 {
        bail!("--width and --height must be within 16..=8192");
    }

    let t_load = Instant::now();
    let raw = std::fs::read(&args.world)
        .with_context(|| format!("failed to read world pack {}", args.world.display()))?;
    let mut world = roshar_pack::codec::decode_world(&raw)
        .with_context(|| format!("failed to decode world pack {}", args.world.display()))?;
    if let Some(date) = &args.date {
        let date = roshar_ui::timeline::parse_date(date)
            .with_context(|| format!("'{date}' is no date of the Rosharan calendar"))?;
        world.era = world.era_of(date);
    }
    let world = Arc::new(world);
    roshar_gen::prepare_world(&world).map_err(anyhow::Error::msg)?;
    println!(
        "Loaded {} ({} regions, {} nations, {} settlements, {} landmarks, {} spots) in {:.1} ms",
        args.world.display(),
        world.regions.len(),
        world.nations.len(),
        world.settlements.len(),
        world.landmarks.len(),
        world.spots.len(),
        t_load.elapsed().as_secs_f64() * 1000.0
    );

    let aspect = args.width as f32 / args.height as f32;

    let terrain = TerrainConfig {
        slots: args.terrain_slots,
        ..TerrainConfig::default()
    };
    if let Some(path) = &args.sequence {
        return sequence::run(
            world,
            path,
            args.frames,
            args.settled,
            args.width,
            args.height,
            args.out_dir.as_deref(),
            terrain,
        );
    }
    if args.bench_layers {
        return bench::run_layers(world, args.time, terrain);
    }
    if args.bench_fly {
        return bench::run(
            world,
            args.width,
            args.height,
            args.time,
            terrain,
            args.prepare_only,
        );
    }

    if let Some(dir) = &args.pictures {
        return place_pictures(world, dir, &args.only, terrain);
    }

    // An entry or a scene brings its own view.
    let elsewhere = args.open.is_some() || args.scene.is_some();
    let no_view = args.camera.view(aspect, args.time).is_none();
    let preset = (args.preset.as_deref()).or((elsewhere && no_view).then_some("orbital_roshar"));

    let storm = if args.highstorm_impact {
        Some(Weather::highstorm_impact())
    } else if args.highstorm {
        Some(Weather::highstorm())
    } else {
        args.night
            .then(Weather::night)
            .or(args.everstorm.then(Weather::everstorm))
    };

    // Build shot list BEFORE opening GPU so any CLI or preset errors fail fast without touching GPU.
    let shots: Vec<(ShotSpec, PathBuf)> = if args.all_presets {
        let out_dir = args
            .out_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("shots"));
        all_presets(&world, aspect, args.time)
            .into_iter()
            .map(|mut spec| {
                spec.weather = storm.unwrap_or(spec.weather);
                let path = out_dir.join(spec.filename);
                (spec, path)
            })
            .collect()
    } else if !args.strip.is_empty() {
        let out_dir = args.out_dir.clone().unwrap_or_default();
        let mut shots = Vec::new();
        for (i, name) in args.strip.iter().enumerate() {
            let mut spec = people::strip(&world, name, aspect, args.time)?;
            spec.weather = storm.unwrap_or(spec.weather);
            shots.push((spec, out_dir.join(format!("{}.png", i + 1))));
        }
        shots
    } else if !args.views.is_empty() {
        let out_dir = args.out_dir.clone().unwrap_or_default();
        let mut shots = Vec::new();
        for (i, text) in args.views.iter().enumerate() {
            let numbers: Option<Vec<f64>> = text.split(',').map(|n| n.parse().ok()).collect();
            let mut spec = match numbers.as_deref() {
                Some(&[x, y, mut z, yaw, pitch]) => custom(roshar_render::View {
                    eye: {
                        let xy = glam::DVec2::new(x, y);
                        if text.split(',').nth(2).is_some_and(|z| z.starts_with('+')) {
                            z += roshar_gen::camera_ground_z(&world, xy);
                        }
                        xy.extend(z)
                    },
                    yaw: (yaw as f32).to_radians(),
                    pitch: (pitch as f32).to_radians(),
                    fov: 56f32.to_radians(),
                    aspect,
                    time: args.time,
                }),
                Some(_) => bail!("--views: '{text}' is not X,Y,Z,YAW,PITCH"),
                None => build_preset(&world, text, aspect, args.time)?,
            };
            spec.weather = storm.unwrap_or(spec.weather);
            shots.push((spec, out_dir.join(format!("{}.png", i + 1))));
        }
        shots
    } else if let Some(preset_name) = preset {
        let mut spec = build_preset(&world, preset_name, aspect, args.time)?;
        spec.weather = storm.unwrap_or(spec.weather);
        let path = args
            .out
            .clone()
            .or_else(|| args.out_dir.as_ref().map(|d| d.join(spec.filename)))
            .unwrap_or_else(|| PathBuf::from(spec.filename));
        vec![(spec, path)]
    } else if let Some(view) = args.camera.view(aspect, args.time) {
        let mut spec = custom(view);
        spec.weather = storm.unwrap_or_default();
        let path = args
            .out
            .clone()
            .unwrap_or_else(|| PathBuf::from(spec.filename));
        vec![(spec, path)]
    } else {
        bail!(
            "specify --all-presets, --preset NAME, or --eye X,Y,Z (try --help or --list-presets)"
        );
    };

    let t_gpu = Instant::now();
    let mut gpu = HeadlessGpu::new(Arc::clone(&world), terrain)?;
    println!(
        "Initialized headless GPU [{}] in {:.1} ms",
        gpu.adapter_name(),
        t_gpu.elapsed().as_secs_f64() * 1000.0
    );

    let t_total = Instant::now();
    let shot_count = shots.len();
    for (mut spec, out_path) in shots {
        let t_shot = Instant::now();
        gpu.set_figures(&spec.figures);
        let with_hud = args.ui || args.welcome || args.input.is_some() || args.open.is_some();
        let (pixels, stats) = if with_hud || args.scene.is_some() {
            let size = (args.width, args.height);
            let realm = Realm {
                shadesmar: args.shadesmar > 0.0,
                share: args.shadesmar,
            };
            let mut explorer = Explorer::start(Arc::clone(&world), Some(spec.view), size, realm);
            let mode = WeatherMode::of(&spec.weather);
            explorer.weather_mode = mode;
            explorer.hud.scale = args.ui_scale;
            explorer.hud.touch = args.touch;
            if args.welcome {
                explorer.hud.open_welcome();
            }
            let stay = spec.name == "custom";
            if let Some(id) = &args.open
                && !explorer.open(id, stay)
            {
                bail!("there is no entry '{id}' in world/lore");
            }
            if let Some(id) = &args.scene
                && !explorer.open_scene(id, stay)
            {
                bail!("there is no scene '{id}' in world/scenes");
            }
            if let Some(Script(steps)) = &args.input {
                match &args.sound {
                    Some(file) => {
                        record(&mut explorer, &mut gpu, steps, file, args.film.as_deref())?
                    }
                    None => explorer.run(steps),
                }
            }
            for url in &explorer.open_urls {
                println!("Would open {url} in the browser");
            }
            // A preset may have its own light; keep it unless the script changed the weather.
            let weather = if explorer.weather_mode == mode {
                explorer.with_scene_light(spec.weather)
            } else {
                explorer.weather()
            };
            spec.view = explorer.view;
            if with_hud {
                gpu.render_explorer(&mut explorer, weather)?
            } else {
                gpu.set_world(&explorer.world);
                gpu.render(&spec.view, weather, args.width, args.height)?
            }
        } else {
            gpu.set_realm(args.shadesmar);
            gpu.render(&spec.view, spec.weather, args.width, args.height)?
        };
        save_png(&out_path, args.width, args.height, pixels)?;
        let elapsed_ms = t_shot.elapsed().as_secs_f64() * 1000.0;
        print_stats(&spec, &out_path, elapsed_ms, &stats);
    }

    println!(
        "Rendered {} shot(s) at {}x{} in {:.2} s total.",
        shot_count,
        args.width,
        args.height,
        t_total.elapsed().as_secs_f64()
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_explorer_heading_with_custom_eye() {
        let args = ["roshar-view", "--eye", "2624182.8,1118038.6,109.0"];
        let with = |extra: &[&str]| Args::try_parse_from(args.iter().chain(extra));
        assert_eq!(with(&[]).unwrap().camera.view(1.0, 0.0).unwrap().yaw, 0.0);
        assert_eq!(
            with(&["--heading", "050.0"])
                .unwrap()
                .camera
                .view(1.0, 0.0)
                .unwrap()
                .yaw,
            40f32.to_radians()
        );
        assert_eq!(
            with(&["--heading", "0"])
                .unwrap()
                .camera
                .view(1.0, 0.0)
                .unwrap()
                .yaw,
            90f32.to_radians()
        );
        assert_eq!(
            with(&["--yaw", "-140"])
                .unwrap()
                .camera
                .view(1.0, 0.0)
                .unwrap()
                .yaw,
            -140f32.to_radians()
        );
        assert!(with(&["--heading", "50", "--yaw", "40"]).is_err());
        assert!(with(&["--pitch", "NaN"]).is_err());
        assert!(with(&["--fov", "180"]).is_err());
        assert!(with(&["--preset", "urithiru"]).is_err());
        assert!(Args::try_parse_from(["roshar-view", "--eye", "0,0,inf"]).is_err());
        assert!(Args::try_parse_from(["roshar-view", "--eye", "0,0"]).is_err());
    }
}
