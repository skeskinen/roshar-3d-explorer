//! Diagnostic full-continent survey PNGs for `roshar-build --surveys`.
//!
//! Renders `1280 × 768` (2× native LOD 0 cover grid `640 × 384`, north-up)
//! diagnostic maps:
//! - `elevation.png`: hypsometric relief with NW hillshading and region grid
//! - `regions.png`: political/ecological biomes with roads, rivers, settlements, and Oathgates
//! - `cover.png`: all 16 `Ground` cover types
//! - `population.png`: log-scaled population density heatmap
//! - `storm.png`: east-to-west Highstorm exposure showing the Misted Mountains shadow

use std::path::Path;

use anyhow::{Context, Result};
use glam::{DVec2, Vec3};
use image::{Rgb, RgbImage};
use roshar_pack::{
    Biome, Ground, LOD0_COVER_SIDE, REGION_COLS, REGION_ROWS, RiverMouth, SettlementKind,
    WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack,
};

const NATIVE_W: u32 = REGION_COLS * LOD0_COVER_SIDE; // 640
const NATIVE_H: u32 = REGION_ROWS * LOD0_COVER_SIDE; // 384
const SCALE: u32 = 2;
const IMG_W: u32 = NATIVE_W * SCALE; // 1280
const IMG_H: u32 = NATIVE_H * SCALE; // 768

/// Write all 5 diagnostic survey PNGs into `out_dir`.
pub fn write_all_surveys(world: &WorldPack, out_dir: &Path) -> Result<Vec<String>> {
    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("creating survey dir {}", out_dir.display()))?;

    let files = [
        ("elevation.png", render_elevation(world)),
        ("regions.png", render_regions(world)),
        ("cover.png", render_cover(world)),
        ("population.png", render_population(world)),
        ("storm.png", render_storm(world)),
        ("hydrology.png", render_hydrology(world)),
    ];

    let mut written = Vec::with_capacity(files.len());
    for (name, img) in files {
        let path = out_dir.join(name);
        img.save(&path)
            .with_context(|| format!("writing survey {}", path.display()))?;
        written.push(path.display().to_string());
    }
    Ok(written)
}

#[inline]
fn world_to_px(xy: DVec2) -> (i32, i32) {
    let px = ((xy.x / WORLD_WIDTH_M).clamp(0.0, 1.0) * (IMG_W - 1) as f64).round() as i32;
    let py_south = ((xy.y / WORLD_HEIGHT_M).clamp(0.0, 1.0) * (IMG_H - 1) as f64).round() as i32;
    (px, (IMG_H as i32 - 1) - py_south)
}

#[inline]
fn put_px(img: &mut RgbImage, x: i32, y: i32, rgb: [u8; 3]) {
    if x >= 0 && y >= 0 && x < img.width() as i32 && y < img.height() as i32 {
        img.put_pixel(x as u32, y as u32, Rgb(rgb));
    }
}

fn draw_line(img: &mut RgbImage, a: (i32, i32), b: (i32, i32), thick: i32, rgb: [u8; 3]) {
    let dx = (b.0 - a.0) as f32;
    let dy = (b.1 - a.1) as f32;
    let steps = dx.hypot(dy).ceil().max(1.0) as i32;
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let x = (a.0 as f32 + dx * t).round() as i32;
        let y = (a.1 as f32 + dy * t).round() as i32;
        for oy in -thick..=thick {
            for ox in -thick..=thick {
                if ox * ox + oy * oy <= thick * thick + 1 {
                    put_px(img, x + ox, y + oy, rgb);
                }
            }
        }
    }
}

fn draw_disc(img: &mut RgbImage, cx: i32, cy: i32, r: i32, rgb: [u8; 3]) {
    for oy in -r..=r {
        for ox in -r..=r {
            if ox * ox + oy * oy <= r * r {
                put_px(img, cx + ox, cy + oy, rgb);
            }
        }
    }
}

