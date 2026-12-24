//! The bodies: what they are made of, and the clothes on them.
//!
//! All measures are for the reference body of 1.75 m, in the frame of a joint: `x` forward, `y` left, `z` up, limbs
//! hanging along `-z`. Left limbs are described; the right ones are their mirror image.

use glam::{Quat, Vec3, vec3};
use roshar_figure::{Body, JOINTS, Joint, Xf};

use super::sculpt::{Blob, Form, Layer, Stuff, hit};

/// Colours of a figure, see `Looks`.
pub mod slot {
    pub const SKIN: u8 = 0;
    pub const HAIR: u8 = 1;
    pub const SHIRT: u8 = 2;
    pub const TROUSERS: u8 = 3;
    pub const LEATHER: u8 = 4;
    pub const COAT: u8 = 5;
    pub const METAL: u8 = 6;
    pub const TRIM: u8 = 7;
    pub const LIPS: u8 = 8;
    pub const WHITE: u8 = 9;
    pub const IRIS: u8 = 10;
    pub const SHOES: u8 = 11;
}

/// The pose that bodies are made in: arms away from the sides and legs a little apart, so that nothing grows together.
pub fn rest() -> [Xf; JOINTS] {
    let body = Body::default();
    let mut joints = [Xf::default(); JOINTS];
    for j in Joint::ALL {
        let turn = match j {
            Joint::UpperArmL => Quat::from_rotation_x(0.75),
            Joint::UpperArmR => Quat::from_rotation_x(-0.75),
            Joint::ThighL => Quat::from_rotation_x(0.10),
            Joint::ThighR => Quat::from_rotation_x(-0.10),
            _ => Quat::IDENTITY,
        };
        let up = j.parent().map(|p| joints[p as usize]);
        let up = up.unwrap_or(Xf {
            pos: Vec3::ZERO,
            rot: Quat::IDENTITY,
        });
        joints[j as usize] = Xf {
            pos: up.pos + up.rot * body.offset(j),
            rot: up.rot * turn,
        };
    }
    joints
}

#[derive(Default)]
struct Blobs(Vec<Blob>);

fn egg(c: Vec3, r: Vec3) -> Form {
    Form::Egg {
        c,
        r,
        turn: Quat::IDENTITY,
    }
}

fn cone(a: Vec3, b: Vec3, ra: f32, rb: f32) -> Form {
    Form::Cone { a, b, ra, rb }
}

fn right(j: Joint) -> Joint {
    use Joint::*;
    match j {
        ClavicleL => ClavicleR,
        UpperArmL => UpperArmR,
        ForearmL => ForearmR,
        HandL => HandR,
        ThighL => ThighR,
        ShinL => ShinR,
        FootL => FootR,
        ToesL => ToesR,
        middle => middle,
    }
}

impl Blobs {
    fn one(&mut self, joint: Joint, blend: f32, form: Form) -> &mut Self {
        self.0.push(Blob {
            joint: joint as u8,
            form,
            blend,
            outside: false,
        });
        self
    }

    /// All but this, for cuts.
    fn but(&mut self, joint: Joint, blend: f32, form: Form) -> &mut Self {
        self.one(joint, blend, form);
        self.0.last_mut().unwrap().outside = true;
        self
    }

    /// On both sides.
    fn two(&mut self, joint: Joint, blend: f32, form: Form) -> &mut Self {
        self.one(joint, blend, form);
        self.one(right(joint), blend, form.mirrored())
    }

    fn grown(mut self, t: f32) -> Self {
        self.0.iter_mut().for_each(|b| b.form = b.form.grown(t));
        self
    }

    fn and(mut self, other: Blobs) -> Self {
        self.0.extend(other.0);
        self
    }
}

fn layer(stuff: Stuff, slot: u8, cell: f32, blobs: Blobs, cuts: Blobs) -> Layer {
    Layer {
        stuff,
        slot,
        piece: 0,
        cell,
        until: usize::MAX,
        blobs: blobs.0,
        cuts: cuts.0,
    }
}

impl Layer {
    fn piece(mut self, piece: u8) -> Self {
        self.piece = piece;
        self
    }

    fn until(mut self, level: usize) -> Self {
        self.until = level;
        self
    }
}

