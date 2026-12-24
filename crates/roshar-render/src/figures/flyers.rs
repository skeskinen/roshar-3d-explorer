//! The sheetwing, see `roshar_figure::sheetwing`. Measures are for one of size 1, in the frames of its joints: `x`
//! forward, `y` left, `z` up.

use glam::{Quat, Vec3, vec3};
use roshar_figure::sheetwing::{BODY, TAIL, TAIL_PART, WINGS};

use super::beasts::{blob, cone, egg, layer, slab};
use super::people::slot;
use super::sculpt::{Blob, Layer, Stuff};

/// Middle, half axes and turn of each part of a left wing.
const SAILS: [(Vec3, Vec3, f32); 3] = [
    (vec3(-0.10, 0.22, 0.0), vec3(0.60, 0.46, 0.060), -0.15),
    (vec3(-0.12, 0.22, 0.0), vec3(0.42, 0.44, 0.048), -0.22),
    (vec3(-0.13, 0.30, 0.0), vec3(0.20, 0.56, 0.036), 0.30),
];

/// The same on both wings: `form` gets the part and 1 for left or -1.
fn wings(blend: f32, form: impl Fn(usize, f32) -> super::sculpt::Form) -> Vec<Blob> {
    let mut all = Vec::new();
    for (side, wing) in WINGS.iter().enumerate() {
        for (k, joint) in wing.iter().enumerate() {
            all.push(blob(*joint, blend, form(k, [1.0, -1.0][side])));
        }
    }
    all
}

fn sail(k: usize, side: f32, low: f32, grown: Vec3) -> super::sculpt::Form {
    let (c, r, turn) = SAILS[k];
    egg(
        vec3(c.x, c.y * side, c.z - low),
        r * grown,
        Quat::from_rotation_z(turn * side),
    )
}

pub fn sheetwing() -> Vec<Layer> {
    let mut back = wings(0.10, |k, side| sail(k, side, 0.0, Vec3::ONE));
    back.push(blob(
        BODY,
        0.10,
        egg(
            vec3(-0.10, 0.0, 0.0),
            vec3(0.72, 0.20, 0.12),
            Quat::IDENTITY,
        ),
    ));
    back.push(blob(
        TAIL[0],
        0.10,
        cone(Vec3::X * 0.12, Vec3::NEG_X * 0.30, 0.09, 0.05),
    ));
    // A finger along the front of each part keeps the edge clean, and one goes through to the hind edge.
    const FRONT: [[Vec3; 2]; 3] = [
        [vec3(0.44, -0.02, 0.0), vec3(0.24, 0.50, 0.0)],
        [vec3(0.29, 0.0, 0.0), vec3(0.03, 0.50, 0.0)],
        [vec3(0.15, 0.0, 0.0), vec3(-0.34, 0.86, 0.0)],
    ];
    const HIND: [[Vec3; 2]; 3] = [
        [vec3(-0.66, 0.0, 0.0), vec3(-0.56, 0.50, 0.0)],
        [vec3(-0.51, 0.0, 0.0), vec3(-0.44, 0.50, 0.0)],
        [vec3(-0.32, 0.0, 0.0), vec3(-0.34, 0.86, 0.0)],
    ];
    for (k, line) in FRONT.iter().chain(&HIND).enumerate() {
        let thick = [0.042, 0.034, 0.026, 0.024, 0.022, 0.020][k];
        let less = [0.034, 0.026, 0.014, 0.022, 0.020, 0.014][k];
        for (side, wing) in WINGS.iter().enumerate() {
            let [a, b] = line.map(|p| p * vec3(1.0, [1.0, -1.0][side], 1.0));
            back.push(blob(wing[k % 3], 0.07, cone(a, b, thick, less)));
        }
    }
    let back = layer(Stuff::Skin, slot::COAT, 0, 0.022, back);

    // Pale below.
    let mut belly = wings(0.08, |k, side| sail(k, side, 0.022, vec3(0.88, 0.93, 0.80)));
    belly.push(blob(
        BODY,
        0.08,
        egg(
            vec3(-0.08, 0.0, -0.03),
            vec3(0.64, 0.17, 0.115),
            Quat::IDENTITY,
        ),
    ));
    let belly = layer(Stuff::Skin, slot::SKIN, 0, 0.032, belly);

    // Bars over the wings, two short lobes that steer the wind over the eyes, and the end of the tail.
    let mut bars = wings(0.0, |k, side| {
        let (c, r, turn) = SAILS[k];
        egg(
            vec3(c.x - 0.10 * r.x, c.y * side, 0.034 - 0.006 * k as f32),
            vec3(r.x * 0.24, r.y * 0.86, r.z * 0.92),
            Quat::from_rotation_z((turn + 0.25) * side),
        )
    });
    for side in [1.0f32, -1.0] {
        bars.push(blob(
            BODY,
            0.02,
            egg(
                vec3(0.60, 0.15 * side, 0.02),
                vec3(0.20, 0.050, 0.035),
                Quat::from_rotation_z(0.35 * side),
            ),
        ));
        bars.push(blob(
            TAIL[4],
            0.02,
            egg(
                vec3(-0.34, 0.08 * side, 0.0),
                vec3(0.22, 0.060, 0.020),
                Quat::from_rotation_z(-0.45 * side),
            ),
        ));
    }
    let bars = layer(Stuff::Skin, slot::TRIM, 0, 0.026, bars);

    let mut eyes = Vec::new();
    for side in [1.0f32, -1.0] {
        let c = vec3(0.44, 0.125 * side, 0.035);
        eyes.push(blob(BODY, 0.0, egg(c, Vec3::splat(0.028), Quat::IDENTITY)));
    }
    let mut eyes = layer(Stuff::Eye, slot::IRIS, 0, 0.010, eyes);
    eyes.until = 1;

    // The sheets are too thin for the coarse meshes, so flat boxes go through them.
    let mut core = wings(0.0, |k, side| {
        let (c, r, turn) = SAILS[k];
        slab(
            vec3(c.x, c.y * side, 0.0),
            r * [
                vec3(0.66, 0.72, 0.2),
                vec3(0.62, 0.72, 0.2),
                vec3(0.42, 0.60, 0.2),
            ][k],
            Quat::from_rotation_z(turn * side),
            0.0,
        )
    });
    for (k, joint) in TAIL.iter().enumerate() {
        let thick = |k: usize| 0.045 - 0.007 * k as f32;
        let end = Vec3::NEG_X * TAIL_PART;
        core.push(blob(
            *joint,
            0.0,
            cone(Vec3::ZERO, end, thick(k), thick(k + 1)),
        ));
    }
    let mut core = layer(Stuff::Skin, slot::COAT, 0, 0.02, core);
    core.rods = true;
    vec![back, belly, bars, eyes, core]
}
