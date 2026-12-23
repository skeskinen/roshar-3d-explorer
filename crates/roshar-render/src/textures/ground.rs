//! Procedural ground albedo + tangent-space normal/roughness array layers
//! for all 16 Roshar `Ground` materials.
//!
//! Every layer is seamless and tileable at `256 × 256` with
//! multi-scale periodic fBM, Voronoi/stratification patterns, wrapping
//! painterly flecks (pebbles, grass blades, moss, gravel, crem flakes), and a
//! pixel-aligned micro-heightfield converted via wrap-around Sobel gradients
//! into linear tangent-space normals + roughness (`ground_normal_array`).

use std::f32::consts::TAU;

use roshar_pack::Ground;

use super::{
    Rgb, fbm, fleck, mix, opaque, rgb, ridged_fbm, scaled, step, stretched_fbm, stretched_noise,
    unit, voronoi,
};

pub(super) fn generate(ground: Ground, size: usize) -> Vec<u8> {
    let mut tile = opaque(size, |u, v| base_texel(ground, u, v));
    scatter(&mut tile, size, ground);
    let gain = albedo_gain(ground);
    if gain < 1.0 {
        // Scale in linear light so the layer mean moves by exactly `gain`.
        for px in tile.chunks_exact_mut(4) {
            for c in &mut px[..3] {
                let lin = super::srgb_u8_to_linear(*c) * gain;
                *c = super::linear_to_srgb_u8(lin);
            }
        }
    }
    tile
}

/// Linear albedo gain per material. The painted palettes above are pattern colours; these
/// bring dry stone, sand and soil down to believable reflectance (crem ~0.20, sand ~0.30)
/// so sunlit ground stays mid-tone and snow (~0.62) is clearly the brightest surface.
fn albedo_gain(ground: Ground) -> f32 {
    match ground {
        Ground::Cremstone => 0.56,
        Ground::Shale => 0.80,
        Ground::HighlandRock => 0.80,
        Ground::SteppeSoil => 0.62,
        Ground::Farmland => 0.80,
        Ground::Sand => 0.62,
        Ground::Cobble => 0.80,
        Ground::Road => 0.60,
        Ground::TroddenEarth => 0.85,
        Ground::Foundation => 0.68,
        _ => 1.0,
    }
}