fn above(z: f32) -> Form {
    Form::Beyond {
        c: vec3(0.0, 0.0, z),
        n: Vec3::Z,
    }
}

fn below(z: f32) -> Form {
    Form::Beyond {
        c: vec3(0.0, 0.0, z),
        n: Vec3::NEG_Z,
    }
}

fn trunk() -> Blobs {
    use Joint::*;
    let mut b = Blobs::default();
    b.one(
        Pelvis,
        0.05,
        egg(vec3(-0.004, 0.0, 0.050), vec3(0.100, 0.152, 0.098)),
    )
    .two(
        Pelvis,
        0.03,
        egg(vec3(-0.052, 0.066, -0.018), vec3(0.074, 0.078, 0.084)),
    )
    .one(
        Pelvis,
        0.03,
        egg(vec3(0.016, 0.0, -0.028), vec3(0.070, 0.072, 0.056)),
    )
    .one(
        Spine,
        0.07,
        egg(vec3(0.006, 0.0, 0.060), vec3(0.092, 0.130, 0.140)),
    )
    .one(
        Chest,
        0.06,
        egg(vec3(0.004, 0.0, 0.075), vec3(0.108, 0.142, 0.160)),
    )
    .one(
        Chest,
        0.05,
        egg(vec3(-0.006, 0.0, 0.165), vec3(0.088, 0.150, 0.075)),
    )
    .two(
        Chest,
        0.025,
        egg(vec3(0.066, 0.068, 0.118), vec3(0.046, 0.072, 0.050)),
    )
    .two(
        Chest,
        0.03,
        egg(vec3(-0.058, 0.082, 0.085), vec3(0.052, 0.066, 0.115)),
    )
    .two(
        Chest,
        0.05,
        cone(
            vec3(-0.018, 0.030, 0.262),
            vec3(-0.016, 0.125, 0.212),
            0.036,
            0.034,
        ),
    );
    b
}

fn legs() -> Blobs {
    use Joint::*;
    let mut b = Blobs::default();
    b.two(
        ThighL,
        0.04,
        cone(
            vec3(0.0, 0.004, -0.02),
            vec3(0.0, 0.0, -0.415),
            0.080,
            0.050,
        ),
    )
    .two(
        ThighL,
        0.04,
        egg(vec3(0.022, 0.006, -0.190), vec3(0.060, 0.066, 0.160)),
    )
    .two(
        ThighL,
        0.04,
        egg(vec3(-0.014, -0.022, -0.110), vec3(0.068, 0.056, 0.120)),
    )
    .two(
        ShinL,
        0.03,
        egg(vec3(0.010, 0.0, -0.002), vec3(0.050, 0.046, 0.058)),
    )
    .two(
        ShinL,
        0.03,
        cone(
            vec3(0.0, 0.0, -0.03),
            vec3(-0.004, 0.0, -0.405),
            0.044,
            0.030,
        ),
    )
    .two(
        ShinL,
        0.03,
        egg(vec3(-0.022, 0.002, -0.130), vec3(0.050, 0.051, 0.112)),
    );
    b
}

fn neck() -> Blobs {
    let mut b = Blobs::default();
    b.one(
        Joint::Neck,
        0.03,
        cone(
            vec3(-0.012, 0.0, -0.035),
            vec3(0.002, 0.0, 0.085),
            0.053,
            0.048,
        ),
    );
    b
}

fn skull() -> Blobs {
    use Joint::Head;
    let mut b = Blobs::default();
    b.one(
        Head,
        0.03,
        egg(vec3(-0.004, 0.0, 0.092), vec3(0.098, 0.076, 0.088)),
    )
    // The face below it, the jaw and the chin.
    .one(
        Head,
        0.03,
        egg(vec3(0.034, 0.0, 0.034), vec3(0.060, 0.057, 0.072)),
    )
    .two(
        Head,
        0.02,
        cone(
            vec3(0.004, 0.050, 0.018),
            vec3(0.070, 0.016, -0.030),
            0.018,
            0.013,
        ),
    )
    .one(
        Head,
        0.02,
        egg(vec3(0.080, 0.0, -0.030), vec3(0.015, 0.021, 0.014)),
    )
    .two(
        Head,
        0.02,
        egg(vec3(0.070, 0.036, 0.046), vec3(0.020, 0.021, 0.014)),
    )
    .two(
        Head,
        0.012,
        cone(
            vec3(0.090, 0.010, 0.086),
            vec3(0.074, 0.050, 0.086),
            0.009,
            0.007,
        ),
    )
    // The nose.
    .one(
        Head,
        0.012,
        cone(
            vec3(0.092, 0.0, 0.080),
            vec3(0.111, 0.0, 0.036),
            0.0065,
            0.0105,
        ),
    )
    .two(
        Head,
        0.007,
        egg(vec3(0.101, 0.010, 0.032), vec3(0.010, 0.0065, 0.007)),
    )
    .two(
        Head,
        0.006,
        Form::Egg {
            c: vec3(-0.006, 0.077, 0.056),
            r: vec3(0.017, 0.006, 0.030),
            turn: Quat::from_rotation_z(0.35) * Quat::from_rotation_y(-0.15),
        },
    );
    b
}

