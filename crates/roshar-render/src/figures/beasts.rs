//! The bandback and its cart, see `roshar_figure::beast`. Measures are for a beast of size 1, in the frames of its
//! joints: `x` forward, `y` left, `z` up. Those of the legs have `y` forward.

use std::f32::consts::{PI, TAU};

use glam::{Mat3, Quat, Vec2, Vec3, vec2, vec3};
use roshar_figure::{
    JOINTS, Xf,
    beast::{Part, SHAFT, SHIN, THIGH, TRACK, WHEEL, hip, leg},
};

use super::people::slot;
use super::sculpt::{Blob, Form, Layer, Stuff};

/// Pieces that a beast may have.
pub mod load {
    pub const CART: u8 = 1;
    pub const SACKS: u8 = 2;
    pub const CRATES: u8 = 3;
    pub const STRAW: u8 = 4;
}

/// Straight and level, with its legs hanging down.
pub fn rest() -> [Xf; JOINTS] {
    let at = |x: f32, y: f32, z: f32| Xf {
        pos: vec3(x, y, z),
        rot: Quat::IDENTITY,
    };
    let mut joints = [at(0.0, 0.0, 0.0); JOINTS];
    let mut set = |p: Part, x: Xf| joints[p as usize] = x;
    set(Part::Middle, at(0.0, 0.0, 0.80));
    set(Part::Fore, at(0.50, 0.0, 0.80));
    set(Part::Rear, at(-0.50, 0.0, 0.80));
    set(Part::Head, at(1.52, 0.0, 0.68));
    set(Part::Tail, at(-1.48, 0.0, 0.78));
    set(Part::FeelerL, at(1.86, 0.17, 0.78));
    set(Part::FeelerR, at(1.86, -0.17, 0.78));
    // Well behind, or the cart would grow into the tail.
    set(Part::Cart, at(-1.35 - SHAFT, 0.0, WHEEL));
    set(Part::Wheels, at(-1.35 - SHAFT, 0.0, WHEEL));
    let turn = Quat::from_mat3(&Mat3::from_cols(Vec3::NEG_Y, Vec3::X, Vec3::Z));
    for k in 0..6 {
        let [thigh, shin] = leg(k);
        let pos = hip(k);
        joints[thigh] = Xf { pos, rot: turn };
        joints[shin] = Xf {
            pos: pos - Vec3::Z * THIGH,
            rot: turn,
        };
    }
    joints
}

pub fn blob(joint: usize, blend: f32, form: Form) -> Blob {
    Blob {
        joint: joint as u8,
        form,
        blend,
        outside: false,
    }
}

fn on(part: Part, blend: f32, form: Form) -> Blob {
    blob(part as usize, blend, form)
}

/// And its mirror image.
pub fn both(part: usize, blend: f32, form: Form) -> [Blob; 2] {
    [form, form.mirrored()].map(|f| blob(part, blend, f))
}

pub fn cone(a: Vec3, b: Vec3, ra: f32, rb: f32) -> Form {
    Form::Cone { a, b, ra, rb }
}

pub fn egg(c: Vec3, r: Vec3, turn: Quat) -> Form {
    Form::Egg { c, r, turn }
}

pub fn slab(c: Vec3, half: Vec3, turn: Quat, round: f32) -> Form {
    Form::Slab {
        c,
        half,
        turn,
        round,
    }
}

pub fn layer(stuff: Stuff, slot: u8, piece: u8, cell: f32, blobs: Vec<Blob>) -> Layer {
    Layer {
        stuff,
        slot,
        piece,
        cell,
        until: usize::MAX,
        drape: false,
        rods: false,
        blobs,
        cuts: Vec::new(),
    }
}

/// Made of boards and rods.
fn joinery(stuff: Stuff, slot: u8, piece: u8, blobs: Vec<Blob>) -> Layer {
    Layer {
        rods: true,
        ..layer(stuff, slot, piece, 0.01, blobs)
    }
}

