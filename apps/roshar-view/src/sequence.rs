//! `--sequence`: consecutive frames along a slow camera path, with a metric for sudden changes.
//!
//! `--settled` renders every pose twice, with detail chosen for this frame's camera and for the
//! previous frame's camera. The difference contains no camera motion at all, only level changes.
//!
//! Otherwise frames are drawn as the viewer would. Under slow, smooth camera motion a pixel block
//! changes at a nearly constant rate, so the second difference `|f[i-1] - 2 f[i] + f[i+1]|` stays
//! small. A level switch, a hole or a tile that arrives late shows up as a spike. Water and clouds
//! are frozen by keeping the clock still.
//!
//! `peaks` and `chasms` look steeply down in a flight of 500 m/s with only terrain drawn, and count
//! pixels that are not completely covered: cracks between levels and holes while streaming.

use std::{path::Path, sync::Arc, time::Duration, time::Instant};

use anyhow::{Context, Result, bail};
use glam::DVec3;
use roshar_pack::WorldPack;
use roshar_render::{FrameStats, View, Weather, lod::TerrainConfig};

use crate::{gpu::HeadlessGpu, presets::build_preset};

const FRAME: Duration = Duration::from_micros(16_667);
const BLOCK: usize = 16;

/// Pose at `u` in `0..=1` along the path; `ground` is the terrain height at the start.
fn pose(path: &str, start: View, u: f64, frames: usize) -> Option<View> {
    let mut v = start;
    let seconds = frames as f64 / 60.0;
    match path {
        // Exponential descent from 24 km to 120 m above the start.
        "zoom" => {
            v.eye.z += 120.0 * 200f64.powf(1.0 - u);
            v.pitch = -0.75;
        }
        // 60 m/s, 60 m above the starting eye.
        "fly" => {
            v.eye += v.forward().as_dvec3().with_z(0.0).normalize() * (60.0 * seconds * u);
            v.eye += DVec3::Z * 60.0;
            v.pitch = -0.22;
        }
        "peaks" | "chasms" => {
            v.eye += v.forward().as_dvec3().with_z(0.0).normalize() * (500.0 * seconds * u);
            v.eye.z += 700.0;
            v.pitch = -1.15;
        }
        "turn" => v.yaw += (u * seconds * 0.35) as f32,
        _ => return None,
    }
    Some(v)
}

/// Mean brightness (sRGB code values) of each block.
fn blocks(px: &[u8], w: usize, h: usize) -> Vec<f32> {
    let (bw, bh) = (w / BLOCK, h / BLOCK);
    let mut out = vec![0.0f32; bw * bh];
    for y in 0..bh * BLOCK {
        for x in 0..bw * BLOCK {
            let p = &px[(y * w + x) * 4..];
            out[y / BLOCK * bw + x / BLOCK] +=
                0.3 * p[0] as f32 + 0.59 * p[1] as f32 + 0.11 * p[2] as f32;
        }
    }
    out.iter_mut().for_each(|v| *v /= (BLOCK * BLOCK) as f32);
    out
}

/// Image change per frame caused by detail selection alone.
#[derive(Default)]
struct Switches {
    mean: Vec<f32>,
    worst: Vec<f32>,
    /// Percentage of pixels that changed by more than 6 of 255.
    visible: Vec<f32>,
    peak: usize,
    texel_px: (f32, f32),
}

impl Switches {
    fn add(&mut self, a: &[u8], b: &[u8], w: usize, h: usize) {
        let d: Vec<u8> = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).collect();
        let lum = |p: &[u8]| 0.3 * p[0] as f32 + 0.59 * p[1] as f32 + 0.11 * p[2] as f32;
        let n = (w * h) as f32;
        self.visible
            .push(d.chunks(4).filter(|p| lum(p) > 6.0).count() as f32 / n * 100.0);
        let per_block = blocks(&d, w, h);
        self.mean
            .push(per_block.iter().sum::<f32>() / per_block.len() as f32);
        self.worst
            .push(per_block.iter().copied().fold(0.0, f32::max));
        if self.visible.last() > self.visible.get(self.peak) {
            self.peak = self.visible.len() - 1;
        }
    }

    fn print(&mut self) {
        println!(
            "largest detail change at frame {} ({:.3}% of pixels, texel limit {:.3} to {:.3} px)",
            self.peak + 1,
            self.visible[self.peak],
            self.texel_px.0,
            self.texel_px.1
        );
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        println!(
            "detail change per frame: mean |d| {:.3} | pixels changed by >6/255: mean {:.3}% p95 {:.3}% max {:.3}% | worst 16 px block |d|: median {:.2} p95 {:.2} max {:.2}",
            mean(&self.mean),
            mean(&self.visible),
            pct(&mut self.visible, 0.95),
            pct(&mut self.visible, 1.0),
            pct(&mut self.worst, 0.5),
            pct(&mut self.worst, 0.95),
            pct(&mut self.worst, 1.0),
        );
    }
}