/// Hollows of the eyes, the line of the mouth, and the ears.
fn features() -> Blobs {
    use Joint::Head;
    let mut b = Blobs::default();
    b.two(
        Head,
        0.010,
        egg(vec3(0.099, 0.032, 0.066), vec3(0.018, 0.020, 0.011)),
    )
    .one(
        Head,
        0.004,
        cone(
            vec3(0.104, 0.0, 0.006),
            vec3(0.104, 0.0, 0.006),
            0.003,
            0.003,
        ),
    )
    .two(
        Head,
        0.006,
        egg(vec3(0.002, 0.086, 0.057), vec3(0.009, 0.006, 0.017)),
    );
    b
}

/// The point of the face at a height and to a side of the head.
fn on_face(y: f32, z: f32) -> Vec3 {
    let rest = rest();
    let head = rest[Joint::Head as usize].pos;
    hit(
        &skull().0,
        &features().0,
        &rest,
        head + vec3(0.2, y, z),
        Vec3::NEG_X,
    ) - head
}

fn eyes() -> [Layer; 3] {
    use Joint::Head;
    let at = vec3(on_face(0.0315, 0.0665).x - 0.0085, 0.0315, 0.0665);
    let mut white = Blobs::default();
    white.two(Head, 0.001, egg(at, Vec3::splat(0.0128)));
    let mut lids = Blobs::default();
    // Lids close over the ball from above and below.
    lids.two(Head, 0.002, egg(at, Vec3::splat(0.0143)));
    let mut open = Blobs::default();
    open.two(
        Head,
        0.001,
        Form::Egg {
            c: at + vec3(0.015, 0.0005, -0.0012),
            r: vec3(0.016, 0.0135, 0.0044),
            turn: Quat::from_rotation_x(0.08),
        },
    );
    let mut iris = Blobs::default();
    iris.two(
        Head,
        0.001,
        egg(
            at + vec3(0.0094, -0.0005, -0.0005),
            vec3(0.0042, 0.0056, 0.0056),
        ),
    );
    [
        layer(Stuff::Eye, slot::WHITE, 0.0024, white, Blobs::default()).until(2),
        layer(Stuff::Skin, slot::SKIN, 0.0024, lids, open).until(2),
        layer(Stuff::Eye, slot::IRIS, 0.0015, iris, Blobs::default()).until(3),
    ]
}

fn mouth_and_brows() -> [Layer; 2] {
    use Joint::Head;
    let at = |y: f32, z: f32, out: f32| on_face(y, z) + Vec3::X * out;
    let mut lips = Blobs::default();
    lips.two(
        Head,
        0.004,
        cone(
            at(0.005, 0.0085, -0.0010),
            at(0.022, 0.0060, -0.0008),
            0.0034,
            0.0014,
        ),
    )
    .two(
        Head,
        0.004,
        cone(
            at(0.0, 0.0010, -0.0014),
            at(0.019, 0.0045, -0.0010),
            0.0044,
            0.0016,
        ),
    );
    let mut brows = Blobs::default();
    brows
        .two(
            Head,
            0.004,
            cone(
                at(0.015, 0.0865, 0.0),
                at(0.034, 0.0900, 0.0002),
                0.0030,
                0.0026,
            ),
        )
        .two(
            Head,
            0.004,
            cone(
                at(0.034, 0.0900, 0.0002),
                at(0.049, 0.0850, 0.0),
                0.0026,
                0.0014,
            ),
        );
    [
        layer(Stuff::Skin, slot::LIPS, 0.0024, lips, Blobs::default()).until(2),
        layer(Stuff::Hair, slot::HAIR, 0.0026, brows, Blobs::default()).until(2),
    ]
}