/// The bands over its back, from the front to the back, each over the next.
fn bands() -> Vec<Blob> {
    const COUNT: usize = 10;
    (0..COUNT)
        .map(|k| {
            let x = 1.18 - k as f32 * 0.262;
            // Highest a little behind the shoulders.
            let round = |x: f32, a: f32, b: f32| (1.0 - ((x - a) / b).powi(2)).max(0.05).sqrt();
            let (wide, high) = (0.53 * round(x, 0.05, 1.62), 0.47 * round(x, 0.25, 1.85));
            let part = match x {
                x if x > 0.36 => Part::Fore,
                x if x < -0.36 => Part::Rear,
                _ => Part::Middle,
            };
            let own = x - rest()[part as usize].pos.x;
            on(
                part,
                0.012,
                egg(
                    vec3(own, 0.0, -0.10),
                    vec3(0.40, wide, high),
                    Quat::from_rotation_y(-0.50),
                ),
            )
        })
        .collect()
}

fn trunk() -> Vec<Blob> {
    let line =
        |a: f32, b: f32, ra: f32, rb: f32| cone(vec3(a, 0.0, -0.10), vec3(b, 0.0, -0.10), ra, rb);
    vec![
        on(Part::Middle, 0.10, line(-0.40, 0.40, 0.31, 0.31)),
        on(Part::Fore, 0.10, line(0.0, 0.62, 0.31, 0.25)),
        on(Part::Rear, 0.10, line(0.0, -0.62, 0.31, 0.24)),
    ]
}

fn body() -> Vec<Layer> {
    let mut hide = trunk();
    hide.extend([
        on(
            Part::Fore,
            0.12,
            cone(vec3(0.60, 0.0, -0.10), vec3(1.02, 0.0, -0.13), 0.22, 0.15),
        ),
        on(
            Part::Head,
            0.10,
            egg(
                vec3(0.14, 0.0, 0.0),
                vec3(0.27, 0.165, 0.15),
                Quat::IDENTITY,
            ),
        ),
        on(
            Part::Head,
            0.08,
            cone(vec3(0.24, 0.0, -0.03), vec3(0.45, 0.0, -0.09), 0.105, 0.072),
        ),
        // Jaw.
        on(
            Part::Head,
            0.015,
            cone(
                vec3(0.16, 0.0, -0.115),
                vec3(0.41, 0.0, -0.15),
                0.075,
                0.045,
            ),
        ),
    ]);
    for k in 0..6 {
        let [thigh, shin] = leg(k);
        let end = Vec3::NEG_Z * THIGH;
        hide.extend([
            blob(thigh, 0.09, cone(Vec3::Z * 0.02, end, 0.105, 0.060)),
            blob(
                shin,
                0.03,
                cone(Vec3::ZERO, Vec3::NEG_Z * (SHIN - 0.06), 0.058, 0.040),
            ),
        ]);
    }
    let mut hide = layer(Stuff::Skin, slot::SKIN, 0, 0.024, hide);
    hide.cuts = both(
        Part::Head as usize,
        0.01,
        egg(
            vec3(0.455, 0.032, -0.055),
            vec3(0.020, 0.012, 0.016),
            Quat::IDENTITY,
        ),
    )
    .to_vec();

    // A dark sole that spreads a little, and a plate over each knee.
    let mut horn = Vec::new();
    for k in 0..6 {
        let [thigh, shin] = leg(k);
        let out = [-1.0f32, 1.0][k % 2];
        horn.extend([
            blob(
                shin,
                0.04,
                cone(
                    vec3(0.0, 0.0, 0.10 - SHIN),
                    vec3(0.0, 0.0, 0.005 - SHIN),
                    0.050,
                    0.066,
                ),
            ),
            blob(
                shin,
                0.03,
                egg(
                    vec3(out * 0.030, 0.0, -0.035),
                    vec3(0.052, 0.068, 0.10),
                    Quat::IDENTITY,
                ),
            ),
            blob(
                thigh,
                0.02,
                egg(
                    vec3(out * 0.045, 0.0, -0.17),
                    vec3(0.066, 0.092, 0.16),
                    Quat::IDENTITY,
                ),
            ),
        ]);
    }
    horn.extend(both(
        Part::Head as usize,
        0.02,
        // Short horns that point back.
        cone(
            vec3(0.02, 0.13, 0.09),
            vec3(-0.14, 0.21, 0.13),
            0.035,
            0.010,
        ),
    ));
    let horn = layer(Stuff::Shell, slot::SHOES, 0, 0.016, horn);

    // Every other plate reaches farther down.
    let below = |low: f32| {
        on(
            Part::Middle,
            0.05,
            Form::Beyond {
                c: vec3(0.0, 0.0, -low),
                n: Vec3::NEG_Z,
            },
        )
    };
    let shell = |odd: usize, slot: u8| {
        let mut own: Vec<Blob> = (bands().into_iter().enumerate())
            .filter(|(k, _)| k % 2 == odd)
            .map(|(_, b)| b)
            .collect();
        // Knobs in two rows.
        for b in own.clone() {
            let Form::Egg { c, r, turn } = b.form else {
                continue;
            };
            for side in [-1.0f32, 1.0] {
                let up = Quat::from_rotation_x(side * 0.42) * Vec3::Z;
                let at = c + turn * (up * r + Vec3::X * 0.04);
                own.push(Blob {
                    blend: 0.05,
                    form: egg(at, vec3(0.075, 0.042, 0.040), turn),
                    ..b
                });
            }
        }
        if odd == 0 {
            own.push(on(
                Part::Head,
                0.05,
                egg(
                    vec3(0.10, 0.0, 0.075),
                    vec3(0.27, 0.185, 0.105),
                    Quat::from_rotation_y(0.18),
                ),
            ));
        } else {
            for (turn, long) in [(0.0f32, 0.20), (0.62, 0.17), (-0.62, 0.17)] {
                let turn = Quat::from_rotation_z(turn);
                own.push(on(
                    Part::Tail,
                    0.008,
                    egg(turn * vec3(-0.12, 0.0, 0.0), vec3(long, 0.085, 0.030), turn),
                ));
            }
        }
        let mut l = layer(Stuff::Shell, slot, 0, 0.029, own);
        l.cuts = vec![below([0.27, 0.19][odd])];
        l
    };

    let mut feelers = Vec::new();
    for (part, side) in [(Part::FeelerL, 1.0f32), (Part::FeelerR, -1.0)] {
        let bend = vec3(0.13, side * 0.06, 0.12);
        feelers.extend([
            on(part, 0.0, cone(Vec3::ZERO, bend, 0.015, 0.010)),
            on(
                part,
                0.0,
                cone(bend, vec3(0.34, side * 0.12, 0.10), 0.010, 0.004),
            ),
        ]);
    }
    let feelers = joinery(Stuff::Skin, slot::LIPS, 0, feelers);
    let eyes = both(
        Part::Head as usize,
        0.0,
        egg(vec3(0.27, 0.128, 0.022), Vec3::splat(0.026), Quat::IDENTITY),
    );
    let mut eyes = layer(Stuff::Eye, slot::IRIS, 0, 0.006, eyes.to_vec());
    eyes.until = 2;
    vec![
        hide,
        horn,
        shell(0, slot::COAT),
        shell(1, slot::TRIM),
        feelers,
        eyes,
    ]
}

