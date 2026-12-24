//! Procedural surface array layers for all Roshar architectural `Material`s.
//!
//! Seamless `256 × 256` RGBA8 sRGB tiles with grain, arris bevels, lap/tile shadows,
//! stone pores, and painterly fleck scatter across Roshar & Shinovar architecture.

use std::f32::consts::TAU;

use roshar_pack::Material;

use super::{
    Rgb, fbm, fleck, mix, opaque, rgb, ridged_fbm, scaled, step, stretched_fbm, stretched_noise,
    unit, voronoi,
};

pub(super) fn generate(material: Material, size: usize) -> Vec<u8> {
    let mut tile = opaque(size, |u, v| surface_texel(material, u, v));
    scatter_surface(&mut tile, size, material);
    tile
}

/// Weathered stone, not a colour: red holds how bright it is, green and blue which way it leans along
/// `u` and `v`, 0.5 being level.
pub(super) fn boulder(size: usize) -> Vec<u8> {
    let seed = 0xB0_1D;
    let height = |u: f32, v: f32| {
        let (u, v) = (u.rem_euclid(1.0), v.rem_euclid(1.0));
        let broad = fbm(u, v, 5, 5, seed);
        // Few cracks, which run on and end.
        let crack = step(0.90, 0.98, ridged_fbm(u, v, [3, 3], 3, seed ^ 0x31))
            * step(0.42, 0.60, fbm(u, v, 4, 2, seed ^ 0x37));
        let pits = step(0.66, 0.80, fbm(u, v, 40, 2, seed ^ 0x41));
        0.85 * broad + 0.10 * fbm(u, v, 40, 3, seed ^ 0x43) - 0.30 * crack - 0.05 * pits
    };
    let linear = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        // The texture is read as sRGB.
        let coded = match x <= 0.003_130_8 {
            true => x * 12.92,
            false => 1.055 * x.powf(1.0 / 2.4) - 0.055,
        };
        (coded * 255.0).round() as u8
    };
    let d = 1.0 / size as f32;
    let mut tile = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let (u, v) = ((x as f32 + 0.5) * d, (y as f32 + 0.5) * d);
            let h = height(u, v);
            let lean = |a: f32, b: f32| (a - b) / (2.0 * d) * 0.055;
            let along_u = lean(height(u + d, v), height(u - d, v));
            let along_v = lean(height(u, v + d), height(u, v - d));
            let grit = stretched_noise(u, v, [137, 137], seed ^ 9) - 0.5;
            let tone = 0.5 + 1.5 * (h - 0.46) + 0.12 * grit;
            tile.extend([
                linear(tone),
                linear(0.5 - along_u),
                linear(0.5 - along_v),
                255,
            ]);
        }
    }
    tile
}

/// A dark seam `width` wide centred on 0 of a periodic axis.
fn seam_line(at: f32, period: f32, width: f32) -> f32 {
    let m = at.rem_euclid(period);
    let d = m.min(period - m);
    1.0 - step(width * 0.35, width * 0.65, d)
}

/// Long wood fibres bending smoothly around a plank knot
/// with latewood lines and periodic tiling.
fn timber_grain(u: f32, v: f32, seed: u32) -> f32 {
    let drift = stretched_noise(u, v, [4, 9], seed) - 0.5;
    let kx = ((u + unit(seed)).fract() - 0.5) * 7.0;
    let ky = ((v + unit(seed ^ 7)).fract() - 0.5) * 20.0;
    let knot = (1.0 - kx * kx - ky * ky).max(0.0);
    let at = v + 0.033 * drift + 0.032 * knot * ky;
    let lines = stretched_noise(u, at, [6, 94], seed ^ 2);
    let fibres = stretched_noise(u, at, [29, 206], seed ^ 3);
    let late = step(0.62, 0.84, lines);
    (0.50 + 0.36 * drift + 0.62 * (fibres - 0.5) + 0.25 * lines - 0.34 * late - 0.72 * knot * knot)
        .clamp(0.0, 1.0)
}

fn own_unit(seed: u32, index: f32, salt: u32) -> f32 {
    unit(seed ^ salt ^ (index as i32 as u32).wrapping_mul(0x9e37))
}

