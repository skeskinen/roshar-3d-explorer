//! Procedural tree generator for Shinovar's Earth-like forests (`FloraSpecies::ShinOak` & `FloraSpecies::ShinPine`).
//!
//! Generates:
//! - Wandering tapered multi-segment trunk with flared root collar
//! - Anchoring buttress roots running outward along the ground (`fine` LOD)
//! - Multi-level forking limbs (`ShinOak` Broadleaf) or whorled drooping boughs +
//!   lower dead sticks (`ShinPine` Spruce)
//! - Volumetric foliage-spray cards (`ShinOak`) and bent drooping bough curtain +
//!   roof ribbons (`ShinPine`) matching the foliage textures 1:1
//! - Identical `(sx, sz)` normalization across `fine` and `coarse` LODs so `foot z ≈ 0.0`,
//!   `height = 1.0`, and `radius ≈ 0.68–0.72` with zero LOD pop!

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Vec2, Vec3};

use super::{FloraBuilder, FloraVertex};

const GOLDEN_ANGLE: f32 = 2.399_963;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TreeKind {
    Oak,
    Pine,
}

#[derive(Clone, Copy)]
struct Segment {
    a: Vec3,
    b: Vec3,
    radius_a: f32,
    radius_b: f32,
    /// 0 = trunk, 1 = primary limb/bough, 2 = secondary fork, 3 = root.
    level: u8,
}

impl Segment {
    const ROOT: u8 = 3;
    fn is_root(&self) -> bool {
        self.level == Self::ROOT
    }
}

#[derive(Clone, Copy)]
struct Clump {
    center: Vec3,
    radius: Vec2,
    bough: Option<[Vec3; 3]>,
}

#[derive(Default)]
struct Skeleton {
    segments: Vec<Segment>,
    clumps: Vec<Clump>,
}

struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        let mut r = Self(seed | 1);
        for _ in 0..4 {
            r.next();
        }
        r
    }
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

struct TreeSpec {
    kind: TreeKind,
    height: f32,
    radius: f32,
    crown_base: f32,
    crown_radius: f32,
    seed: u32,
    target_radius: f32,
}

const SHIN_OAK_SPEC: TreeSpec = TreeSpec {
    kind: TreeKind::Oak,
    height: 16.0,
    radius: 0.44,
    crown_base: 4.5,
    crown_radius: 6.2,
    seed: 104_729,
    target_radius: 0.72,
};

const SHIN_PINE_SPEC: TreeSpec = TreeSpec {
    kind: TreeKind::Pine,
    height: 19.0,
    radius: 0.34,
    crown_base: 2.6,
    crown_radius: 4.5,
    seed: 224_737,
    target_radius: 0.68,
};

pub(super) fn append_shin_oak(b: &mut FloraBuilder, bark: f32, fol: f32, fine: bool) {
    append_shin_tree(b, &SHIN_OAK_SPEC, bark, fol, fine);
}

pub(super) fn append_shin_pine(b: &mut FloraBuilder, bark: f32, fol: f32, fine: bool) {
    append_shin_tree(b, &SHIN_PINE_SPEC, bark, fol, fine);
}

