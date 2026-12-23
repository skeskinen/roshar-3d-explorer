//! Procedural multi-LOD 3D Roshar flora meshes (`FloraSpecies::COUNT = 8`).
//!
//! Every species provides both `fine` and `coarse` meshes normalized to:
//! - foot anchored at `z = 0.0` (slight `-0.03` embed on trunks/shells)
//! - total height `≈ 1.0`
//! - horizontal radius `≈ 0.5` so instance matrices scale cleanly by `(radius, radius, height)`.
//!
//! `layer_and_sway[0]` selects `species * 2` (bark/shell/stalk) or
//! `species * 2 + 1` (foliage/frond/tendril card); `layer_and_sway[1]` carries
//! wind sway weight `0..1` driven by `weather.wind` and `weather.highstorm`.

use std::f32::consts::TAU;

use glam::Vec3;
use roshar_pack::FloraSpecies;

use super::{FloraBuilder, FloraVertex, shin_trees};

pub(super) fn append_species(b: &mut FloraBuilder, species: FloraSpecies, fine: bool) {
    let bark = (species as usize * 2) as f32;
    let fol = (species as usize * 2 + 1) as f32;

    match species {
        FloraSpecies::Rockbud => build_rockbud(b, bark, fol, fine),
        FloraSpecies::Shalebark => build_shalebark(b, bark, fol, fine),
        FloraSpecies::Knobweed => build_knobweed(b, bark, fol, fine),
        FloraSpecies::Pralla => build_pralla(b, bark, fol, fine),
        FloraSpecies::LavisPolyp => build_lavis_polyp(b, bark, fol, fine),
        FloraSpecies::StormTree => build_storm_tree(b, bark, fol, fine),
        FloraSpecies::ShinOak => shin_trees::append_shin_oak(b, bark, fol, fine),
        FloraSpecies::ShinPine => shin_trees::append_shin_pine(b, bark, fol, fine),
    }
}

/// 0: Rockbud — ribbed domed stony carapace + radiating splayed green leafy tendrils/fronds.
fn build_rockbud(b: &mut FloraBuilder, bark: f32, fol: f32, fine: bool) {
    // Multi-lobe ribbed stony carapace (`z in [-0.03, 0.50]`, radius ~ 0.42)
    let sides: u32 = if fine { 12 } else { 6 };
    let rings: &[(f32, f32)] = if fine {
        &[
            (-0.03, 0.36),
            (0.12, 0.43),
            (0.28, 0.40),
            (0.42, 0.28),
            (0.50, 0.14),
        ]
    } else {
        &[(-0.03, 0.38), (0.24, 0.41), (0.48, 0.16)]
    };
    push_ribbed_dome(
        b,
        rings,
        sides,
        if fine { 0.12 } else { 0.05 },
        5.0,
        bark,
        0.02,
    );

    if fine {
        // 12 splayed curved green leafy frond blades emerging from crevices up to z = 1.0
        let count = 12;
        for i in 0..count {
            let ang = (i as f32 + if i % 2 == 0 { 0.0 } else { 0.35 }) * TAU / count as f32;
            let dir = Vec3::new(ang.cos(), ang.sin(), 0.0);
            let side = Vec3::new(-ang.sin(), ang.cos(), 0.0);
            let inner = i % 2 == 0;
            let p0 = dir * 0.12 + Vec3::Z * 0.38;
            let p1 = dir * (if inner { 0.30 } else { 0.38 })
                + Vec3::Z * (if inner { 0.76 } else { 0.68 });
            let p2 = dir * (if inner { 0.46 } else { 0.54 })
                + Vec3::Z * (if inner { 0.98 } else { 0.84 });
            let w0 = 0.065;
            let w1 = 0.125;
            let w2 = 0.055;
            let n0 = (dir * 0.45 + Vec3::Z * 0.88).normalize();
            let n1 = (dir * 0.55 + Vec3::Z * 0.83).normalize();
            let n2 = (dir * 0.65 + Vec3::Z * 0.76).normalize();
            // Lower half of frond blade
            b.push_card(
                [
                    p0 - side * w0,
                    p0 + side * w0,
                    p1 + side * w1,
                    p1 - side * w1,
                ],
                [n0, n0, n1, n1],
                [[0.15, 1.0], [0.85, 1.0], [1.0, 0.45], [0.0, 0.45]],
                [0.12, 0.12, 0.55, 0.55],
                fol,
            );
            // Upper arching tip of frond blade
            b.push_card(
                [
                    p1 - side * w1,
                    p1 + side * w1,
                    p2 + side * w2,
                    p2 - side * w2,
                ],
                [n1, n1, n2, n2],
                [[0.0, 0.45], [1.0, 0.45], [0.85, 0.0], [0.15, 0.0]],
                [0.55, 0.55, 0.90, 0.90],
                fol,
            );
        }
    } else {
        // Coarse: 3 crossed radiating frond cards emerging from the shell
        let heart = Vec3::new(0.0, 0.0, 0.58);
        for i in 0..3 {
            let ang = i as f32 * TAU / 6.0;
            let across = Vec3::new(ang.cos(), ang.sin(), 0.0) * 0.50;
            let up = Vec3::Z * 0.34;
            b.push_centered_card(
                Vec3::new(0.0, 0.0, 0.66),
                across,
                up,
                heart,
                fol,
                0.15,
                0.80,
            );
        }
    }
}