fn harness() -> Vec<Layer> {
    // A belt over all that is there.
    let grown = |t: f32| {
        let all = bands().into_iter().chain(trunk());
        all.map(move |b| Blob {
            form: b.form.grown(t),
            blend: 0.05,
            ..b
        })
        .collect::<Vec<_>>()
    };
    let mut belt = layer(
        Stuff::Leather,
        slot::LEATHER,
        load::CART,
        0.022,
        grown(0.022),
    );
    belt.cuts = vec![Blob {
        outside: true,
        ..on(
            Part::Rear,
            0.01,
            slab(
                vec3(-0.30, 0.0, 0.0),
                vec3(0.045, 1.0, 1.0),
                Quat::IDENTITY,
                0.0,
            ),
        )
    }];
    // From there to the bar.
    let straps = joinery(
        Stuff::Leather,
        slot::LEATHER,
        load::CART,
        both(
            Part::Rear as usize,
            0.0,
            cone(
                vec3(-0.30, 0.475, -0.12),
                vec3(-0.85, 0.40, -0.12),
                0.017,
                0.017,
            ),
        )
        .to_vec(),
    );
    vec![belt, straps]
}

fn cart() -> Vec<Layer> {
    use Part::{Cart, Wheels};
    let plank = |c: Vec3, half: Vec3| slab(c, half, Quat::IDENTITY, 0.006);
    const LONG: f32 = 1.02;
    const WIDE: f32 = 0.62;
    let mut wood = Vec::new();
    // Boards of the floor.
    for k in 0..5 {
        let y = (k as f32 - 2.0) * 0.248;
        wood.push(on(
            Cart,
            0.0,
            plank(vec3(0.0, y, 0.165), vec3(LONG, 0.119, 0.020)),
        ));
    }
    for x in [-0.8, 0.0, 0.8] {
        wood.push(on(
            Cart,
            0.0,
            plank(vec3(x, 0.0, 0.115), vec3(0.045, WIDE + 0.02, 0.035)),
        ));
        wood.extend(both(
            Cart as usize,
            0.0,
            plank(vec3(x, WIDE + 0.030, 0.36), vec3(0.030, 0.022, 0.29)),
        ));
    }
    for z in [0.27, 0.42, 0.57] {
        wood.extend(both(
            Cart as usize,
            0.0,
            plank(vec3(0.0, WIDE, z), vec3(LONG, 0.016, 0.058)),
        ));
        for x in [-LONG, LONG] {
            wood.push(on(
                Cart,
                0.0,
                plank(vec3(x, 0.0, z), vec3(0.016, WIDE, 0.058)),
            ));
        }
    }
    let across = |x: f32, y: f32, z: f32, r: f32| cone(vec3(x, -y, z), vec3(x, y, z), r, r);
    wood.extend([
        on(Cart, 0.01, across(0.0, TRACK - 0.10, 0.0, 0.042)),
        on(
            Cart,
            0.01,
            plank(vec3(0.0, 0.0, 0.055), vec3(0.06, 0.5, 0.05)),
        ),
        on(
            Cart,
            0.02,
            cone(
                vec3(-0.7, 0.0, 0.085),
                vec3(SHAFT - 0.03, 0.0, 0.0),
                0.050,
                0.040,
            ),
        ),
        on(Cart, 0.02, across(SHAFT - 0.03, 0.40, 0.0, 0.034)),
    ]);

    let mut wheels = Vec::new();
    let mut tyres = Vec::new();
    for side in [-TRACK, TRACK] {
        let centre = Vec3::Y * side;
        const RIM: usize = 18;
        for k in 0..RIM {
            let turn = Quat::from_rotation_y(k as f32 * TAU / RIM as f32);
            let along = (PI / RIM as f32).tan() * WHEEL;
            wheels.push(on(
                Wheels,
                0.012,
                slab(
                    centre + turn * Vec3::Z * (WHEEL - 0.055),
                    vec3(along + 0.004, 0.036, 0.040),
                    turn,
                    0.008,
                ),
            ));
            tyres.push(on(
                Wheels,
                0.010,
                slab(
                    centre + turn * Vec3::Z * (WHEEL - 0.009),
                    vec3(along + 0.002, 0.032, 0.009),
                    turn,
                    0.004,
                ),
            ));
        }
        for k in 0..8 {
            let turn = Quat::from_rotation_y((k as f32 + 0.5) * TAU / 8.0);
            wheels.push(on(
                Wheels,
                0.015,
                cone(
                    centre + turn * Vec3::Z * 0.06,
                    centre + turn * Vec3::Z * (WHEEL - 0.07),
                    0.030,
                    0.022,
                ),
            ));
        }
        wheels.push(on(
            Wheels,
            0.02,
            cone(
                centre - Vec3::Y * 0.07,
                centre + Vec3::Y * 0.07,
                0.085,
                0.085,
            ),
        ));
    }
    vec![
        joinery(Stuff::Wood, slot::HAIR, load::CART, wood),
        joinery(Stuff::Wood, slot::HAIR, load::CART, wheels),
        joinery(Stuff::Leather, slot::METAL, load::CART, tyres),
    ]
}