/// Build the normalized tree mesh into `b`.
/// Computes normalization scale `(sx, sz)` from the `fine` mesh bounds so `fine`
/// and `coarse` share exact dimensions (`foot z ≈ 0.0`, `height = 1.0`, `radius ≈ 0.68–0.72`).
fn append_shin_tree(b: &mut FloraBuilder, spec: &TreeSpec, bark: f32, fol: f32, fine: bool) {
    let skeleton = grow(spec);

    // Measure canonical fine bounds so coarse matches the exact same normalized envelope.
    let mut probe = FloraBuilder::default();
    emit_tree_raw(&mut probe, &skeleton, spec, bark, fol, true);
    let mut raw_max_z = 1.0f32;
    let mut raw_max_r = 1.0f32;
    for v in &probe.vertices {
        let p = Vec3::from(v.position);
        raw_max_z = raw_max_z.max(p.z);
        raw_max_r = raw_max_r.max(p.truncate().length());
    }
    let sz = 1.0 / raw_max_z.max(0.1);
    let sx = spec.target_radius / raw_max_r.max(0.1);

    let start_vert = b.vertices.len();
    if fine {
        let idx_offset = start_vert as u32;
        b.vertices.extend(probe.vertices);
        b.indices
            .extend(probe.indices.into_iter().map(|i| i + idx_offset));
    } else {
        emit_tree_raw(b, &skeleton, spec, bark, fol, false);
    }

    // Normalize positions & inversely scale normals to preserve exact unit surface orientation.
    for v in &mut b.vertices[start_vert..] {
        let mut p = Vec3::from(v.position);
        p.x *= sx;
        p.y *= sx;
        p.z = (p.z * sz).clamp(-0.042, 1.02);
        v.position = p.into();

        let n = Vec3::from(v.normal);
        let scaled_n = Vec3::new(n.x / sx, n.y / sx, n.z / sz).normalize_or(Vec3::Z);
        v.normal = scaled_n.into();
    }
}

// ---------------------------------------------------------------------------
// Skeleton growth
// ---------------------------------------------------------------------------