fn draw_ring(img: &mut RgbImage, cx: i32, cy: i32, r_inner: i32, r_outer: i32, rgb: [u8; 3]) {
    let ri2 = r_inner * r_inner;
    let ro2 = r_outer * r_outer;
    for oy in -r_outer..=r_outer {
        for ox in -r_outer..=r_outer {
            let d2 = ox * ox + oy * oy;
            if d2 >= ri2 && d2 <= ro2 {
                put_px(img, cx + ox, cy + oy, rgb);
            }
        }
    }
}

#[inline]
fn cell_at(world: &WorldPack, gx: u32, gy: u32) -> (Ground, Biome, u8, u8, u16) {
    let rx = (gx / LOD0_COVER_SIDE).min(REGION_COLS - 1);
    let ry = (gy / LOD0_COVER_SIDE).min(REGION_ROWS - 1);
    let lx = (gx % LOD0_COVER_SIDE) as usize;
    let ly = (gy % LOD0_COVER_SIDE) as usize;
    let r = world.region(rx, ry);
    let i = ly * LOD0_COVER_SIDE as usize + lx;
    (
        r.cover[i],
        r.biomes[i],
        r.population[i],
        r.storm_exposure[i],
        r.nation_id,
    )
}

#[inline]
fn cell_world_xy(gx: u32, gy: u32) -> DVec2 {
    DVec2::new(
        (gx as f64 + 0.5) / NATIVE_W as f64 * WORLD_WIDTH_M,
        (gy as f64 + 0.5) / NATIVE_H as f64 * WORLD_HEIGHT_M,
    )
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn to_u8_rgb(c: [f32; 3]) -> [u8; 3] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn render_elevation(world: &WorldPack) -> RgbImage {
    let mut img = RgbImage::new(IMG_W, IMG_H);
    let sun = Vec3::new(-0.55, 0.55, 0.63).normalize();
    let dx_m = (WORLD_WIDTH_M / IMG_W as f64) as f32;

    for py in 0..IMG_H {
        let wy = (IMG_H - 1 - py) as f64 / (IMG_H - 1) as f64 * WORLD_HEIGHT_M;
        let gy = ((IMG_H - 1 - py) / SCALE).min(NATIVE_H - 1);
        for px in 0..IMG_W {
            let wx = px as f64 / (IMG_W - 1) as f64 * WORLD_WIDTH_M;
            let gx = (px / SCALE).min(NATIVE_W - 1);

            let h = roshar_gen::overview_height(world, DVec2::new(wx, wy), 4_096.0);
            let (g, b, _, _, _) = cell_at(world, gx, gy);

            let mut rgb = if b == Biome::Purelake || g == Ground::PurelakeWater {
                [0.14, 0.72, 0.76]
            } else if h <= 0.0 || g == Ground::Ocean {
                let depth_t = (-h / 1200.0).clamp(0.0, 1.0);
                lerp_rgb([0.11, 0.28, 0.46], [0.03, 0.09, 0.20], depth_t)
            } else {
                // Hypsometric land ramp: coastal beige -> plains tan -> hills ochre -> peaks brown -> snow white
                let base = if h < 180.0 {
                    lerp_rgb([0.70, 0.66, 0.54], [0.58, 0.54, 0.44], h / 180.0)
                } else if h < 700.0 {
                    lerp_rgb([0.58, 0.54, 0.44], [0.54, 0.42, 0.31], (h - 180.0) / 520.0)
                } else if h < 1900.0 {
                    lerp_rgb([0.54, 0.42, 0.31], [0.42, 0.38, 0.36], (h - 700.0) / 1200.0)
                } else if h < 2600.0 {
                    lerp_rgb([0.42, 0.38, 0.36], [0.92, 0.94, 0.97], (h - 1900.0) / 700.0)
                } else {
                    [0.95, 0.97, 1.0]
                };

                // Slight green tint for lush Shinovar!
                let base = if b == Biome::Shinovar || b == Biome::NightwatcherValley {
                    lerp_rgb(base, [0.30, 0.58, 0.26], 0.55)
                } else {
                    base
                };

                // NW directional hillshading.
                let hx = roshar_gen::overview_height(
                    world,
                    DVec2::new((wx + dx_m as f64).min(WORLD_WIDTH_M), wy),
                    4_096.0,
                );
                let hy = roshar_gen::overview_height(
                    world,
                    DVec2::new(wx, (wy + dx_m as f64).min(WORLD_HEIGHT_M)),
                    4_096.0,
                );
                let sx = (hx - h) / dx_m * 14.0;
                let sy = (hy - h) / dx_m * 14.0;
                let n = Vec3::new(-sx, -sy, 1.0).normalize();
                let shade = (0.45 + 0.72 * n.dot(sun).max(0.0)).clamp(0.25, 1.15);
                [base[0] * shade, base[1] * shade, base[2] * shade]
            };

            // Subtle 20×12 LOD 0 region grid lines.
            let cell_px_w = LOD0_COVER_SIDE * SCALE;
            if px % cell_px_w == 0 || py % cell_px_w == 0 {
                rgb = lerp_rgb(rgb, [0.95, 0.95, 0.95], 0.14);
            }

            img.put_pixel(px, py, Rgb(to_u8_rgb(rgb)));
        }
    }
    img
}

fn biome_color(b: Biome) -> [u8; 3] {
    match b {
        Biome::Ocean => [16, 44, 82],
        Biome::AlethiHeartland => [176, 138, 96],
        Biome::ShatteredPlains => [156, 86, 62],
        Biome::StormBarrens => [132, 114, 98],
        Biome::Frostlands => [148, 166, 184],
        Biome::VedenHighlands => [158, 108, 98],
        Biome::HorneaterPeaks => [102, 74, 72],
        Biome::TowerMountains => [198, 206, 218],
        Biome::Purelake => [42, 192, 198],
        Biome::MakabakSteppe => [206, 168, 96],
        Biome::Shinovar => [82, 158, 76],
        Biome::MistedMountains => [124, 132, 150],
        Biome::StormCoast => [152, 146, 112],
        Biome::ReshiArchipelago => [88, 174, 136],
        Biome::AimianRuins => [118, 94, 132],
        Biome::NightwatcherValley => [58, 132, 82],
    }
}

fn render_regions(world: &WorldPack) -> RgbImage {
    let mut img = RgbImage::new(IMG_W, IMG_H);

    for gy in 0..NATIVE_H {
        for gx in 0..NATIVE_W {
            let (_, b, _, _, _) = cell_at(world, gx, gy);
            let mut c = biome_color(b);

            // Crisp dark border along coastline & biome boundaries.
            let is_border = (gx + 1 < NATIVE_W && cell_at(world, gx + 1, gy).1 != b)
                || (gy + 1 < NATIVE_H && cell_at(world, gx, gy + 1).1 != b);
            if is_border {
                c = [
                    (c[0] as f32 * 0.62) as u8,
                    (c[1] as f32 * 0.62) as u8,
                    (c[2] as f32 * 0.62) as u8,
                ];
            }

            let y0 = (NATIVE_H - 1 - gy) * SCALE;
            let x0 = gx * SCALE;
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    img.put_pixel(x0 + dx, y0 + dy, Rgb(c));
                }
            }
        }
    }

    // Overlay rivers (cyan-blue).
    for riv in &world.rivers {
        for seg in riv.points.windows(2) {
            draw_line(
                &mut img,
                world_to_px(seg[0]),
                world_to_px(seg[1]),
                1,
                [70, 175, 240],
            );
        }
    }

    // Overlay trade roads (warm ivory/gold).
    for rd in &world.roads {
        let col = if rd.paved {
            [248, 226, 152]
        } else {
            [210, 185, 130]
        };
        for seg in rd.points.windows(2) {
            draw_line(&mut img, world_to_px(seg[0]), world_to_px(seg[1]), 1, col);
        }
    }

    // Overlay canonical settlements + Oathgate rings!
    for s in &world.settlements {
        let (cx, cy) = world_to_px(s.pos);
        let (r, col) = match s.kind {
            SettlementKind::Urithiru => (6, [255, 255, 255]),
            SettlementKind::Capital => (5, [255, 232, 92]),
            SettlementKind::Warcamp => (5, [255, 108, 72]),
            SettlementKind::City => (4, [255, 245, 210]),
            _ => (3, [235, 230, 215]),
        };
        draw_disc(&mut img, cx, cy, r + 1, [20, 20, 24]);
        draw_disc(&mut img, cx, cy, r, col);
        if s.has_oathgate {
            draw_ring(&mut img, cx, cy, r + 2, r + 3, [64, 245, 255]);
        }
    }

    img
}