fn hands() -> Blobs {
    use Joint::HandL;
    let mut b = Blobs::default();
    // The palm faces the thigh, the thumb is in front.
    b.two(
        HandL,
        0.02,
        cone(
            vec3(0.0, 0.0, 0.010),
            vec3(0.002, 0.0, -0.030),
            0.024,
            0.023,
        ),
    )
    .two(
        HandL,
        0.02,
        Form::Slab {
            c: vec3(0.002, -0.001, -0.052),
            half: vec3(0.041, 0.0135, 0.044),
            turn: Quat::IDENTITY,
            round: 0.0125,
        },
    );
    let fingers = [
        (0.030, 0.071, 0.0086),
        (0.010, 0.080, 0.0088),
        (-0.010, 0.074, 0.0084),
        (-0.029, 0.058, 0.0074),
    ];
    for (x, long, r) in fingers {
        let mut at = vec3(x, -0.001, -0.088);
        let mut curl = 0.16 - x * 2.0;
        for (part, share) in [0.44f32, 0.31, 0.25].into_iter().enumerate() {
            let way = vec3(x * 0.8, -curl.sin(), -curl.cos()).normalize();
            let to = at + way * long * share;
            let r = r * (1.0 - 0.08 * part as f32);
            b.two(HandL, 0.004, cone(at, to, r, r * 0.92));
            at = to;
            curl += 0.36;
        }
    }
    b.two(
        HandL,
        0.012,
        cone(
            vec3(0.026, -0.006, -0.020),
            vec3(0.050, -0.016, -0.052),
            0.0150,
            0.0110,
        ),
    )
    .two(
        HandL,
        0.005,
        cone(
            vec3(0.050, -0.016, -0.052),
            vec3(0.054, -0.024, -0.084),
            0.0105,
            0.0088,
        ),
    );
    b
}

fn shoes() -> [Layer; 2] {
    use Joint::*;
    let mut b = Blobs::default();
    b.two(
        ShinL,
        0.02,
        cone(
            vec3(-0.012, 0.0, -0.215),
            vec3(-0.004, 0.0, -0.405),
            0.062,
            0.044,
        ),
    )
    .two(
        FootL,
        0.03,
        egg(vec3(-0.006, 0.0, -0.004), vec3(0.050, 0.043, 0.056)),
    )
    .two(
        FootL,
        0.03,
        egg(vec3(-0.032, 0.0, -0.034), vec3(0.044, 0.038, 0.040)),
    )
    .two(
        FootL,
        0.04,
        cone(
            vec3(0.010, 0.0, -0.022),
            vec3(0.108, 0.004, -0.040),
            0.040,
            0.030,
        ),
    )
    .two(
        ToesL,
        0.03,
        egg(vec3(0.004, 0.002, 0.026), vec3(0.052, 0.044, 0.032)),
    )
    .two(
        ToesL,
        0.03,
        egg(vec3(0.040, -0.002, 0.022), vec3(0.036, 0.037, 0.024)),
    );
    let mut cut = Blobs::default();
    cut.two(ShinL, 0.004, above(-0.225))
        .two(FootL, 0.002, below(-0.058))
        .two(ToesL, 0.002, below(0.010));
    let mut sole = Blobs::default();
    let flat = |c: Vec3, half: Vec3| Form::Slab {
        c,
        half,
        turn: Quat::IDENTITY,
        round: 0.012,
    };
    sole.two(
        FootL,
        0.02,
        flat(vec3(-0.026, 0.0, -0.059), vec3(0.052, 0.036, 0.0125)),
    )
    .two(
        FootL,
        0.02,
        flat(vec3(0.060, 0.002, -0.060), vec3(0.066, 0.036, 0.0120)),
    )
    .two(
        ToesL,
        0.02,
        flat(vec3(0.020, 0.001, 0.008), vec3(0.060, 0.044, 0.0120)),
    );
    [
        layer(Stuff::Leather, slot::SHOES, 0.0105, b, cut),
        layer(
            Stuff::Leather,
            slot::LEATHER,
            0.0105,
            sole,
            Blobs::default(),
        )
        .until(2),
    ]
}

