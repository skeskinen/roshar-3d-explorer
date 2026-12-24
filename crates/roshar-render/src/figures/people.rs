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
        let up: Option<Xf> = j.parent().map(|p| joints[p as usize]);
        // What is held stands upright.
        let turn = match (j, up) {
            (Joint::Held, Some(up)) => up.rot.inverse(),
            _ => turn,
        };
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
    /// Only what is on this joint.
    fn of(mut self, joint: Joint) -> Self {
        self.0.retain(|b| b.joint == joint as u8);
        self
    }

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
        drape: false,
        rods: false,
        blobs: blobs.0,
        cuts: cuts.0,
    }
}

impl Layer {
    fn piece(mut self, piece: u8) -> Self {
        self.piece = piece;
        self
    }

    fn draped(mut self) -> Self {
        self.drape = true;
        self
    }

    fn rods(mut self) -> Self {
        self.rods = true;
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

/// A limb that hangs down from its joint, cut off at a height, and nothing else that is far from it.
fn cut_off(z: f32) -> Form {
    Form::Slab {
        c: vec3(0.0, 0.0, z - 0.10),
        half: vec3(0.13, 0.13, 0.10),
        turn: Quat::IDENTITY,
        round: 0.002,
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

/// With heavy brows and a broad jaw, or softer ones.
#[derive(Clone, Copy, PartialEq)]
enum Face {
    Broad,
    Soft,
}

fn skull(face: Face) -> Blobs {
    use Joint::Head;
    // How far the jaw goes in, how much thicker brows and nose are.
    let (jaw, brow, nose) = match face {
        Face::Broad => (0.0, 0.009, 0.0105),
        Face::Soft => (0.006, 0.0065, 0.0088),
    };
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
            vec3(0.004, 0.050 - jaw, 0.018),
            vec3(0.070 - 0.5 * jaw, 0.016 - 0.5 * jaw, -0.030),
            0.018,
            0.013,
        ),
    )
    .one(
        Head,
        0.02,
        egg(vec3(0.080, 0.0, -0.030), vec3(0.015, 0.021 - jaw, 0.014)),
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
            brow,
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
            nose,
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
fn on_face(face: Face, y: f32, z: f32) -> Vec3 {
    let rest = rest();
    let head = rest[Joint::Head as usize].pos;
    hit(
        &skull(face).0,
        &features().0,
        &rest,
        head + vec3(0.2, y, z),
        Vec3::NEG_X,
    ) - head
}

fn eyes(face: Face) -> [Layer; 3] {
    use Joint::Head;
    let at = vec3(on_face(face, 0.0315, 0.0665).x - 0.0085, 0.0315, 0.0665);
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

fn mouth_and_brows(face: Face) -> [Layer; 2] {
    use Joint::Head;
    let at = |y: f32, z: f32, out: f32| on_face(face, y, z) + Vec3::X * out;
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

/// Both hands without their fingers.
fn palms() -> Blobs {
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
    b
}

/// Open hands.
fn hands() -> Blobs {
    use Joint::HandL;
    let mut b = palms();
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

/// Hands closed around a rod that goes from back to front across the palms.
fn fists() -> Blobs {
    use Joint::HandL;
    let mut b = palms();
    for (k, x) in [0.031f32, 0.0105, -0.0105, -0.030].into_iter().enumerate() {
        let r = [0.0095, 0.0098, 0.0094, 0.0084][k];
        // Around the middle of the rod.
        let around = [
            vec3(0.030, -0.006, 0.0),
            vec3(0.029, 0.018, 0.0),
            vec3(0.004, 0.030, 0.0),
            vec3(-0.020, 0.020, 0.0),
            vec3(-0.026, 0.002, 0.0),
        ]
        .map(|p| vec3(x, -0.0315 - p.y, -0.080 - p.x));
        let knuckle = vec3(x, -0.002, -0.088);
        b.two(HandL, 0.004, cone(knuckle, around[0], r * 1.05, r));
        for w in around.windows(2) {
            b.two(HandL, 0.004, cone(w[0], w[1], r, r * 0.97));
        }
    }
    b.two(
        HandL,
        0.012,
        cone(
            vec3(0.024, -0.008, -0.020),
            vec3(0.046, -0.036, -0.046),
            0.0150,
            0.0115,
        ),
    )
    .two(
        HandL,
        0.005,
        cone(
            vec3(0.046, -0.036, -0.046),
            vec3(0.030, -0.064, -0.066),
            0.0108,
            0.0090,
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
    pub const BUN: u8 = 4;
    pub const PLAIT: u8 = 5;
    pub const HEADSCARF: u8 = 6;
    pub const CAP: u8 = 7;
    pub const WAISTCOAT: u8 = 8;
    pub const APRON: u8 = 9;
    pub const CAPE: u8 = 10;
    pub const SPEAR: u8 = 11;
    pub const BASKET: u8 = 12;
    pub const SACK: u8 = 13;
    pub const HAND_L: u8 = 14;
    pub const HAND_R: u8 = 15;
    pub const FIST_L: u8 = 16;
    pub const FIST_R: u8 = 17;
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
    let lip = |y: f32, z: f32| on_face(Face::Broad, y, z);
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
        layer(Stuff::Hair, slot::HAIR, 0.0070, short, cut).piece(piece::SHORT_HAIR),
        layer(Stuff::Hair, slot::HAIR, 0.0078, long, face_cut()).piece(piece::LONG_HAIR),
        layer(Stuff::Hair, slot::HAIR, 0.0056, beard, mouth).piece(piece::BEARD),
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

const FINE: f32 = 0.0064;
const BODY: f32 = 0.0135;

/// Head, neck, hands and what a collar leaves free of the chest.
fn skin(face: Face) -> Vec<Layer> {
    let mut chest = Blobs::default();
    chest.one(
        Joint::Chest,
        0.03,
        egg(
            vec3(0.002, 0.0, 0.150),
            vec3(0.108, 0.140, 0.105) * if face == Face::Soft { 0.86 } else { 1.0 },
        ),
    );
    let skin =
        |cell: f32, blobs: Blobs, cuts: Blobs| layer(Stuff::Skin, slot::SKIN, cell, blobs, cuts);
    let mut layers = vec![
        skin(FINE, skull(face).and(neck()), features()),
        skin(0.0085, chest.and(neck()), Blobs::default()).until(3),
    ];
    for (joint, open, shut) in [
        (Joint::HandL, piece::HAND_L, piece::FIST_L),
        (Joint::HandR, piece::HAND_R, piece::FIST_R),
    ] {
        layers.push(skin(0.0074, hands().of(joint), Blobs::default()).piece(open));
        layers.push(skin(0.0074, fists().of(joint), Blobs::default()).piece(shut));
    }
    layers.extend(eyes(face));
    layers.extend(mouth_and_brows(face));
    layers
}

/// Trousers down into the boots, and those.
fn trousers_and_boots() -> Vec<Layer> {
    use Joint::*;
    let mut hem = Blobs::default();
    hem.one(Spine, 0.004, above(0.045))
        .two(ShinL, 0.004, below(-0.345));
    let mut hips = trunk();
    hips.0.truncate(5);
    let cloth = legs().and(hips).grown(0.010);
    let mut layers = vec![layer(Stuff::Cloth, slot::TROUSERS, BODY, cloth, hem)];
    layers.extend(shoes());
    layers
}

/// The part of a garment between two heights in the frame of the spine, a little outside it.
fn girdle(stuff: Stuff, slot: u8, of: Blobs, (low, high): (f32, f32)) -> Layer {
    let mut cuts = Blobs::default();
    cuts.one(Joint::Spine, 0.008, above(high))
        .one(Joint::Spine, 0.008, below(low));
    layer(stuff, slot, 0.0085, of.grown(0.006), cuts)
}

/// A buckle where the front of a girdle is.
fn buckle(girdle: &Layer) -> Layer {
    let rest = rest();
    let middle = rest[Joint::Spine as usize].pos;
    let from = middle + vec3(0.4, 0.0, -0.006);
    let c = hit(&girdle.blobs, &[], &rest, from, Vec3::NEG_X) - middle;
    let mut buckle = Blobs::default();
    buckle.one(
        Joint::Spine,
        0.001,
        Form::Slab {
            c,
            half: vec3(0.006, 0.026, 0.025),
            turn: Quat::IDENTITY,
            round: 0.004,
        },
    );
    layer(Stuff::Metal, slot::METAL, 0.0045, buckle, Blobs::default()).until(2)
}

/// A band round the end of a sleeve.
fn cuff(side: Joint, sleeves: Blobs, (low, high): (f32, f32)) -> Layer {
    let mut arm = sleeves.grown(0.0035);
    arm.0.retain(|b| b.joint == side as u8);
    let mut wrist = Blobs::default();
    wrist
        .one(side, 0.006, below(low))
        .one(side, 0.006, above(high));
    layer(Stuff::Cloth, slot::TRIM, 0.0065, arm, wrist).until(3)
}

fn neckline() -> Blobs {
    let mut b = Blobs::default();
    for form in collar(0.0) {
        b.one(Joint::Neck, 0.006, form);
    }
    b
}

/// A band round the neck of a garment.
fn neckband(of: impl Fn() -> Blobs) -> [Layer; 2] {
    use Joint::Neck;
    let [ring, slit] = collar(0.016);
    // Whatever is in neither of the two wider forms goes: the ring first, then the slit on its own.
    let (mut ring_only, mut slit_only) = (neckline(), neckline());
    ring_only.but(Neck, 0.002, ring);
    slit_only
        .but(Neck, 0.002, slit)
        .one(Neck, 0.002, above(0.030));
    [ring_only, slit_only]
        .map(|cut| layer(Stuff::Cloth, slot::TRIM, 0.0048, of().grown(0.0045), cut).until(2))
}

/// A round felt cap with a rolled rim.
fn cap() -> [Layer; 2] {
    use Joint::Head;
    let tilt = Quat::from_rotation_y(-0.16);
    let mut crown = Blobs::default();
    crown.one(
        Head,
        0.01,
        Form::Egg {
            c: vec3(-0.012, 0.0, 0.122),
            r: vec3(0.112, 0.092, 0.082),
            turn: tilt,
        },
    );
    let mut cut = Blobs::default();
    cut.one(
        Head,
        0.004,
        Form::Beyond {
            c: vec3(-0.012, 0.0, 0.112),
            n: tilt * Vec3::NEG_Z,
        },
    );
    let mut rim = Blobs::default();
    for k in 0..16 {
        let at = |k: i32| {
            let a = k as f32 * std::f32::consts::TAU / 16.0;
            vec3(-0.012, 0.0, 0.116) + tilt * vec3(a.cos() * 0.110, a.sin() * 0.090, 0.0)
        };
        rim.one(Head, 0.004, cone(at(k), at(k + 1), 0.0135, 0.0135));
    }
    [
        layer(Stuff::Cloth, slot::COAT, 0.0100, crown, cut).piece(piece::CAP),
        layer(Stuff::Cloth, slot::TRIM, 0.0100, rim, Blobs::default()).piece(piece::CAP),
    ]
}

/// A man in shirt, trousers and boots.
pub fn townsman() -> Vec<Layer> {
    use Joint::*;
    let mut layers = skin(Face::Broad);
    layers.extend(hair());
    layers.extend(basket());
    layers.push(sack());
    layers.push(cape());
    layers.extend(cap());
    layers.extend(trousers_and_boots());

    const HEM: f32 = -0.115;
    let mut cuts = neckline();
    cuts.two(ForearmL, 0.008, below(-0.236))
        .one(Pelvis, 0.012, below(HEM));
    layers.push(layer(Stuff::Cloth, slot::SHIRT, BODY, shirt(), cuts));
    layers.extend(neckband(tunic));
    layers.extend([ForearmL, ForearmR].map(|side| cuff(side, sleeves(), (-0.241, -0.212))));
    let belt = girdle(Stuff::Leather, slot::LEATHER, tunic(), (-0.028, 0.016));
    layers.push(buckle(&belt));
    layers.push(belt);

    // Open in front, without sleeves, down to the belt.
    let mut open = Blobs::default();
    open.one(Spine, 0.006, below(0.014))
        .one(Neck, 0.006, collar(0.012)[0])
        .one(
            Chest,
            0.006,
            cone(vec3(0.13, 0.0, 0.26), vec3(0.15, 0.0, -0.20), 0.075, 0.045),
        )
        .two(
            UpperArmL,
            0.006,
            cone(vec3(0.0, 0.03, 0.06), vec3(0.0, 0.03, -0.30), 0.070, 0.070),
        );
    layers.push(
        layer(Stuff::Cloth, slot::COAT, 0.0130, tunic().grown(0.009), open).piece(piece::WAISTCOAT),
    );
    layers
}

/// A short cape down the back, tied in front.
fn cape() -> Layer {
    use Joint::Chest;
    let mut b = Blobs::default();
    b.two(
        Chest,
        0.05,
        cone(
            vec3(-0.020, 0.030, 0.254),
            vec3(-0.030, 0.150, 0.205),
            0.055,
            0.062,
        ),
    )
    .two(
        Chest,
        0.05,
        cone(
            vec3(0.030, 0.045, 0.235),
            vec3(0.075, 0.020, 0.170),
            0.046,
            0.034,
        ),
    )
    .one(
        Chest,
        0.06,
        egg(vec3(-0.085, 0.0, 0.110), vec3(0.070, 0.180, 0.140)),
    )
    .two(
        Chest,
        0.06,
        cone(
            vec3(-0.110, 0.085, 0.080),
            vec3(-0.165, 0.110, -0.330),
            0.062,
            0.080,
        ),
    )
    .one(
        Chest,
        0.06,
        cone(
            vec3(-0.120, 0.0, 0.080),
            vec3(-0.178, 0.0, -0.330),
            0.062,
            0.075,
        ),
    );
    let mut cut = Blobs::default();
    cut.one(Joint::Neck, 0.006, collar(0.012)[0])
        .one(Chest, 0.006, below(-0.340));
    layer(Stuff::Cloth, slot::COAT, 0.0180, b, cut).piece(piece::CAPE)
}

/// A shallow basket before the belly, with loaves and roots in it. The hands hold its sides, see `Act::Basket`.
fn basket() -> [Layer; 3] {
    use Joint::Chest;
    let c = vec3(0.370, 0.0, -0.175);
    let mut bowl = Blobs::default();
    bowl.one(Chest, 0.01, egg(c, vec3(0.180, 0.152, 0.125)));
    let mut cut = Blobs::default();
    cut.one(Chest, 0.004, above(c.z + 0.052))
        .one(Chest, 0.006, below(c.z - 0.105));
    let mut rim = Blobs::default();
    for k in 0..20 {
        let at = |k: i32| {
            let a = k as f32 * std::f32::consts::TAU / 20.0;
            c + vec3(a.cos() * 0.168, a.sin() * 0.142, 0.054)
        };
        rim.one(Chest, 0.003, cone(at(k), at(k + 1), 0.0115, 0.0115));
    }
    let mut goods = Blobs::default();
    for k in 0..9 {
        let a = k as f32 * 2.399_963;
        let r = ((k as f32 + 0.3) / 9.0).sqrt() * 0.105;
        let at = c + vec3(a.cos() * r * 1.15, a.sin() * r, 0.062 + 0.016 * chance(k));
        goods.one(
            Chest,
            0.004,
            Form::Egg {
                c: at,
                r: vec3(0.046 + 0.022 * chance(k + 3), 0.032, 0.030),
                turn: Quat::from_rotation_z(a * 1.7),
            },
        );
    }
    let part =
        |stuff, slot, cell, blobs, cuts| layer(stuff, slot, cell, blobs, cuts).piece(piece::BASKET);
    [
        part(Stuff::Leather, slot::METAL, 0.0145, bowl, cut),
        part(Stuff::Leather, slot::LEATHER, 0.0105, rim, Blobs::default()).until(3),
        part(
            Stuff::Leather,
            slot::TROUSERS,
            0.0095,
            goods,
            Blobs::default(),
        )
        .until(3),
    ]
}

/// A full sack on the left shoulder, see `Act::Sack`.
fn sack() -> Layer {
    use Joint::Chest;
    let mut b = Blobs::default();
    b.one(
        Chest,
        0.05,
        egg(vec3(-0.080, 0.190, 0.385), vec3(0.215, 0.105, 0.105)),
    )
    .one(
        Chest,
        0.05,
        egg(vec3(-0.215, 0.195, 0.330), vec3(0.120, 0.105, 0.120)),
    )
    .one(
        Chest,
        0.03,
        egg(vec3(0.100, 0.186, 0.385), vec3(0.090, 0.075, 0.070)),
    )
    .one(
        Chest,
        0.02,
        egg(vec3(0.200, 0.182, 0.385), vec3(0.036, 0.048, 0.050)),
    );
    layer(Stuff::Cloth, slot::TRIM, 0.0180, b, Blobs::default()).piece(piece::SACK)
}

/// A bodice that follows the waist.
fn bodice() -> Blobs {
    use Joint::*;
    let mut b = Blobs::default();
    b.one(
        Chest,
        0.05,
        egg(vec3(0.000, 0.0, 0.085), vec3(0.106, 0.134, 0.165)),
    )
    .one(
        Chest,
        0.05,
        egg(vec3(-0.010, 0.0, 0.165), vec3(0.090, 0.146, 0.076)),
    )
    .two(
        Chest,
        0.035,
        egg(vec3(0.058, 0.060, 0.072), vec3(0.066, 0.068, 0.066)),
    )
    .two(
        Chest,
        0.05,
        cone(
            vec3(-0.018, 0.030, 0.250),
            vec3(-0.014, 0.125, 0.208),
            0.041,
            0.040,
        ),
    )
    .one(
        Spine,
        0.07,
        egg(vec3(0.002, 0.0, 0.050), vec3(0.094, 0.120, 0.150)),
    );
    b
}

/// A skirt to the ankles that both legs carry.
fn skirt() -> Blobs {
    use Joint::*;
    let mut b = Blobs::default();
    b.one(
        Pelvis,
        0.07,
        egg(vec3(-0.008, 0.0, 0.055), vec3(0.116, 0.150, 0.120)),
    )
    .two(
        Pelvis,
        0.06,
        egg(vec3(-0.036, 0.060, -0.030), vec3(0.112, 0.106, 0.120)),
    )
    .two(
        ThighL,
        0.10,
        cone(
            vec3(0.000, -0.012, -0.02),
            vec3(0.004, -0.030, -0.40),
            0.112,
            0.136,
        ),
    )
    .two(
        ShinL,
        0.10,
        cone(
            vec3(0.004, -0.030, 0.02),
            vec3(0.000, -0.045, -0.46),
            0.134,
            0.172,
        ),
    );
    b
}

/// The right sleeve ends at the wrist. The left one is longer and covers the hand, as is the custom in much of the world.
fn dress_sleeves() -> Blobs {
    use Joint::*;
    let mut b = sleeves();
    b.one(
        HandL,
        0.03,
        cone(
            vec3(0.006, -0.002, 0.02),
            vec3(0.016, -0.014, -0.170),
            0.047,
            0.070,
        ),
    );
    b
}

fn womans_hair() -> Vec<Layer> {
    use Joint::*;
    let mut all = Blobs::default();
    all.one(
        Head,
        0.02,
        egg(vec3(-0.009, 0.0, 0.093), vec3(0.099, 0.077, 0.089) + 0.004),
    )
    .one(
        Head,
        0.03,
        egg(vec3(-0.034, 0.0, 0.052), vec3(0.070, 0.070, 0.070)),
    );
    // Combed back from the brow, on both sides of a parting.
    for k in 0..15 {
        let t = (k as f32 + 0.5) / 15.0;
        let from = vec3(0.080 - 0.07 * t, 0.006 + 0.066 * t, 0.158 - 0.062 * t * t);
        let to = vec3(-0.085, 0.020 + 0.040 * t, 0.120 - 0.090 * t);
        let mid = from.lerp(to, 0.5) - vec3(-0.006, 0.0, 0.092);
        let mid =
            vec3(-0.006, 0.0, 0.092) + mid / (mid / vec3(0.099, 0.077, 0.089)).length() * 1.05;
        all.two(Head, 0.006, cone(from, mid, 0.0095, 0.0110)).two(
            Head,
            0.006,
            cone(mid, to, 0.0110, 0.0100),
        );
    }
    let mut cut = Blobs::default();
    cut.one(
        Head,
        0.006,
        egg(vec3(0.125, 0.0, 0.040), vec3(0.070, 0.070, 0.086)),
    )
    .two(
        Head,
        0.006,
        egg(vec3(0.056, 0.085, 0.006), vec3(0.046, 0.040, 0.062)),
    )
    .two(
        Head,
        0.006,
        egg(vec3(0.004, 0.092, 0.040), vec3(0.019, 0.020, 0.028)),
    );
    let hair =
        |blobs, cuts, piece| layer(Stuff::Hair, slot::HAIR, 0.0064, blobs, cuts).piece(piece);

    let mut bun = Blobs::default();
    for k in 0..12 {
        let at = |k: i32| {
            let a = k as f32 * 0.9;
            let r = 0.032 * (1.0 - k as f32 / 16.0);
            vec3(-0.112 - 0.0022 * k as f32, a.cos() * r, 0.082 + a.sin() * r)
        };
        bun.one(Head, 0.004, cone(at(k), at(k + 1), 0.0165, 0.0160));
    }
    let mut plait = Blobs::default();
    // Down over the back, thinner and thinner.
    let rest = rest();
    for k in 0..15 {
        let t = k as f32 / 14.0;
        let p = vec3(-0.100, 0.0, 1.605).lerp(vec3(-0.152, 0.0, 1.215), t)
            + vec3(
                -0.030 * (t * std::f32::consts::PI).sin() + 0.02 * t,
                0.0,
                0.0,
            );
        let joint = if t < 0.12 {
            Head
        } else if t < 0.30 {
            Neck
        } else {
            Chest
        };
        let side = if k % 2 == 0 { 0.011 } else { -0.011 };
        plait.one(
            joint,
            0.006,
            Form::Egg {
                c: p - rest[joint as usize].pos + vec3(0.0, side, 0.0),
                r: vec3(0.017, 0.016, 0.024) * (1.1 - 0.4 * t),
                turn: Quat::from_rotation_x(side.signum() * 0.5),
            },
        );
    }

    // A cloth over the hair, knotted behind.
    let mut scarf = Blobs::default();
    scarf
        .one(
            Head,
            0.02,
            egg(vec3(-0.012, 0.0, 0.097), vec3(0.122, 0.099, 0.110)),
        )
        .one(
            Head,
            0.04,
            egg(vec3(-0.050, 0.0, 0.030), vec3(0.074, 0.076, 0.080)),
        )
        .one(
            Neck,
            0.05,
            cone(
                vec3(-0.070, 0.0, 0.060),
                vec3(-0.075, 0.0, -0.010),
                0.052,
                0.060,
            ),
        )
        .one(
            Chest,
            0.05,
            egg(vec3(-0.090, 0.0, 0.190), vec3(0.040, 0.085, 0.080)),
        );
    let mut face = Blobs::default();
    face.one(
        Head,
        0.006,
        egg(vec3(0.120, 0.0, 0.036), vec3(0.074, 0.074, 0.096)),
    )
    .two(
        Head,
        0.006,
        egg(vec3(0.060, 0.080, -0.010), vec3(0.050, 0.044, 0.070)),
    );
    vec![
        hair(all, cut, 0),
        hair(bun, Blobs::default(), piece::BUN),
        hair(plait, Blobs::default(), piece::PLAIT),
        layer(Stuff::Cloth, slot::COAT, 0.0095, scarf, face).piece(piece::HEADSCARF),
    ]
}

/// A woman in a long dress with a sash.
pub fn townswoman() -> Vec<Layer> {
    use Joint::*;
    let mut layers = skin(Face::Soft);
    layers.extend(womans_hair());
    layers.extend(shoes());

    // Seen when she runs.
    let mut stockings = legs();
    stockings
        .0
        .retain(|b| b.joint == ShinL as u8 || b.joint == ShinR as u8);
    let mut ankle = Blobs::default();
    ankle.two(ShinL, 0.004, below(-0.345));
    layers.push(layer(
        Stuff::Cloth,
        slot::TROUSERS,
        BODY,
        stockings.grown(0.006),
        ankle,
    ));

    let hem = |low: f32, high: Option<f32>| {
        let mut cuts = Blobs::default();
        cuts.one(Pelvis, 0.004, below(low));
        if let Some(high) = high {
            cuts.one(Pelvis, 0.004, above(high));
        }
        cuts
    };
    // Bodice and skirt meet under the sash.
    let mut cuts = neckline();
    cuts.one(ForearmR, 0.008, cut_off(-0.236))
        .one(HandL, 0.008, cut_off(-0.135))
        .one(
            Pelvis,
            0.004,
            Form::Slab {
                c: vec3(0.0, 0.0, -0.890),
                half: vec3(0.40, 0.26, 1.00),
                turn: Quat::IDENTITY,
                round: 0.002,
            },
        );
    let dress = || bodice().and(skirt());
    let cloth = |blobs, cuts| layer(Stuff::Cloth, slot::SHIRT, BODY, blobs, cuts);
    let mut upper = dress().and(dress_sleeves());
    upper
        .0
        .retain(|b| ![ThighL, ThighR, ShinL, ShinR].contains(&Joint::ALL[b.joint as usize]));
    layers.push(cloth(upper, cuts));
    let mut cuts = hem(-0.835, None);
    cuts.one(Pelvis, 0.004, above(0.150));
    layers.push(layer(Stuff::Cloth, slot::SHIRT, 0.0180, dress(), cuts).draped());
    layers.extend(neckband(bodice));
    layers.push(cuff(ForearmR, sleeves(), (-0.241, -0.212)));
    layers.push(cuff(HandL, dress_sleeves(), (-0.140, -0.108)));
    layers.push(
        layer(
            Stuff::Cloth,
            slot::TRIM,
            0.0120,
            skirt().grown(0.004),
            hem(-0.839, Some(-0.795)),
        )
        .draped()
        .until(3),
    );
    layers.push(girdle(Stuff::Cloth, slot::TRIM, dress(), (0.005, 0.062)));
    let mut end = Blobs::default();
    // The loose end of the sash hangs from a knot at the left hip.
    end.one(
        Pelvis,
        0.01,
        egg(vec3(0.094, 0.100, 0.128), vec3(0.022, 0.024, 0.022)),
    )
    .one(
        ThighL,
        0.02,
        cone(
            vec3(0.100, 0.012, 0.122),
            vec3(0.154, 0.018, -0.140),
            0.014,
            0.022,
        ),
    );
    layers.push(
        layer(Stuff::Cloth, slot::TRIM, 0.0085, end, Blobs::default())
            .draped()
            .until(3),
    );

    let mut front = Blobs::default();
    front
        .one(
            Pelvis,
            0.006,
            Form::Beyond {
                c: vec3(0.040, 0.0, 0.0),
                n: Vec3::NEG_X,
            },
        )
        .one(Spine, 0.006, above(0.030))
        .two(ShinL, 0.006, below(-0.130));
    layers.push(
        layer(
            Stuff::Cloth,
            slot::COAT,
            0.0150,
            dress().grown(0.008),
            front,
        )
        .draped()
        .piece(piece::APRON),
    );
    layers.extend(basket());
    layers.push(cape());
    layers
}

/// A town guard of our own design: a quilted coat to the knees, a plain breastplate, a brimmed helmet with a low crest,
/// and a short sword at the side.
pub fn guard() -> Vec<Layer> {
    use Joint::*;
    let mut layers = skin(Face::Broad);
    layers.extend(hair().into_iter().filter(|l| l.piece != piece::LONG_HAIR));
    layers.extend(trousers_and_boots());

    let coat = || {
        let mut b = tunic().grown(0.006);
        b.two(
            ThighL,
            0.07,
            cone(
                vec3(0.004, -0.006, -0.06),
                vec3(0.006, 0.0, -0.36),
                0.116,
                0.124,
            ),
        );
        b
    };
    let mut cuts = Blobs::default();
    cuts.one(Neck, 0.006, collar(0.004)[0])
        .two(ForearmL, 0.008, below(-0.236))
        .two(ThighL, 0.010, below(-0.345))
        // Slit in front and behind, to ride and run.
        .one(
            Pelvis,
            0.010,
            cone(vec3(0.16, 0.0, -0.17), vec3(0.18, 0.0, -0.46), 0.004, 0.060),
        )
        .one(
            Pelvis,
            0.010,
            cone(
                vec3(-0.18, 0.0, -0.17),
                vec3(-0.18, 0.0, -0.46),
                0.004,
                0.060,
            ),
        );
    layers.push(layer(
        Stuff::Cloth,
        slot::COAT,
        BODY,
        coat().and(sleeves().grown(0.006)),
        cuts,
    ));
    layers.extend(
        [ForearmL, ForearmR].map(|side| cuff(side, sleeves().grown(0.006), (-0.241, -0.180))),
    );

    // Two plates, held at the shoulders and under the arms.
    let mut plate = coat();
    plate
        .0
        .retain(|b| [Chest as u8, Spine as u8].contains(&b.joint));
    let mut plate = plate.grown(0.010);
    plate.one(
        Chest,
        0.05,
        egg(vec3(0.030, 0.0, 0.090), vec3(0.128, 0.120, 0.130)),
    );
    let mut free = Blobs::default();
    free.one(
        Neck,
        0.006,
        cone(vec3(0.0, 0.0, -0.05), vec3(0.02, 0.0, 0.10), 0.080, 0.110),
    )
    .one(Spine, 0.006, below(0.020))
    .two(
        UpperArmL,
        0.006,
        cone(vec3(0.0, 0.02, 0.08), vec3(0.0, 0.02, -0.30), 0.085, 0.085),
    );
    layers.push(layer(Stuff::Metal, slot::METAL, 0.0095, plate, free));
    let mut straps = Blobs::default();
    straps.two(
        Chest,
        0.01,
        Form::Slab {
            c: vec3(-0.004, 0.088, 0.262),
            half: vec3(0.085, 0.021, 0.009),
            turn: Quat::from_rotation_x(-0.42),
            round: 0.006,
        },
    );
    layers.push(
        layer(
            Stuff::Leather,
            slot::LEATHER,
            0.0070,
            straps,
            Blobs::default(),
        )
        .until(3),
    );
    let belt = girdle(Stuff::Leather, slot::LEATHER, coat(), (-0.035, 0.012));
    layers.push(buckle(&belt));
    layers.push(belt);

    let mut dome = Blobs::default();
    dome.one(
        Head,
        0.01,
        egg(vec3(-0.006, 0.0, 0.105), vec3(0.116, 0.098, 0.112)),
    )
    // The crest from the brow to the nape.
    .one(
        Head,
        0.012,
        Form::Slab {
            c: vec3(-0.008, 0.0, 0.196),
            half: vec3(0.070, 0.006, 0.026),
            turn: Quat::from_rotation_y(-0.06),
            round: 0.005,
        },
    );
    let mut rim = Blobs::default();
    let brim = vec3(-0.004, 0.0, 0.106);
    rim.one(
        Head,
        0.004,
        Form::Beyond {
            c: brim,
            n: Vec3::NEG_Z,
        },
    );
    layers.push(layer(Stuff::Metal, slot::METAL, 0.0075, dome, rim));
    let mut around = Blobs::default();
    around.one(
        Head,
        0.004,
        Form::Egg {
            c: brim,
            r: vec3(0.166, 0.142, 0.0105),
            turn: Quat::from_rotation_y(0.05),
        },
    );
    layers.push(layer(
        Stuff::Metal,
        slot::METAL,
        0.0060,
        around,
        Blobs::default(),
    ));
    let mut chin = Blobs::default();
    chin.two(
        Head,
        0.002,
        cone(
            vec3(0.012, 0.079, 0.100),
            vec3(0.030, 0.060, 0.000),
            0.0050,
            0.0050,
        ),
    )
    .two(
        Head,
        0.002,
        cone(
            vec3(0.030, 0.060, 0.000),
            vec3(0.052, 0.0, -0.050),
            0.0050,
            0.0050,
        ),
    );
    layers.push(
        layer(
            Stuff::Leather,
            slot::LEATHER,
            0.0045,
            chin,
            Blobs::default(),
        )
        .until(2),
    );

    // The sheath hangs from the belt on the left, its tip back.
    let (mouth, tip) = (vec3(0.045, 0.178, 0.050), vec3(-0.215, 0.232, -0.420));
    let way = (mouth - tip).normalize();
    let turn = Quat::from_rotation_arc(Vec3::Z, way);
    let mut sheath = Blobs::default();
    sheath.one(
        Pelvis,
        0.004,
        Form::Slab {
            c: (mouth + tip) * 0.5,
            half: vec3(0.026, 0.011, (mouth - tip).length() * 0.5),
            turn,
            round: 0.009,
        },
    );
    layers.push(
        layer(
            Stuff::Leather,
            slot::LEATHER,
            0.0085,
            sheath,
            Blobs::default(),
        )
        .until(3),
    );
    let mut hilt = Blobs::default();
    hilt.one(
        Pelvis,
        0.003,
        cone(mouth + way * 0.018, mouth + way * 0.118, 0.0115, 0.0100),
    )
    .one(Pelvis, 0.003, egg(mouth + way * 0.130, Vec3::splat(0.0180)))
    .one(
        Pelvis,
        0.003,
        Form::Slab {
            c: mouth + way * 0.014,
            half: vec3(0.055, 0.011, 0.008),
            turn,
            round: 0.006,
        },
    );
    layers.push(layer(Stuff::Metal, slot::TRIM, 0.0062, hilt, Blobs::default()).until(3));

    // The spear is held at its balance.
    let mut shaft = Blobs::default();
    shaft.one(
        Held,
        0.002,
        cone(
            vec3(0.0, 0.0, -1.240),
            vec3(0.0, 0.0, 0.900),
            0.0165,
            0.0140,
        ),
    );
    let mut head = Blobs::default();
    head.one(
        Held,
        0.006,
        Form::Egg {
            c: vec3(0.0, 0.0, 1.020),
            r: vec3(0.030, 0.0085, 0.150),
            turn: Quat::IDENTITY,
        },
    )
    .one(
        Held,
        0.006,
        cone(vec3(0.0, 0.0, 0.830), vec3(0.0, 0.0, 0.930), 0.0175, 0.0120),
    )
    .one(
        Held,
        0.004,
        cone(
            vec3(0.0, 0.0, -1.245),
            vec3(0.0, 0.0, -1.170),
            0.0175,
            0.0165,
        ),
    );
    layers.push(
        layer(
            Stuff::Leather,
            slot::LEATHER,
            0.0120,
            shaft,
            Blobs::default(),
        )
        .rods()
        .piece(piece::SPEAR),
    );
    layers
        .push(layer(Stuff::Metal, slot::METAL, 0.0062, head, Blobs::default()).piece(piece::SPEAR));
    layers
}