fn ground_color(g: Ground) -> [u8; 3] {
    match g {
        Ground::Ocean => [18, 48, 92],
        Ground::PurelakeWater => [44, 198, 206],
        Ground::Cremstone => [174, 162, 144],
        Ground::Shale => [120, 114, 106],
        Ground::ChasmRock => [66, 70, 68],
        Ground::HighlandRock => [138, 136, 132],
        Ground::SteppeSoil => [198, 158, 98],
        Ground::ShinGrass => [78, 152, 64],
        Ground::Farmland => [146, 164, 78],
        Ground::Snow => [236, 242, 248],
        Ground::VolcanicRock => [74, 60, 58],
        Ground::Sand => [222, 206, 158],
        Ground::Cobble => [156, 156, 164],
        Ground::Road => [168, 144, 114],
        Ground::TroddenEarth => [134, 108, 82],
        Ground::Foundation => [206, 202, 192],
    }
}

fn render_cover(world: &WorldPack) -> RgbImage {
    let mut img = RgbImage::new(IMG_W, IMG_H);
    for gy in 0..NATIVE_H {
        for gx in 0..NATIVE_W {
            let (g, _, _, _, _) = cell_at(world, gx, gy);
            let c = ground_color(g);
            let y0 = (NATIVE_H - 1 - gy) * SCALE;
            let x0 = gx * SCALE;
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    img.put_pixel(x0 + dx, y0 + dy, Rgb(c));
                }
            }
        }
    }
    img
}

