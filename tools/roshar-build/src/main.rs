//! `roshar-build` — Staged Roshar world pack compiler & survey generator.
//!
//! Stages:
//!   1. Load declarative `WorldSource` (`world/` TOML + traced coast, mountains and rivers)
//!   2. Compile `WorldPack` (`240` LOD 0 regions in parallel via `roshar-gen`)
//!   3. Encode deflated binary `roshar.world` and verify full decode roundtrip
//!   4. Write full-continent diagnostic survey PNGs (`--surveys`)

mod survey;

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Parser;
use glam::DVec2;
use roshar_pack::{LOD0_VERTS, REGION_COLS, REGION_COUNT, REGION_ROWS, WorldPack, codec};

#[derive(Parser, Debug)]
#[command(
    name = "roshar-build",
    about = "Compile Simulated Roshar world sources into a binary WorldPack and optional survey PNGs"
)]
struct Cli {
    /// Directory containing `world.toml`, `regions/*.toml`, and `spots/*.toml`.
    #[arg(long, default_value = "world")]
    world_dir: PathBuf,

    /// Output path for the compiled deflated `.world` binary pack.
    #[arg(long, default_value = "world/build/roshar.world")]
    out: PathBuf,

    /// Write full-continent diagnostic survey PNGs (`elevation.png`, `regions.png`,
    /// `cover.png`, `population.png`, `storm.png`) into the output directory.
    #[arg(long)]
    surveys: bool,

    /// Check the existing --out pack without rebuilding. Exit with an error on suspicious drops.
    #[arg(long, conflicts_with = "surveys")]
    lint_only: bool,

    /// Densely scan a square of the existing pack. Centre X,Y and half-width, in metres.
    #[arg(long, value_name = "X,Y,R", value_parser = parse_area, conflicts_with = "surveys")]
    lint_area: Option<(DVec2, f64)>,

    /// Survey the existing pack on a 256 m grid across the whole world (slow).
    #[arg(long, conflicts_with_all = ["surveys", "lint_area"])]
    lint_grid: bool,
}

fn parse_area(s: &str) -> std::result::Result<(DVec2, f64), String> {
    let v = s
        .split(',')
        .map(|x| x.trim().parse::<f64>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| "expected X,Y,R in metres")?;
    let [x, y, r] = v[..] else {
        return Err("expected X,Y,R in metres".into());
    };
    if !(0.0..=roshar_pack::WORLD_WIDTH_M).contains(&x)
        || !(0.0..=roshar_pack::WORLD_HEIGHT_M).contains(&y)
        || !(32.0..=50_000.0).contains(&r)
    {
        return Err("expected a centre inside the world and half-width 32..50000 m".into());
    }
    Ok((DVec2::new(x, y), r))
}

impl Cli {
    fn check_existing(&self) -> bool {
        self.lint_only || self.lint_grid || self.lint_area.is_some()
    }
}

