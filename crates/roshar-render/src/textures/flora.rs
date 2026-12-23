//! Procedural flora array layers for all 8 Roshar `FloraSpecies`.
//!
//! Layout (`FLORA_ARRAY_LAYERS = 16`):
//! - `species * 2`: seamless tileable bark / carapace / stalk texture (opaque).
//! - `species * 2 + 1`: painterly foliage / frond / tendril card (`Canvas` with
//!   clean alpha cutout and mean-color edge bleed so mipmaps stay crisp).
//!
//! `ShinOak`, `ShinPine`, and `StormTree` use furrowed plate
//! bark with cracks & lichen, and painted foliage cards
//! (`leafy` Broadleaf twig-and-leaf canopy & `spruce` hanging needle bough curtains).

use std::f32::consts::{PI, TAU};

use glam::Vec2;
use roshar_pack::FloraSpecies;

use super::{
    Canvas, Rgb, fbm, mix, opaque, rgb, scaled, step, stretched_fbm, stretched_noise, unit, voronoi,
};

/// Mean linear RGB color for each species' foliage (calibrated directly to generated cards).
pub(super) fn mean_linear_rgb(species: FloraSpecies) -> [f32; 3] {
    match species {
        FloraSpecies::Rockbud => [0.240, 0.420, 0.133],
        FloraSpecies::Shalebark => [0.251, 0.320, 0.148],
        FloraSpecies::Knobweed => [0.223, 0.382, 0.109],
        FloraSpecies::Pralla => [0.202, 0.383, 0.123],
        FloraSpecies::LavisPolyp => [0.372, 0.513, 0.125],
        FloraSpecies::StormTree => [0.098, 0.169, 0.055],
        FloraSpecies::ShinOak => [0.075, 0.148, 0.037],
        FloraSpecies::ShinPine => [0.068, 0.126, 0.046],
    }
}

/// Shaded & lit sRGB foliage palettes per Roshar flora species.
/// `ShinOak` and `ShinPine` use the `Broadleaf` and `Spruce` palettes.
fn foliage_palette(species: FloraSpecies) -> (Rgb, Rgb) {
    match species {
        FloraSpecies::Rockbud => (rgb(74, 126, 62), rgb(164, 198, 122)),
        FloraSpecies::Shalebark => (rgb(96, 118, 76), rgb(172, 184, 134)),
        FloraSpecies::Knobweed => (rgb(92, 132, 66), rgb(174, 206, 124)),
        FloraSpecies::Pralla => (rgb(66, 118, 60), rgb(150, 190, 116)),
        FloraSpecies::LavisPolyp => (rgb(112, 146, 64), rgb(192, 214, 118)),
        FloraSpecies::StormTree => (rgb(52, 82, 46), rgb(118, 142, 84)),
        FloraSpecies::ShinOak => (rgb(27, 62, 40), rgb(124, 151, 68)),
        FloraSpecies::ShinPine => (rgb(24, 50, 42), rgb(112, 144, 80)),
    }
}

fn foliage_fill(species: FloraSpecies) -> Rgb {
    let (dark, light) = foliage_palette(species);
    mix(dark, light, 0.45)
}

// ---------------------------------------------------------------------------
// Furrowed bark plate generator
// ---------------------------------------------------------------------------

struct BarkPlates {
    size: [usize; 2],
    centres: Vec<[f32; 3]>,
}