fn render_population(world: &WorldPack) -> RgbImage {
    let mut img = RgbImage::new(IMG_W, IMG_H);
    for gy in 0..NATIVE_H {
        for gx in 0..NATIVE_W {
            let (g, b, pop, _, _) = cell_at(world, gx, gy);
            let rgb = if b == Biome::Ocean || g == Ground::Ocean {
                [10, 18, 34]
            } else {
                let t = pop as f32 / 255.0;
                // Dark indigo -> violet -> magenta -> amber -> white
                let c = if t < 0.33 {
                    lerp_rgb([0.09, 0.08, 0.18], [0.42, 0.12, 0.54], t / 0.33)
                } else if t < 0.66 {
                    lerp_rgb([0.42, 0.12, 0.54], [0.92, 0.36, 0.18], (t - 0.33) / 0.33)
                } else {
                    lerp_rgb([0.92, 0.36, 0.18], [1.0, 0.96, 0.82], (t - 0.66) / 0.34)
                };
                to_u8_rgb(c)
            };
            let y0 = (NATIVE_H - 1 - gy) * SCALE;
            let x0 = gx * SCALE;
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    img.put_pixel(x0 + dx, y0 + dy, Rgb(rgb));
                }
            }
        }
    }
    img
}

fn render_storm(world: &WorldPack) -> RgbImage {
    let mut img = RgbImage::new(IMG_W, IMG_H);
    for gy in 0..NATIVE_H {
        for gx in 0..NATIVE_W {
            let (g, b, _, storm, _) = cell_at(world, gx, gy);
            let xy = cell_world_xy(gx, gy);
            let h = roshar_gen::overview_height(world, xy, 4_096.0);
            let t = storm as f32 / 255.0;

            // Sheltered emerald/teal (Shinovar) -> golden -> highstorm violet/crimson in East.
            let mut c = if t < 0.25 {
                lerp_rgb([0.14, 0.62, 0.44], [0.46, 0.72, 0.44], t / 0.25)
            } else if t < 0.60 {
                lerp_rgb([0.46, 0.72, 0.44], [0.88, 0.58, 0.24], (t - 0.25) / 0.35)
            } else {
                lerp_rgb([0.88, 0.58, 0.24], [0.58, 0.12, 0.56], (t - 0.60) / 0.40)
            };

            // Dim ocean slightly so continent silhouette + Misted Mountains barrier read sharply!
            if b == Biome::Ocean || g == Ground::Ocean {
                c = [c[0] * 0.42, c[1] * 0.46, c[2] * 0.58];
            } else if h > 1600.0 {
                // Highlight tall mountain barriers catching the Highstorms!
                let m = ((h - 1600.0) / 2400.0).clamp(0.0, 1.0);
                c = lerp_rgb(c, [0.96, 0.98, 1.0], m * 0.55);
            }

            let rgb = to_u8_rgb(c);
            let y0 = (NATIVE_H - 1 - gy) * SCALE;
            let x0 = gx * SCALE;
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    img.put_pixel(x0 + dx, y0 + dy, Rgb(rgb));
                }
            }
        }
    }
    img
}