/// 1: Shalebark — gnarled branching stony stems with clustered hardy foliage pads.
fn build_shalebark(b: &mut FloraBuilder, bark: f32, fol: f32, fine: bool) {
    let heart = Vec3::new(0.0, 0.0, 0.68);
    if fine {
        // Gnarled lower stony trunk
        let p0 = Vec3::new(0.0, 0.0, -0.03);
        let p1 = Vec3::new(-0.04, 0.02, 0.28);
        let p2 = Vec3::new(-0.08, -0.02, 0.54);
        b.push_tube(p0, p1, 0.11, 0.085, 6, bark, 0.0, 0.06, false);
        b.push_tube(p1, p2, 0.085, 0.062, 6, bark, 0.06, 0.14, true);

        let branches: [(Vec3, Vec3, f32); 5] = [
            (p1, Vec3::new(0.32, 0.16, 0.64), 0.24),
            (p1, Vec3::new(-0.34, -0.18, 0.66), 0.25),
            (p2, Vec3::new(0.14, -0.32, 0.78), 0.24),
            (p2, Vec3::new(-0.18, 0.30, 0.80), 0.24),
            (p2, Vec3::new(-0.04, 0.02, 0.86), 0.26),
        ];
        for (i, (start, end, card_r)) in branches.into_iter().enumerate() {
            b.push_tube(start, end, 0.052, 0.026, 5, bark, 0.10, 0.24, true);
            // Two crossed tilted foliage pad cards at each branch crown
            let base_ang = i as f32 * 1.25;
            for k in 0..2 {
                let ang = base_ang + k as f32 * 1.45;
                let across = Vec3::new(ang.cos(), ang.sin(), 0.0) * card_r;
                let tilt = Vec3::new(-ang.sin() * 0.25, ang.cos() * 0.25, 0.95).normalize();
                let up = tilt * (card_r * 0.72);
                let center = (end + Vec3::Z * 0.04).min(Vec3::new(0.42, 0.42, 0.85));
                b.push_centered_card(center, across, up, heart, fol, 0.25, 0.72);
            }
        }
    } else {
        b.push_tube(
            Vec3::new(0.0, 0.0, -0.03),
            Vec3::new(-0.04, 0.0, 0.60),
            0.10,
            0.055,
            5,
            bark,
            0.0,
            0.12,
            true,
        );
        for i in 0..3 {
            let ang = i as f32 * TAU / 6.0;
            let across = Vec3::new(ang.cos(), ang.sin(), 0.0) * 0.48;
            let up = Vec3::Z * 0.32;
            b.push_centered_card(
                Vec3::new(0.0, 0.0, 0.68),
                across,
                up,
                heart,
                fol,
                0.20,
                0.68,
            );
        }
    }
}