fn loads() -> Vec<Layer> {
    use Part::Cart;
    let mut sacks = Vec::new();
    for (k, (x, y, z)) in [
        (-0.72, 0.30, 0.34),
        (-0.70, -0.31, 0.34),
        (-0.24, 0.31, 0.35),
        (-0.22, -0.29, 0.34),
        (0.26, 0.29, 0.34),
        (0.25, -0.31, 0.35),
        (0.72, 0.31, 0.34),
        (0.71, -0.30, 0.34),
        (-0.48, 0.05, 0.60),
        (0.02, 0.10, 0.61),
        (0.47, -0.06, 0.60),
    ]
    .into_iter()
    .enumerate()
    {
        let turn =
            Quat::from_rotation_z((k as f32 * 2.4).sin() * 0.35 + (k > 7) as u8 as f32 * 1.4);
        sacks.push(on(
            Cart,
            0.012,
            slab(vec3(x, y, z), vec3(0.23, 0.27, 0.14), turn, 0.13),
        ));
    }
    let mut crates = Vec::new();
    for (x, y, z, a, b, c) in [
        (-0.60, 0.22, 0.42, 0.34, 0.32, 0.23),
        (-0.62, -0.36, 0.36, 0.30, 0.20, 0.17),
        (0.18, 0.02, 0.45, 0.36, 0.50, 0.26),
        (0.76, 0.24, 0.35, 0.18, 0.30, 0.16),
        (0.76, -0.32, 0.38, 0.18, 0.22, 0.19),
        (0.16, 0.10, 0.84, 0.28, 0.32, 0.13),
    ] {
        let (c, half) = (vec3(x, y, z), vec3(a, b, c));
        crates.push(on(Cart, 0.0, slab(c, half, Quat::IDENTITY, 0.01)));
        // Battens round the edges.
        for end in [-0.85f32, 0.85] {
            crates.push(on(
                Cart,
                0.0,
                slab(
                    c + Vec3::X * end * a,
                    vec3(0.03, half.y + 0.014, half.z + 0.014),
                    Quat::IDENTITY,
                    0.004,
                ),
            ));
        }
    }
    let mut straw = Vec::new();
    for k in 0..15 {
        let (i, j) = (k % 5, k / 5);
        let wild = |n: f32| (k as f32 * n + n).sin();
        straw.push(on(
            Cart,
            0.16,
            egg(
                vec3(
                    (i as f32 - 2.0) * 0.40 + 0.05 * wild(3.1),
                    (j as f32 - 1.0) * 0.38 + 0.05 * wild(5.3),
                    0.62 + 0.10 * wild(7.7) + if j == 1 { 0.16 } else { 0.0 },
                ),
                vec3(0.27, 0.27, 0.30 + 0.05 * wild(2.3)),
                Quat::from_rotation_z(wild(4.0)),
            ),
        ));
    }
    vec![
        layer(Stuff::Cloth, slot::SHIRT, load::SACKS, 0.030, sacks),
        joinery(Stuff::Wood, slot::TROUSERS, load::CRATES, crates),
        layer(Stuff::Hair, slot::WHITE, load::STRAW, 0.034, straw),
    ]
}

