//! The tarnback, see `roshar_figure::tarnback`. Measures are for one of size 1, in the frames of its joints: `x`
//! forward, `y` left, `z` up. Legs point along `-z` and bend on `y`.

use std::f32::consts::TAU;

use glam::{Quat, Vec2, Vec3, vec3};
use roshar_figure::tarnback::{HEAD, LEGS, LOWER, Part, SOLE, UPPER, leg};

use super::beasts::{blob, both, cone, egg, layer, slab};
use super::people::slot;
use super::sculpt::{Blob, Form, Layer, Stuff};

/// Pieces that one may have.
pub mod growth {
    pub const REEDS: u8 = 1;
    pub const FANS: u8 = 2;
    pub const BUSHES: u8 = 3;
    pub const MOSS: u8 = 4;
}

/// Half length and breadth of the shell.
const LONG: f32 = 3.6;
const WIDE: f32 = 3.1;
/// Height of the water over the middle of the shell.
const WATER: f32 = 0.34;

fn on(part: Part, blend: f32, form: Form) -> Blob {
    blob(part as usize, blend, form)
}

/// A place on the rim, `turn` around it from the front, `out` of its half length and breadth.
fn rim(turn: f32, out: f32, z: f32) -> Vec3 {
    vec3(turn.cos() * LONG * out, turn.sin() * WIDE * out, z)
}

fn even(k: usize, n: usize) -> f32 {
    k as f32 / n as f32 * TAU
}

/// Irregular, but always the same.
fn wild(k: usize, n: f32) -> f32 {
    ((k as f32 + 1.0) * n).sin()
}

fn shell() -> Vec<Layer> {
    let hull = |grown: f32| {
        egg(
            vec3(0.0, 0.0, -0.22),
            vec3(LONG, WIDE, 1.25) + grown,
            Quat::IDENTITY,
        )
    };
    let bowl = |grown: f32| {
        on(
            Part::Shell,
            0.10,
            egg(
                vec3(0.05, 0.0, 1.50),
                vec3(3.30, 2.80, 1.48) + grown,
                Quat::IDENTITY,
            ),
        )
    };
    let flat = on(
        Part::Shell,
        0.25,
        Form::Beyond {
            c: Vec3::NEG_Z * 0.62,
            n: Vec3::NEG_Z,
        },
    );
    // Ribs under it, from the middle to the rim.
    let mut under = vec![on(Part::Shell, 0.0, hull(0.0))];
    for k in 0..22 {
        let a = even(k, 22) + 0.03 * wild(k, 5.1);
        under.push(on(
            Part::Shell,
            0.16,
            cone(rim(a, 0.55, -0.92), rim(a, 0.97, -0.24), 0.16, 0.11),
        ));
    }
    let mut under = layer(Stuff::Shell, slot::COAT, 0, 0.106, under);
    under.cuts = vec![bowl(0.0), flat];

    // Plates that lap over the rim, no two alike.
    let mut plates = Vec::new();
    for k in 0..19 {
        let a = even(k, 19) + 0.05 * wild(k, 3.7);
        let size = 1.0 + 0.16 * wild(k, 7.3);
        let turn = Quat::from_rotation_z((a.sin() * LONG).atan2(a.cos() * WIDE))
            * Quat::from_rotation_y(0.38 + 0.08 * wild(k, 2.9));
        plates.push(on(
            Part::Shell,
            0.03,
            egg(
                rim(a, 0.90, 0.14 + 0.05 * wild(k, 4.4)),
                vec3(0.86, 0.66, 0.15) * size,
                turn,
            ),
        ));
        plates.push(on(
            Part::Shell,
            0.06,
            egg(rim(a, 1.04, 0.05), vec3(0.30, 0.10, 0.15) * size, turn),
        ));
    }
    let mut plates = layer(Stuff::Shell, slot::TRIM, 0, 0.078, plates);
    plates.cuts = vec![bowl(-0.10)];

    let mut water = layer(
        Stuff::Eye,
        slot::WHITE,
        0,
        0.142,
        vec![on(
            Part::Shell,
            0.0,
            slab(
                vec3(0.05, 0.0, WATER - 0.08),
                vec3(2.12, 1.80, 0.08),
                Quat::IDENTITY,
                0.0,
            ),
        )],
    );
    // Round like the bowl.
    water.cuts = vec![Blob {
        outside: true,
        ..on(
            Part::Shell,
            0.0,
            egg(
                vec3(0.05, 0.0, 1.50),
                vec3(3.34, 2.84, 1.50),
                Quat::IDENTITY,
            ),
        )
    }];
    vec![under, plates, water]
}