fn surface_texel(material: Material, u: f32, v: f32) -> Rgb {
    let seed = 0x9000 + material as u32 * 613;
    let broad = || fbm(u, v, 4, 3, seed);
    let fine = || fbm(u, v, 48, 3, seed ^ 0x17);
    let grit_raw = || stretched_noise(u, v, [137, 137], seed ^ 9);

    match material {
        // 0: Horizontal crem-coated stone courses (Brick arris bevels + Concrete pores + storm streaks)
        Material::CremStone => {
            let (cols, rows) = (4.0, 6.0);
            let course = (v * rows).floor();
            let fy = (v * rows).fract();
            let along = u * cols + if course as i32 % 2 == 0 { 0.0 } else { 0.5 };
            let block = along.rem_euclid(cols).floor();
            let grit = fine() - 0.5;
            let mw = 0.042 + 0.016 * grit;
            let mortar = seam_line(v * rows, 1.0, mw).max(seam_line(along, 1.0, mw * 0.85));
            // Brick rounded upper arris catch-light above recessed mortar joint
            let bevel = step(0.84, 0.95, fy) - (1.0 - step(0.04, 0.16, fy));
            let pores = step(0.74, 0.82, fbm(u, v, 96, 2, seed ^ 0x115));
            let rain_streak = stretched_fbm(u, v, [26, 4], 3, seed ^ 0x109);
            let crem_wash = fbm(u, v, 6, 3, seed ^ 0x111);
            let warmth = own_unit(seed, block * 31.0 + course, 4) - 0.5;
            let base = mix(
                rgb(144, 134, 118),
                rgb(196, 186, 166),
                0.52 * crem_wash + 0.48 * fine(),
            );
            let tone = (1.0 + 0.24 * warmth + 0.16 * grit + 0.20 * bevel) * (1.0 - 0.18 * pores);
            let dressed = scaled(base, tone);
            let streaked = mix(
                dressed,
                rgb(118, 110, 96),
                step(0.58, 0.86, rain_streak) * 0.30,
            );
            mix(
                streaked,
                scaled(rgb(96, 88, 78), 0.86 + 0.15 * grit),
                mortar * 0.72,
            )
        }

        // 1: Monumental dark basalt/granite ashlar (Stone mineral vein/grit + Brick arris bevels)
        Material::DarkAshlar => {
            let (cols, rows) = (3.0, 4.0);
            let course = (v * rows).floor();
            let fy = (v * rows).fract();
            let along = u * cols + if course as i32 % 2 == 0 { 0.0 } else { 0.5 };
            let block = along.rem_euclid(cols).floor();
            let grit = grit_raw();
            let fine_n = fine() - 0.5;
            let joint = seam_line(v * rows, 1.0, 0.030).max(seam_line(along, 1.0, 0.026));
            let bevel = step(0.86, 0.96, fy) - (1.0 - step(0.03, 0.13, fy));
            let vein = fbm(u, v, 8, 3, seed ^ 0x209);
            let chisel = stretched_noise(u, v, [96, 24], seed ^ 0x211);
            let warmth = own_unit(seed, block * 29.0 + course, 5) - 0.5;
            let body = mix(
                rgb(58, 60, 65),
                rgb(112, 112, 114),
                0.42 * vein + 0.30 * chisel + 0.28 * broad(),
            );
            let mineral = scaled(
                body,
                (1.0 + 0.22 * (grit - 0.5) + 0.12 * step(0.76, 0.88, grit))
                    * (1.0 + 0.18 * warmth + 0.18 * bevel + 0.10 * fine_n),
            );
            mix(mineral, rgb(32, 34, 38), joint * 0.84)
        }

        // 2: Carved ivory terraced limestone (Panel folded bevels + Stone vein & frieze)
        Material::PaleLimestone => {
            let (cols, rows) = (4.0, 5.0);
            let course = (v * rows).floor();
            let fy = (v * rows).fract();
            let along = u * cols + if course as i32 % 2 == 0 { 0.0 } else { 0.5 };
            let block = along.rem_euclid(cols).floor();
            let joint = seam_line(v * rows, 1.0, 0.024).max(seam_line(along, 1.0, 0.022));
            let bevel = 0.14 * (1.0 - step(0.02, 0.09, fy)) - 0.16 * step(0.90, 0.98, fy);
            let frieze = 1.0 - step(0.0, 0.045, (v - 0.12).abs());
            let flute = 0.5 + 0.5 * (u * TAU * 16.0).sin();
            let vein = stretched_fbm(u, v, [8, 14], 3, seed ^ 0x309);
            let grit = grit_raw();
            let own = own_unit(seed, block * 23.0 + course, 6) - 0.5;
            let stone = mix(
                rgb(214, 205, 188),
                rgb(240, 234, 220),
                0.45 * vein + 0.35 * fine() + 0.20 * grit,
            );
            let carved = scaled(
                stone,
                (1.0 + 0.10 * own + bevel + 0.08 * (grit - 0.5))
                    * (1.0 - frieze * (0.12 - 0.09 * flute)),
            );
            mix(carved, rgb(152, 144, 130), joint * 0.58)
        }

        // 3: `Wood` + `Pattern::Planks`/`Lap` weathered timber planks
        Material::Timber => {
            let board = (v * 4.0).floor();
            let across = (v * 4.0).fract();
            let gap = 1.0 - step(0.0, 0.038, across.min(1.0 - across));
            let grain = timber_grain(u, v, seed ^ (board as u32).wrapping_mul(173));
            // Lap overhang shadow & bright lip edge on each plank
            let under = step(0.88, 0.97, across);
            let lip = step(0.014, 0.048, across) - step(0.048, 0.11, across);
            let board_tone = 0.86 + 0.24 * own_unit(seed, board, 9) + 0.11 * lip;
            let dark = rgb(86, 60, 39);
            let light = rgb(162, 125, 84);
            let end_u = (u + own_unit(seed, board, 37)).fract();
            let end_joint = 1.0 - step(0.0, 0.012, end_u.min(1.0 - end_u));
            let wood = scaled(mix(dark, light, grain), board_tone * (1.0 - 0.28 * under));
            mix(wood, rgb(38, 27, 18), (gap * 0.84).max(end_joint * 0.65))
        }

        // 4: `Pattern::Tiles` + `Pattern::Felt` overlapping storm-shedding roof tiles
        Material::StormRoof => {
            let (cols, rows) = (8.0, 10.0);
            let shifted_v = (v * rows + 0.5).rem_euclid(rows);
            let row = shifted_v.floor();
            let f = shifted_v.fract();
            let stagger = if (row as i32) % 2 == 0 { 0.0 } else { 0.5 };
            let along = u * cols + stagger;
            let col = along.rem_euclid(cols).floor();
            let fx = along.fract();
            // Tiles sinusoidal roll across each tile + lower-course overhang shadow
            let roll = (fx * TAU).cos();
            let edge_shadow = 1.0 - step(0.0, 0.12, f);
            let side_cut = seam_line(along, 1.0, 0.055);
            let grit = fbm(u, v, 128, 2, seed ^ 0x418) - 0.5;
            let crem_streak = stretched_fbm(u, v, [14, 5], 2, seed ^ 0x409);
            let tone = 1.0 + 0.18 * (own_unit(seed, row * 17.0 + col, 7) - 0.5) + 0.14 * grit;
            let slate = mix(
                rgb(72, 78, 86),
                rgb(118, 124, 130),
                0.50 + 0.30 * f + 0.20 * fine(),
            );
            let weathered = mix(
                slate,
                rgb(166, 160, 146),
                step(0.64, 0.88, crem_streak) * 0.34,
            );
            scaled(
                weathered,
                tone * (1.0 + 0.12 * roll) * (1.0 - 0.44 * edge_shadow) * (1.0 - 0.30 * side_cut),
            )
        }

        // 5: Woven fabric canvas with stitched panel seams (pale neutral so Highprince tint shines!)
        Material::Canvas => {
            let warp = 0.5 + 0.5 * (u * TAU * 64.0).sin();
            let weft = 0.5 + 0.5 * (v * TAU * 64.0).sin();
            let weave = 0.5 * warp + 0.5 * weft;
            let fold = stretched_fbm(u, v, [3, 6], 3, seed ^ 0x501);
            let seam_u = seam_line(u * 2.0, 1.0, 0.020);
            let stitch = step(0.4, 0.6, (v * 48.0).fract()) * seam_u;
            let dark_linen = rgb(202, 198, 188);
            let bright_linen = rgb(242, 239, 230);
            let cloth = mix(
                dark_linen,
                bright_linen,
                0.50 * fold + 0.30 * weave + 0.20 * fine(),
            );
            let seamed = scaled(cloth, 1.0 - 0.14 * seam_u);
            mix(seamed, rgb(164, 158, 146), stitch * 0.35)
        }

        // 6: Brushed ancient metallic bronze with subtle verdigris patina & engraved glyph bands
        Material::Bronze => {
            let brush = stretched_fbm(u, v, [48, 8], 2, seed ^ 0x601);
            let patina_mask = step(0.64, 0.86, fbm(u, v, 8, 3, seed ^ 0x609));
            let band_y = (v * 4.0).fract();
            let groove = 1.0 - step(0.0, 0.025, (band_y - 0.14).abs().min((band_y - 0.86).abs()));
            let glyph_zone = step(0.24, 0.30, band_y) * (1.0 - step(0.70, 0.76, band_y));
            let glyph_pat =
                step(0.76, 0.88, ridged_fbm(u, v, [12, 12], 2, seed ^ 0x619)) * glyph_zone;
            let engraving = groove.max(glyph_pat * 0.7);
            let deep_bronze = rgb(124, 92, 52);
            let bright_bronze = rgb(206, 166, 102);
            let verdigris = rgb(88, 138, 118);
            let metal = mix(
                deep_bronze,
                bright_bronze,
                0.55 * brush + 0.30 * broad() + 0.15 * fine(),
            );
            let patinated = mix(metal, verdigris, patina_mask * 0.38);
            mix(patinated, rgb(66, 54, 36), engraving * 0.52)
        }

        // 7: Stacked dry-stone masonry (Stone mineral grain + Voronoi dry-stone + moss/lichen)
        Material::FieldStone => {
            let warp_u = (u + (fbm(u, v, 6, 2, seed ^ 0x701) - 0.5) * 0.06).rem_euclid(1.0);
            let warp_v = (v + (fbm(u, v, 6, 2, seed ^ 0x707) - 0.5) * 0.04).rem_euclid(1.0);
            let (edge, _, tone, key) = voronoi(warp_u, warp_v, [6, 10], 0.80, seed ^ 0x711);
            let crevice = 1.0 - step(0.025, 0.115, edge);
            let ridge = 1.0 - step(0.0, 0.06, (edge - 0.12).abs());
            let hue = unit(key.wrapping_add(71));
            let vein = fbm(u, v, 8, 3, seed ^ 0x721);
            let grit = grit_raw();
            let grey_stone = rgb(114, 112, 108);
            let brown_stone = rgb(154, 142, 124);
            let pale_stone = rgb(184, 178, 164);
            let rock = mix(
                mix(grey_stone, brown_stone, hue),
                pale_stone,
                0.42 * tone + 0.32 * vein + 0.26 * fine(),
            );
            let mineral = scaled(
                rock,
                1.0 + 0.22 * (grit - 0.5) + 0.11 * step(0.76, 0.88, grit) + 0.10 * ridge,
            );
            let lichen = step(0.68, 0.86, fbm(u, v, 10, 2, seed ^ 0x719));
            let weathered = mix(mineral, rgb(138, 148, 108), lichen * 0.40);
            mix(weathered, rgb(44, 41, 38), crevice * 0.82)
        }

        // 8: Warm sun-baked Makabaki terracotta/ochre stucco (Render dual-scale trowel grain)
        Material::OchrePlaster => {
            let trowel = stretched_fbm(u, v, [7, 11], 3, seed ^ 0x801);
            let render_fine = fbm(u, v, 96, 2, seed ^ 0x805) - 0.5;
            let sun_fade = broad();
            let craze = step(0.86, 0.96, ridged_fbm(u, v, [12, 12], 2, seed ^ 0x809));
            let deep_ochre = rgb(184, 134, 88);
            let warm_stucco = rgb(218, 174, 122);
            let pale_sun = rgb(234, 200, 152);
            let base = mix(
                mix(deep_ochre, warm_stucco, 0.55 * trowel + 0.45 * fine()),
                pale_sun,
                sun_fade * 0.35,
            );
            let rendered = scaled(base, 1.0 - 0.14 * render_fine);
            mix(rendered, rgb(148, 104, 68), craze * 0.25)
        }

        // 9: Luminous pale sapphire-white crystalline Stormlight glass
        Material::StormlightGlass => {
            let (edge, cell_d, tone, _) = voronoi(u, v, [10, 10], 0.85, seed ^ 0x901);
            let facet = step(0.02, 0.14, edge);
            let shimmer = fbm(u, v, 8, 3, seed ^ 0x909);
            let mx = (u * 2.0).fract().min(1.0 - (u * 2.0).fract());
            let my = (v * 2.0).fract().min(1.0 - (v * 2.0).fract());
            let mullion = 1.0 - step(0.015, 0.036, mx.min(my));
            let sapphire = rgb(142, 206, 246);
            let storm_white = rgb(228, 246, 255);
            let glow_core = rgb(246, 252, 255);
            let crystal = mix(
                sapphire,
                storm_white,
                0.45 * tone + 0.35 * shimmer + 0.20 * facet,
            );
            let radiant = mix(crystal, glow_core, (1.0 - cell_d).clamp(0.0, 1.0) * 0.35);
            mix(radiant, rgb(92, 128, 154), mullion * 0.65)
        }

        // 10: Four bays by four storeys of a town house, the row of doors at the bottom
        Material::Facade => {
            let (bay, row) = ((u * 4.0).floor(), (v * 4.0).floor());
            let x = (u * 4.0).fract() - 0.5;
            let up = 1.0 - (v * 4.0).fract();
            let ground_floor = row == 3.0;
            let door = ground_floor && bay as i32 % 2 == 0;
            let own = |salt| own_unit(seed, bay + row * 4.0, salt);
            let grit = grit_raw() - 0.5;
            let stone = {
                let course = (v * 40.0).floor();
                let along = u * 16.0 + if course as i32 % 2 == 0 { 0.0 } else { 0.5 };
                let block = own_unit(seed, along.rem_euclid(16.0).floor() * 41.0 + course, 3);
                let joint = seam_line(v * 40.0, 1.0, 0.10).max(seam_line(along, 1.0, 0.05));
                let streak = stretched_fbm(u, v, [30, 4], 3, seed ^ 0xa09);
                let base = mix(rgb(186, 178, 164), rgb(222, 214, 200), fine());
                let tone = 1.0 + 0.16 * (block - 0.5) + 0.12 * grit - 0.16 * joint;
                scaled(base, tone * (1.0 - 0.22 * step(0.55, 0.85, streak)))
            };
            // Ledge between the storeys, with its shadow.
            let ledge = step(0.93, 0.945, up);
            let shade = step(0.86, 0.93, up) * (1.0 - ledge);
            let wall = scaled(stone, 1.0 + 0.14 * ledge - 0.34 * shade);
            let (lo, hi, half) = if door {
                // Above a doorstep.
                (0.04, 0.70, 0.17)
            } else {
                (0.30, 0.30 + 0.38 + 0.08 * own(21), 0.13)
            };
            let inside = |grow: f32| x.abs() < half + grow && up > lo - grow && up < hi + grow;
            let timber = |dark: Rgb, light: Rgb| mix(dark, light, timber_grain(v, u, seed ^ 5));
            if inside(0.0) {
                if door {
                    let plank = seam_line(x * 14.0, 1.0, 0.12);
                    let leaf = timber(rgb(70, 44, 28), rgb(134, 92, 56));
                    scaled(leaf, 1.0 - 0.45 * plank)
                } else {
                    let bar = x.abs() < 0.012 || (up - 0.5 * (lo + hi)).abs() < 0.010;
                    let pane = mix(rgb(34, 38, 46), rgb(74, 84, 98), (up - lo) / (hi - lo));
                    if bar { rgb(96, 80, 62) } else { pane }
                }
            } else if inside(0.035) {
                scaled(stone, 1.16)
            } else if !ground_floor && inside(0.0 + 0.14) && up > lo && up < hi {
                // Storm shutters, folded back.
                let paint = [
                    rgb(92, 70, 52),
                    rgb(74, 88, 104),
                    rgb(112, 62, 50),
                    rgb(92, 98, 80),
                ][(own(33) * 4.0) as usize % 4];
                let slat = seam_line(up * 26.0, 1.0, 0.5);
                scaled(paint, 1.05 - 0.35 * slat)
            } else {
                wall
            }
        }

        // 15: The same bays and storeys in plaster, with lattices in pointed windows
        Material::Lattice => {
            let (bay, row) = ((u * 4.0).floor(), (v * 4.0).floor());
            let x = (u * 4.0).fract() - 0.5;
            let up = 1.0 - (v * 4.0).fract();
            let door = row == 3.0 && bay as i32 % 2 == 0;
            let own = |salt| own_unit(seed, bay + row * 4.0, salt);
            let grit = grit_raw() - 0.5;
            let streak = stretched_fbm(u, v, [26, 4], 3, seed ^ 0xf09);
            let plaster = scaled(
                mix(
                    rgb(206, 194, 172),
                    rgb(232, 222, 202),
                    0.6 * fine() + 0.4 * broad(),
                ),
                (1.0 + 0.09 * grit) * (1.0 - 0.16 * step(0.55, 0.85, streak)),
            );
            let (deep, warm) = (rgb(46, 104, 116), rgb(170, 84, 52));
            // A band of diamonds under a ledge, on every other floor.
            let frieze = |across: f32, along: f32| {
                let d = ((across - 0.5).abs() * 2.0) + ((along.rem_euclid(1.0) - 0.5).abs() * 2.0);
                let star = 1.0 - step(0.42, 0.50, d);
                let rim = 1.0 - step(0.06, 0.12, (d - 0.78).abs());
                mix(mix(deep, warm, star), rgb(236, 224, 196), rim)
            };
            let ledge = step(0.955, 0.965, up);
            let shade = step(0.90, 0.955, up) * (1.0 - ledge);
            let banded = row as i32 % 2 == 0 && (0.82..0.93).contains(&up);
            let wall = if banded {
                frieze((up - 0.82) / 0.11, u * 32.0)
            } else {
                scaled(plaster, 1.0 + 0.10 * ledge - 0.22 * shade)
            };
            let (lo, spring, half) = if door {
                (0.03, 0.46, 0.17)
            } else {
                (0.30, 0.52, 0.13)
            };
            // Two arcs that meet in a point: distance out of the opening.
            let out = if up > spring {
                (x.abs() + half * 0.55).hypot(up - spring) - half * 1.55
            } else {
                (x.abs() - half).max(lo - up)
            };
            let panel = x.abs() < half + 0.075 && up > lo - 0.02 && up < spring + 0.27;
            if out < 0.0 {
                if door {
                    let stud = seam_line(x * 12.0, 1.0, 0.14).max(seam_line(up * 12.0, 1.0, 0.10));
                    let leaf = mix(
                        rgb(82, 52, 32),
                        rgb(140, 94, 56),
                        timber_grain(v, u, seed ^ 5),
                    );
                    let split = 1.0 - step(0.006, 0.014, x.abs());
                    scaled(leaf, 1.0 - 0.4 * stud.max(split))
                } else {
                    // Crossing laths before a dark room.
                    let (a, b) = ((x + up) * 26.0, (x - up) * 26.0);
                    let lath = seam_line(a, 1.0, 0.42).max(seam_line(b, 1.0, 0.42));
                    let rail = 1.0 - step(0.006, 0.014, (up - spring).abs());
                    let wood = scaled(rgb(128, 88, 54), 0.85 + 0.3 * own(9));
                    mix(rgb(30, 28, 32), wood, (lath * 0.85).max(rail))
                }
            } else if out < 0.022 {
                rgb(238, 226, 200)
            } else if panel && (own(17) < 0.55 || door) {
                let edge = (x.abs() - half - 0.055).max(up - spring - 0.25);
                if edge > 0.0 {
                    rgb(236, 224, 196)
                } else if up > spring {
                    let vine = fbm(u, v, 40, 2, seed ^ 0xf21);
                    mix(deep, rgb(226, 208, 168), step(0.50, 0.58, vine))
                } else {
                    scaled(plaster, 1.06)
                }
            } else {
                wall
            }
        }

        // 16: Flaws and streaks inside glass
        Material::Prism => {
            let streak = stretched_fbm(u, v, [5, 17], 3, seed ^ 0x1009);
            let flaw = step(0.70, 0.86, ridged_fbm(u, v, [7, 7], 3, seed ^ 0x1011));
            let tone = 150.0 + 60.0 * streak + 20.0 * (fine() - 0.5) + 40.0 * flaw;
            rgb(tone as u8, tone as u8, tone as u8)
        }

        // 11: Layers of red, orange and white rock
        Material::Strata => {
            const BANDS: usize = 24;
            const LAYERS: [u8; BANDS] = [
                0, 1, 2, 0, 0, 3, 1, 2, 1, 0, 3, 2, 1, 0, 0, 1, 3, 0, 2, 1, 1, 0, 3, 2,
            ];
            // The stretches of a fin do not share `u`, so the layers hardly depend on it.
            let warp = (fbm(u, v, 3, 3, seed ^ 0xb01) - 0.5) * 0.2;
            let at = v * BANDS as f32 + warp;
            let colour = |i: f32| match LAYERS[i.rem_euclid(BANDS as f32) as usize] {
                0 => rgb(134, 76, 60),
                1 => rgb(178, 124, 86),
                2 => rgb(204, 190, 170),
                _ => rgb(156, 98, 74),
            };
            let edge = step(0.55, 1.0, at.rem_euclid(1.0));
            let rock = mix(colour(at.floor()), colour(at.floor() + 1.0), edge);
            // Fine bedding and storm-worn flutes.
            let bed = stretched_noise(u, v + warp / 60.0, [4, 110], seed ^ 0xb07) - 0.5;
            let flute = stretched_fbm(u, v, [22, 3], 3, seed ^ 0xb0d) - 0.5;
            let grit = grit_raw() - 0.5;
            scaled(rock, 1.0 + 0.34 * bed + 0.24 * flute + 0.12 * grit)
        }

        // 12: Four panes by four floors, between bronze bars
        Material::Glass => {
            let (pane, floor) = ((u * 4.0).floor(), (v * 4.0).floor());
            let x = (u * 4.0).fract() - 0.5;
            let up = 1.0 - (v * 4.0).fract();
            let own = |salt| own_unit(seed, pane + floor * 4.0, salt);
            let haze = fbm(u, v, 5, 3, seed ^ 0xc01) - 0.5;
            let deep = mix(rgb(44, 66, 82), rgb(78, 108, 126), up);
            let glass = scaled(deep, 0.86 + 0.28 * own(3) + 0.35 * haze);
            // Lower edge of the floor above, bars between the panes and a thin one across.
            let slab = 1.0 - step(0.06, 0.075, up.min(1.0 - up));
            let bar = step(0.455, 0.468, x.abs());
            let thin = 1.0 - step(0.008, 0.018, (up - 0.66).abs());
            let bronze = scaled(rgb(150, 122, 88), 0.85 + 0.3 * fine());
            mix(glass, bronze, slab.max(bar).max(thin * 0.8).clamp(0.0, 1.0))
        }

        // 14: Four bays by two floors, doors in the lower one
        Material::Cloister => {
            let (bay, row) = ((u * 4.0).floor(), (v * 2.0).floor());
            let x = ((u * 4.0).fract() - 0.5) * 3.9;
            let up = (1.0 - (v * 2.0).fract()) * 4.572;
            let own = |salt| own_unit(seed, bay + row * 4.0, salt);
            let grit = grit_raw() - 0.5;
            let course = (v * 20.0).floor();
            let along = u * 12.0 + if course as i32 % 2 == 0 { 0.0 } else { 0.5 };
            let block = own_unit(seed, along.rem_euclid(12.0).floor() * 41.0 + course, 3);
            let joint = seam_line(v * 20.0, 1.0, 0.05).max(seam_line(along, 1.0, 0.03));
            let stone = scaled(
                mix(rgb(196, 176, 148), rgb(222, 204, 176), fine()),
                1.0 + 0.10 * (block - 0.5) + 0.10 * grit - 0.14 * joint,
            );
            let door = row == 1.0;
            let (sill, spring, half) = if door {
                (0.14, 2.5, 0.85)
            } else {
                (1.0, 2.6, 1.0)
            };
            // Distance out of the arched opening.
            let out = if up > spring {
                x.hypot(up - spring) - half
            } else {
                (x.abs() - half).max(sill - up)
            };
            let band = step(4.20, 4.24, up);
            if out < 0.0 {
                if door {
                    let plank = seam_line(x * 5.0, 1.0, 0.10);
                    let split = 1.0 - step(0.015, 0.035, x.abs());
                    let wood = mix(
                        rgb(66, 46, 32),
                        rgb(108, 78, 52),
                        timber_grain(v, u, seed ^ 5),
                    );
                    scaled(wood, (0.9 + 0.2 * own(4)) * (1.0 - 0.4 * plank.max(split)))
                } else {
                    let bar = x.abs() < 0.05 || (up - spring).abs() < 0.05;
                    if bar {
                        rgb(120, 92, 58)
                    } else {
                        rgb(74, 70, 72)
                    }
                }
            } else if out < 0.28 {
                scaled(stone, 1.13 - 0.35 * step(0.20, 0.28, out))
            } else {
                scaled(stone, 1.0 + 0.10 * band)
            }
        }

        // 13: Eight rows of plants on dark earth
        Material::Crop => {
            let row = (v * 8.0 + (fbm(u, v, 9, 2, seed ^ 0xd01) - 0.5) * 0.5).rem_euclid(1.0);
            let leaf = fbm(u, v, 44, 3, seed ^ 0xd05);
            let plant = step(0.20, 0.34, row) * (1.0 - step(0.72, 0.88, row));
            let grown = (plant * step(0.28, 0.50, leaf + 0.18 * plant)).clamp(0.0, 1.0);
            let green = mix(rgb(96, 98, 84), rgb(236, 236, 214), leaf);
            mix(rgb(70, 54, 40), green, grown)
        }
    }
}