pub fn bandback() -> Vec<Layer> {
    let mut all = body();
    all.extend(harness());
    all.extend(cart());
    all.extend(loads());
    all
}

/// Where the men under a bridge go, from its middle.
pub fn bearers() -> impl Iterator<Item = Vec2> {
    (0..5).flat_map(|row| [-0.80, 0.0, 0.80].map(|y| vec2((2.0 - row as f32) * 1.55, y)))
}

/// Half the length of a bridge that a crew carries.
pub const BRIDGE_M: f32 = 4.4;

/// A bridge on the shoulders of its crew, from the height of these up. Between its beams there is room for heads.
pub fn bridge() -> Vec<Layer> {
    let root = |form: Form| on(Part::Root, 0.0, form);
    let plank = |c: Vec3, half: Vec3| root(slab(c, half, Quat::IDENTITY, 0.0));
    let mut wood = Vec::new();
    for y in [-1.20, -0.40, 0.40, 1.20] {
        wood.push(plank(vec3(0.0, y, 0.20), vec3(BRIDGE_M, 0.050, 0.115)));
    }
    // Bars to hold it by, before each row.
    let mut rows: Vec<f32> = bearers().map(|b| b.x).collect();
    rows.dedup();
    for x in rows {
        let end = |y: f32| vec3(x + 0.225, y, 0.050);
        wood.push(root(cone(end(-1.30), end(1.30), 0.030, 0.030)));
    }
    let boards = 26;
    for k in 0..boards {
        let half = BRIDGE_M / boards as f32;
        let x = (2.0 * k as f32 + 1.0) * half - BRIDGE_M;
        // None as long as the next.
        let long = 1.32 + 0.05 * (k as f32 * 2.7).sin();
        wood.push(plank(vec3(x, 0.0, 0.342), vec3(half - 0.008, long, 0.026)));
    }
    vec![joinery(Stuff::Wood, slot::HAIR, 0, wood)]
}