fn hide() -> Vec<Layer> {
    let mut hide = vec![
        on(
            Part::Shell,
            0.3,
            egg(
                vec3(-0.1, 0.0, -0.68),
                vec3(2.45, 1.75, 0.72),
                Quat::IDENTITY,
            ),
        ),
        on(
            Part::Shell,
            0.3,
            cone(vec3(1.2, 0.0, -0.70), vec3(2.35, 0.0, -0.55), 0.55, 0.36),
        ),
        on(Part::Neck, 0.18, cone(Vec3::ZERO, HEAD, 0.37, 0.25)),
        on(
            Part::Head,
            0.15,
            egg(vec3(0.12, 0.0, 0.0), vec3(0.52, 0.34, 0.27), Quat::IDENTITY),
        ),
        on(
            Part::Head,
            0.10,
            cone(vec3(0.35, 0.0, -0.05), vec3(0.62, 0.0, -0.24), 0.20, 0.10),
        ),
    ];
    for k in 0..LEGS {
        let [upper, lower] = leg(k);
        let end = Vec3::NEG_Z * UPPER;
        hide.extend([
            blob(upper, 0.22, cone(Vec3::Z * 0.25, end, 0.36, 0.17)),
            // Folds of skin where it comes out over the shell.
            blob(
                upper,
                0.12,
                egg(vec3(0.0, 0.0, -1.0), vec3(0.47, 0.47, 0.26), Quat::IDENTITY),
            ),
            blob(
                upper,
                0.10,
                egg(
                    vec3(0.0, 0.0, -1.38),
                    vec3(0.40, 0.40, 0.18),
                    Quat::IDENTITY,
                ),
            ),
            // Muscle over the first third.
            blob(
                upper,
                0.25,
                egg(
                    vec3(0.0, 0.0, -0.75),
                    vec3(0.32, 0.30, 0.85),
                    Quat::IDENTITY,
                ),
            ),
            blob(lower, 0.05, cone(Vec3::ZERO, Vec3::NEG_Z * 1.4, 0.16, 0.11)),
        ]);
    }
    let hide = layer(Stuff::Skin, slot::SKIN, 0, 0.101, hide);

    let mut horn = Vec::new();
    for k in 0..LEGS {
        let [upper, lower] = leg(k);
        // A cap over the knee, then rings down to the foot, each narrower than the last.
        horn.push(blob(
            lower,
            0.06,
            egg(
                vec3(0.0, 0.0, -0.02),
                vec3(0.25, 0.22, 0.34),
                Quat::IDENTITY,
            ),
        ));
        horn.push(blob(
            upper,
            0.05,
            cone(
                vec3(0.0, 0.0, 0.55 - UPPER),
                vec3(0.0, 0.0, 0.10 - UPPER),
                0.17,
                0.22,
            ),
        ));
        const RINGS: usize = 6;
        for r in 0..RINGS {
            let t = |r: usize| 0.62 + (LOWER - 0.70) * r as f32 / RINGS as f32;
            let wide = 0.195 - 0.010 * r as f32;
            horn.push(blob(
                lower,
                0.012,
                cone(
                    Vec3::NEG_Z * t(r),
                    Vec3::NEG_Z * (t(r + 1) - 0.02),
                    wide * 0.60,
                    wide,
                ),
            ));
        }
        // Three toes.
        let foot = Vec3::NEG_Z * (LOWER - 0.12);
        for toe in 0..3 {
            let a = even(toe, 3);
            let out = vec3(a.cos() * 0.42, a.sin() * 0.42, SOLE - 0.06);
            horn.push(blob(
                lower,
                0.05,
                cone(foot, foot + out - Vec3::Z * 0.14, 0.12, 0.05),
            ));
        }
    }
    // The rings break up in the coarse meshes, so the shins go on inside them.
    let shins = (0..LEGS).map(|k| {
        let end = Vec3::NEG_Z * (LOWER - 0.1);
        blob(leg(k)[1], 0.0, cone(Vec3::NEG_Z, end, 0.115, 0.095))
    });
    let mut shins = layer(Stuff::Shell, slot::SHOES, 0, 0.05, shins.collect());
    shins.rods = true;
    // A plate over the head that goes out into a crest, and a beak.
    horn.extend([
        on(
            Part::Head,
            0.08,
            egg(
                vec3(-0.02, 0.0, 0.14),
                vec3(0.60, 0.38, 0.19),
                Quat::from_rotation_y(0.22),
            ),
        ),
        on(
            Part::Head,
            0.08,
            cone(vec3(-0.25, 0.0, 0.24), vec3(-0.80, 0.0, 0.52), 0.12, 0.03),
        ),
        on(
            Part::Head,
            0.04,
            cone(vec3(0.60, 0.0, -0.20), vec3(0.74, 0.0, -0.44), 0.11, 0.03),
        ),
    ]);
    for k in 0..5 {
        let a = (k as f32 - 2.0) * 0.42;
        let turn = Quat::from_rotation_z(a) * Quat::from_rotation_y(-0.12);
        let long = 0.95 - 0.10 * (k as f32 - 2.0).abs();
        horn.push(on(
            Part::Tail,
            0.03,
            egg(turn * vec3(-0.65, 0.0, 0.0), vec3(long, 0.20, 0.07), turn),
        ));
    }
    let horn = layer(Stuff::Shell, slot::SHOES, 0, 0.064, horn);

    // Two eyes on each side, the smaller one behind.
    let mut eyes = both(
        Part::Head as usize,
        0.0,
        egg(vec3(0.34, 0.265, 0.03), Vec3::splat(0.072), Quat::IDENTITY),
    )
    .to_vec();
    eyes.extend(both(
        Part::Head as usize,
        0.0,
        egg(vec3(0.12, 0.325, 0.01), Vec3::splat(0.050), Quat::IDENTITY),
    ));
    let mut eyes = layer(Stuff::Eye, slot::IRIS, 0, 0.016, eyes);
    eyes.until = 2;

    // They hang down to the ground, and fringes comb it.
    let mut combs = Vec::new();
    for (part, side) in [(Part::CombL, 1.0f32), (Part::CombR, -1.0)] {
        let at = |t: f32| vec3(0.55 * (t * 2.6).sin(), side * 0.10 * t, -2.95 * t);
        const PIECES: usize = 7;
        for k in 0..PIECES {
            let [a, b] = [k, k + 1].map(|k| k as f32 / PIECES as f32);
            combs.push(on(
                part,
                0.02,
                cone(at(a), at(b), 0.085 - 0.055 * a, 0.085 - 0.055 * b),
            ));
        }
        for k in 0..7 {
            let from = at(0.72 + 0.045 * k as f32);
            let out = vec3(-0.30 + 0.03 * k as f32, side * 0.06, -0.26);
            combs.push(on(part, 0.0, cone(from, from + out, 0.022, 0.010)));
        }
    }
    let mut combs = layer(Stuff::Skin, slot::LIPS, 0, 0.026, combs);
    combs.rods = true;
    vec![hide, horn, shins, eyes, combs]
}