/// Synthesize a seamless `size × size` linear RGBA8 tangent-space normal + roughness map
/// for `ground`:
/// - `rgb`: tangent-space normal `(nx, ny, nz) * 0.5 + 0.5` (`+X` east/+u, `+Y` north/+v, `+Z` up)
/// - `a`: linear surface roughness in `0..1` (`0.15` water, `0.30` wet chasm stone,
///   `0.45` snow/cobble, `0.85` cremstone/soil/grass).
pub(super) fn generate_normal_roughness(ground: Ground, size: usize) -> Vec<u8> {
    let mut height = vec![0.0f32; size * size];
    let mut rough = vec![0.8f32; size * size];

    for y in 0..size {
        let v = (y as f32 + 0.5) / size as f32;
        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            let (h, r) = height_and_roughness(ground, u, v);
            let idx = y * size + x;
            height[idx] = h;
            rough[idx] = r;
        }
    }

    // Stamp matching scatter pebble/blade micro-bumps into the heightfield so
    // close-up lighting aligns pixel-for-pixel with the painted albedo flecks.
    scatter_height(&mut height, size, ground);

    // Per-material Sobel slope scale (controls tangent-space bump crispness).
    let strength = match ground {
        Ground::Ocean => 0.35,
        Ground::PurelakeWater => 0.40,
        Ground::Cremstone => 2.15,
        Ground::Shale => 2.55,
        Ground::ChasmRock => 2.65,
        Ground::HighlandRock => 2.50,
        Ground::SteppeSoil => 1.75,
        Ground::ShinGrass => 1.95,
        Ground::Farmland => 2.40,
        Ground::Snow => 2.40,
        Ground::VolcanicRock => 2.85,
        Ground::Sand => 1.50,
        Ground::Cobble => 3.10,
        Ground::Road => 2.10,
        Ground::TroddenEarth => 2.05,
        Ground::Foundation => 2.25,
    };

    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        let ym = (y + size - 1) % size;
        let yp = (y + 1) % size;
        for x in 0..size {
            let xm = (x + size - 1) % size;
            let xp = (x + 1) % size;

            let tl = height[ym * size + xm];
            let tc = height[ym * size + x];
            let tr = height[ym * size + xp];
            let ml = height[y * size + xm];
            let mr = height[y * size + xp];
            let bl = height[yp * size + xm];
            let bc = height[yp * size + x];
            let br = height[yp * size + xp];

            // Wrap-around 3×3 Sobel gradient (normalized by 8)
            let dh_du = ((tr + 2.0 * mr + br) - (tl + 2.0 * ml + bl)) * 0.125;
            let dh_dv = ((bl + 2.0 * bc + br) - (tl + 2.0 * tc + tr)) * 0.125;

            let nx = -dh_du * strength;
            let ny = -dh_dv * strength;
            let nz = 1.0f32;
            let inv_len = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let nx = nx * inv_len;
            let ny = ny * inv_len;
            let nz = nz * inv_len;

            out.push(((nx * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            out.push(((ny * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            out.push(((nz * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            out.push((rough[y * size + x].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        }
    }
    out
}

/// Linear RGB means calibrated directly to the synthesized `ground_array` layers
/// so LOD transitions between textured close-up terrain and orbital/distant views are seamless.
pub(super) fn mean_linear_rgb(ground: Ground) -> [f32; 3] {
    match ground {
        Ground::Ocean => [0.018, 0.076, 0.164],
        Ground::PurelakeWater => [0.068, 0.329, 0.410],
        Ground::Cremstone => [0.217, 0.195, 0.158],
        Ground::Shale => [0.154, 0.142, 0.122],
        Ground::ChasmRock => [0.124, 0.123, 0.113],
        Ground::HighlandRock => [0.187, 0.178, 0.150],
        Ground::SteppeSoil => [0.266, 0.193, 0.118],
        Ground::ShinGrass => [0.075, 0.131, 0.033],
        Ground::Farmland => [0.161, 0.194, 0.066],
        Ground::Snow => [0.547, 0.618, 0.731],
        Ground::VolcanicRock => [0.114, 0.105, 0.114],
        Ground::Sand => [0.347, 0.291, 0.194],
        Ground::Cobble => [0.174, 0.165, 0.157],
        Ground::Road => [0.246, 0.212, 0.160],
        Ground::TroddenEarth => [0.204, 0.145, 0.089],
        Ground::Foundation => [0.210, 0.199, 0.179],
    }
}

fn base_texel(ground: Ground, u: f32, v: f32) -> Rgb {
    let seed = 0x6000 + ground as u32 * 977;
    let broad = || fbm(u, v, 5, 3, seed);
    let mid = || fbm(u, v, 16, 3, seed ^ 0x25);
    let fine = || fbm(u, v, 58, 2, seed ^ 0x11);
    let grit = || fbm(u, v, 128, 2, seed ^ 0x66);

    match ground {
        // 0: Deep maritime blue with subtle bathymetric swell & wave ripples
        Ground::Ocean => {
            let swell = stretched_fbm(u, v, [6, 14], 3, seed ^ 0x101);
            let ripple = stretched_fbm(u, v, [28, 12], 2, seed ^ 0x203);
            let bathy = broad();
            let deep = rgb(24, 62, 98);
            let mid_blue = rgb(44, 88, 122);
            let crest = rgb(66, 114, 146);
            let base = mix(deep, mid_blue, 0.52 * bathy + 0.48 * swell);
            mix(base, crest, step(0.58, 0.86, ripple) * 0.42)
        }

        // 1: Crystal turquoise/aqua shallow water & pale stone bottom shimmer
        Ground::PurelakeWater => {
            let caustic_a = ridged_fbm(u, v, [8, 8], 3, seed ^ 0x301);
            let caustic_b = ridged_fbm(u + 0.17, v + 0.31, [12, 12], 2, seed ^ 0x307);
            let shimmer = (caustic_a * caustic_b).powf(0.8);
            let bed = voronoi(u, v, [14, 14], 0.72, seed ^ 0x311).2;
            let deep_aqua = rgb(52, 138, 158);
            let turquoise = rgb(86, 166, 180);
            let sunlit = rgb(146, 214, 218);
            let water = mix(
                deep_aqua,
                turquoise,
                0.45 * broad() + 0.35 * bed + 0.20 * mid(),
            );
            mix(water, sunlit, step(0.32, 0.72, shimmer) * 0.55)
        }

        // 2: Iconic Roshar stratified pale grey-ochre layered crem sediment rock
        Ground::Cremstone => {
            let warp = (fbm(u, v, 5, 3, seed ^ 0x401) - 0.5) * 0.12;
            let bands = stretched_fbm(u, (v + warp).rem_euclid(1.0), [4, 26], 3, seed ^ 0x409);
            let strata_wave = 0.5 + 0.5 * ((v + warp * 0.7) * TAU * 6.0).sin();
            let crack_ridge = ridged_fbm(u, v, [10, 18], 3, seed ^ 0x419);
            let crevice = step(0.80, 0.94, crack_ridge);
            let dark_crem = rgb(134, 125, 110);
            let mid_crem = rgb(168, 160, 146);
            let pale_crem = rgb(196, 189, 174);
            let t = (bands * 0.58 + strata_wave * 0.24 + fine() * 0.18).clamp(0.0, 1.0);
            let rock = if t < 0.5 {
                mix(dark_crem, mid_crem, t * 2.0)
            } else {
                mix(mid_crem, pale_crem, (t - 0.5) * 2.0)
            };
            let dusted = mix(rock, rgb(104, 96, 86), crevice * 0.48);
            scaled(dusted, 0.94 + 0.12 * grit())
        }

        // 3: Weathered fractured dark-grey/brown flaky shale rock (Rock grit + Voronoi plates)
        Ground::Shale => {
            let warp = (fbm(u, v, 6, 2, seed ^ 0x501) - 0.5) * 0.08;
            let (edge, _, tone, _) = voronoi(
                (u + warp).rem_euclid(1.0),
                (v + warp * 0.6).rem_euclid(1.0),
                [7, 13],
                0.78,
                seed ^ 0x509,
            );
            let crack = 1.0 - step(0.02, 0.11, edge);
            let flake = stretched_fbm(u, v, [8, 22], 3, seed ^ 0x515);
            let rock_grain = fbm(u, v, 8, 4, seed ^ 0x521) * 0.45 + fine() * 0.25 + grit() * 0.30;
            let dark_shale = rgb(98, 95, 90);
            let brown_shale = rgb(146, 139, 128);
            let slate_hi = rgb(172, 168, 162);
            let body = mix(
                mix(
                    dark_shale,
                    brown_shale,
                    0.38 * tone + 0.34 * flake + 0.28 * rock_grain,
                ),
                slate_hi,
                step(0.58, 0.84, mid()) * 0.42,
            );
            let fissured = mix(body, rgb(62, 59, 56), crack * 0.56);
            scaled(fissured, 0.92 + 0.16 * grit())
        }

        // 4: Dark wet mossy-slate Shattered Plains canyon stone with horizontal strata
        Ground::ChasmRock => {
            let warp = (fbm(u, v, 4, 2, seed ^ 0x601) - 0.5) * 0.09;
            let strata = stretched_fbm(u, (v + warp).rem_euclid(1.0), [5, 20], 3, seed ^ 0x607);
            let seam = step(0.74, 0.90, ridged_fbm(u, v, [6, 16], 2, seed ^ 0x613));
            let moss_mask = step(0.56, 0.78, fbm(u, v, 7, 3, seed ^ 0x61f));
            let wet_dark = rgb(74, 73, 72);
            let wet_slate = rgb(124, 122, 118);
            let wet_moss = rgb(94, 118, 86);
            let stone = mix(wet_dark, wet_slate, 0.58 * strata + 0.42 * fine());
            let mossy = mix(stone, wet_moss, moss_mask * 0.44);
            mix(mossy, rgb(48, 48, 47), seam * 0.48)
        }

        // 5: Craggy storm-scoured grey stone with Rock 4-octave grit, lichen & crem pockets
        Ground::HighlandRock => {
            let crag = ridged_fbm(u, v, [8, 8], 3, seed ^ 0x701);
            let rock_base = fbm(u, v, 8, 4, seed ^ 0x705) * 0.50 + fine() * 0.22 + grit() * 0.28;
            let scour = stretched_fbm(u, v, [18, 6], 3, seed ^ 0x709);
            let lichen_mask = step(0.60, 0.82, fbm(u, v, 9, 3, seed ^ 0x711));
            let crem_pocket = step(0.64, 0.86, broad());
            let dark_rock = rgb(104, 102, 96);
            let grey_rock = rgb(162, 157, 146);
            let crem_dust = rgb(186, 178, 158);
            let lichen = rgb(132, 144, 102);
            let base = mix(
                dark_rock,
                grey_rock,
                0.35 * crag + 0.38 * rock_base + 0.27 * scour,
            );
            let with_crem = mix(base, crem_dust, crem_pocket * 0.34);
            mix(with_crem, lichen, lichen_mask * 0.34)
        }

        // 6: Warm dry ochre-terracotta earth with pebbled crust
        Ground::SteppeSoil => {
            let (edge, _, cell_tone, _) = voronoi(u, v, [10, 10], 0.82, seed ^ 0x801);
            let crust_crack = 1.0 - step(0.015, 0.085, edge);
            let wind_silt = stretched_fbm(u, v, [16, 7], 3, seed ^ 0x809);
            let rust = rgb(156, 130, 100);
            let ochre = rgb(194, 172, 140);
            let pale_dust = rgb(212, 194, 162);
            let earth = mix(
                mix(
                    rust,
                    ochre,
                    0.55 * wind_silt + 0.25 * cell_tone + 0.20 * fine(),
                ),
                pale_dust,
                step(0.62, 0.86, broad()) * 0.35,
            );
            mix(earth, rgb(120, 98, 74), crust_crack * 0.32)
        }

        // 7: Lawn/meadow + Forest moss & needle-litter variation for Shinovar!
        Ground::ShinGrass => {
            let tufts = stretched_fbm(u, v, [76, 33], 2, seed ^ 0x44);
            let b = broad();
            let f = fine();
            let t = tufts * 0.50 + f * 0.30 + b * 0.20;
            // Sunlit lawn + meadow palette
            let lawn = mix(rgb(45, 70, 43), rgb(108, 134, 62), t);
            // Forest moss & warm forest-floor litter patches
            let moss = mix(rgb(46, 72, 36), rgb(88, 112, 50), f);
            let litter = mix(rgb(72, 54, 39), rgb(111, 86, 56), f);
            let moss_mask = step(0.42, 0.76, fbm(u, v, 7, 3, seed ^ 0x919));
            let litter_peek = step(0.76, 0.94, fbm(u, v, 20, 2, seed ^ 0x907));
            let grass = mix(lawn, moss, moss_mask * 0.38);
            mix(grass, litter, litter_peek * 0.30)
        }

        // 8: Furrowed agricultural rows of lavis/grain soil & green shoots
        Ground::Farmland => {
            let furrow_phase = (v * 8.0 + (fbm(u, v, 4, 2, seed ^ 0xa01) - 0.5) * 0.16) * TAU;
            let ridge = 0.5 + 0.5 * furrow_phase.sin();
            let shoot_clump = stretched_fbm(u, v, [32, 10], 2, seed ^ 0xa09);
            let shoots = step(0.28, 0.65, ridge) * step(0.18, 0.58, shoot_clump);
            let trough_soil = rgb(98, 86, 62);
            let ridge_soil = rgb(146, 130, 92);
            let crop_dark = rgb(104, 152, 72);
            let crop_bright = rgb(156, 198, 104);
            let soil = mix(trough_soil, ridge_soil, ridge * 0.72 + fine() * 0.28);
            let crop = mix(crop_dark, crop_bright, 0.55 * shoot_clump + 0.45 * broad());
            mix(soil, crop, shoots * 0.92)
        }

        // 9: Crisp high-altitude snowdrifts with blue-white wind ripples (calibrated to avoid whiteout clipping)
        Ground::Snow => {
            let drift = stretched_fbm(u, v, [6, 14], 3, seed ^ 0xb01);
            let sastrugi = stretched_fbm(u, v, [18, 5], 2, seed ^ 0xb09);
            let sparkle = step(0.84, 0.96, grit());
            let shadow_blue = rgb(172, 188, 210);
            let snow_white = rgb(218, 224, 234);
            let bright = rgb(236, 240, 246);
            let base = mix(
                shadow_blue,
                snow_white,
                0.56 * drift + 0.30 * sastrugi + 0.14 * fine(),
            );
            mix(base, bright, sparkle * 0.35)
        }

        // 10: Dark basalt/obsidian ridges with subtle warm mineral veins
        Ground::VolcanicRock => {
            let (edge, _, tone, _) = voronoi(u, v, [8, 8], 0.72, seed ^ 0xc01);
            let ridge = ridged_fbm(u, v, [10, 10], 3, seed ^ 0xc09);
            let fissure = 1.0 - step(0.015, 0.08, edge);
            let mineral_mask = fissure * step(0.55, 0.82, fbm(u, v, 6, 2, seed ^ 0xc15));
            let obsidian = rgb(72, 70, 74);
            let basalt = rgb(118, 114, 118);
            let rust_vein = rgb(156, 102, 76);
            let stone = mix(obsidian, basalt, 0.48 * ridge + 0.32 * tone + 0.20 * fine());
            let cracked = mix(stone, rgb(52, 50, 54), fissure * 0.45);
            mix(cracked, rust_vein, mineral_mask * 0.65)
        }

        // 11: Pale golden shell-flecked coastal sand (Sand grit + wind ripples)
        Ground::Sand => {
            let ripple = stretched_fbm(u, v, [6, 22], 2, seed ^ 0xd01);
            let wave = 0.5 + 0.5 * ((v + (broad() - 0.5) * 0.08) * TAU * 10.0).sin();
            let sand_grain = grit() * 0.55 + broad() * 0.45;
            let shadow_sand = rgb(176, 160, 128);
            let warm_sand = rgb(218, 204, 174);
            let shell_glint = step(0.84, 0.96, stretched_noise(u, v, [128, 128], seed ^ 0xd17));
            let base = mix(
                shadow_sand,
                warm_sand,
                0.38 * sand_grain + 0.34 * ripple + 0.28 * wave,
            );
            mix(base, rgb(240, 234, 218), shell_glint * 0.36)
        }

        // 12: Fitted Vorin storm-resistant dressed stone cobblestones
        Ground::Cobble => {
            let rows = 8.0;
            let cols = 6.0;
            let ry = (v * rows).floor();
            let fy = (v * rows).fract();
            let stagger = if (ry as i32) % 2 == 0 { 0.0 } else { 0.5 };
            let rx = (u * cols + stagger).floor();
            let fx = (u * cols + stagger).fract();
            let warp = (fbm(u, v, 16, 2, seed ^ 0xe01) - 0.5) * 0.06;
            let dx = (fx + warp).min(1.0 - (fx + warp)).max(0.0);
            let dy = (fy + warp * 0.8).min(1.0 - (fy + warp * 0.8)).max(0.0);
            let mortar = 1.0 - step(0.04, 0.11, dx.min(dy));
            let bevel = step(0.08, 0.22, dy) * (1.0 - step(0.75, 0.92, fy));
            let cell_key = seed
                ^ (rx.rem_euclid(cols) as u32).wrapping_mul(0x9e37_79b9)
                ^ (ry.rem_euclid(rows) as u32).wrapping_mul(0x85eb_ca6b);
            let stone_tone = unit(cell_key);
            let warm = rgb(148, 142, 134);
            let cool = rgb(124, 124, 126);
            let stone = scaled(
                mix(cool, warm, stone_tone),
                0.88 + 0.16 * fine() + 0.10 * bevel,
            );
            mix(stone, rgb(68, 65, 62), mortar * 0.78)
        }

        // 13: Packed crem-and-gravel caravan road (Gravel grit + wheel ruts)
        Ground::Road => {
            let rut_a = (-((u - 0.28).abs() / 0.11).powi(2)).exp();
            let rut_b = (-((u - 0.72).abs() / 0.11).powi(2)).exp();
            let ruts = (rut_a + rut_b).min(1.0);
            let gravel = grit() * 0.45 + fine() * 0.40 + broad() * 0.15;
            let streak = stretched_fbm(u, v, [18, 6], 3, seed ^ 0xf01);
            let verge = rgb(156, 144, 126);
            let packed = rgb(202, 192, 170);
            let rut_dark = rgb(142, 128, 108);
            let base = mix(verge, packed, 0.55 * gravel + 0.45 * streak);
            let rutted = mix(base, rut_dark, ruts * 0.40);
            scaled(rutted, 0.94 + 0.12 * grit())
        }

        // 14: Dirt polished-earth & packed mud of warcamps & shepherd yards
        Ground::TroddenEarth => {
            let churn = fine() * 0.56 + broad() * 0.44;
            let polished = step(0.49, 0.83, fbm(u, v, 9, 3, seed ^ 0xbb));
            let damp = step(0.62, 0.86, fbm(u, v, 5, 3, seed ^ 0x1019));
            let packed_mud = rgb(104, 86, 68);
            let dry_dirt = rgb(164, 142, 114);
            let worn_earth = rgb(176, 152, 120);
            let wet_spot = rgb(88, 72, 58);
            let earth = mix(packed_mud, dry_dirt, churn);
            let worn = mix(earth, worn_earth, polished * 0.38);
            mix(worn, wet_spot, damp * 0.36)
        }

        // 15: Pale cut stone masonry plinth paving
        Ground::Foundation => {
            let rows = 4.0;
            let cols = 4.0;
            let ry = (v * rows).floor();
            let fy = (v * rows).fract();
            let stagger = if (ry as i32) % 2 == 0 { 0.0 } else { 0.5 };
            let rx = (u * cols + stagger).floor();
            let fx = (u * cols + stagger).fract();
            let joint = 1.0 - step(0.015, 0.042, fx.min(1.0 - fx).min(fy.min(1.0 - fy)));
            let cell_key = seed
                ^ (rx.rem_euclid(cols) as u32).wrapping_mul(0x9e37_79b9)
                ^ (ry.rem_euclid(rows) as u32).wrapping_mul(0x85eb_ca6b);
            let slab_var = 0.93 + 0.12 * unit(cell_key);
            let pale = rgb(166, 162, 154);
            let cream = rgb(146, 142, 136);
            let slab = scaled(mix(cream, pale, 0.52 * broad() + 0.48 * fine()), slab_var);
            mix(slab, rgb(92, 88, 84), joint * 0.72)
        }
    }
}

/// Seamless micro-heightfield `h` and linear roughness `r` for each of the 16 `Ground` materials,
/// sharing seeds & frequencies with `base_texel` so normal relief matches albedo features 1:1.
fn height_and_roughness(ground: Ground, u: f32, v: f32) -> (f32, f32) {
    let seed = 0x6000 + ground as u32 * 977;
    let broad = || fbm(u, v, 5, 3, seed);
    let fine = || fbm(u, v, 58, 2, seed ^ 0x11);
    let grit = || fbm(u, v, 128, 2, seed ^ 0x66);

    match ground {
        // 0: Gentle ocean swell + cross-ripples, low glossy roughness
        Ground::Ocean => {
            let swell = stretched_fbm(u, v, [6, 14], 3, seed ^ 0x101);
            let ripple = stretched_fbm(u, v, [28, 12], 2, seed ^ 0x203);
            let h = 0.55 * swell + 0.45 * ripple;
            let rough = 0.13 + 0.09 * step(0.58, 0.86, ripple);
            (h, rough)
        }

        // 1: Shallow Purelake ripples & submerged stone bed caustics
        Ground::PurelakeWater => {
            let ca = ridged_fbm(u, v, [8, 8], 3, seed ^ 0x301);
            let cb = ridged_fbm(u + 0.17, v + 0.31, [12, 12], 2, seed ^ 0x307);
            let h = 0.50 * ca + 0.35 * cb + 0.15 * fine();
            let rough = 0.14 + 0.06 * (ca * cb);
            (h, rough)
        }

        // 2: Stratified cremstone ledges + deep fracture cracks + fine sediment grit
        Ground::Cremstone => {
            let warp = (fbm(u, v, 5, 3, seed ^ 0x401) - 0.5) * 0.12;
            let bands = stretched_fbm(u, (v + warp).rem_euclid(1.0), [4, 26], 3, seed ^ 0x409);
            let strata_wave = 0.5 + 0.5 * ((v + warp * 0.7) * TAU * 6.0).sin();
            let crack_ridge = ridged_fbm(u, v, [10, 18], 3, seed ^ 0x419);
            let crevice = step(0.76, 0.93, crack_ridge);
            let ledge = step(0.30, 0.70, strata_wave);
            let h = 0.38 * bands + 0.28 * ledge + 0.18 * fine() + 0.16 * grit() - 0.52 * crevice;
            let rough = 0.80 + 0.12 * crevice - 0.08 * ledge;
            (h, rough)
        }

        // 3: Flaky overlapping Voronoi shale plates + sharp fracture fissures
        Ground::Shale => {
            let warp = (fbm(u, v, 6, 2, seed ^ 0x501) - 0.5) * 0.08;
            let (edge, _, tone, _) = voronoi(
                (u + warp).rem_euclid(1.0),
                (v + warp * 0.6).rem_euclid(1.0),
                [7, 13],
                0.78,
                seed ^ 0x509,
            );
            let plate = step(0.02, 0.12, edge);
            let flake = stretched_fbm(u, v, [8, 22], 3, seed ^ 0x515);
            let h = plate * (0.42 * tone + 0.34 * flake + 0.14 * fine() + 0.10 * grit())
                - 0.45 * (1.0 - plate);
            let rough = 0.74 + 0.14 * (1.0 - plate) + 0.06 * fine();
            (h, rough)
        }

        // 4: Wet dark canyon strata + deep recessed crevices + soft raised moss patches
        Ground::ChasmRock => {
            let warp = (fbm(u, v, 4, 2, seed ^ 0x601) - 0.5) * 0.09;
            let strata = stretched_fbm(u, (v + warp).rem_euclid(1.0), [5, 20], 3, seed ^ 0x607);
            let seam = step(0.72, 0.90, ridged_fbm(u, v, [6, 16], 2, seed ^ 0x613));
            let moss_mask = step(0.56, 0.78, fbm(u, v, 7, 3, seed ^ 0x61f));
            let h = 0.48 * strata + 0.22 * fine() + 0.16 * moss_mask * grit() - 0.56 * seam;
            // Wet dark stone has specular sheen (~0.26); mossy pockets stay matte (~0.76)
            let rough = 0.26 + 0.50 * moss_mask + 0.14 * seam;
            (h, rough)
        }

        // 5: Craggy storm-scoured ridges + wind grooves + rough rock grit
        Ground::HighlandRock => {
            let crag = ridged_fbm(u, v, [8, 8], 3, seed ^ 0x701);
            let rock_base = fbm(u, v, 8, 4, seed ^ 0x705);
            let scour = stretched_fbm(u, v, [18, 6], 3, seed ^ 0x709);
            let h = 0.42 * crag + 0.26 * rock_base + 0.18 * scour + 0.14 * grit();
            let rough = 0.78 + 0.12 * fine() - 0.06 * crag;
            (h, rough)
        }

        // 6: Sun-baked mud crust plates with recessed cracks & wind silt ripples
        Ground::SteppeSoil => {
            let (edge, _, cell_tone, _) = voronoi(u, v, [10, 10], 0.82, seed ^ 0x801);
            let crust = step(0.015, 0.09, edge);
            let wind_silt = stretched_fbm(u, v, [16, 7], 3, seed ^ 0x809);
            let h = crust * (0.35 * cell_tone + 0.35 * wind_silt + 0.30 * fine())
                - 0.42 * (1.0 - crust);
            let rough = 0.86 + 0.08 * (1.0 - crust);
            (h, rough)
        }

        // 7: Dense Shinovar grass blade tufts, moss cushions & loam depressions
        Ground::ShinGrass => {
            let tufts = stretched_fbm(u, v, [76, 33], 2, seed ^ 0x44);
            let blades = stretched_fbm(u, v, [36, 84], 2, seed ^ 0x933);
            let moss_cushion = step(0.42, 0.76, fbm(u, v, 7, 3, seed ^ 0x919));
            let litter_dip = step(0.76, 0.94, fbm(u, v, 20, 2, seed ^ 0x907));
            let h = 0.40 * tufts + 0.34 * blades + 0.18 * grit() + 0.12 * moss_cushion
                - 0.22 * litter_dip;
            let rough = 0.82 + 0.10 * litter_dip - 0.06 * tufts;
            (h, rough)
        }

        // 8: Deep plowed agricultural furrow ridges + clumpy soil/shoot micro-relief
        Ground::Farmland => {
            let furrow_phase = (v * 8.0 + (fbm(u, v, 4, 2, seed ^ 0xa01) - 0.5) * 0.16) * TAU;
            let ridge = 0.5 + 0.5 * furrow_phase.sin();
            let shoot_clump = stretched_fbm(u, v, [32, 10], 2, seed ^ 0xa09);
            let h = 0.62 * ridge + 0.22 * shoot_clump * ridge + 0.16 * fine();
            let rough = 0.84 + 0.08 * (1.0 - ridge);
            (h, rough)
        }

        // 9: Wind-rippled snow sastrugi & soft drifts with crisp moderate specular sheen
        Ground::Snow => {
            let drift = stretched_fbm(u, v, [6, 14], 3, seed ^ 0xb01);
            let sastrugi = stretched_fbm(u, v, [18, 5], 2, seed ^ 0xb09);
            let phase = (v + (drift - 0.5) * 0.14) * TAU * 8.0;
            let wind_ripple = 0.5 + 0.5 * phase.sin();
            let wind_crest = step(0.55, 0.88, sastrugi);
            let h = 0.34 * drift + 0.30 * sastrugi + 0.22 * wind_ripple + 0.14 * fine();
            let rough = 0.48 - 0.14 * wind_crest + 0.06 * fine();
            (h, rough)
        }

        // 10: Jagged columnar Voronoi basalt blocks, sharp ridges & deep fissures
        Ground::VolcanicRock => {
            let (edge, _, tone, _) = voronoi(u, v, [8, 8], 0.72, seed ^ 0xc01);
            let ridge = ridged_fbm(u, v, [10, 10], 3, seed ^ 0xc09);
            let block = step(0.015, 0.09, edge);
            let h = block * (0.48 * ridge + 0.32 * tone + 0.20 * grit()) - 0.55 * (1.0 - block);
            // Fractured obsidian facets gleam slightly (~0.48), rough vesicular basalt ~0.72
            let rough = 0.68 - 0.22 * step(0.65, 0.90, ridge) + 0.14 * (1.0 - block);
            (h, rough)
        }

        // 11: Crisp wind-blown asymmetric coastal sand ripples & fine quartz grain
        Ground::Sand => {
            let ripple = stretched_fbm(u, v, [6, 22], 2, seed ^ 0xd01);
            let phase = (v + (broad() - 0.5) * 0.08) * TAU * 10.0;
            // Slightly steeper leeward face for authentic wind-blown sand dunes/ripples
            let wave = 0.5 + 0.38 * phase.sin() + 0.12 * (phase * 2.0 + 0.6).sin();
            let h = 0.56 * wave + 0.28 * ripple + 0.16 * grit();
            let rough = 0.54 + 0.10 * (1.0 - wave) - 0.08 * step(0.84, 0.96, grit());
            (h, rough)
        }

        // 12: Dressed cobblestones with crowned stone tops & deeply recessed mortar joints
        Ground::Cobble => {
            let rows = 8.0;
            let cols = 6.0;
            let ry = (v * rows).floor();
            let fy = (v * rows).fract();
            let stagger = if (ry as i32) % 2 == 0 { 0.0 } else { 0.5 };
            let rx = (u * cols + stagger).floor();
            let fx = (u * cols + stagger).fract();
            let warp = (fbm(u, v, 16, 2, seed ^ 0xe01) - 0.5) * 0.06;
            let dx = (fx + warp).min(1.0 - (fx + warp)).max(0.0);
            let dy = (fy + warp * 0.8).min(1.0 - (fy + warp * 0.8)).max(0.0);
            let stone_mask = step(0.035, 0.12, dx.min(dy));
            let dome = (step(0.04, 0.24, dx) * step(0.04, 0.24, dy)).sqrt();
            let cell_key = seed
                ^ (rx.rem_euclid(cols) as u32).wrapping_mul(0x9e37_79b9)
                ^ (ry.rem_euclid(rows) as u32).wrapping_mul(0x85eb_ca6b);
            let stone_h = 0.72 + 0.28 * unit(cell_key);
            let h = stone_mask * (0.68 * dome * stone_h + 0.14 * fine() + 0.08 * grit())
                - 0.45 * (1.0 - stone_mask);
            // Worn stone crowns have damp sheen (~0.44); mortar joints are rough (~0.86)
            let rough = 0.44 + 0.42 * (1.0 - stone_mask) + 0.08 * fine();
            (h, rough)
        }

        // 13: Packed gravel caravan road with depressed wheel ruts & gravel texture
        Ground::Road => {
            let rut_a = (-((u - 0.28).abs() / 0.11).powi(2)).exp();
            let rut_b = (-((u - 0.72).abs() / 0.11).powi(2)).exp();
            let ruts = (rut_a + rut_b).min(1.0);
            let streak = stretched_fbm(u, v, [18, 6], 3, seed ^ 0xf01);
            let h = 0.46 * (1.0 - ruts * 0.72) + 0.24 * streak + 0.30 * grit();
            let rough = 0.84 - 0.20 * ruts;
            (h, rough)
        }

        // 14: Churned lumpy trodden earth & smooth damp mud hollows
        Ground::TroddenEarth => {
            let churn = fine() * 0.56 + broad() * 0.44;
            let damp = step(0.62, 0.86, fbm(u, v, 5, 3, seed ^ 0x1019));
            let h = 0.52 * churn + 0.26 * grit() - 0.30 * damp;
            let rough = 0.86 - 0.46 * damp;
            (h, rough)
        }

        // 15: Cut stone foundation slabs with crisp recessed joints & chiseled surface grain
        Ground::Foundation => {
            let rows = 4.0;
            let cols = 4.0;
            let ry = (v * rows).floor();
            let fy = (v * rows).fract();
            let stagger = if (ry as i32) % 2 == 0 { 0.0 } else { 0.5 };
            let rx = (u * cols + stagger).floor();
            let fx = (u * cols + stagger).fract();
            let edge = fx.min(1.0 - fx).min(fy.min(1.0 - fy));
            let slab_mask = step(0.014, 0.044, edge);
            let bevel = step(0.018, 0.075, edge);
            let cell_key = seed
                ^ (rx.rem_euclid(cols) as u32).wrapping_mul(0x9e37_79b9)
                ^ (ry.rem_euclid(rows) as u32).wrapping_mul(0x85eb_ca6b);
            let slab_h = 0.85 + 0.15 * unit(cell_key);
            let h = slab_mask * (0.64 * bevel * slab_h + 0.14 * fine() + 0.10 * grit())
                - 0.48 * (1.0 - slab_mask);
            let rough = 0.56 + 0.30 * (1.0 - slab_mask) + 0.06 * fine();
            (h, rough)
        }
    }
}

fn scatter_count(cover: Ground) -> usize {
    match cover {
        Ground::ShinGrass => 5600,
        Ground::Road => 3000,
        Ground::Farmland | Ground::TroddenEarth => 2200,
        Ground::HighlandRock | Ground::Shale => 1500,
        Ground::Sand => 1400,
        Ground::SteppeSoil | Ground::Cremstone => 1200,
        Ground::ChasmRock | Ground::VolcanicRock => 800,
        Ground::Cobble | Ground::Foundation => 420,
        Ground::Ocean | Ground::PurelakeWater | Ground::Snow => 0,
    }
}

fn scatter(tile: &mut [u8], size: usize, cover: Ground) {
    let count = scatter_count(cover);
    if count == 0 {
        return;
    }
    let mut seed = 0xd018_7511 ^ (cover as u32).wrapping_mul(0x517c_c1b7);
    let mut next = || {
        seed = seed.wrapping_add(0x9e37_79b9);
        unit(seed)
    };
    let s = size as f32;
    for _ in 0..count {
        let at = [next() * s, next() * s];
        let angle = next() * TAU;
        let t = next();
        let k = next() * next();
        let (extent, colour) = match cover {
            // Lawn/meadow grass blades + subtle forest-floor litter needles!
            Ground::ShinGrass => {
                if t < 0.88 {
                    let fresh = mix(rgb(40, 66, 32), rgb(118, 144, 64), t / 0.88);
                    ([1.35 + 2.85 * k, 0.42 + 0.28 * k], fresh)
                } else {
                    // Occasional forest needle / dry blade / warm moss fleck
                    let litter = mix(rgb(64, 52, 34), rgb(138, 114, 68), (t - 0.88) / 0.12);
                    ([1.5 + 2.8 * k, 0.45], litter)
                }
            }
            Ground::Farmland => {
                let is_shoot = t > 0.45;
                if is_shoot {
                    (
                        [1.5 + 2.5 * k, 0.5],
                        mix(rgb(108, 152, 76), rgb(172, 202, 112), next()),
                    )
                } else {
                    let r = 0.6 + 1.6 * k;
                    (
                        [r, r * 0.65],
                        mix(rgb(108, 92, 72), rgb(164, 144, 112), next()),
                    )
                }
            }
            Ground::Cremstone => {
                let r = 0.7 + 2.0 * k;
                (
                    [r * 1.4, r * 0.55],
                    mix(rgb(126, 118, 104), rgb(202, 194, 176), t),
                )
            }
            Ground::Shale | Ground::ChasmRock => {
                let r = 0.65 + 2.1 * k;
                let base = if cover == Ground::ChasmRock {
                    mix(rgb(64, 68, 64), rgb(134, 138, 126), t)
                } else {
                    mix(rgb(88, 84, 78), rgb(174, 168, 156), t)
                };
                ([r * 1.3, r * (0.44 + 0.32 * next())], base)
            }
            // Rock stone/pebble flecks
            Ground::HighlandRock => {
                let r = 0.6 + 2.0 * k;
                let stone = mix(rgb(78, 76, 72), rgb(192, 185, 166), t);
                ([r, r * (0.44 + 0.52 * next())], stone)
            }
            Ground::SteppeSoil => {
                let r = 0.6 + 1.8 * k;
                ([r, r * 0.7], mix(rgb(138, 110, 82), rgb(214, 190, 154), t))
            }
            Ground::VolcanicRock => {
                let r = 0.6 + 1.8 * k;
                ([r, r * 0.6], mix(rgb(60, 58, 62), rgb(146, 134, 128), t))
            }
            // Sand fine shell & quartz grain scatter
            Ground::Sand => {
                let r = 0.42 + 1.15 * k;
                let grain = scaled(mix(rgb(148, 136, 112), rgb(216, 208, 188), t), 1.12);
                ([r, r * (0.48 + 0.48 * next())], grain)
            }
            // Gravel dense stone scatter on packed caravan road
            Ground::Road => {
                let r = 0.55 + 1.95 * k;
                let stone = mix(rgb(92, 86, 78), rgb(206, 196, 174), t);
                ([r, r * (0.44 + 0.52 * next())], stone)
            }
            // Dirt varied earth clods & pebbles
            Ground::TroddenEarth => {
                let r = 0.55 + 1.75 * k;
                let clod = mix(rgb(76, 62, 50), rgb(172, 148, 118), t);
                ([r, r * (0.44 + 0.50 * next())], clod)
            }
            _ => {
                let r = 0.5 + 1.2 * k;
                (
                    [r, r * 0.65],
                    mix(rgb(132, 128, 124), rgb(206, 200, 192), t),
                )
            }
        };
        fleck(tile, size, at, angle, extent, colour);
    }
}

/// Stamp matching micro-height bumps for scattered pebbles, gravel, and grass blades
/// using the exact same deterministic RNG stream as `scatter()`.
fn scatter_height(height: &mut [f32], size: usize, cover: Ground) {
    let count = scatter_count(cover);
    if count == 0 {
        return;
    }
    let mut seed = 0xd018_7511 ^ (cover as u32).wrapping_mul(0x517c_c1b7);
    let mut next = || {
        seed = seed.wrapping_add(0x9e37_79b9);
        unit(seed)
    };
    let s = size as f32;
    let sz_i = size as i32;
    for _ in 0..count {
        let [x, y] = [next() * s, next() * s];
        let angle = next() * TAU;
        let t = next();
        let k = next() * next();
        // Advance the exact same extra RNG draws as `scatter()` so positions & shapes match!
        let (extent, bump) = match cover {
            Ground::ShinGrass => {
                if t < 0.88 {
                    ([1.35 + 2.85 * k, 0.42 + 0.28 * k], 0.14 + 0.10 * t)
                } else {
                    ([1.5 + 2.8 * k, 0.45], 0.10)
                }
            }
            Ground::Farmland => {
                let _ = next();
                if t > 0.45 {
                    ([1.5 + 2.5 * k, 0.5], 0.14)
                } else {
                    let r = 0.6 + 1.6 * k;
                    ([r, r * 0.65], 0.16)
                }
            }
            Ground::Cremstone => {
                let r = 0.7 + 2.0 * k;
                ([r * 1.4, r * 0.55], 0.14 * (t - 0.35))
            }
            Ground::Shale | Ground::ChasmRock => {
                let r = 0.65 + 2.1 * k;
                let w = r * (0.44 + 0.32 * next());
                ([r * 1.3, w], 0.16 * (t - 0.3))
            }
            Ground::HighlandRock => {
                let r = 0.6 + 2.0 * k;
                let w = r * (0.44 + 0.52 * next());
                ([r, w], 0.20)
            }
            Ground::SteppeSoil => {
                let r = 0.6 + 1.8 * k;
                ([r, r * 0.7], 0.15)
            }
            Ground::VolcanicRock => {
                let r = 0.6 + 1.8 * k;
                ([r, r * 0.6], 0.20)
            }
            Ground::Sand => {
                let r = 0.42 + 1.15 * k;
                let w = r * (0.48 + 0.48 * next());
                ([r, w], 0.08)
            }
            Ground::Road => {
                let r = 0.55 + 1.95 * k;
                let w = r * (0.44 + 0.52 * next());
                ([r, w], 0.22)
            }
            Ground::TroddenEarth => {
                let r = 0.55 + 1.75 * k;
                let w = r * (0.44 + 0.50 * next());
                ([r, w], 0.18)
            }
            _ => {
                let r = 0.5 + 1.2 * k;
                ([r, r * 0.65], 0.10)
            }
        };

        let [length, width] = extent;
        let (sn, cs) = angle.sin_cos();
        let dx = length * cs.abs() + width * sn.abs() + 1.0;
        let dy = length * sn.abs() + width * cs.abs() + 1.0;
        let taper = if width < 1.0 { 0.75 } else { 0.32 };
        for iy in (y - dy).floor() as i32..=(y + dy).ceil() as i32 {
            let wy = iy.rem_euclid(sz_i) as usize;
            for ix in (x - dx).floor() as i32..=(x + dx).ceil() as i32 {
                let (u, v) = (ix as f32 - x, iy as f32 - y);
                let along = (cs * u + sn * v) / length.max(0.25);
                let across = cs * v - sn * u;
                let edge = (width * (1.0 - taper * along.abs()) - across.abs())
                    .min((1.0 - along.abs()) * length);
                if edge <= -0.5 {
                    continue;
                }
                let wx = ix.rem_euclid(sz_i) as usize;
                let amount = ((edge + 0.5) / (width.max(0.5) + 0.5)).clamp(0.0, 1.0);
                height[wy * size + wx] += bump * amount;
            }
        }
    }
}