fn pct(v: &mut [f32], q: f64) -> f32 {
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f64 * q) as usize]
}

/// Keep capture memory independent of sequence length. Give the encoder two
/// frames of slack so normal JPEG writes can overlap the next render.
struct Frames {
    queue: std::sync::mpsc::SyncSender<Vec<u8>>,
    worker: std::thread::JoinHandle<Result<()>>,
}

impl Frames {
    fn new(dir: &Path, w: u32, h: u32) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let dir = dir.to_owned();
        let (queue, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(2);
        let worker = std::thread::Builder::new()
            .name("frame-writer".into())
            .spawn(move || {
                for (i, px) in rx.into_iter().enumerate() {
                    let rgb = px
                        .chunks_exact(4)
                        .flat_map(|p| [p[0], p[1], p[2]])
                        .collect();
                    image::RgbImage::from_raw(w, h, rgb)
                        .context("frame size")?
                        .save(dir.join(format!("{i:04}.jpg")))?;
                }
                Ok(())
            })?;
        Ok(Self { queue, worker })
    }

    fn finish(self) -> Result<()> {
        drop(self.queue);
        self.worker
            .join()
            .map_err(|_| anyhow::anyhow!("frame writer panicked"))?
    }
}

fn report_tiles(frames: &[FrameStats]) {
    let count = |f: fn(&FrameStats) -> bool| frames.iter().filter(|s| f(s)).count();
    let max = |f: fn(&FrameStats) -> usize| frames.iter().map(f).max().unwrap_or_default();
    let requested = frames.iter().map(|s| s.tiles_wanted).sum::<usize>();
    let exact = frames.iter().map(|s| s.tiles_exact).sum::<usize>();
    println!(
        "tiles: peak {}/{} cached, {:.2}% exact, worst lag {} levels, {} frames with missing visible tiles, {} with pending objects",
        max(|s| s.cached_zones),
        frames[0].terrain_slots,
        100.0 * exact as f64 / requested.max(1) as f64,
        max(|s| s.worst_lod_lag as usize),
        count(|s| s.tiles_exact < s.tiles_wanted),
        count(|s| s.object_cells_queued > 0),
    );
    if let Some((i, pair)) = frames.windows(2).enumerate().max_by(|(_, a), (_, b)| {
        let change = |p: &[FrameStats]| (p[1].texel_px / p[0].texel_px - 1.).abs();
        change(a).total_cmp(&change(b))
    }) {
        let sizes = frames.iter().map(|s| s.texel_px);
        println!(
            "detail target: {:.3}..{:.3} px/texel, largest step {:+.2}% at frame {} ({:.3} to {:.3})",
            sizes.clone().fold(f32::INFINITY, f32::min),
            sizes.fold(0., f32::max),
            (pair[1].texel_px / pair[0].texel_px - 1.) * 100.,
            i + 1,
            pair[0].texel_px,
            pair[1].texel_px,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    world: Arc<WorldPack>,
    path: &str,
    frames: usize,
    settled: bool,
    w: u32,
    h: u32,
    out: Option<&Path>,
    terrain: TerrainConfig,
) -> Result<()> {
    anyhow::ensure!(
        frames >= 3,
        "a sequence needs at least three frames for a second difference"
    );
    anyhow::ensure!(
        w >= BLOCK as u32 && h >= BLOCK as u32,
        "sequence images must be at least {BLOCK} by {BLOCK} pixels"
    );
    let preset = match path {
        "zoom" => "alethi_warcamp_ground",
        "fly" => "river_valley_lait",
        "turn" => "kholinar",
        "peaks" => "horneater_peaks",
        "chasms" => "zoom_shattered_plains_chasm",
        _ => bail!("unknown sequence path '{path}' (zoom, fly, turn, peaks, chasms)"),
    };
    let start = build_preset(&world, preset, w as f32 / h as f32, 12.5)?.view;
    let mut gpu = HeadlessGpu::new(Arc::clone(&world), terrain)?;
    let holes = matches!(path, "peaks" | "chasms");
    if holes {
        gpu.layers = 1;
    }
    let mut uncovered = Vec::new();
    let mut worst_gap = None;
    let images = out.map(|dir| Frames::new(dir, w, h)).transpose()?;
    let at = |i: usize| pose(path, start, i as f64 / (frames - 1).max(1) as f64, frames);
    // Both modes start from a loaded view, so only changes along the path count.
    let first = at(0).context("path")?;
    gpu.render(&first, Weather::default(), w, h)?;

    let mut history: Vec<Vec<f32>> = Vec::new();
    let mut tiles = Vec::new();
    let mut peak_pair = None;
    let mut switch = Switches::default();
    let (mut worst, mut p99s, mut means) = (vec![], vec![], vec![]);
    println!("sequence {path} from {preset}, {frames} frames at {w}x{h}, settled: {settled}");
    for i in 0..frames {
        let t = Instant::now();
        let view = at(i).context("path")?;
        let (px, stats) = if settled {
            gpu.render(&view, Weather::default(), w, h)?
        } else {
            gpu.render_interactive(&view, w, h)?
        };
        uncovered.push(gpu.uncovered as f32);
        if let Some((x, y, a)) = gpu.gap
            && worst_gap.is_none_or(|(_, _, _, prev)| a < prev)
        {
            worst_gap = Some((i, x, y, a));
        }
        tiles.push(stats);
        if settled && i > 0 {
            gpu.set_detail_eye(at(i - 1).map(|v| v.eye));
            let (old, prev) = gpu.render(&view, Weather::default(), w, h)?;
            gpu.set_detail_eye(None);
            switch.add(&px, &old, w as usize, h as usize);
            if switch.peak + 1 == i {
                switch.texel_px = (prev.texel_px, tiles[i].texel_px);
                if out.is_some() {
                    peak_pair = Some((old, px.clone()));
                }
            }
        }
        history.push(blocks(&px, w as usize, h as usize));
        if let [.., a, b, c] = &history[..] {
            let mut d: Vec<f32> = a
                .iter()
                .zip(b)
                .zip(c)
                .map(|((a, b), c)| (a - 2.0 * b + c).abs())
                .collect();
            means.push(d.iter().sum::<f32>() / d.len() as f32);
            p99s.push(pct(&mut d, 0.99));
            worst.push((d[d.len() - 1], i - 1, tiles[i - 1].streaming_queued));
        }
        if history.len() > 3 {
            history.remove(0);
        }
        if let Some(writer) = &images
            && writer.queue.send(px).is_err()
        {
            // Recover the original I/O error from the worker.
            break;
        }
        if !settled {
            std::thread::sleep(FRAME.saturating_sub(t.elapsed()));
        }
    }
    if let Some(writer) = images {
        writer.finish()?;
    }
    if let (Some(dir), Some((old, new))) = (out, peak_pair) {
        crate::save_png(&dir.join("peak-previous.png"), w, h, old)?;
        crate::save_png(&dir.join("peak-current.png"), w, h, new)?;
    }
    report_tiles(&tiles);
    if holes {
        let frames_with = uncovered.iter().filter(|&&n| n > 0.0).count();
        println!(
            "not fully covered: {frames_with} of {frames} frames, at most {} pixels, {} in total",
            pct(&mut uncovered, 1.0),
            uncovered.iter().sum::<f32>()
        );
        if let Some((i, x, y, a)) = worst_gap {
            let view = at(i).context("path")?;
            println!(
                "least coverage {a}/255 at ({x}, {y}) in frame {i}, eye {:.1}, yaw {:.2}, pitch {:.2}",
                view.eye,
                view.yaw.to_degrees(),
                view.pitch.to_degrees()
            );
        }
    }
    if settled {
        switch.print();
    }
    let mut peak: Vec<f32> = worst.iter().map(|w| w.0).collect();
    println!(
        "second difference in 16 px blocks (0..255): mean {:.3}  | per-frame p99: median {:.2} p95 {:.2} | per-frame worst block: median {:.2} p95 {:.2} max {:.2}",
        means.iter().sum::<f32>() / means.len() as f32,
        pct(&mut p99s, 0.5),
        pct(&mut p99s, 0.95),
        pct(&mut peak, 0.5),
        pct(&mut peak, 0.95),
        pct(&mut peak, 1.0),
    );
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    print!("largest spikes:");
    for (d, i, q) in worst.iter().take(8) {
        print!("  frame {i} {d:.1} (queued {q})");
    }
    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_peak_uses_pixel_changes_and_skips_frame_zero() {
        let blank = vec![0; BLOCK * BLOCK * 4];
        let mut changed = blank.clone();
        let mut switches = Switches::default();
        for n in [2, 6, 3] {
            changed.fill(0);
            changed[..n * 4].fill(10);
            switches.add(&blank, &changed, BLOCK, BLOCK);
        }
        assert_eq!(switches.peak + 1, 2);
        assert_eq!(switches.visible[1], 600.0 / (BLOCK * BLOCK) as f32);
    }
}