/// What has taken root on its back.
fn garden() -> Vec<Layer> {
    // An island of earth at the back, moss along the rim, and a beard of it below.
    let mut moss = vec![on(
        Part::Shell,
        0.2,
        egg(
            vec3(-1.75, 0.25, 0.30),
            vec3(0.95, 1.15, 0.34),
            Quat::IDENTITY,
        ),
    )];
    for k in 0..15 {
        let a = 2.0 + 2.6 * k as f32 / 14.0 + 0.1 * wild(k, 6.1);
        moss.push(on(
            Part::Shell,
            0.10,
            egg(
                rim(a, 0.80 + 0.06 * wild(k, 2.3), 0.40),
                vec3(0.36, 0.30, 0.13) * (1.0 + 0.3 * wild(k, 4.9)),
                Quat::from_rotation_z(a),
            ),
        ));
    }
    // It hangs in tufts, some long and most short.
    for k in 0..38 {
        let a = 1.0 + 4.4 * k as f32 / 37.0 + 0.09 * wild(k, 8.3);
        let top = rim(a, 0.98 + 0.03 * wild(k, 5.9), 0.0);
        let long = 0.35 + 1.25 * wild(k, 3.3).powi(4);
        let swung = vec3(0.10 * wild(k, 6.7), 0.10 * wild(k, 9.1), -long * 0.55);
        let end = vec3(0.16 * wild(k, 2.7), 0.16 * wild(k, 7.9), -long);
        moss.push(on(Part::Shell, 0.10, cone(top, top + swung, 0.13, 0.065)));
        moss.push(on(
            Part::Shell,
            0.05,
            cone(top + swung, top + end, 0.065, 0.015),
        ));
    }
    let moss = layer(Stuff::Hair, slot::HAIR, growth::MOSS, 0.078, moss);

    let mut stems = Vec::new();
    let mut leaves = Vec::new();
    for (k, (x, y, high)) in [(-1.9, 0.55, 1.9), (-1.55, -0.45, 1.3), (-2.25, -0.15, 1.05)]
        .into_iter()
        .enumerate()
    {
        let foot = vec3(x, y, 0.45);
        let bend = foot + vec3(-0.12, 0.10 * wild(k, 2.0), high * 0.55);
        let top = foot + vec3(-0.34, 0.16 * wild(k, 3.0), high);
        stems.push(on(Part::Shell, 0.03, cone(foot, bend, 0.085, 0.060)));
        stems.push(on(Part::Shell, 0.03, cone(bend, top, 0.060, 0.035)));
        // Flat crowns, one over the other.
        for (tier, size) in [(1.0f32, 0.62f32), (0.74, 0.80)] {
            for leaf in 0..5 {
                let a = even(leaf, 5) + wild(k, 5.0) + tier * 3.0;
                let d = Vec2::from_angle(a) * 0.42 * size;
                let c = foot.lerp(top, tier) + d.extend(0.04 * wild(leaf + k, 7.0));
                leaves.push(on(
                    Part::Shell,
                    0.05,
                    egg(c, vec3(0.44, 0.30, 0.11) * size, Quat::from_rotation_z(a)),
                ));
            }
        }
    }
    let stems = Layer {
        rods: true,
        ..layer(Stuff::Wood, slot::LEATHER, growth::BUSHES, 0.02, stems)
    };
    let leaves = layer(Stuff::Hair, slot::SHIRT, growth::BUSHES, 0.071, leaves);

    // Reeds that stand in the water.
    let mut reeds = Vec::new();
    for k in 0..34 {
        let a = 3.6 + 1.7 * k as f32 / 33.0 + 0.2 * wild(k, 9.7);
        let foot = rim(a, 0.52 + 0.10 * wild(k, 3.1), 0.15);
        let lean = vec3(
            0.22 * wild(k, 5.7),
            0.22 * wild(k, 6.9),
            0.75 + 0.35 * wild(k, 2.2),
        );
        reeds.push(on(Part::Shell, 0.0, cone(foot, foot + lean, 0.020, 0.012)));
    }
    let reeds = Layer {
        rods: true,
        ..layer(Stuff::Hair, slot::TROUSERS, growth::REEDS, 0.02, reeds)
    };

    // Shelves that grow outwards from the rim.
    let mut fans = Vec::new();
    for k in 0..9 {
        let a = 0.75 + 1.55 * k as f32 / 8.0 + 0.10 * wild(k, 4.3);
        let size = 0.75 + 0.30 * wild(k, 6.6);
        let turn = Quat::from_rotation_z(a) * Quat::from_rotation_y(-0.55 + 0.2 * wild(k, 3.9));
        for (step, small) in [(0.0f32, 1.0f32), (0.15, 0.72)] {
            fans.push(on(
                Part::Shell,
                0.02,
                egg(
                    rim(a, 0.90, 0.42 + step) + turn * Vec3::X * 0.2,
                    vec3(0.42, 0.50, 0.09) * size * small,
                    turn,
                ),
            ));
        }
    }
    let fans = layer(Stuff::Shell, slot::METAL, growth::FANS, 0.06, fans);
    vec![moss, stems, leaves, reeds, fans]
}

pub fn tarnback() -> Vec<Layer> {
    let mut all = shell();
    all.extend(hide());
    all.extend(garden());
    all
}