/// 2: Knobweed — bundle of tall jointed stalks with bulbous sap-nodes & feathery wind-whipped tufts.
fn build_knobweed(b: &mut FloraBuilder, bark: f32, fol: f32, fine: bool) {
    let stalks: &[(f32, f32, f32, f32)] = if fine {
        // (angle, lean_radius, height, thickness)
        &[
            (0.0, 0.14, 0.92, 0.036),
            (1.05, 0.24, 0.84, 0.032),
            (2.15, 0.28, 0.78, 0.030),
            (3.25, 0.22, 0.88, 0.033),
            (4.35, 0.26, 0.80, 0.030),
            (5.40, 0.18, 0.96, 0.035),
        ]
    } else {
        &[
            (0.2, 0.16, 0.90, 0.040),
            (2.3, 0.22, 0.82, 0.038),
            (4.4, 0.20, 0.86, 0.038),
        ]
    };

    let sides = if fine { 6 } else { 4 };
    let heart = Vec3::new(0.0, 0.0, 0.82);

    for &(ang, lean, h, r) in stalks {
        let dir = Vec3::new(ang.cos(), ang.sin(), 0.0);
        let p0 = dir * 0.06 + Vec3::Z * -0.02;
        let p1 = dir * (lean * 0.45) + Vec3::Z * (h * 0.34);
        let p2 = dir * (lean * 0.80) + Vec3::Z * (h * 0.66);
        let p3 = dir * lean + Vec3::Z * (h * 0.84);

        b.push_tube(p0, p1, r, r * 0.92, sides, bark, 0.0, 0.22, false);
        b.push_tube(p1, p2, r * 0.92, r * 0.82, sides, bark, 0.22, 0.55, false);
        b.push_tube(p2, p3, r * 0.82, r * 0.65, sides, bark, 0.55, 0.82, true);

        // Bulbous swollen sap-nodes at stalk joints (fine LOD)
        if fine {
            for &(node_p, sway) in &[(p1, 0.22), (p2, 0.55)] {
                b.push_tube(
                    node_p - Vec3::Z * 0.028,
                    node_p,
                    r * 0.92,
                    r * 1.48,
                    sides,
                    bark,
                    sway,
                    sway,
                    false,
                );
                b.push_tube(
                    node_p,
                    node_p + Vec3::Z * 0.028,
                    r * 1.48,
                    r * 0.88,
                    sides,
                    bark,
                    sway,
                    sway,
                    false,
                );
            }
        }

        // Crossed feathery top plume tuft cards (high wind sway!)
        let tuft_r = if fine { 0.17 } else { 0.24 };
        let tuft_h = if fine { 0.14 } else { 0.18 };
        let center = p3 + Vec3::Z * (tuft_h * 0.55);
        for k in 0..2 {
            let ca = ang + k as f32 * 1.57;
            let across = Vec3::new(ca.cos(), ca.sin(), 0.0) * tuft_r;
            let up = Vec3::Z * tuft_h;
            b.push_centered_card(center, across, up, heart, fol, 0.78, 1.00);
        }
    }
}

/// 3: Pralla — low ground-hugging rosette of wide curved fan-fronds.
fn build_pralla(b: &mut FloraBuilder, bark: f32, fol: f32, fine: bool) {
    // Low central fibrous crown hub
    b.push_tube(
        Vec3::new(0.0, 0.0, -0.02),
        Vec3::new(0.0, 0.0, 0.16),
        0.13,
        0.09,
        if fine { 8 } else { 5 },
        bark,
        0.0,
        0.05,
        true,
    );

    let count = if fine { 8 } else { 4 };
    for i in 0..count {
        let ang = (i as f32 + if fine && i % 2 == 1 { 0.15 } else { 0.0 }) * TAU / count as f32;
        let dir = Vec3::new(ang.cos(), ang.sin(), 0.0);
        let side = Vec3::new(-ang.sin(), ang.cos(), 0.0);
        let lift = if i % 2 == 0 { 0.94 } else { 0.76 };
        let reach = if i % 2 == 0 { 0.52 } else { 0.48 };

        if fine {
            // 2-segment arched wide fan-frond
            let p0 = dir * 0.05 + Vec3::Z * 0.08;
            let p1 = dir * (reach * 0.56) + Vec3::Z * (lift * 0.80);
            let p2 = dir * reach + Vec3::Z * (lift * 0.62);
            let w0 = 0.07;
            let w1 = 0.21;
            let w2 = 0.18;
            let n0 = (Vec3::Z * 0.92 + dir * 0.35).normalize();
            let n1 = (Vec3::Z * 0.96 + dir * 0.22).normalize();
            let n2 = (Vec3::Z * 0.78 + dir * 0.62).normalize();
            b.push_card(
                [
                    p0 - side * w0,
                    p0 + side * w0,
                    p1 + side * w1,
                    p1 - side * w1,
                ],
                [n0, n0, n1, n1],
                [[0.25, 1.0], [0.75, 1.0], [1.0, 0.42], [0.0, 0.42]],
                [0.08, 0.08, 0.42, 0.42],
                fol,
            );
            b.push_card(
                [
                    p1 - side * w1,
                    p1 + side * w1,
                    p2 + side * w2,
                    p2 - side * w2,
                ],
                [n1, n1, n2, n2],
                [[0.0, 0.42], [1.0, 0.42], [0.95, 0.0], [0.05, 0.0]],
                [0.42, 0.42, 0.72, 0.72],
                fol,
            );
        } else {
            let p0 = dir * 0.05 + Vec3::Z * 0.06;
            let p2 = dir * reach + Vec3::Z * lift;
            let w0 = 0.10;
            let w2 = 0.24;
            let n = (Vec3::Z * 0.88 + dir * 0.45).normalize();
            b.push_card(
                [
                    p0 - side * w0,
                    p0 + side * w0,
                    p2 + side * w2,
                    p2 - side * w2,
                ],
                [n, n, n, n],
                [[0.20, 1.0], [0.80, 1.0], [1.0, 0.0], [0.0, 0.0]],
                [0.10, 0.10, 0.62, 0.62],
                fol,
            );
        }
    }
}

