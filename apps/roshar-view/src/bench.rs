//! `--bench-fly`: real-time paced camera paths through the interactive (non-settling) renderer.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use roshar_pack::WorldPack;
use roshar_render::{Renderer, View, lod::TerrainConfig};

use crate::{gpu::HeadlessGpu, presets::build_preset};

const FRAME: Duration = Duration::from_micros(16_667);
const SECONDS: f64 = 4.0;

/// Camera pose at `t` seconds given the starting pose.
type Path = fn(View, f64) -> View;

fn walk(mut v: View, t: f64) -> View {
    v.eye += v.forward().as_dvec3().with_z(0.0).normalize() * (5.0 * t);
    v
}
fn fly(mut v: View, t: f64) -> View {
    v.eye += v.forward().as_dvec3().with_z(0.0).normalize() * (200.0 * t);
    v
}
fn yaw(mut v: View, t: f64) -> View {
    v.yaw += (t * 90.0_f64.to_radians()) as f32;
    v
}
/// Exponential descent from 1,000x the starting altitude offset to the preset pose.
fn zoom(mut v: View, t: f64) -> View {
    let k = (1.0 - (t / (SECONDS * 0.75)).min(1.0)) * 1000f64.ln();
    v.eye.z += 400.0 * (k.exp() - 1.0);
    v.pitch = v.pitch.min(-0.9);
    v
}
fn hold(v: View, _t: f64) -> View {
    v
}

fn pct(v: &[f64], q: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q) as usize]
}

/// CPU seconds used by this process so far.
fn cpu_seconds() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let fields: Vec<&str> = stat
        .rsplit(')')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    let ticks = |i: usize| {
        fields
            .get(i)
            .and_then(|f| f.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    (ticks(11) + ticks(12)) / 100.0
}

/// Resident memory of this process in MB.
fn resident_mb() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
    line.and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok())
        .unwrap_or(0.0)
        / 1000.0
}