/// Numbers of pieces that figures may have or lack.
pub mod piece {
    pub const SHORT_HAIR: u8 = 1;
    pub const LONG_HAIR: u8 = 2;
    pub const BEARD: u8 = 3;
}

/// Evenly spread over `0..1`.
fn chance(k: u32) -> f32 {
    ((k as f32 + 0.5) * 0.618_034).fract()
}

/// Locks that start all over the scalp and lie along it, down and back.
fn locks(count: u32, long: f32, thick: f32, lift: f32) -> Blobs {
    let (c, r) = (vec3(-0.006, 0.0, 0.092), vec3(0.099, 0.077, 0.089));
    let on = |d: Vec3, out: f32| c + d * (r + out);
    let mut b = Blobs::default();
    for k in 0..count {
        // From the crown outwards, along a spiral.
        let down = 1.0 - 1.35 * (k as f32 + 0.5) / count as f32;
        let round = k as f32 * 2.399_963;
        let flat = (1.0 - down * down).sqrt();
        let from = vec3(round.cos() * flat, round.sin() * flat, down);
        let sway = (chance(k) - 0.5) * 0.9;
        let fall = vec3(-0.45 + 0.35 * sway, sway, -1.0);
        let way = (fall - from * fall.dot(from)).normalize_or(Vec3::NEG_X);
        let long = long * (0.7 + 0.6 * chance(k + 61));
        let to = (from + way * long / 0.088).normalize();
        let end = lift * (0.4 + 1.2 * chance(k + 17));
        b.one(
            Joint::Head,
            0.007,
            cone(on(from, 0.002), on(to, end), thick, thick * 0.35),
        );
    }
    b
}

fn face_cut() -> Blobs {
    use Joint::Head;
    let mut b = Blobs::default();
    // Free forehead and cheeks, and the ears.
    b.one(
        Head,
        0.006,
        egg(vec3(0.125, 0.0, 0.040), vec3(0.074, 0.072, 0.084)),
    )
    .two(
        Head,
        0.006,
        egg(vec3(0.056, 0.085, 0.010), vec3(0.050, 0.040, 0.066)),
    );
    b
}

fn hair() -> [Layer; 3] {
    use Joint::*;
    let cap = |t: f32| {
        let mut b = Blobs::default();
        b.one(
            Head,
            0.02,
            egg(vec3(-0.008, 0.0, 0.092), vec3(0.098, 0.076, 0.088) + t),
        )
        .one(
            Head,
            0.03,
            egg(vec3(-0.032, 0.0, 0.055), vec3(0.068, 0.068, 0.066)),
        );
        b
    };
    let short = cap(0.002).and(locks(90, 0.040, 0.0125, 0.013));
    let mut cut = face_cut();
    cut.one(
        Head,
        0.01,
        Form::Beyond {
            c: vec3(-0.05, 0.0, 0.002),
            n: vec3(0.25, 0.0, -1.0).normalize(),
        },
    )
    .two(
        Head,
        0.006,
        egg(vec3(0.004, 0.090, 0.043), vec3(0.021, 0.020, 0.032)),
    );

    let mut long = cap(0.003).and(locks(70, 0.055, 0.0130, 0.009));
    for k in 0..26 {
        // Hanging down behind and beside the neck.
        let round = 1.15 + (k as f32 + 0.5) / 26.0 * (std::f32::consts::TAU - 2.3);
        let side = vec3(round.cos() * 0.088 - 0.006, round.sin() * 0.074, 0.050);
        let low = vec3(
            round.cos() * (0.070 + 0.018 * chance(k)) - 0.022,
            round.sin() * (0.066 + 0.016 * chance(k + 9)),
            -0.075 - 0.035 * chance(k + 31),
        );
        let bend = side.lerp(low, 0.55) + vec3(round.cos(), round.sin(), 0.0) * 0.007;
        long.one(Head, 0.008, cone(side, bend, 0.0135, 0.0125)).one(
            Head,
            0.006,
            cone(bend, low, 0.0125, 0.0040),
        );
    }
    let mut beard = Blobs::default();
    for k in 0..30 {
        // Tufts along the jaw, from the ear to the chin.
        let along = (k as f32 + 0.5) / 30.0;
        let jaw = vec3(0.006, 0.058, 0.030).lerp(vec3(0.078, 0.012, -0.030), along);
        let from = jaw + vec3(0.0, 0.0, 0.026 * chance(k) - 0.008);
        let to = from + vec3(0.006, 0.002, -0.022 - 0.010 * chance(k + 7));
        beard.two(Head, 0.008, cone(from, to, 0.0125, 0.0060));
    }
    for k in 0..9 {
        let y = (chance(k * 3 + 1) - 0.5) * 0.034;
        let from = vec3(0.083 - y.abs() * 0.4, y, -0.022 - 0.016 * chance(k));
        beard.one(
            Head,
            0.010,
            cone(from, from + vec3(0.002, 0.0, -0.030), 0.0130, 0.0055),
        );
    }
    let lip = |y: f32, z: f32| on_face(y, z);
    beard.two(
        Head,
        0.006,
        cone(lip(0.004, 0.0165), lip(0.025, 0.0060), 0.0038, 0.0036),
    );
    let mut mouth = Blobs::default();
    mouth.one(
        Head,
        0.006,
        egg(vec3(0.100, 0.0, 0.002), vec3(0.022, 0.021, 0.0100)),
    );
    [
        layer(Stuff::Hair, slot::HAIR, 0.0062, short, cut).piece(piece::SHORT_HAIR),
        layer(Stuff::Hair, slot::HAIR, 0.0062, long, face_cut()).piece(piece::LONG_HAIR),
        layer(Stuff::Hair, slot::HAIR, 0.0050, beard, mouth).piece(piece::BEARD),
    ]
}