fn grow(spec: &TreeSpec) -> Skeleton {
    let mut rng = Rng::new(spec.seed.wrapping_mul(0x9e37_79b9));
    let mut out = Skeleton::default();
    let h = spec.height;
    let r0 = spec.radius;

    // Slightly wandering multi-segment trunk so trees never read as ruler-straight posts.
    let pieces = 6usize;
    let lean = Vec2::new(rng.signed(), rng.signed()) * 0.016 * h;
    let bow = Vec2::new(rng.signed(), rng.signed()) * 0.010 * h;
    let top_radius = 0.16;
    let trunk_height = match spec.kind {
        TreeKind::Oak => (spec.crown_base + (h - spec.crown_base) * 0.45).min(h * 0.78),
        TreeKind::Pine => h * 0.96,
    };
    let trunk_at = |f: f32| -> Vec3 {
        let side = lean * f + bow * (f * PI).sin();
        Vec3::new(side.x, side.y, trunk_height * f)
    };
    let trunk_radius = |f: f32| -> f32 {
        let flare = 1.0 + 0.35 * (1.0 - (f * 12.0).min(1.0)).powi(2);
        r0 * flare * (1.0 - f * (1.0 - top_radius))
    };

    // Embed foot slightly below z = 0 (-0.02 * h) so trunks anchor cleanly on sloped terrain.
    for i in 0..pieces {
        let (f0, f1) = (i as f32 / pieces as f32, (i + 1) as f32 / pieces as f32);
        let mut a = trunk_at(f0);
        if i == 0 {
            a.z = -0.025 * h;
        }
        out.segments.push(Segment {
            a,
            b: trunk_at(f1),
            radius_a: trunk_radius(f0),
            radius_b: trunk_radius(f1),
            level: 0,
        });
    }

    let mut azimuth = rng.unit() * TAU;
    let from = (spec.crown_base / h.max(0.1)).clamp(0.0, 0.9);
    let wide = spec.crown_radius;

    match spec.kind {
        TreeKind::Oak => {
            // `Species::Broadleaf`: stem forks into 8 spreading limbs reaching out
            // over a rounded dome, each forking once, with lush clumps on tip/fork/elbow.
            let stem_top = trunk_height / h.max(0.1);
            let length = h - spec.crown_base;
            let mid = spec.crown_base + length * 0.42;
            let (below, above) = (length * 0.30, length * 0.50);
            let on_dome = |az: f32, rise: f32| -> Vec3 {
                Vec3::new(
                    az.cos() * rise.cos() * wide * 0.84,
                    az.sin() * rise.cos() * wide * 0.84,
                    mid + rise.sin() * if rise < 0.0 { below } else { above },
                )
            };
            let tall = length * 0.46;
            let limbs = 8usize;
            for i in 0..limbs {
                let t = i as f32 / (limbs - 1) as f32;
                let f = from + (stem_top - from) * t;
                azimuth += GOLDEN_ANGLE + rng.signed() * 0.35;
                let rise = -0.82 + 1.85 * t + rng.signed() * 0.18;
                let start = trunk_at(f);
                let tip = on_dome(azimuth, rise);
                let elbow = start + (tip - start) * 0.5 + Vec3::Z * wide * 0.12;
                let radius = trunk_radius(f) * 0.55;
                out.segments.push(Segment {
                    a: start,
                    b: elbow,
                    radius_a: radius,
                    radius_b: radius * 0.60,
                    level: 1,
                });
                out.segments.push(Segment {
                    a: elbow,
                    b: tip,
                    radius_a: radius * 0.60,
                    radius_b: 0.025,
                    level: 2,
                });
                let fork = on_dome(
                    azimuth + rng.signed() * 0.58,
                    rise + 0.34 + rng.unit() * 0.28,
                );
                out.segments.push(Segment {
                    a: elbow,
                    b: fork,
                    radius_a: radius * 0.42,
                    radius_b: 0.018,
                    level: 2,
                });
                let size = wide * rng.range(0.38, 0.48);
                for (centre, scale) in [(tip, 1.0), (fork, 0.86), (elbow, 0.72)] {
                    out.clumps.push(Clump {
                        center: centre,
                        radius: Vec2::new(size * scale, size * scale * 0.74),
                        bough: None,
                    });
                }
            }
            out.clumps.push(Clump {
                center: Vec3::new(0.0, 0.0, mid + tall * 0.76),
                radius: Vec2::new(wide * 0.52, tall * 0.42),
                bough: None,
            });
        }

        TreeKind::Pine => {
            // `Species::Spruce`: uneven annual whorls of drooping boughs from crown
            // foot to spire tip + between-whorl boughs + exposed dead sticks beneath the skirt.
            let skirt = from;
            let whorls = 9usize;
            let gaps: Vec<f32> = (1..whorls).map(|_| rng.range(0.75, 1.25)).collect();
            let total: f32 = gaps.iter().sum();
            let mut t = 0.0f32;
            for i in 0..whorls {
                let f = skirt + (0.95 - skirt) * t;
                let reach =
                    wide * 0.88 * (1.0 - t).max(0.0).powf(0.80) * rng.range(0.86, 1.08) + 0.28;
                let thick = trunk_radius(f) * 0.34;
                let boughs = if t < 0.60 { 4 } else { 3 };
                let turn = rng.unit() * TAU;
                for k in 0..boughs {
                    let az = turn + (k as f32 + rng.signed() * 0.32) * TAU / boughs as f32;
                    let mut length = reach * rng.range(0.82, 1.10);
                    if rng.unit() < 0.06 {
                        length *= rng.range(0.45, 0.68);
                    }
                    push_spruce_bough(&mut out, &mut rng, trunk_at(f), az, length, thick, t, true);
                }
                let Some(gap) = gaps.get(i) else {
                    break;
                };
                let next = t + gap / total;
                // One smaller between-whorl bough per gap for organic silhouette break-up
                let between = rng.range(t + 0.30 * (next - t), next - 0.25 * (next - t));
                let bf = skirt + (0.95 - skirt) * between;
                let between_az = rng.unit() * TAU;
                let blen = reach * rng.range(0.48, 0.74);
                push_spruce_bough(
                    &mut out,
                    &mut rng,
                    trunk_at(bf),
                    between_az,
                    blen,
                    thick * 0.62,
                    t,
                    false,
                );
                t = next;
            }
            // Dead lower sticks below the green skirt (as on real conifers)
            for _ in 0..4 {
                let f = rng.range(skirt * 0.35, skirt * 0.96);
                azimuth += GOLDEN_ANGLE;
                let start = trunk_at(f);
                let dir =
                    Vec3::new(azimuth.cos(), azimuth.sin(), rng.range(-0.32, -0.04)).normalize();
                out.segments.push(Segment {
                    a: start,
                    b: start + dir * wide * rng.range(0.28, 0.52),
                    radius_a: r0 * 0.16,
                    radius_b: r0 * 0.06,
                    level: 1,
                });
            }
            // Pointed leader spire tuft at the very top
            out.clumps.push(Clump {
                center: trunk_at(1.0) + Vec3::Z * h * 0.015,
                radius: Vec2::new(h * 0.032 + 0.22, h * 0.065),
                bough: None,
            });
        }
    }

    out.segments.extend(grow_roots(spec));
    out
}