/// 4: LavisPolyp — cluster of bulbous ribbed agricultural grain pods topped with green shoot tufts.
fn build_lavis_polyp(b: &mut FloraBuilder, bark: f32, fol: f32, fine: bool) {
    let pods: &[(f32, f32, f32, f32)] = if fine {
        // (ox, oy, height, radius)
        &[
            (0.0, 0.0, 0.68, 0.22),
            (0.24, 0.08, 0.54, 0.17),
            (-0.22, 0.12, 0.56, 0.18),
            (-0.08, -0.24, 0.50, 0.16),
            (0.14, -0.20, 0.48, 0.16),
        ]
    } else {
        &[
            (0.0, 0.0, 0.66, 0.24),
            (0.20, 0.12, 0.52, 0.18),
            (-0.20, -0.10, 0.52, 0.18),
        ]
    };

    let sides: u32 = if fine { 8 } else { 5 };
    let heart = Vec3::new(0.0, 0.0, 0.75);

    for (idx, &(ox, oy, h, r)) in pods.iter().enumerate() {
        let base_p = Vec3::new(ox, oy, -0.02);
        let rings = [
            (-0.02, r * 0.68),
            (h * 0.28, r * 1.04),
            (h * 0.64, r * 0.96),
            (h, r * 0.42),
        ];
        push_offset_ribbed_pod(
            b,
            base_p,
            &rings,
            sides,
            if fine { 0.10 } else { 0.04 },
            bark,
        );

        // Crown shoot tuft rising up to ~1.0 on central pod
        let tuft_h = if idx == 0 { 0.18 } else { 0.14 };
        let tuft_w = if idx == 0 { 0.22 } else { 0.17 };
        let center = Vec3::new(ox, oy, h + tuft_h * 0.72);
        for k in 0..2 {
            let ang = idx as f32 * 0.7 + k as f32 * 1.57;
            let across = Vec3::new(ang.cos(), ang.sin(), 0.0) * tuft_w;
            let up = Vec3::Z * tuft_h;
            b.push_centered_card(center, across, up, heart, fol, 0.18, 0.72);
        }
    }
}