impl BarkPlates {
    fn new([width, height]: [usize; 2], seed: u32) -> Self {
        let mut centres = Vec::with_capacity((width + 2) * (height + 2));
        for y in 0..height + 2 {
            for x in 0..width + 2 {
                let key = seed ^ (((y % height) * width + x % width) as u32 * 347);
                centres.push([
                    x as f32 - 0.87 + unit(key) * 0.74,
                    y as f32 - 0.87 + unit(key + 1) * 0.74,
                    unit(key + 2),
                ]);
            }
        }
        Self {
            size: [width, height],
            centres,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn texel(
        &self,
        u: f32,
        v: f32,
        seed: u32,
        dark: Rgb,
        light: Rgb,
        lichen_col: Rgb,
        lichen_amt: f32,
    ) -> Rgb {
        let grain = stretched_noise(u, v, [120, 239], seed ^ 7) - 0.5;
        let cloud = stretched_noise(u, v, [6, 7], seed) - 0.5;
        let flake = stretched_noise(u, v, [36, 47], seed ^ 3) - 0.5;
        let [w, h] = self.size;
        let x = (u + 0.059 * cloud + 0.022 * flake + 0.010 * grain).rem_euclid(1.0) * w as f32;
        let y = (v + 0.019 * flake + 0.014 * grain).rem_euclid(1.0) * h as f32;
        let mut first = f32::INFINITY;
        let mut second = f32::INFINITY;
        let mut plate = 0.0;
        let col = (x as usize).min(w - 1);
        let row = (y as usize).min(h - 1);
        for j in row..row + 3 {
            let start = j * (w + 2) + col;
            for &[cx, cy, tone] in &self.centres[start..start + 3] {
                let d = (cx - x).powi(2) + (cy - y).powi(2);
                if d < first {
                    second = first;
                    first = d;
                    plate = tone;
                } else {
                    second = second.min(d);
                }
            }
        }
        let edge = second - first;
        let split = 1.0 - step(0.035, 0.23, edge + 0.10 * grain);
        let ridge = 1.0 - step(0.0, 0.090, (edge - 0.23).abs());
        let streak = stretched_noise(x / w as f32, v, [41, 18], seed ^ 1) - 0.5;
        let crack = step(0.16, 0.38, streak - 0.20 * flake);
        let tone = 0.42 + 0.35 * plate + 0.42 * cloud + 0.41 * flake + 0.22 * streak + 0.15 * ridge;
        let colour = mix(dark, light, tone);
        let lichen = step(0.28, 0.48, flake - 0.62 * cloud + 0.24 * grain);
        let weathered = mix(colour, lichen_col, lichen_amt * lichen);
        scaled(weathered, 1.0 - 0.39 * split - 0.29 * crack + 0.34 * grain)
    }
}

// ---------------------------------------------------------------------------
// Bark / Carapace / Stalk layers (species * 2, seamless tileable opaque)
// ---------------------------------------------------------------------------

pub(super) fn generate_bark(species: FloraSpecies, size: usize) -> Vec<u8> {
    let seed = 0xb000 + species as u32 * 389;
    match species {
        // Furrowed broadleaf bark (`period = [19, 5]`)
        FloraSpecies::ShinOak => {
            let plates = BarkPlates::new([19, 5], seed);
            opaque(size, |u, v| {
                plates.texel(
                    u,
                    v,
                    seed,
                    rgb(49, 40, 35),
                    rgb(142, 134, 116),
                    rgb(148, 154, 126),
                    0.56,
                )
            })
        }
        // Scaly conifer pine/spruce bark (`period = [12, 7]`)
        FloraSpecies::ShinPine => {
            let plates = BarkPlates::new([12, 7], seed);
            opaque(size, |u, v| {
                plates.texel(
                    u,
                    v,
                    seed,
                    rgb(52, 38, 30),
                    rgb(162, 124, 96),
                    rgb(148, 152, 130),
                    0.36,
                )
            })
        }
        // Storm-scarred Roshar bark using plate fissures with windward crem crust
        FloraSpecies::StormTree => {
            let plates = BarkPlates::new([14, 6], seed);
            opaque(size, |u, v| {
                plates.texel(
                    u,
                    v,
                    seed,
                    rgb(48, 44, 40),
                    rgb(138, 128, 114),
                    rgb(174, 168, 152),
                    0.62,
                )
            })
        }
        _ => opaque(size, |u, v| bark_texel(species, u, v, seed)),
    }
}

fn bark_texel(species: FloraSpecies, u: f32, v: f32, seed: u32) -> Rgb {
    let grain = stretched_noise(u, v, [96, 160], seed ^ 7) - 0.5;
    let broad = fbm(u, v, 6, 3, seed);
    let fine = fbm(u, v, 36, 2, seed ^ 13);

    match species {
        // 0: Stony plated dome carapace with concentric ribs & crevice moss
        FloraSpecies::Rockbud => {
            let ribs = 0.5 + 0.5 * (u * TAU * 10.0 + (broad - 0.5) * 1.4).sin();
            let (edge, _, tone, _) = voronoi(u, v, [10, 8], 0.65, seed ^ 0x11);
            let crevice = 1.0 - step(0.02, 0.12, edge);
            let shell_dark = rgb(108, 102, 92);
            let shell_pale = rgb(168, 160, 144);
            let moss = rgb(94, 122, 74);
            let plate = mix(
                shell_dark,
                shell_pale,
                0.42 * ribs + 0.35 * tone + 0.23 * fine,
            );
            let mossed = mix(plate, moss, crevice * step(0.45, 0.78, broad) * 0.55);
            mix(mossed, rgb(56, 52, 48), crevice * 0.45)
        }

        // 1: Flaky stony shalebark plates with vertical fissures & pale crem dust
        FloraSpecies::Shalebark => {
            let warp = (broad - 0.5) * 0.08;
            let (edge, _, tone, _) =
                voronoi((u + warp).rem_euclid(1.0), v, [10, 6], 0.76, seed ^ 0x21);
            let split = 1.0 - step(0.025, 0.13, edge);
            let dark_bark = rgb(78, 72, 64);
            let stony_bark = rgb(142, 134, 120);
            let crem = rgb(174, 166, 150);
            let body = mix(
                dark_bark,
                stony_bark,
                0.45 * tone + 0.35 * broad + 0.20 * fine,
            );
            let dusted = mix(body, crem, step(0.66, 0.88, fine) * 0.32);
            scaled(
                mix(dusted, rgb(42, 38, 34), split * 0.65),
                1.0 + 0.18 * grain,
            )
        }

        // 2: Jointed olive-green sap-stalk skin with dark swollen node rings
        FloraSpecies::Knobweed => {
            let striation = stretched_fbm(u, v, [42, 6], 2, seed ^ 0x31);
            let node_v = (v * 3.0).fract();
            let node_band = 1.0 - step(0.0, 0.10, (node_v - 0.5).abs());
            let stalk_dark = rgb(88, 108, 62);
            let stalk_light = rgb(156, 174, 102);
            let node_ring = rgb(74, 82, 48);
            let skin = mix(stalk_dark, stalk_light, 0.55 * striation + 0.45 * broad);
            mix(skin, node_ring, node_band * 0.65)
        }

        // 3: Fibrous dark brown-green gnarled creeping pralla stem
        FloraSpecies::Pralla => {
            let fibres = stretched_fbm(u, v, [32, 8], 3, seed ^ 0x41);
            let dark = rgb(62, 68, 46);
            let light = rgb(118, 126, 82);
            scaled(
                mix(dark, light, 0.65 * fibres + 0.35 * broad),
                1.0 + 0.16 * grain,
            )
        }

        // 4: Fleshy ribbed agricultural lavis-polyp pod skin
        FloraSpecies::LavisPolyp => {
            let flute = 0.5 + 0.5 * (u * TAU * 8.0 + (broad - 0.5) * 0.6).sin();
            let speckle = step(0.74, 0.90, stretched_noise(u, v, [64, 64], seed ^ 0x51));
            let pod_groove = rgb(142, 128, 84);
            let pod_body = rgb(198, 182, 124);
            let pod_blush = rgb(168, 184, 104);
            let base = mix(
                pod_groove,
                pod_body,
                0.55 * flute + 0.30 * broad + 0.15 * fine,
            );
            let tinted = mix(base, pod_blush, step(0.55, 0.85, v) * 0.38);
            mix(tinted, rgb(120, 102, 66), speckle * 0.25)
        }

        FloraSpecies::StormTree | FloraSpecies::ShinOak | FloraSpecies::ShinPine => {
            unreachable!("handled by BarkPlates above")
        }
    }
}

// ---------------------------------------------------------------------------
// Foliage / Frond / Tendril cards (species * 2 + 1, Canvas with alpha cutout)
// ---------------------------------------------------------------------------

pub(super) fn generate_foliage(species: FloraSpecies, size: usize) -> Vec<u8> {
    let mut canvas = Canvas::new(size);
    let seed = 0xf000 + species as u32 * 211;
    let mut n = 0u32;
    let mut next = || {
        n += 1;
        unit(seed ^ n.wrapping_mul(0x9e37_79b9))
    };

    match species {
        FloraSpecies::Rockbud => paint_rockbud_tendrils(&mut canvas, &mut next),
        FloraSpecies::Shalebark => paint_shalebark_pads(&mut canvas, &mut next),
        FloraSpecies::Knobweed => paint_knobweed_tuft(&mut canvas, &mut next),
        FloraSpecies::Pralla => paint_pralla_fan(&mut canvas, &mut next),
        FloraSpecies::LavisPolyp => paint_lavis_shoots(&mut canvas, &mut next),
        FloraSpecies::StormTree => paint_stormtree_bough(&mut canvas, &mut next),
        FloraSpecies::ShinOak => paint_shin_broadleaf(&mut canvas, &mut next),
        FloraSpecies::ShinPine => paint_shin_spruce(&mut canvas, &mut next),
    }

    canvas.finish(foliage_fill(species))
}

/// Radiating fleshy green tendrils & lance-leaves emerging from a rockbud base.
fn paint_rockbud_tendrils(canvas: &mut Canvas, next: &mut impl FnMut() -> f32) {
    let (dark, light) = foliage_palette(FloraSpecies::Rockbud);
    let root = Vec2::new(0.5, 0.94);
    let count = 24;
    for i in 0..count {
        let frac = (i as f32 + 0.5) / count as f32;
        let angle = -PI * 0.5 + (frac - 0.5) * 1.95 + (next() - 0.5) * 0.14;
        let len = 0.56 + 0.34 * (1.0 - (frac - 0.5).abs() * 1.4).max(0.2) + 0.08 * next();
        let dir = Vec2::from_angle(angle);
        let droop = Vec2::new((frac - 0.5) * 0.16, 0.08);
        let mid = root + dir * (len * 0.55);
        let tip = (root + dir * len + droop).clamp(Vec2::splat(0.04), Vec2::splat(0.96));
        let col = mix(dark, light, 0.25 + 0.65 * next());
        let width = 0.048 + 0.032 * next();
        canvas.leaf(root.into(), mid.into(), width * 0.85, mix(dark, col, 0.55));
        canvas.leaf(mid.into(), tip.into(), width * 0.72, mix(col, light, 0.45));
        // Central pale vein along each tendril
        canvas.stroke(root.into(), tip.into(), 0.005, mix(col, light, 0.7));
    }
}

/// Clustered hardy olive-green leafy pads on dark stony shalebark twigs.
fn paint_shalebark_pads(canvas: &mut Canvas, next: &mut impl FnMut() -> f32) {
    let (dark, light) = foliage_palette(FloraSpecies::Shalebark);
    let stem = rgb(78, 70, 60);
    let root = Vec2::new(0.5, 0.88);
    for i in 0..11 {
        let ang = -PI * 0.5 + (i as f32 / 10.0 - 0.5) * 2.2 + (next() - 0.5) * 0.2;
        let len = 0.36 + 0.28 * next();
        let tip = (root + Vec2::from_angle(ang) * len).clamp(Vec2::splat(0.10), Vec2::splat(0.90));
        canvas.stroke(root.into(), tip.into(), 0.013, stem);
        let cluster_tone = 0.20 + 0.55 * next();
        for _ in 0..24 {
            let t = 0.24 + 0.76 * next();
            let base = root.lerp(tip, t);
            let leaf_ang = ang + (next() - 0.5) * 2.5;
            let reach = 0.075 + 0.085 * next();
            let end = (base + Vec2::from_angle(leaf_ang) * reach)
                .clamp(Vec2::splat(0.04), Vec2::splat(0.96));
            let col = mix(dark, light, cluster_tone + 0.35 * next() - 0.12);
            canvas.leaf(base.into(), end.into(), reach * 0.78, col);
        }
    }
}

/// Feathery nodding reed-blades & golden-green plume at a knobweed stalk tip.
fn paint_knobweed_tuft(canvas: &mut Canvas, next: &mut impl FnMut() -> f32) {
    let (dark, light) = foliage_palette(FloraSpecies::Knobweed);
    let root = Vec2::new(0.5, 0.90);
    for i in 0..42 {
        let frac = (i as f32 + 0.5) / 42.0;
        let spread = (frac - 0.5) * 2.2 + (next() - 0.5) * 0.16;
        let angle = -PI * 0.5 + spread;
        let len = 0.44 + 0.40 * (1.0 - (frac - 0.5).abs() * 1.1).max(0.25) + 0.08 * next();
        let p0 = root;
        let p1 = p0 + Vec2::from_angle(angle) * (len * 0.55);
        let p2 = (p0 + Vec2::from_angle(angle + spread * 0.22) * len + Vec2::new(0.0, 0.09))
            .clamp(Vec2::splat(0.04), Vec2::splat(0.95));
        let col = mix(dark, light, 0.22 + 0.68 * next());
        canvas.stroke(p0.into(), p1.into(), 0.022, mix(dark, col, 0.6));
        canvas.leaf(p1.into(), p2.into(), 0.042, col);
    }
}

/// Wide ribbed fan-shaped Roshar pralla frond with prominent radiating veins.
fn paint_pralla_fan(canvas: &mut Canvas, next: &mut impl FnMut() -> f32) {
    let (dark, light) = foliage_palette(FloraSpecies::Pralla);
    let root = Vec2::new(0.5, 0.95);
    let ribs = 15;
    for i in 0..ribs {
        let frac = i as f32 / (ribs - 1) as f32;
        let angle = -PI * 0.5 + (frac - 0.5) * 1.95;
        let env = 0.62 + 0.38 * (frac * PI).sin();
        let len = 0.84 * env;
        let tip =
            (root + Vec2::from_angle(angle) * len).clamp(Vec2::splat(0.03), Vec2::splat(0.97));
        let tone = 0.28 + 0.45 * (frac * PI).sin() + 0.22 * next();
        let col = mix(dark, light, tone);
        // Broad overlapping fan lobe
        canvas.leaf(root.into(), tip.into(), 0.125 * env, col);
        // Distinct pale radiating rib vein
        canvas.stroke(root.into(), tip.into(), 0.008, mix(col, light, 0.58));
    }
}

/// Glossy chartreuse-green agricultural shoots bursting from a lavis polyp crown.
fn paint_lavis_shoots(canvas: &mut Canvas, next: &mut impl FnMut() -> f32) {
    let (dark, light) = foliage_palette(FloraSpecies::LavisPolyp);
    let root = Vec2::new(0.5, 0.93);
    for i in 0..22 {
        let frac = (i as f32 + 0.5) / 22.0;
        let angle = -PI * 0.5 + (frac - 0.5) * 1.55 + (next() - 0.5) * 0.14;
        let len = 0.52 + 0.36 * (1.0 - (frac - 0.5).abs() * 1.2).max(0.25);
        let mid = root + Vec2::from_angle(angle) * (len * 0.55);
        let tip = (root + Vec2::from_angle(angle * 1.05) * len)
            .clamp(Vec2::splat(0.04), Vec2::splat(0.96));
        let col = mix(dark, light, 0.25 + 0.68 * next());
        canvas.leaf(root.into(), mid.into(), 0.064, mix(dark, col, 0.5));
        canvas.leaf(mid.into(), tip.into(), 0.056, mix(col, light, 0.45));
    }
}

/// Asymmetric wind-swept bough of hardy dark olive-green StormTree leaves.
fn paint_stormtree_bough(canvas: &mut Canvas, next: &mut impl FnMut() -> f32) {
    let (dark, light) = foliage_palette(FloraSpecies::StormTree);
    let wood = rgb(68, 60, 52);
    let root = Vec2::new(0.78, 0.74);
    for i in 0..9 {
        let t = i as f32 / 8.0;
        let ang = PI + (t - 0.45) * 1.32 + (next() - 0.5) * 0.18;
        let len = 0.48 + 0.24 * next();
        let mid = (root + Vec2::from_angle(ang) * (len * 0.55))
            .clamp(Vec2::splat(0.10), Vec2::splat(0.90));
        let tip = (root + Vec2::from_angle(ang) * len + Vec2::new(-0.08, -0.04))
            .clamp(Vec2::splat(0.05), Vec2::splat(0.92));
        canvas.stroke(root.into(), mid.into(), 0.015, wood);
        canvas.stroke(mid.into(), tip.into(), 0.009, wood);
        let bough_tone = 0.22 + 0.52 * next();
        for _ in 0..28 {
            let f = 0.12 + 0.88 * next();
            let at = if f < 0.5 {
                root.lerp(mid, f * 2.0)
            } else {
                mid.lerp(tip, f * 2.0 - 1.0)
            };
            // Leaves stream leeward (-u)
            let leaf_ang = PI + (next() - 0.5) * 1.6;
            let reach = 0.08 + 0.095 * next();
            let end = (at + Vec2::from_angle(leaf_ang) * reach)
                .clamp(Vec2::splat(0.04), Vec2::splat(0.96));
            let col = mix(dark, light, bough_tone + 0.35 * f + 0.25 * next() - 0.25);
            canvas.leaf(at.into(), end.into(), reach * 0.68, col);
        }
    }
}

/// Broadleaf twig-and-leaf canopy card:
/// 13 branching limbs × 8 side twigs × 14 individually folded, shaded leaves per twig,
/// with twig colour coherence that survives mipmap downsampling cleanly.
fn paint_shin_broadleaf(canvas: &mut Canvas, next: &mut impl FnMut() -> f32) {
    let (dark, light) = foliage_palette(FloraSpecies::ShinOak);
    let (limbs, twigs, size, bend) = (13usize, 8usize, 0.042f32, -0.10f32);
    let root = Vec2::new(0.5, 0.53 - 0.10 * bend);
    let wood = rgb(65, 53, 38);
    let mut leaves = Vec::with_capacity(limbs * twigs * 14);

    for i in 0..limbs {
        let bearing = (i as f32 + next() * 0.61) * TAU / limbs as f32;
        let axis = Vec2::from_angle(bearing);
        let length = 0.20 + 0.17 * next();
        let mid = root + axis * length * 0.53 - Vec2::Y * 0.043 * bend;
        let tip = root + axis * length + Vec2::Y * 0.068 * bend;
        canvas.stroke(root.into(), mid.into(), 0.004, wood);
        canvas.stroke(mid.into(), tip.into(), 0.002, wood);
        let branch = 0.37 * next() + 0.22 * (1.0 - tip.y) - 0.05;

        for k in 0..twigs {
            let t = (k as f32 + next()) / twigs as f32;
            let sign = if k % 2 == 0 { -1.0 } else { 1.0 };
            let at = if t < 0.5 {
                root.lerp(mid, t * 2.0)
            } else {
                mid.lerp(tip, t * 2.0 - 1.0)
            };
            let angle = bearing + sign * (0.25 + 0.98 * next());
            let distance = 0.064 + 0.141 * next();
            let direct = Vec2::from_angle(angle);
            let end = at + direct * distance + Vec2::Y * bend * distance;
            let knee = at.lerp(end, 0.5) - Vec2::Y * 0.045 * bend;
            let tone = branch + next() * 0.30;
            let twig = mix(wood, rgb(105, 118, 52), 0.12 + 0.61 * tone);
            let mut a = at;

            for leaf in 0..14 {
                let f = (leaf as f32 + next()) / 14.0;
                let p = at.lerp(knee, f).lerp(knee.lerp(end, f), f);
                if p.min_element() < 0.04 || p.max_element() > 0.96 {
                    break;
                }
                canvas.stroke(a.into(), p.into(), 0.002, twig);
                let side = if leaf % 2 == 0 { -1.0 } else { 1.0 };
                let way = (direct + Vec2::Y * bend * (0.51 + f)).to_angle();
                let face = way + side * (0.29 + next() * 1.40 - 0.15 * f);
                let reach = size * (0.62 + 0.72 * next());
                let b = p + Vec2::from_angle(face) * reach;
                if b.min_element() > 0.025 && b.max_element() < 0.975 {
                    let colour = mix(dark, light, tone + 0.33 * f + 0.61 * next() - 0.38);
                    let width = reach * (0.29 + 0.46 * next());
                    leaves.push((p.lerp(b, -0.052), b, width, colour));
                }
                a = p;
            }
        }
    }
    // Twigs show naturally through the gaps between leaves.
    for (a, b, width, colour) in leaves {
        canvas.leaf(a.into(), b.into(), width, colour);
    }
}

/// Spruce bough card (aligned with `meshes/flora.rs`
/// whorled drooping conifer bough ribbons): woody midrib running left (`u=0` stem)
/// to right (`u=1` tip) at `v ≈ 0.33`, short new shoots above, hanging needle
/// curtains below!
fn paint_shin_spruce(canvas: &mut Canvas, next: &mut impl FnMut() -> f32) {
    let (dark, light) = foliage_palette(FloraSpecies::ShinPine);
    let wood = rgb(49, 44, 35);
    let rib = |x: f32| Vec2::new(x, 0.33 + 0.014 * (x * 15.0).sin());
    let mut last = rib(0.024);
    for i in 1..=12 {
        let p = rib(i as f32 * 0.080);
        canvas.stroke(last.into(), p.into(), 0.014 - 0.010 * p.x, wood);
        last = p;
    }
    for side in [1.0f32, -1.0] {
        for i in 0..17 {
            let x = 0.03 + 0.89 * (i as f32 + next()) / 17.0;
            let start = rib(x);
            let envelope = 0.31 + 0.69 * (PI * x.sqrt()).sin();
            let reach = (if side > 0.0 { 0.58 } else { 0.23 }) * envelope * (0.32 + 0.68 * next());
            let adv = ((0.09 + 0.19 * next()) * envelope).min(0.95 - x);
            let tone = 0.39 * next() + 0.21 * x;
            let count = ((reach + adv) * 20.0) as u32 + 4;
            let mut a = start;
            for k in 1..=count {
                let t = k as f32 / count as f32;
                let p = start
                    + Vec2::new(
                        adv * t * (1.6 - 0.6 * t),
                        side * reach * t * (0.70 + 0.30 * t),
                    );
                canvas.stroke(a.into(), p.into(), 0.004, wood);
                a = p;
                let swing = if k % 2 == 0 { -1.0 } else { 1.0 };
                let offset =
                    Vec2::new(swing * (0.015 + 0.048 * next()), side * 0.069) * (1.0 - t * 0.65);
                let value = tone + t * 0.20 + next() * 0.37;
                for j in 0..13 {
                    let f = (j as f32 + next()) / 13.0;
                    let at = p + offset * f;
                    let tip = at + Vec2::new((next() - 0.40) * 0.054, side * next() * 0.043);
                    if tip.min_element() < 0.02 || tip.max_element() > 0.98 {
                        continue;
                    }
                    let colour = mix(dark, light, value + next() * 0.40 + f * 0.19 - 0.30);
                    canvas.stroke(at.into(), tip.into(), 0.0025, colour);
                }
            }
        }
    }
}