/// Painterly micro-fleck scatter on natural stone, timber, and roof materials
/// so close-up Roshar & Shinovar walls, roofs, and bridges have crisp tactile texture.
fn scatter_surface(tile: &mut [u8], size: usize, material: Material) {
    let count = match material {
        Material::FieldStone => 900,
        Material::CremStone | Material::DarkAshlar => 650,
        Material::StormRoof => 550,
        Material::Timber => 420,
        Material::PaleLimestone | Material::OchrePlaster => 300,
        _ => return,
    };
    let mut seed = 0xa741_3319 ^ (material as u32).wrapping_mul(0x517c_c1b7);
    let mut next = || {
        seed = seed.wrapping_add(0x9e37_79b9);
        unit(seed)
    };
    let s = size as f32;
    for _ in 0..count {
        let at = [next() * s, next() * s];
        let t = next();
        let k = next() * next();
        let (angle, extent, colour) = match material {
            Material::Timber => {
                // Horizontal wood grain splinters aligned with plank axis (u)
                let ang = (next() - 0.5) * 0.16;
                let col = mix(rgb(66, 46, 30), rgb(172, 134, 92), t);
                (ang, [1.8 + 4.0 * k, 0.42 + 0.28 * k], col)
            }
            Material::FieldStone => {
                let ang = next() * TAU;
                let r = 0.55 + 1.85 * k;
                let col = mix(rgb(76, 74, 70), rgb(192, 184, 166), t);
                (ang, [r, r * (0.45 + 0.50 * next())], col)
            }
            Material::CremStone => {
                let ang = next() * TAU;
                let r = 0.45 + 1.4 * k;
                let col = mix(rgb(122, 114, 100), rgb(206, 196, 178), t);
                (ang, [r * 1.2, r * 0.55], col)
            }
            Material::DarkAshlar => {
                let ang = next() * TAU;
                let r = 0.45 + 1.3 * k;
                let col = mix(rgb(48, 50, 54), rgb(126, 126, 128), t);
                (ang, [r, r * 0.6], col)
            }
            Material::StormRoof => {
                let ang = next() * TAU;
                let r = 0.45 + 1.35 * k;
                let col = mix(rgb(64, 70, 78), rgb(168, 162, 148), t);
                (ang, [r, r * 0.6], col)
            }
            Material::PaleLimestone => {
                let ang = next() * TAU;
                let r = 0.4 + 1.0 * k;
                let col = mix(rgb(196, 188, 174), rgb(242, 238, 226), t);
                (ang, [r, r * 0.65], col)
            }
            Material::OchrePlaster => {
                let ang = next() * TAU;
                let r = 0.45 + 1.15 * k;
                let col = mix(rgb(172, 124, 80), rgb(236, 202, 154), t);
                (ang, [r, r * 0.65], col)
            }
            _ => continue,
        };
        fleck(tile, size, at, angle, extent, colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `roshar_gen` paints towns on distant ground in these colours.
    #[test]
    fn means_are_those_known_to_the_generator() {
        for m in Material::ALL {
            let tile = generate(m, 128);
            let mut sum = [0.0f32; 3];
            for px in tile.chunks_exact(4) {
                for (s, c) in sum.iter_mut().zip(px) {
                    *s += super::super::srgb_u8_to_linear(*c);
                }
            }
            let mean = sum.map(|s| s / (tile.len() / 4) as f32);
            let known = roshar_gen::MATERIAL_RGB[m as usize];
            let off = mean.iter().zip(known).map(|(a, b)| (a - b).abs());
            assert!(off.fold(0.0, f32::max) < 0.01, "{m:?}: {mean:.3?}");
        }
    }
}