#[allow(clippy::too_many_arguments)]
fn push_spruce_bough(
    out: &mut Skeleton,
    rng: &mut Rng,
    start: Vec3,
    azimuth: f32,
    reach: f32,
    thick: f32,
    t: f32,
    is_whorl: bool,
) {
    let outward = Vec3::new(azimuth.cos(), azimuth.sin(), 0.0);
    let sideways = Vec3::new(-azimuth.sin(), azimuth.cos(), 0.0) * rng.signed() * 0.16;
    let droop = (0.28 * (1.0 - t) + 0.05) * rng.range(0.75, 1.25);
    let lift = rng.range(0.03, 0.10);
    let elbow = start + (outward + sideways * 0.5) * reach * 0.60 - Vec3::Z * reach * droop * 0.85;
    let tip = start + (outward + sideways) * reach - Vec3::Z * reach * (droop * 0.85 - lift);
    // Keep woody branch segments on primary lower/mid whorl boughs so looking up shows real wood!
    if is_whorl && t < 0.55 {
        let root = thick.max(0.03);
        let mid = (thick * 0.55).max(0.018);
        out.segments.push(Segment {
            a: start,
            b: elbow,
            radius_a: root,
            radius_b: mid,
            level: 1,
        });
    }
    let size = rng.range(0.88, 1.12);
    out.clumps.push(Clump {
        center: elbow + (tip - elbow) * 0.10 - Vec3::Z * reach * 0.05,
        radius: Vec2::new(reach * 0.54, reach * 0.22 + 0.18) * size,
        bough: Some([start, elbow, tip]),
    });
}