/// A loose shirt down over the hips, without its sleeves.
fn tunic() -> Blobs {
    use Joint::*;
    let mut b = Blobs::default();
    b.one(
        Chest,
        0.06,
        egg(vec3(0.002, 0.0, 0.080), vec3(0.126, 0.156, 0.175)),
    )
    .one(
        Chest,
        0.05,
        egg(vec3(-0.008, 0.0, 0.165), vec3(0.100, 0.156, 0.080)),
    )
    .two(
        Chest,
        0.05,
        cone(
            vec3(-0.018, 0.030, 0.250),
            vec3(-0.014, 0.125, 0.208),
            0.044,
            0.044,
        ),
    )
    .one(
        Spine,
        0.08,
        egg(vec3(0.004, 0.0, 0.060), vec3(0.114, 0.146, 0.150)),
    )
    .two(
        Pelvis,
        0.06,
        cone(
            vec3(0.004, 0.050, 0.08),
            vec3(0.002, 0.056, -0.04),
            0.106,
            0.120,
        ),
    )
    .two(
        ThighL,
        0.06,
        cone(
            vec3(0.004, -0.010, 0.0),
            vec3(0.006, 0.0, -0.13),
            0.110,
            0.110,
        ),
    );
    b.two(
        Pelvis,
        0.04,
        egg(vec3(-0.050, 0.062, -0.020), vec3(0.104, 0.106, 0.112)),
    );
    b
}

fn sleeves() -> Blobs {
    use Joint::*;
    let mut b = Blobs::default();
    b.two(
        UpperArmL,
        0.04,
        egg(vec3(0.0, -0.002, -0.026), vec3(0.055, 0.050, 0.074)),
    )
    .two(
        UpperArmL,
        0.04,
        cone(
            vec3(0.0, -0.004, -0.03),
            vec3(-0.004, 0.0, -0.31),
            0.054,
            0.048,
        ),
    )
    .two(
        ForearmL,
        0.03,
        cone(
            vec3(-0.004, 0.0, 0.01),
            vec3(0.0, 0.0, -0.200),
            0.049,
            0.041,
        ),
    )
    .two(
        ForearmL,
        0.02,
        cone(vec3(0.0, 0.0, -0.200), vec3(0.0, 0.0, -0.26), 0.039, 0.033),
    );
    b
}

fn shirt() -> Blobs {
    tunic().and(sleeves())
}

fn collar(wider: f32) -> [Form; 2] {
    [
        cone(
            vec3(-0.004, 0.0, 0.004),
            vec3(0.004, 0.0, 0.10),
            0.062 + wider,
            0.090 + wider,
        ),
        cone(
            vec3(0.062, 0.0, -0.005),
            vec3(0.128, 0.0, -0.080),
            0.032 + wider,
            0.008 + wider,
        ),
    ]
}