/// 5: StormTree — thick wind-leaning trunk (leaning west `-X` away from eastern highstorms!)
/// with heavy buttress roots and broad asymmetric leeward crown clusters.
fn build_storm_tree(b: &mut FloraBuilder, bark: f32, fol: f32, fine: bool) {
    let heart = Vec3::new(-0.22, 0.0, 0.72);
    if fine {
        // Thick trunk leaning westward (-X) away from eastern highstorms
        let t0 = Vec3::new(0.08, 0.0, -0.015);
        let t1 = Vec3::new(-0.02, 0.01, 0.26);
        let t2 = Vec3::new(-0.14, 0.02, 0.54);
        let t3 = Vec3::new(-0.26, 0.00, 0.76);
        b.push_tube(t0, t1, 0.14, 0.10, 8, bark, 0.0, 0.05, false);
        b.push_tube(t1, t2, 0.10, 0.075, 7, bark, 0.05, 0.14, false);
        b.push_tube(t2, t3, 0.075, 0.042, 6, bark, 0.14, 0.24, true);

        // 4 heavy anchoring buttress roots (strongest on the windward +X eastern side!)
        let roots = [
            (Vec3::new(0.32, 0.10, 0.01), 0.058),
            (Vec3::new(0.30, -0.12, 0.01), 0.056),
            (Vec3::new(-0.06, 0.24, 0.01), 0.048),
            (Vec3::new(-0.08, -0.24, 0.01), 0.048),
        ];
        for (foot, r) in roots {
            b.push_tube(
                foot,
                t0 + Vec3::Z * 0.22,
                r,
                r * 0.65,
                5,
                bark,
                0.0,
                0.03,
                false,
            );
        }

        // Leeward-swept limbs extending broadly toward -X
        let limbs = [
            (t2, Vec3::new(-0.56, 0.24, 0.66)),
            (t2, Vec3::new(-0.54, -0.26, 0.64)),
            (t2, Vec3::new(-0.06, 0.34, 0.70)),
            (t2, Vec3::new(-0.06, -0.34, 0.68)),
            (t3, Vec3::new(-0.50, -0.02, 0.86)),
        ];
        for (start, end) in limbs {
            b.push_tube(start, end, 0.048, 0.022, 5, bark, 0.14, 0.30, true);
        }

        // Broad asymmetric wind-swept foliage clusters leaning leeward (-X)
        let clusters: &[(Vec3, f32, f32)] = &[
            (Vec3::new(-0.34, 0.00, 0.82), 0.42, 0.22),
            (Vec3::new(-0.52, 0.22, 0.66), 0.36, 0.20),
            (Vec3::new(-0.50, -0.24, 0.64), 0.36, 0.20),
            (Vec3::new(-0.10, 0.32, 0.70), 0.34, 0.20),
            (Vec3::new(-0.10, -0.32, 0.68), 0.34, 0.20),
            (Vec3::new(0.12, 0.02, 0.74), 0.30, 0.18),
            (Vec3::new(-0.28, 0.02, 0.56), 0.38, 0.20),
        ];
        for (i, &(center, cw, ch)) in clusters.iter().enumerate() {
            for k in 0..2 {
                let ang = i as f32 * 0.9 + k as f32 * 1.52;
                let across = Vec3::new(ang.cos(), ang.sin(), 0.0) * cw;
                let up = Vec3::new(-0.18, 0.0, 0.98).normalize() * ch;
                b.push_centered_card(center, across, up, heart, fol, 0.24, 0.82);
            }
        }
    } else {
        b.push_tube(
            Vec3::new(0.06, 0.0, -0.04),
            Vec3::new(-0.18, 0.0, 0.68),
            0.13,
            0.055,
            5,
            bark,
            0.0,
            0.18,
            true,
        );
        for i in 0..4 {
            let ang = i as f32 * TAU / 8.0;
            let across = Vec3::new(ang.cos(), ang.sin(), 0.0) * 0.72;
            let up = Vec3::Z * 0.32;
            b.push_centered_card(
                Vec3::new(-0.20, 0.0, 0.70),
                across,
                up,
                heart,
                fol,
                0.22,
                0.78,
            );
        }
    }
}