/// Buttress roots emerging from the lower stem
/// and running windingly outward along the ground before dipping beneath soil.
fn grow_roots(spec: &TreeSpec) -> Vec<Segment> {
    let (count, near, far, thick) = match spec.kind {
        TreeKind::Oak => (5usize, 2.8, 4.8, 0.44),
        TreeKind::Pine => (5usize, 3.0, 5.2, 0.40),
    };
    let mut rng = Rng::new(spec.seed.wrapping_mul(0x85eb_ca6b) ^ 0x5bd1_e995);
    let r0 = spec.radius;
    let first = rng.unit() * TAU;
    let mut out = Vec::new();
    let lying = |at: Vec2, radius: f32| (at.extend(radius * 0.26), radius);
    let under = |at: Vec2, radius: f32| (at.extend(-radius * 0.6 - 0.05), radius);

    for n in 0..count {
        let step = TAU / count as f32;
        let mut heading = first + (n as f32 + rng.signed() * 0.28) * step;
        let girth = r0 * thick * rng.range(0.75, 1.12);
        let reach = r0 * rng.range(near, far);
        let way = Vec2::from_angle(heading);

        let high = (
            (way * r0 * 0.35).extend(r0 * rng.range(1.4, 2.3)),
            girth * 0.85,
        );
        let mut at = way * r0 * rng.range(1.5, 1.9);
        let mut last = lying(at, girth);
        out.push(Segment {
            a: high.0,
            b: last.0,
            radius_a: high.1,
            radius_b: last.1,
            level: Segment::ROOT,
        });

        const RUN: usize = 2;
        for k in 0..RUN {
            heading += rng.signed() * 0.55;
            at += Vec2::from_angle(heading) * (reach / RUN as f32) * rng.range(0.75, 1.25);
            let radius = girth * [0.58, 0.20][k];
            let next = if k + 1 == RUN {
                under(at, radius)
            } else {
                lying(at, radius)
            };
            out.push(Segment {
                a: last.0,
                b: next.0,
                radius_a: last.1,
                radius_b: next.1,
                level: Segment::ROOT,
            });
            last = next;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Wood & Crown mesh synthesis
// ---------------------------------------------------------------------------

fn square_to(axis: Vec3) -> (Vec3, Vec3) {
    let helper = if axis.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let side = axis.cross(helper).normalize();
    (side, axis.cross(side))
}

fn emit_tree_raw(
    b: &mut FloraBuilder,
    skeleton: &Skeleton,
    spec: &TreeSpec,
    bark: f32,
    fol: f32,
    fine: bool,
) {
    let h = spec.height.max(1.0);
    let trunk_end = skeleton.segments.partition_point(|s| s.level == 0);
    let stem = &skeleton.segments[..trunk_end];
    let avg_r = stem.iter().map(|s| s.radius_a).sum::<f32>() / trunk_end.max(1) as f32;
    let rounds = |r: f32| (r * TAU / 1.2).round().max(1.0);
    let stem_girth = rounds(avg_r);

    // 1. Trunk, limbs, and (on fine LOD) buttress roots
    if fine {
        for seg in &skeleton.segments {
            let sides: u32 = match seg.level {
                0 => 8,
                1 => 5,
                2 => 4,
                _ => 5, // roots
            };
            let girth = if seg.level == 0 {
                stem_girth
            } else {
                rounds(seg.radius_a)
            };
            let sway_a = if seg.is_root() {
                0.0
            } else {
                ((seg.a.z / h).clamp(0.0, 1.0)).powf(1.4) * 0.24
            };
            let sway_b = if seg.is_root() {
                0.0
            } else {
                ((seg.b.z / h).clamp(0.0, 1.0)).powf(1.4) * 0.28
            };
            push_bark_segment(
                b,
                seg.a,
                seg.b,
                seg.radius_a,
                seg.radius_b,
                sides,
                girth,
                bark,
                sway_a,
                sway_b,
            );
        }
    } else {
        // Coarse LOD: 3-piece tapered trunk + (for Oak) 3-sided tapered primary limbs
        for idx in (0..trunk_end).step_by(2) {
            let first = stem[idx];
            let last = stem[(idx + 1).min(trunk_end - 1)];
            let sway_a = ((first.a.z / h).clamp(0.0, 1.0)).powf(1.4) * 0.22;
            let sway_b = ((last.b.z / h).clamp(0.0, 1.0)).powf(1.4) * 0.24;
            push_bark_segment(
                b,
                first.a,
                last.b,
                first.radius_a,
                last.radius_b,
                5,
                stem_girth,
                bark,
                sway_a,
                sway_b,
            );
        }
        if spec.kind == TreeKind::Oak {
            for seg in skeleton.segments.iter().filter(|s| s.level == 1) {
                let sway_a = ((seg.a.z / h).clamp(0.0, 1.0)).powf(1.4) * 0.22;
                let sway_b = ((seg.b.z / h).clamp(0.0, 1.0)).powf(1.4) * 0.26;
                push_tapered_limb_cone(
                    b,
                    seg.a,
                    seg.b,
                    (seg.radius_a * 1.25).max(0.08),
                    3,
                    bark,
                    sway_a,
                    sway_b,
                );
            }
        }
    }

    // 2. Foliage crown
    let clumps = &skeleton.clumps;
    let mut bottom = f32::INFINITY;
    let mut top = f32::NEG_INFINITY;
    let mut width = 0.0f32;
    for c in clumps {
        bottom = bottom.min(c.center.z - c.radius.y);
        top = top.max(c.center.z + c.radius.y);
        width = width.max(c.center.truncate().length() + c.radius.x);
    }
    let crown_h = (top - bottom).max(0.5);
    let crown_w = width.max(0.1);
    let height_at = |p: Vec3| ((p.z - bottom) / crown_h).clamp(0.0, 1.0);

    let crown_normal = |p: Vec3, heart: Vec3| -> Vec3 {
        let local = (p - heart).normalize_or_zero();
        let outward = p.with_z(0.0) / crown_w;
        let hf = height_at(p);
        (local * 0.63 + outward + Vec3::Z * (0.18 + 0.46 * hf)).normalize_or(Vec3::Z)
    };

    for (i, c) in clumps.iter().enumerate() {
        let mut rng = Rng::new(
            c.center.z.to_bits()
                ^ (i as u32 + 1).wrapping_mul(0x9e37_79b9)
                ^ c.radius.x.to_bits().rotate_left(11),
        );

        match spec.kind {
            TreeKind::Oak => {
                // `crown::sprays` for Broadleaf: 3 cards per clump on fine (2 main + 1 fill),
                // 2 wider cards per clump on coarse so silhouette & aerial density stay full.
                let r = c.radius * 1.31 * if fine { 1.08 } else { 1.22 };
                let dir = c
                    .center
                    .truncate()
                    .normalize_or(Vec2::from_angle(rng.unit() * TAU));
                let turn = dir.to_angle() + rng.signed() * 0.64;
                let card_count = if fine { 3usize } else { 2usize };
                for ci in 0..card_count {
                    let extra = ci >= 2;
                    let angle = turn + ci as f32 * 2.24 + rng.signed() * 0.26;
                    let out = Vec2::from_angle(angle).extend(0.0);
                    let across = out.cross(Vec3::Z);
                    let (scale, offset) = if extra { (0.64, 0.34) } else { (1.0, 0.22) };
                    let spread = r.x * scale * rng.range(0.94, 1.16);
                    let rise = r.y * scale * rng.range(0.90, 1.14);
                    let lean = rng.range(-0.80, 0.88);
                    let tilt = rng.signed() * 0.54;
                    let center =
                        c.center + out * (r.x * offset) + Vec3::Z * r.y * (0.22 * rng.signed());
                    let side = (across + Vec3::Z * tilt) * spread;
                    let side_vec = if rng.unit() < 0.5 { -side } else { side };
                    let up_vec = (Vec3::Z + out * lean - across * tilt).normalize() * rise;
                    let corners = [
                        center - side_vec - up_vec,
                        center + side_vec - up_vec,
                        center + side_vec + up_vec,
                        center - side_vec + up_vec,
                    ];
                    let normals = corners.map(|p| crown_normal(p, c.center));
                    let sways = corners.map(|p| (0.24 + 0.68 * height_at(p)).clamp(0.0, 1.0));
                    push_oriented_card(
                        b,
                        corners,
                        normals,
                        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                        sways,
                        fol,
                    );
                }
            }

            TreeKind::Pine => {
                // `crown::spruce`: leader spire uses 2 vertical crossed cards;
                // drooping boughs use bent 2-quad drape + roof ribbons (fine) or 1 wide wing card (coarse).
                let Some([start, bend, tip]) = c.bough else {
                    let turn = rng.unit() * TAU;
                    for ci in 0..2 {
                        let out = Vec2::from_angle(turn + ci as f32 * FRAC_PI_2).extend(0.0);
                        let across = Vec3::Z * c.radius.y;
                        let up = out * c.radius.x;
                        let corners = [
                            c.center - across - up,
                            c.center + across - up,
                            c.center + across + up,
                            c.center - across + up,
                        ];
                        let normals = corners.map(|p| crown_normal(p, c.center));
                        let sways = [0.72, 0.94, 0.94, 0.72];
                        push_oriented_card(
                            b,
                            corners,
                            normals,
                            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                            sways,
                            fol,
                        );
                    }
                    continue;
                };

                let side = (tip - start).cross(Vec3::Z).normalize_or(Vec3::Y);
                let out = Vec3::Z.cross(side);
                let hf = height_at(c.center);
                let end = tip + (tip - bend) * 0.30 + out * (0.10 + 0.16 * hf);
                let wide = (c.radius.x * 0.84 + 0.14) * rng.range(0.76, 1.02);
                let fall = (c.radius.y * 0.98 + 0.44) * rng.range(0.82, 1.15);
                let roll = rng.signed() * 0.56;
                let drape = (Vec3::Z + side * roll - out * (0.22 + hf * 0.22)) * fall;
                let roof = (side + Vec3::Z * roll) * wide;
                let heart = c.center - Vec3::Z * fall * 0.50;

                if !fine {
                    // `detail == 2` wide banked conifer bough card
                    let wing = roof * 1.15 + drape * 0.78;
                    let mid =
                        start.lerp(end, 0.5) + Vec3::Z * (bend.z - start.lerp(end, 0.6).z) * 0.55;
                    let center = mid - wing * 0.30;
                    let across = (end - start) * 0.48;
                    let corners = [
                        center - across - wing,
                        center + across - wing,
                        center + across + wing,
                        center - across + wing,
                    ];
                    let normals = corners.map(|p| crown_normal(p, heart));
                    let sways = [0.18, 0.85, 0.85, 0.18];
                    push_oriented_card(
                        b,
                        corners,
                        normals,
                        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                        sways,
                        fol,
                    );
                    continue;
                }

                // `detail == 0`: bent 2-segment hanging drape curtain + banked needle roof!
                let drape = drape + side * (0.58 * wide).copysign(roll);
                let roof = if rng.unit() < 0.5 { -roof } else { roof } + Vec3::Z * wide * 0.32;
                let a = bend.distance(start);
                let u_mid = a / (a + end.distance(bend)).max(0.001);

                for wing in [drape, roof] {
                    let cols = [
                        (start, 0.0f32, 0.68f32),
                        (bend, u_mid, 1.07f32),
                        (end, 1.0f32, 0.64f32),
                    ];
                    let base = b.vertices.len() as u32;
                    let mut n_sum = Vec3::ZERO;
                    for &(p, u, scale) in &cols {
                        let p_lo = p - wing * (1.34 * scale);
                        let p_hi = p + wing * (0.66 * scale);
                        let n_lo = crown_normal(p_lo, heart);
                        let n_hi = crown_normal(p_hi, heart);
                        n_sum += n_lo + n_hi;
                        let sway = (0.14 + u * 0.78).clamp(0.0, 1.0);
                        b.vertices.push(FloraVertex {
                            position: p_lo.into(),
                            normal: n_lo.into(),
                            uv: [u, 1.0],
                            layer_and_sway: [fol, sway],
                        });
                        b.vertices.push(FloraVertex {
                            position: p_hi.into(),
                            normal: n_hi.into(),
                            uv: [u, 0.0],
                            layer_and_sway: [fol, sway],
                        });
                    }
                    // Orient geometric front face toward the outward/upward crown normal
                    let p0 = Vec3::from(b.vertices[base as usize].position);
                    let p1 = Vec3::from(b.vertices[base as usize + 2].position);
                    let p2 = Vec3::from(b.vertices[base as usize + 3].position);
                    let flip = (p1 - p0).cross(p2 - p0).dot(n_sum) < 0.0;
                    for seg_base in [base, base + 2] {
                        if flip {
                            b.indices.extend([
                                seg_base,
                                seg_base + 3,
                                seg_base + 2,
                                seg_base,
                                seg_base + 1,
                                seg_base + 3,
                            ]);
                        } else {
                            b.indices.extend([
                                seg_base,
                                seg_base + 2,
                                seg_base + 3,
                                seg_base,
                                seg_base + 3,
                                seg_base + 1,
                            ]);
                        }
                    }
                }
            }
        }
    }
}

/// Push a continuous bark-textured tapered wood tube segment with matching UV tiling.
#[allow(clippy::too_many_arguments)]
fn push_bark_segment(
    b: &mut FloraBuilder,
    a: Vec3,
    end: Vec3,
    ra: f32,
    rb: f32,
    sides: u32,
    girth: f32,
    layer: f32,
    sway_a: f32,
    sway_b: f32,
) {
    let diff = end - a;
    let len = diff.length();
    if len < 1e-4 {
        return;
    }
    let axis = diff / len;
    let (side, other) = square_to(axis);
    let from = b.indices.len();
    let base = b.vertices.len() as u32;
    let v0 = a.z / 2.4;
    let v1 = (a.z + len) / 2.4;

    for i in 0..=sides {
        let frac = i as f32 / sides as f32;
        let ang = frac * TAU;
        let out = side * ang.cos() + other * ang.sin();
        let u = frac * girth;
        b.vertices.push(FloraVertex {
            position: (a + out * ra).into(),
            normal: out.normalize_or(Vec3::Z).into(),
            uv: [u, v0],
            layer_and_sway: [layer, sway_a.clamp(0.0, 1.0)],
        });
        b.vertices.push(FloraVertex {
            position: (end + out * rb).into(),
            normal: out.normalize_or(Vec3::Z).into(),
            uv: [u, v1],
            layer_and_sway: [layer, sway_b.clamp(0.0, 1.0)],
        });
    }
    for i in 0..sides {
        let i0 = base + i * 2;
        let i1 = i0 + 1;
        let i2 = i0 + 2;
        let i3 = i0 + 3;
        b.indices.extend([i0, i2, i3, i0, i3, i1]);
    }
    b.fix_winding(from);
}

/// `detail == 1` tapered 3-sided limb cone (saves triangles while preserving limb silhouette).
#[allow(clippy::too_many_arguments)]
fn push_tapered_limb_cone(
    b: &mut FloraBuilder,
    a: Vec3,
    end: Vec3,
    ra: f32,
    sides: u32,
    layer: f32,
    sway_a: f32,
    sway_b: f32,
) {
    let diff = end - a;
    let len = diff.length();
    if len < 1e-4 {
        return;
    }
    let axis = diff / len;
    let (side, other) = square_to(axis);
    let from = b.indices.len();
    let base = b.vertices.len() as u32;
    let v0 = a.z / 2.4;
    let v1 = (a.z + len) / 2.4;
    for i in 0..=sides {
        let frac = i as f32 / sides as f32;
        let ang = frac * TAU;
        let out = side * ang.cos() + other * ang.sin();
        b.vertices.push(FloraVertex {
            position: (a + out * ra).into(),
            normal: out.normalize_or(Vec3::Z).into(),
            uv: [frac, v0],
            layer_and_sway: [layer, sway_a.clamp(0.0, 1.0)],
        });
    }
    let tip = b.vertices.len() as u32;
    b.vertices.push(FloraVertex {
        position: end.into(),
        normal: axis.into(),
        uv: [0.5, v1],
        layer_and_sway: [layer, sway_b.clamp(0.0, 1.0)],
    });
    for i in 0..sides {
        b.indices.extend([base + i, base + i + 1, tip]);
    }
    b.fix_winding(from);
}

/// Push a double-sided foliage card whose front-facing winding aligns with its volumetric crown normal,
/// so `flora.wgsl`'s backface normal flip never darkens the outward/sunlit side of a canopy card.
fn push_oriented_card(
    b: &mut FloraBuilder,
    corners: [Vec3; 4],
    normals: [Vec3; 4],
    uvs: [[f32; 2]; 4],
    sways: [f32; 4],
    layer: f32,
) {
    let base = b.vertices.len() as u32;
    let mut n_sum = Vec3::ZERO;
    for i in 0..4 {
        let n = normals[i].normalize_or(Vec3::Z);
        n_sum += n;
        b.vertices.push(FloraVertex {
            position: corners[i].into(),
            normal: n.into(),
            uv: uvs[i],
            layer_and_sway: [layer, sways[i].clamp(0.0, 1.0)],
        });
    }
    let geom = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
    if geom.dot(n_sum) < 0.0 {
        b.indices
            .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    } else {
        b.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}