/// A man in shirt, trousers and boots.
pub fn townsman() -> Vec<Layer> {
    use Joint::*;
    const FINE: f32 = 0.0064;
    const BODY: f32 = 0.0135;
    let mut layers = Vec::new();
    layers.push(layer(
        Stuff::Skin,
        slot::SKIN,
        FINE,
        skull().and(neck()),
        features(),
    ));
    layers.push(layer(
        Stuff::Skin,
        slot::SKIN,
        FINE,
        hands(),
        Blobs::default(),
    ));
    let mut chest = Blobs::default();
    chest.one(
        Chest,
        0.03,
        egg(vec3(0.002, 0.0, 0.150), vec3(0.108, 0.140, 0.105)),
    );
    layers.push(
        layer(
            Stuff::Skin,
            slot::SKIN,
            0.0085,
            chest.and(neck()),
            Blobs::default(),
        )
        .until(3),
    );
    layers.extend(eyes());
    layers.extend(mouth_and_brows());
    layers.extend(hair());
    layers.extend(shoes());

    let mut hem = Blobs::default();
    hem.two(ThighL, 0.003, below(-0.38))
        .two(ShinL, 0.003, below(-0.330));
    hem.0.clear();
    hem.one(Spine, 0.004, above(0.045))
        .two(ShinL, 0.004, below(-0.345));
    layers.push(layer(
        Stuff::Cloth,
        slot::TROUSERS,
        BODY,
        legs()
            .and({
                let mut b = trunk();
                b.0.truncate(5);
                b
            })
            .grown(0.010),
        hem,
    ));

    const HEM: f32 = -0.115;
    let mut cuts = Blobs::default();
    cuts.two(ForearmL, 0.008, below(-0.236))
        .one(Pelvis, 0.012, below(HEM));
    let mut neckline = Blobs::default();
    for form in collar(0.0) {
        neckline.one(Neck, 0.006, form);
    }
    let whole = Blobs(cuts.0.clone()).and(Blobs(neckline.0.clone()));
    layers.push(layer(Stuff::Cloth, slot::SHIRT, BODY, shirt(), whole));

    // Bands round the neck, the wrists and the waist lie on the shirt.
    let mut band = neckline;
    let [ring, slit] = collar(0.016);
    // Whatever is in neither of the two wider forms goes: the ring first, then the slit on its own.
    let mut ring_only = Blobs(band.0.clone());
    ring_only.but(Neck, 0.002, ring);
    band.but(Neck, 0.002, slit).one(Neck, 0.002, above(0.030));
    for cut in [ring_only, band] {
        layers.push(layer(Stuff::Cloth, slot::TRIM, 0.0048, tunic().grown(0.0045), cut).until(2));
    }
    for side in [ForearmL, ForearmR] {
        let mut arm = sleeves().grown(0.0035);
        arm.0.retain(|b| b.joint == side as u8);
        let mut wrist = Blobs::default();
        wrist
            .one(side, 0.006, below(-0.241))
            .one(side, 0.006, above(-0.212));
        layers.push(layer(Stuff::Cloth, slot::TRIM, 0.0065, arm, wrist).until(3));
    }
    let mut waist = Blobs::default();
    waist
        .one(Spine, 0.008, above(0.016))
        .one(Spine, 0.008, below(-0.028));
    let belt = tunic().grown(0.006);
    let rest = rest();
    let middle = rest[Spine as usize].pos;
    let front = hit(
        &belt.0,
        &[],
        &rest,
        middle + vec3(0.4, 0.0, -0.006),
        Vec3::NEG_X,
    ) - middle;
    layers.push(layer(Stuff::Leather, slot::LEATHER, 0.0085, belt, waist));
    let mut buckle = Blobs::default();
    buckle.one(
        Spine,
        0.001,
        Form::Slab {
            c: front,
            half: vec3(0.006, 0.026, 0.025),
            turn: Quat::IDENTITY,
            round: 0.004,
        },
    );
    layers.push(layer(Stuff::Metal, slot::METAL, 0.0045, buckle, Blobs::default()).until(2));
    layers
}