/// Helper: ribbed domed stony carapace centered on origin.
fn push_ribbed_dome(
    b: &mut FloraBuilder,
    rings: &[(f32, f32)],
    sides: u32,
    rib_amp: f32,
    rib_freq: f32,
    layer: f32,
    sway: f32,
) {
    let from = b.indices.len();
    let base = b.vertices.len() as u32;
    for (ri, &(z, r)) in rings.iter().enumerate() {
        let v = 1.0 - ri as f32 / (rings.len() - 1).max(1) as f32;
        for si in 0..=sides {
            let frac = si as f32 / sides as f32;
            let ang = frac * TAU;
            let (s, c) = ang.sin_cos();
            let lobe = 1.0 + rib_amp * (ang * rib_freq).cos();
            let rr = r * lobe;
            let pos = Vec3::new(c * rr, s * rr, z);
            let n = Vec3::new(c * 0.82, s * 0.82, 0.42 + v * 0.55).normalize();
            b.vertices.push(FloraVertex {
                position: pos.into(),
                normal: n.into(),
                uv: [frac * 2.0, v],
                layer_and_sway: [layer, sway],
            });
        }
    }
    let stride = sides + 1;
    for ri in 0..(rings.len() as u32 - 1) {
        for si in 0..sides {
            let a = base + ri * stride + si;
            let c = a + 1;
            let d = a + stride;
            let e = d + 1;
            b.indices.extend([a, c, e, a, e, d]);
        }
    }
    b.fix_winding(from);

    // Top cap closing the carapace dome
    if let Some(&(top_z, top_r)) = rings.last() {
        let cap_from = b.indices.len();
        let center = b.vertices.len() as u32;
        b.vertices.push(FloraVertex {
            position: [0.0, 0.0, top_z + 0.02],
            normal: [0.0, 0.0, 1.0],
            uv: [0.5, 0.5],
            layer_and_sway: [layer, sway],
        });
        for si in 0..=sides {
            let ang = si as f32 / sides as f32 * TAU;
            let (s, c) = ang.sin_cos();
            let lobe = 1.0 + rib_amp * (ang * rib_freq).cos();
            b.vertices.push(FloraVertex {
                position: [c * top_r * lobe, s * top_r * lobe, top_z],
                normal: [0.0, 0.0, 1.0],
                uv: [0.5 + 0.5 * c, 0.5 + 0.5 * s],
                layer_and_sway: [layer, sway],
            });
        }
        for si in 0..sides {
            b.indices.extend([center, center + 1 + si, center + 2 + si]);
        }
        b.fix_winding(cap_from);
    }
}

/// Helper: bulbous ribbed agricultural lavis pod offset at `origin`.
fn push_offset_ribbed_pod(
    b: &mut FloraBuilder,
    origin: Vec3,
    rings: &[(f32, f32)],
    sides: u32,
    rib_amp: f32,
    layer: f32,
) {
    let from = b.indices.len();
    let base = b.vertices.len() as u32;
    for (ri, &(z, r)) in rings.iter().enumerate() {
        let v = 1.0 - ri as f32 / (rings.len() - 1).max(1) as f32;
        let sway = (z.max(0.0) * 0.14).clamp(0.0, 0.18);
        for si in 0..=sides {
            let frac = si as f32 / sides as f32;
            let ang = frac * TAU;
            let (s, c) = ang.sin_cos();
            let rib = 1.0 + rib_amp * (ang * 6.0).cos();
            let pos = Vec3::new(origin.x + c * r * rib, origin.y + s * r * rib, z);
            let n = Vec3::new(c, s, (v - 0.35) * 0.65).normalize_or(Vec3::Z);
            b.vertices.push(FloraVertex {
                position: pos.into(),
                normal: n.into(),
                uv: [frac * 2.0, v],
                layer_and_sway: [layer, sway],
            });
        }
    }
    let stride = sides + 1;
    for ri in 0..(rings.len() as u32 - 1) {
        for si in 0..sides {
            let a = base + ri * stride + si;
            let c = a + 1;
            let d = a + stride;
            let e = d + 1;
            b.indices.extend([a, c, e, a, e, d]);
        }
    }
    b.fix_winding(from);

    if let Some(&(top_z, top_r)) = rings.last() {
        let cap_from = b.indices.len();
        let center = b.vertices.len() as u32;
        b.vertices.push(FloraVertex {
            position: [origin.x, origin.y, top_z + 0.02],
            normal: [0.0, 0.0, 1.0],
            uv: [0.5, 0.5],
            layer_and_sway: [layer, 0.12],
        });
        for si in 0..=sides {
            let ang = si as f32 / sides as f32 * TAU;
            let (s, c) = ang.sin_cos();
            let rib = 1.0 + rib_amp * (ang * 6.0).cos();
            b.vertices.push(FloraVertex {
                position: [
                    origin.x + c * top_r * rib,
                    origin.y + s * top_r * rib,
                    top_z,
                ],
                normal: [0.0, 0.0, 1.0],
                uv: [0.5 + 0.5 * c, 0.5 + 0.5 * s],
                layer_and_sway: [layer, 0.12],
            });
        }
        for si in 0..sides {
            b.indices.extend([center, center + 1 + si, center + 2 + si]);
        }
        b.fix_winding(cap_from);
    }
}