/// Render `hydrology.png` (`1280 × 768`): Roshar landmass hillshaded relief, turquoise Purelake,
/// every verified Strahler-ordered river/tributary colored and widened by order & discharge,
/// with gold markers at confluences and crimson-red markers at Ocean/Purelake mouths!
fn render_hydrology(world: &WorldPack) -> RgbImage {
    let mut img = RgbImage::new(IMG_W, IMG_H);
    let sun = Vec3::new(-0.55, 0.55, 0.63).normalize();
    let dx_m = (WORLD_WIDTH_M / IMG_W as f64) as f32;

    // 1. Subdued hypsometric hillshaded relief backdrop so bright Strahler rivers pop crisply.
    for py in 0..IMG_H {
        let wy = (IMG_H - 1 - py) as f64 / (IMG_H - 1) as f64 * WORLD_HEIGHT_M;
        let gy = ((IMG_H - 1 - py) / SCALE).min(NATIVE_H - 1);
        for px in 0..IMG_W {
            let wx = px as f64 / (IMG_W - 1) as f64 * WORLD_WIDTH_M;
            let gx = (px / SCALE).min(NATIVE_W - 1);

            let h = roshar_gen::overview_height(world, DVec2::new(wx, wy), 4_096.0);
            let (g, b, _, _, _) = cell_at(world, gx, gy);

            let rgb = if b == Biome::Purelake || g == Ground::PurelakeWater {
                [0.14, 0.68, 0.74]
            } else if h <= 0.0 || g == Ground::Ocean {
                let depth_t = (-h / 1200.0).clamp(0.0, 1.0);
                lerp_rgb([0.07, 0.16, 0.28], [0.02, 0.06, 0.14], depth_t)
            } else {
                let base = if h < 220.0 {
                    lerp_rgb([0.36, 0.34, 0.29], [0.31, 0.29, 0.25], h / 220.0)
                } else if h < 900.0 {
                    lerp_rgb([0.31, 0.29, 0.25], [0.34, 0.28, 0.23], (h - 220.0) / 680.0)
                } else if h < 2100.0 {
                    lerp_rgb([0.34, 0.28, 0.23], [0.46, 0.44, 0.43], (h - 900.0) / 1200.0)
                } else {
                    lerp_rgb(
                        [0.46, 0.44, 0.43],
                        [0.76, 0.79, 0.84],
                        ((h - 2100.0) / 1400.0).clamp(0.0, 1.0),
                    )
                };

                let hx = roshar_gen::overview_height(
                    world,
                    DVec2::new((wx + dx_m as f64).min(WORLD_WIDTH_M), wy),
                    4_096.0,
                );
                let hy = roshar_gen::overview_height(
                    world,
                    DVec2::new(wx, (wy + dx_m as f64).min(WORLD_HEIGHT_M)),
                    4_096.0,
                );
                let sx = (hx - h) / dx_m * 16.0;
                let sy = (hy - h) / dx_m * 16.0;
                let n = Vec3::new(-sx, -sy, 1.0).normalize();
                let shade = (0.48 + 0.70 * n.dot(sun).max(0.0)).clamp(0.28, 1.15);
                [base[0] * shade, base[1] * shade, base[2] * shade]
            };

            img.put_pixel(px, py, Rgb(to_u8_rgb(rgb)));
        }
    }

    // 2. Draw rivers sorted by ascending Strahler order so major trunks overlay tributaries cleanly.
    let mut order_indices: Vec<usize> = (0..world.rivers.len()).collect();
    order_indices.sort_by_key(|&i| (world.rivers[i].strahler, world.rivers[i].width_m as i32));

    // Pass A: subtle dark outline halo under Strahler >= 3 mainstems for crisp contrast.
    for &i in &order_indices {
        let riv = &world.rivers[i];
        if riv.strahler < 3 {
            continue;
        }
        let halo_thick = match riv.strahler {
            3 => 2,
            4 => 3,
            _ => 4,
        };
        for seg in riv.points.windows(2) {
            draw_line(
                &mut img,
                world_to_px(seg[0]),
                world_to_px(seg[1]),
                halo_thick,
                [10, 28, 52],
            );
        }
    }

    // Pass B: Strahler-colored river channels widening downstream by local `widths_m` & order.
    for &i in &order_indices {
        let riv = &world.rivers[i];
        let base_col = match riv.strahler {
            1 => [86, 178, 232],
            2 => [56, 168, 252],
            3 => [42, 206, 255],
            4 => [118, 234, 255],
            _ => [186, 248, 255],
        };
        for k in 0..riv.points.len().saturating_sub(1) {
            let local_w = riv.widths_m.get(k).copied().unwrap_or(riv.width_m);
            let thick = if riv.strahler >= 5 || local_w >= 170.0 {
                3
            } else if riv.strahler >= 4 || local_w >= 110.0 {
                2
            } else if riv.strahler >= 2 || local_w >= 45.0 {
                1
            } else {
                0
            };
            draw_line(
                &mut img,
                world_to_px(riv.points[k]),
                world_to_px(riv.points[k + 1]),
                thick,
                base_col,
            );
        }
    }

    // 3. Draw gold markers at Confluences and crimson-red / bright-gold markers at Ocean & Purelake mouths.
    for riv in &world.rivers {
        let Some(&mouth_xy) = riv.points.last() else {
            continue;
        };
        let (mx, my) = world_to_px(mouth_xy);
        match riv.mouth {
            RiverMouth::Chasm => draw_disc(&mut img, mx, my, 2, [150, 96, 200]),
            RiverMouth::Confluence(_) => {
                draw_disc(&mut img, mx, my, 3, [22, 18, 12]);
                draw_disc(&mut img, mx, my, 2, [255, 214, 64]);
            }
            RiverMouth::Purelake => {
                draw_disc(&mut img, mx, my, 4, [20, 16, 16]);
                draw_disc(&mut img, mx, my, 3, [255, 168, 44]);
            }
            RiverMouth::Ocean => {
                draw_disc(&mut img, mx, my, 4, [24, 12, 12]);
                draw_disc(&mut img, mx, my, 3, [242, 62, 58]);
            }
        }
    }

    img
}