fn terrain_lint(world: &WorldPack, cli: &Cli) -> Result<()> {
    let t = Instant::now();
    let strict = cli.check_existing();
    let report = if cli.lint_grid {
        println!("  scanning the world at 256 m intervals");
        roshar_gen::terrain_lint::lint_grid(world)
    } else {
        roshar_gen::terrain_lint::lint_terrain(world, cli.lint_area)
    };
    let count = report.drops.len();
    println!(
        "  terrain lint: {} transects, {} samples, {count} suspicious straight drops in {:.2} s",
        report.transects,
        report.samples,
        t.elapsed().as_secs_f64()
    );
    for d in report.drops.iter().take(if strict { count } else { 10 }) {
        println!(
            "  warning: {:.1} m step over <={:.0} cm, traced {:.0} m at X {:.1} Y {:.1}  (--lint-area {:.1},{:.1},1000)",
            d.drop_m,
            roshar_gen::terrain_lint::RESOLUTION_M * 100.0,
            d.length_m,
            d.xy.x,
            d.xy.y,
            d.xy.x,
            d.xy.y
        );
    }
    if strict && count > 0 {
        bail!("inspect {count} suspected terrain discontinuities");
    }
    if count > 10 {
        println!("  showing the 10 largest drops, use --lint-only for all locations");
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if cli.check_existing() {
        let bytes =
            std::fs::read(&cli.out).with_context(|| format!("reading {}", cli.out.display()))?;
        let world = codec::decode_world(&bytes)?;
        roshar_gen::prepare_world(&world).map_err(anyhow::Error::msg)?;
        return terrain_lint(&world, &cli);
    }
    let total_t0 = Instant::now();

    // Stage 1: Load declarative WorldSource.
    let t1 = Instant::now();
    let source = roshar_lore::load_world_source(&cli.world_dir)
        .with_context(|| format!("Stage 1 failed loading {}", cli.world_dir.display()))?;
    let shore = &source.terrain.coast.shore_km;
    let land = shore.iter().filter(|&&s| s > 0.0).count() as f64 / shore.len() as f64;
    let oathgates = source.settlements.iter().filter(|s| s.has_oathgate).count();
    println!(
        "[stage 1/4] sources loaded in {:.0} ms: {:.1}% land, {} nations, {} settlements ({} Oathgates), {} roads, {} drawn rivers, {} spots, {} landmarks",
        t1.elapsed().as_secs_f64() * 1000.0,
        100.0 * land,
        source.nations.len(),
        source.settlements.len(),
        oathgates,
        source.roads.len(),
        source.terrain.rivers.len(),
        source.spots.len(),
        source.landmarks.len(),
    );

    // Stage 2: Compile 240 LOD 0 regions into WorldPack (rayon parallel).
    let t2 = Instant::now();
    let world = roshar_gen::build_world_pack(&source);
    let (mut min_z, mut max_z) = (f32::MAX, f32::MIN);
    let mut land_regions = 0usize;
    for r in &world.regions {
        min_z = min_z.min(r.min_z);
        max_z = max_z.max(r.max_z);
        if r.dominant_biome != roshar_pack::Biome::Ocean {
            land_regions += 1;
        }
    }
    println!(
        "[stage 2/4] compiled {} LOD 0 regions ({} land-dominant, elev {:.0}..{:.0} m) in {:.0} ms",
        world.regions.len(),
        land_regions,
        min_z,
        max_z,
        t2.elapsed().as_secs_f64() * 1000.0,
    );

    // Stage 3: Encode deflated binary pack + verify full decode roundtrip & seam integrity.
    let t3 = Instant::now();
    let bytes = codec::encode_world(&world);
    if let Some(parent) = cli.out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating output dir {}", parent.display()))?;
    }
    std::fs::write(&cli.out, &bytes)
        .with_context(|| format!("writing world pack {}", cli.out.display()))?;

    let decoded = codec::decode_world(&bytes).context("Stage 3 roundtrip decode failed")?;
    verify_world_pack(&world, &decoded)?;
    let hydro_report = roshar_gen::verify_world_hydrology(&decoded)
        .map_err(|e| anyhow::anyhow!("Stage 3 global hydrology verification failed: {e}"))?;
    println!(
        "[stage 3/4] wrote {} ({:.1} KB deflated, roundtrip + edge seams + hydrology OK) in {:.0} ms",
        cli.out.display(),
        bytes.len() as f64 / 1024.0,
        t3.elapsed().as_secs_f64() * 1000.0,
    );
    println!("  hydrology: {hydro_report}");
    terrain_lint(&decoded, &cli)?;
    let t = Instant::now();
    let fresh = codec::decode_world(&bytes)?;
    let decode_ms = t.elapsed().as_secs_f64() * 1000.0;
    roshar_gen::prepare_world(&fresh).map_err(|e| anyhow::anyhow!(e))?;
    println!(
        "  base terrain {:.1} KB encoded; load: decode {decode_ms:.0} ms + prepare {:.0} ms",
        decoded.terrain.base.len() as f64 / 1024.0,
        t.elapsed().as_secs_f64() * 1000.0 - decode_ms,
    );
    let road_points: usize = decoded.roads.iter().map(|r| r.points.len()).sum();
    println!(
        "  roads: {} routed over {road_points} points",
        decoded.roads.len()
    );

    // Stage 4: Optional diagnostic survey PNGs.
    if cli.surveys {
        let t4 = Instant::now();
        let survey_dir = cli
            .out
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let written = survey::write_all_surveys(&decoded, &survey_dir)?;
        println!(
            "[stage 4/4] wrote {} survey PNGs in {:.0} ms:",
            written.len(),
            t4.elapsed().as_secs_f64() * 1000.0
        );
        for p in written {
            println!("  - {p}");
        }
    } else {
        println!("[stage 4/4] surveys skipped (pass --surveys to write continent PNGs)");
    }

    println!(
        "done in {:.2} s: {} ({:.1} KB), {} regions, {} settlements",
        total_t0.elapsed().as_secs_f64(),
        cli.out.display(),
        bytes.len() as f64 / 1024.0,
        decoded.regions.len(),
        decoded.settlements.len(),
    );
    Ok(())
}

fn verify_world_pack(orig: &WorldPack, dec: &WorldPack) -> Result<()> {
    if dec.regions.len() != REGION_COUNT {
        bail!(
            "expected {} regions, decoded {}",
            REGION_COUNT,
            dec.regions.len()
        );
    }
    if dec.nations.len() != orig.nations.len()
        || dec.settlements.len() != orig.settlements.len()
        || dec.roads.len() != orig.roads.len()
        || dec.rivers.len() != orig.rivers.len()
        || dec.spots.len() != orig.spots.len()
        || dec.landmarks.len() != orig.landmarks.len()
    {
        bail!("roundtrip metadata count mismatch");
    }
    if dec.lore != orig.lore {
        bail!("the lore changed in the roundtrip");
    }

    // Verify exact shared edge heights across all 240 decoded LOD 0 regions.
    for ry in 0..REGION_ROWS {
        for rx in 0..REGION_COLS {
            let r = dec.region(rx, ry);
            if rx + 1 < REGION_COLS {
                let east = dec.region(rx + 1, ry);
                for vy in 0..LOD0_VERTS {
                    let a = r.heights[vy * LOD0_VERTS + (LOD0_VERTS - 1)];
                    let b = east.heights[vy * LOD0_VERTS];
                    if (a - b).abs() > 1e-4 {
                        bail!("horizontal LOD 0 height seam at ({rx},{ry}) row {vy}: {a} vs {b}");
                    }
                }
            }
            if ry + 1 < REGION_ROWS {
                let north = dec.region(rx, ry + 1);
                for vx in 0..LOD0_VERTS {
                    let a = r.heights[(LOD0_VERTS - 1) * LOD0_VERTS + vx];
                    let b = north.heights[vx];
                    if (a - b).abs() > 1e-4 {
                        bail!("vertical LOD 0 height seam at ({rx},{ry}) col {vx}: {a} vs {b}");
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lint_area_takes_world_metres_and_a_bounded_radius() {
        assert_eq!(
            parse_area("2624182.8, 1118038.6, 1500").unwrap(),
            (DVec2::new(2624182.8, 1118038.6), 1500.0)
        );
        for bad in [
            "12,34",
            "0,0,0",
            "-1,1,100",
            "3,4,50001",
            "0,NaN,40",
            "0,0,inf",
            "1,2,3,4",
        ] {
            assert!(parse_area(bad).is_err(), "{bad}");
        }
    }
}