pub fn run(
    world: Arc<WorldPack>,
    w: u32,
    h: u32,
    time: f32,
    terrain: TerrainConfig,
    prepare_only: bool,
) -> Result<()> {
    let aspect = w as f32 / h as f32;
    let mut gpu = HeadlessGpu::new(Arc::clone(&world), terrain)?;
    let run_frame = |gpu: &mut HeadlessGpu, view: &View| {
        if prepare_only {
            gpu.bench_prepare(view, w, h)
        } else {
            gpu.bench_frame(view, w, h, Renderer::ALL_LAYERS)
        }
    };
    let mode = if prepare_only {
        "prepare only, no draws. GPU columns disabled, >16ms counts prepare time"
    } else {
        "GPU ms are serialized wall times"
    };
    println!("bench-fly {w}x{h} on {} ({mode})", gpu.adapter_name());
    println!(
        "{:<26} {:>6} | {:>7} {:>7} {:>7} | {:>7} {:>7} | {:>7} {:>7} | {:>5} {:>5} {:>7} {:>8} | {:>7} {:>8} {:>6} {:>6} | {:>6} {:>3} {:>5} {:>6} {:>5} {:>5}",
        "path",
        "frames",
        "cpu50",
        "cpu95",
        "cpuMax",
        "shad50",
        "shad95",
        "main50",
        "main95",
        ">16ms",
        "tiles",
        "queued%",
        "settle_s",
        "objq%",
        "objset_s",
        "solids",
        "flora",
        "exact%",
        "lag",
        "upMax",
        "upMsMx",
        "tau",
        "cores"
    );
    let paths: [(&str, &str, Path); 7] = [
        ("orbital_roshar", "hold", hold),
        ("river_valley_lait", "hold", hold),
        ("river_valley_lait", "walk", walk),
        ("zoom_shattered_plains_chasm", "fly", fly),
        ("kholinar", "yaw", yaw),
        ("shinovar", "fly", fly),
        ("horneater_peaks", "zoom", zoom),
    ];
    for (preset, name, path) in paths {
        let start = build_preset(&world, preset, aspect, time)?.view;
        let t0 = Instant::now();
        let (mut cpu, mut shadow, mut main) = (vec![], vec![], vec![]);
        let (mut slow, mut queued, mut tiles, mut last_queued) = (0, 0, 0, 0.0);
        let (mut obj_queued, mut obj_last, mut solids, mut flora) = (0, 0.0, 0, 0);
        let cpu0 = cpu_seconds();
        let (mut exact, mut lag, mut uploads, mut upload_ms, mut tau) = (0.0, 0, 0, 0.0f32, 0.0f32);
        while t0.elapsed().as_secs_f64() < SECONDS {
            let tf = Instant::now();
            let t = t0.elapsed().as_secs_f64();
            let mut view = path(start, t);
            view.time = time + t as f32;
            let f = run_frame(&mut gpu, &view)?;
            if f.prepare_ms + f.shadow_ms + f.main_ms > 16.7 {
                slow += 1;
            }
            if f.stats.streaming_queued > 0 {
                queued += 1;
                last_queued = t;
            }
            if f.stats.object_cells_queued > 0 {
                obj_queued += 1;
                obj_last = t;
            }
            solids = solids.max(f.stats.solid_instances);
            flora = flora.max(f.stats.flora_instances);
            tiles = tiles.max(f.stats.detail_nodes_drawn);
            exact += f.stats.tiles_exact as f64 / f.stats.tiles_wanted.max(1) as f64;
            lag = lag.max(f.stats.worst_lod_lag);
            uploads = uploads.max(f.stats.tile_uploads);
            upload_ms = upload_ms.max(f.stats.tile_upload_ms);
            tau = tau.max(f.stats.texel_px);
            cpu.push(f.prepare_ms);
            shadow.push(f.shadow_ms);
            main.push(f.main_ms);
            std::thread::sleep(FRAME.saturating_sub(tf.elapsed()));
        }
        let n = cpu.len();
        println!(
            "{:<26} {n:>6} | {:>7.2} {:>7.2} {:>7.2} | {:>7.2} {:>7.2} | {:>7.2} {:>7.2} | {slow:>5} {tiles:>5} {:>6.0}% {last_queued:>8.2} | {:>6.0}% {obj_last:>8.2} {solids:>6} {flora:>6} | {:>5.1}% {lag:>3} {uploads:>5} {upload_ms:>6.2} {tau:>5.2} {:>5.2}",
            format!("{}/{name}", &preset[..preset.len().min(20)]),
            pct(&cpu, 0.5),
            pct(&cpu, 0.95),
            pct(&cpu, 1.0),
            pct(&shadow, 0.5),
            pct(&shadow, 0.95),
            pct(&main, 0.5),
            pct(&main, 0.95),
            100.0 * queued as f64 / n as f64,
            100.0 * obj_queued as f64 / n as f64,
            100.0 * exact / n as f64,
            (cpu_seconds() - cpu0) / t0.elapsed().as_secs_f64(),
        );
    }
    println!(
        "terrain maps {:.0} MB of video memory, process {:.0} MB resident",
        gpu.terrain_mb(),
        resident_mb()
    );

    println!("teleports: seconds until the view is within 1 level, and complete");
    for preset in [
        "urithiru",
        "azimir_oathgate_dome",
        "thaylen_city_bay",
        "nightwatcher_valley",
        "reshi_taina",
    ] {
        let view = build_preset(&world, preset, aspect, time)?.view;
        let (t0, mut close, mut full, mut worst) = (Instant::now(), None, None, 0.0f64);
        let mut spike = (0, 0.0, 0, 0);
        let mut times = Vec::new();
        while full.is_none() && t0.elapsed().as_secs_f64() < 15.0 {
            let tf = Instant::now();
            let f = run_frame(&mut gpu, &view)?;
            if f.prepare_ms > worst {
                worst = f.prepare_ms;
                spike = (
                    f.stats.tile_uploads,
                    f.stats.tile_upload_ms,
                    f.stats.streaming_queued,
                    f.stats.object_cells_queued,
                );
            }
            times.push(f.prepare_ms);
            let t = t0.elapsed().as_secs_f64();
            if f.stats.worst_lod_lag <= 1 {
                close.get_or_insert(t);
            }
            if f.stats.streaming_queued == 0 {
                full = Some(t);
            }
            std::thread::sleep(FRAME.saturating_sub(tf.elapsed()));
        }
        println!(
            "{preset:<26} {:>6.2} {:>6.2}  (prepare p95 {:.2} ms, worst {worst:.2} ms including {} uploads in {:.2} ms, {} tiles and {} object cells pending)",
            close.unwrap_or(f64::NAN),
            full.unwrap_or(f64::NAN),
            pct(&times, 0.95),
            spike.0,
            spike.1,
            spike.2,
            spike.3
        );
    }
    Ok(())
}

/// `--bench-layers`: unpaced (GPU fully clocked) main-pass cost per layer mask, settled views.
pub fn run_layers(world: Arc<WorldPack>, time: f32, terrain: TerrainConfig) -> Result<()> {
    let mut gpu = HeadlessGpu::new(Arc::clone(&world), terrain)?;
    let masks: [(&str, u8); 6] = [
        ("empty", 0),
        ("terrain", 1),
        ("solid+flora", 6),
        ("water", 8),
        ("sky", 16),
        ("all", 31),
    ];
    println!("median main-pass ms, 40 back-to-back frames; isolated layers have no occluders");
    for preset in [
        "orbital_roshar",
        "regional_east",
        "zoom_shattered_plains_high",
        "river_valley_lait",
        "kholinar",
        "closeup_shinovar_forest",
    ] {
        for (w, h) in [(1280u32, 720u32), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let view = build_preset(&world, preset, w as f32 / h as f32, time)?.view;
            gpu.settle();
            print!("{preset:<28} {w:>4}x{h:<4}");
            let mut shadow = vec![];
            for (name, mask) in masks {
                let mut ms = vec![];
                for i in 0..48 {
                    let f = gpu.bench_frame(&view, w, h, mask)?;
                    if i >= 8 {
                        ms.push(f.main_ms);
                        shadow.push(f.shadow_ms);
                    }
                }
                print!("  {name} {:>5.2}", pct(&ms, 0.5));
            }
            println!("  | shadow {:>5.2}", pct(&shadow, 0.5));
        }
    }
    Ok(())
}
