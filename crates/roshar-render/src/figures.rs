//! People: skinned meshes, instanced, posed by `roshar_figure`.
//!
//! The joints of every figure in view are a row of a small float texture that the vertex shader reads, since storage
//! buffers do not exist in WebGL2.

mod beasts;
mod flyers;
mod giants;
mod people;
mod sculpt;

use std::{collections::HashMap, ops::Range};

use glam::{DVec2, DVec3, Mat3, Mat4, Quat, Vec3};
use roshar_figure::{
    Act, Body, Follower, JOINTS, Joint, Pose, State, Xf,
    beast::{self, Beast, Treader},
    pose,
    sheetwing::{self, Sheetwing},
    tarnback::Tarnback,
};
use roshar_pack::WorldPack;
use wgpu::util::DeviceExt;

use crate::{DEPTH_FORMAT, SAMPLE_COUNT, View, lod::Frustum};
use sculpt::{FigureVertex, Layer, Mesh, sculpt};

pub use beasts::{BRIDGE_M, bearers, load};
pub use people::{piece, slot};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const FIGURE_WGSL: &str = include_str!("shaders/figure.wgsl");

/// Colours of a figure.
pub const SLOTS: usize = 12;
/// Texels of a row: three for each joint, then the colours, then the pieces it has.
const ROW: usize = JOINTS * 3 + SLOTS + 1;
/// Figures drawn at once.
const MOST: usize = 1024;
/// How much larger the cells of the meshes are at each level of detail, the height on screen, in pixels, down to
/// which it is used, and how many figures may have it or a finer one, the nearest first.
const LEVELS: [(f32, f32, usize); 4] = [
    (1.0, 420.0, 6),
    (2.0, 170.0, 40),
    (3.6, 60.0, 200),
    (6.5, 0.0, MOST),
];
/// Smaller ones are not drawn.
const LEAST_PX: f32 = 2.5;
/// How far the steps of giants are heard.
const HEARD_M: f32 = 350.0;

/// Which body and clothes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Townsman,
    Townswoman,
    Guard,
    /// A draught animal, and the cart it may have.
    Bandback,
    /// A giant with a bowl on its back.
    Tarnback,
    /// Flat, and in the air.
    Sheetwing,
    /// What a crew carries.
    Bridge,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Townsman,
        Kind::Townswoman,
        Kind::Guard,
        Kind::Bandback,
        Kind::Tarnback,
        Kind::Sheetwing,
        Kind::Bridge,
    ];

    fn layers(self) -> Vec<Layer> {
        match self {
            Kind::Townsman => people::townsman(),
            Kind::Townswoman => people::townswoman(),
            Kind::Guard => people::guard(),
            Kind::Bandback => beasts::bandback(),
            Kind::Tarnback => giants::tarnback(),
            Kind::Sheetwing => flyers::sheetwing(),
            Kind::Bridge => beasts::bridge(),
        }
    }

    fn rest(self) -> [Xf; JOINTS] {
        match self {
            Kind::Bandback => beasts::rest(),
            Kind::Tarnback => roshar_figure::tarnback::rest(),
            Kind::Sheetwing => roshar_figure::sheetwing::rest(),
            Kind::Bridge => [Xf::default(); JOINTS],
            _ => people::rest(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Looks {
    /// Linear colours, by `slot`.
    pub colours: [Vec3; SLOTS],
    /// Bit `1 << n` for every piece `n` that it has, see `piece`.
    pub pieces: u32,
}

/// A colour as painters give it.
fn rgb(hex: u32) -> Vec3 {
    let c = |shift: u32| ((hex >> shift & 255) as f32 / 255.0).powf(2.2);
    Vec3::new(c(16), c(8), c(0))
}

/// Evenly spread over `0..1`, another one for every `k`.
pub(crate) fn chance(seed: u32, k: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / (1 << 24) as f32
}

fn pick(from: &[u32], seed: u32, k: u32) -> Vec3 {
    let c = rgb(from[(chance(seed, k) * from.len() as f32) as usize]);
    c * (0.88 + 0.24 * chance(seed, k + 100))
}

/// Where someone is from, which their colours follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Folk {
    #[default]
    East,
    /// The dry south-west: bright cloth in warm colours.
    West,
    /// The far west beyond the mountains: fair skin, undyed wool and one bright piece.
    Shin,
    /// The north-west: fair hair, blues and whites.
    North,
}

/// Skin, hair, shirts and dresses, coats and scarves, trimmings.
type Palette = [&'static [u32]; 5];

impl Folk {
    fn palette(self) -> Palette {
        match self {
            Folk::East => [
                &[0x9E7258, 0x94684E, 0xA87E64, 0x86604A],
                &[0x231B17, 0x2A211C, 0x1D1816, 0x3A2C22],
                &[
                    0xA39A86, 0x8A7E68, 0x5F6B70, 0x6E4A3A, 0x515A45, 0x94897A, 0x44566E, 0x6A3440,
                ],
                &[0x4F5D74, 0x6B5B45, 0x5A6A4E, 0x7A4A3C, 0x8C8370, 0x4A4550],
                &[0x5A4636, 0x3E4650, 0x6E6250, 0x4A3A44, 0x8A7444],
            ],
            Folk::West => [
                &[0x5E4030, 0x6A4835, 0x523628, 0x74503A],
                &[0x17120F, 0x1E1814, 0x241B15],
                &[
                    0xB3A27E, 0x8E5830, 0x9C7436, 0x74352A, 0xB8AE98, 0x365854, 0x64405A,
                ],
                &[0x94702E, 0x7C382A, 0x2C5656, 0xA48648, 0x58344C],
                &[0xAC8C48, 0x2A4A50, 0x702C28, 0xB8AE96],
            ],
            Folk::Shin => [
                &[0xB48E76, 0xAC846C, 0xBC9882],
                &[0x4A3524, 0x6A4C30, 0x352619, 0x7A5C3A],
                &[0xA89F8A, 0x9A907A, 0x8C846E, 0xB0A898],
                &[0x8C4030, 0x42643C, 0xA08034, 0x365A7E],
                &[0x7A6A50, 0x8C4030, 0x5A7A4A],
            ],
            Folk::North => [
                &[0xB08A60, 0xA67E58, 0xBC9870],
                &[0x94743A, 0xA08042, 0x82652F, 0x8A6A3A],
                &[0xA8ACAA, 0x4E687E, 0x384F68, 0x84908E, 0x6A5A7A, 0x90805E],
                &[0x3A5470, 0xA08A5A, 0x6A8A8A, 0x54486A],
                &[0xA88E48, 0x2E425A, 0xB0B0A8],
            ],
        }
    }
}

impl Looks {
    fn beast(seed: u32, cart: bool) -> Self {
        let mut colours = [Vec3::splat(0.2); SLOTS];
        let mut set = |slot: u8, from: &[u32], k: u32| {
            colours[slot as usize] = pick(from, seed, k);
        };
        set(slot::SKIN, &[0x6E6056, 0x625852, 0x766654], 1);
        set(slot::LIPS, &[0x6A5048], 2);
        // Bands of two colours.
        set(slot::COAT, &[0x4C5050, 0x504C4A, 0x4C4E42, 0x54483E], 3);
        set(slot::TRIM, &[0x6C6250, 0x685A4C, 0x706854], 4);
        set(slot::SHOES, &[0x3E3834, 0x4A4038], 5);
        set(slot::IRIS, &[0x18120E], 6);
        set(slot::LEATHER, &[0x4A2F1C, 0x5B3C24], 7);
        set(slot::METAL, &[0x3A3836], 8);
        set(slot::HAIR, &[0x74604A, 0x6A5C4C, 0x7C6A54], 9);
        set(slot::SHIRT, &[0xA8987A, 0x988868, 0xB0A488], 10);
        set(slot::TROUSERS, &[0x86704E, 0x786244], 11);
        set(slot::WHITE, &[0x9A8654, 0x8C7A4C], 12);
        let goods = [0, 1 << load::SACKS, 1 << load::CRATES, 1 << load::STRAW];
        let goods = goods[(chance(seed, 13) * 4.0) as usize];
        Self {
            colours,
            pieces: if cart { 1 << load::CART | goods } else { 0 },
        }
    }

    fn sheetwing(seed: u32) -> Self {
        let mut colours = [Vec3::splat(0.2); SLOTS];
        let mut set = |slot: u8, from: &[u32], k: u32| {
            colours[slot as usize] = pick(from, seed, k);
        };
        // The bars go with the back.
        let sort = (chance(seed, 1) * 3.0) as usize % 3;
        set(slot::COAT, &[[0x2E4A58, 0x54403A, 0x3C4A3C][sort]], 2);
        set(slot::TRIM, &[[0x7FB0AE, 0xC88A50, 0xA8A860][sort]], 3);
        set(slot::SKIN, &[0xC9C2AC, 0xBFB8B0, 0xD0C4A4], 4);
        set(slot::IRIS, &[0x120E0C], 5);
        Self { colours, pieces: 0 }
    }

    fn tarnback(seed: u32) -> Self {
        let mut colours = [Vec3::splat(0.2); SLOTS];
        let mut set = |slot: u8, from: &[u32], k: u32| {
            colours[slot as usize] = pick(from, seed, k);
        };
        set(slot::COAT, &[0x4E5E60, 0x5A5C54, 0x4A5258], 1);
        set(slot::TRIM, &[0x8E8468, 0x9A7E62, 0x7E8672], 2);
        set(slot::SKIN, &[0x7A6654, 0x6C625A, 0x84705A], 3);
        set(slot::SHOES, &[0x3E3A3A, 0x4A4138], 4);
        set(slot::LIPS, &[0x7C5048, 0x6A4A56], 5);
        set(slot::IRIS, &[0x140F0C], 6);
        // Water, moss, bark, leaves, reeds and fans.
        set(slot::WHITE, &[0x16303A, 0x1C3438], 7);
        set(slot::HAIR, &[0x4E5E2A, 0x5C6230, 0x48582E], 8);
        set(slot::LEATHER, &[0x5A4836], 9);
        set(slot::SHIRT, &[0x5E7A34, 0x7E7A2E, 0x8A5230], 10);
        set(slot::TROUSERS, &[0x8A9048, 0xA0904E], 11);
        set(slot::METAL, &[0xB0705A, 0xA8904C, 0x7A6C96, 0x5E8E88], 12);
        use giants::growth::*;
        let some = [(REEDS, 0.8), (FANS, 0.8), (BUSHES, 0.85), (MOSS, 0.95)];
        let pieces = (some.iter())
            .filter(|(g, share)| chance(seed, 20 + *g as u32) < *share)
            .fold(0, |all, (g, _)| all | 1 << g);
        Self { colours, pieces }
    }

    pub fn of(kind: Kind, folk: Folk, seed: u32) -> Self {
        let [skins, hairs, shirts, coats, trims] = folk.palette();
        let skin = pick(skins, seed, 1);
        let mut colours = [Vec3::splat(0.2); SLOTS];
        let mut set = |slot: u8, colour: Vec3| colours[slot as usize] = colour;
        set(slot::SKIN, skin);
        set(slot::LIPS, skin * Vec3::new(0.86, 0.62, 0.62));
        set(slot::HAIR, pick(hairs, seed, 2));
        set(slot::SHIRT, pick(shirts, seed, 3));
        let trousers = [0x4A4238, 0x5C4F3E, 0x3A3D42, 0x6B5C46];
        set(slot::TROUSERS, pick(&trousers, seed, 4));
        set(
            slot::LEATHER,
            pick(&[0x4A2F1C, 0x38261A, 0x5B3C24], seed, 5),
        );
        set(slot::SHOES, pick(&[0x3B2A1E, 0x2C211A, 0x54402E], seed, 6));
        set(slot::TRIM, pick(trims, seed, 10));
        set(slot::COAT, pick(coats, seed, 11));
        set(slot::METAL, rgb(0xA08050));
        set(slot::WHITE, rgb(0xC8C0B6));
        set(
            slot::IRIS,
            pick(&[0x3A2415, 0x2C1B10, 0x4A3018, 0x46543A], seed, 7),
        );
        if kind == Kind::Guard {
            // All in the same coat.
            set(
                slot::COAT,
                rgb([0x364853, 0x643224, 0x5A5F44, 0x4A5A7A][folk as usize]),
            );
            set(slot::METAL, rgb(0x9A9C9E));
            set(slot::TRIM, rgb(0x8A7444));
        }
        let likely = |k: u32, share: f32| chance(seed, k) < share;
        let either =
            |k: u32, share: f32, a: u8, b: u8| 1u32 << if likely(k, share) { a } else { b };
        let maybe = |k: u32, share: f32, a: u8| (likely(k, share) as u32) << a;
        let pieces = match kind {
            Kind::Townsman if likely(12, 0.28) => 1 << piece::CAP | 1 << piece::SHORT_HAIR,
            Kind::Townsman => either(8, 0.7, piece::SHORT_HAIR, piece::LONG_HAIR),
            Kind::Townswoman if likely(12, 0.30) => 1 << piece::HEADSCARF,
            Kind::Townswoman => either(8, 0.5, piece::BUN, piece::PLAIT),
            Kind::Guard => 1 << piece::SHORT_HAIR,
            Kind::Bandback | Kind::Tarnback | Kind::Sheetwing | Kind::Bridge => 0,
        } | match kind {
            Kind::Townsman => {
                maybe(9, 0.35, piece::BEARD)
                    | match chance(seed, 13) {
                        c if c < 0.40 => 1 << piece::WAISTCOAT,
                        c if c < 0.52 => 1 << piece::CAPE,
                        _ => 0,
                    }
            }
            Kind::Townswoman => match chance(seed, 13) {
                c if c < 0.35 => 1 << piece::APRON,
                c if c < 0.50 => 1 << piece::CAPE,
                _ => 0,
            },
            Kind::Guard => maybe(9, 0.3, piece::BEARD),
            Kind::Bandback | Kind::Tarnback | Kind::Sheetwing | Kind::Bridge => 0,
        };
        let hands = 1 << piece::HAND_L | 1 << piece::HAND_R;
        Self {
            colours,
            pieces: pieces | hands,
        }
    }
}

/// An animal at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Creature {
    Bandback(Beast),
    Tarnback(Tarnback),
    Sheetwing(Sheetwing),
}

impl Creature {
    fn size(&self) -> f32 {
        match self {
            Creature::Bandback(b) => b.size,
            Creature::Tarnback(b) => b.size,
            Creature::Sheetwing(b) => b.size,
        }
    }

    /// How far it reaches from its middle.
    fn reach(&self) -> f32 {
        match self {
            Creature::Bandback(b) => beast::REACH * b.size,
            Creature::Tarnback(b) => roshar_figure::tarnback::REACH * b.size,
            Creature::Sheetwing(b) => sheetwing::REACH * b.size,
        }
    }
}

/// Someone somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    pub kind: Kind,
    pub body: Body,
    pub looks: Looks,
    pub state: State,
    /// Height of the floor it stands on, if that is not the ground.
    pub floor: Option<f32>,
    /// In Shadesmar.
    pub there: bool,
    /// What an animal does; `state` has only its place then.
    pub beast: Option<Creature>,
    /// The place of a thing, and how it is turned.
    pub thing: Option<(DVec3, Quat)>,
}

impl Figure {
    pub fn new(kind: Kind, folk: Folk, state: State) -> Self {
        let seed = state.seed;
        let size = 0.5 * (chance(seed, 20) + chance(seed, 21));
        let (height_m, broad) = match kind {
            Kind::Townsman => (1.66 + 0.28 * size, 0.94),
            Kind::Townswoman => (1.54 + 0.24 * size, 0.89),
            Kind::Guard => (1.74 + 0.20 * size, 1.00),
            Kind::Bandback | Kind::Tarnback | Kind::Sheetwing | Kind::Bridge => (1.45, 1.00),
        };
        Self {
            kind,
            body: Body {
                height_m,
                build: broad + 0.14 * chance(seed, 22),
                limbs: 0.94 + 0.16 * chance(seed, 23),
            },
            looks: Looks::of(kind, folk, seed),
            state,
            floor: None,
            there: false,
            beast: None,
            thing: None,
        }
    }

    /// A bridge that is carried, with the height of the shoulders under its middle.
    pub fn bridge(at: DVec3, yaw: f32, pitch: f32, seed: u32) -> Self {
        let state = State::standing(at.truncate(), yaw, seed);
        let mut one = Self::new(Kind::Bridge, Folk::East, state);
        let rot = Quat::from_rotation_z(yaw) * Quat::from_rotation_y(-pitch);
        one.looks = Looks::beast(seed, false);
        (one.thing, one.floor) = (Some((at, rot)), Some(at.z as f32));
        one
    }

    /// A bandback, with a cart or without.
    pub fn drawing(b: Beast, cart: bool) -> Self {
        let mut state = State::standing(b.pos, b.yaw, b.seed);
        state.clock = b.clock;
        let mut one = Self::new(Kind::Bandback, Folk::East, state);
        one.body.height_m = 1.45 * b.size;
        one.beast = Some(Creature::Bandback(b));
        one.looks = Looks::beast(b.seed, cart);
        one
    }

    pub fn sheetwing(b: Sheetwing) -> Self {
        let state = State::standing(b.pos.truncate(), b.yaw, b.seed);
        let mut one = Self::new(Kind::Sheetwing, Folk::East, state);
        one.body.height_m = 2.2 * b.size;
        one.floor = Some(b.pos.z as f32);
        one.beast = Some(Creature::Sheetwing(b));
        one.looks = Looks::sheetwing(b.seed);
        one
    }

    pub fn tarnback(b: Tarnback) -> Self {
        let state = State::standing(b.pos, b.yaw, b.seed);
        let mut one = Self::new(Kind::Tarnback, Folk::East, state);
        one.body.height_m = 7.0 * b.size;
        one.beast = Some(Creature::Tarnback(b));
        one.looks = Looks::tarnback(b.seed);
        one
    }

    /// Smaller, slighter, and without a beard.
    pub fn child(kind: Kind, folk: Folk, state: State) -> Self {
        let mut child = Self::new(kind, folk, state);
        child.body = Body {
            height_m: 1.02 + 0.42 * chance(state.seed, 24),
            build: 0.92,
            limbs: 0.90,
        };
        child.looks.pieces &= !(1 << piece::BEARD | 1 << piece::CAPE | 1 << piece::APRON);
        child
    }

    /// Busy with something, and with what that takes in its hands.
    pub fn doing(mut self, act: Act) -> Self {
        self.state.act = act;
        self.looks.pieces |= match act {
            Act::Basket => 1 << piece::BASKET,
            Act::Sack => 1 << piece::SACK,
            Act::Post | Act::Drill | Act::Duel(_) => 1 << piece::SPEAR,
            _ => 0,
        };
        if act == Act::Sack {
            self.looks.pieces &= !(1 << piece::CAPE);
        }
        for (closed, open, fist) in [
            (act.fists()[0], piece::HAND_L, piece::FIST_L),
            (act.fists()[1], piece::HAND_R, piece::FIST_R),
        ] {
            if closed {
                self.looks.pieces = self.looks.pieces & !(1 << open) | 1 << fist;
            }
        }
        self
    }

    /// A coat in the colour of a banner.
    pub fn wear(&mut self, tint: Vec3) {
        // Dyed cloth is duller.
        let tint = tint * 0.32;
        let grey = Vec3::splat(tint.element_sum() / 3.0);
        self.looks.colours[slot::COAT as usize] = tint.lerp(grey, 0.35);
    }

    /// A grown-up in the dress of the land at `state.pos`.
    pub fn traveller(world: &WorldPack, state: State) -> Self {
        let kind = [Kind::Townsman, Kind::Townswoman][(state.seed % 2) as usize];
        Self::new(kind, crate::crowd::folk_at(world, state.pos), state)
    }

    /// Any of the people of a town.
    pub fn anyone(folk: Folk, state: State) -> Self {
        let which = chance(state.seed, 25);
        let kind = if which < 0.5 {
            Kind::Townsman
        } else {
            Kind::Townswoman
        };
        match (which * 50.0).fract() {
            w if w < 0.14 => Self::child(kind, folk, state),
            w if w > 0.96 => Self::new(Kind::Guard, folk, state),
            _ => Self::new(kind, folk, state),
        }
    }
}

struct Model {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    levels: [Range<u32>; LEVELS.len()],
}

/// What is kept of a figure from frame to frame.
#[derive(Default)]
struct Track {
    follower: Follower,
    treader: Treader,
    giant: roshar_figure::tarnback::Treader,
    pose: Option<Pose>,
    /// View time and stride of `pose`.
    time: f32,
}

pub struct FigureRenderer {
    pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    rows: wgpu::Texture,
    rows_bg: wgpu::BindGroup,
    texels: Vec<[f32; 4]>,
    instances: wgpu::Buffer,
    models: HashMap<Kind, Model>,
    /// How to get from the resting body to the joint, by joint.
    unrest: [[Mat4; JOINTS]; Kind::ALL.len()],
    /// Comes first among the figures.
    posed: Option<(Figure, Pose)>,
    figures: Vec<Figure>,
    /// When and where giants trod lately, and their sizes.
    treads: Vec<(f32, DVec3, f32)>,
    tracks: Vec<Track>,
    pub(crate) ground: Ground,
    draws: Vec<(Kind, Range<u32>, Range<u32>)>,
    shadows: Vec<(Kind, Range<u32>, Range<u32>)>,
    pub triangles: usize,
}

fn joined(meshes: Vec<Mesh>) -> (Mesh, [Range<u32>; LEVELS.len()]) {
    let mut all = Mesh::default();
    let mut ranges = std::array::from_fn(|_| 0..0);
    for (level, mesh) in meshes.into_iter().enumerate() {
        let (base, first) = (all.vertices.len() as u32, all.indices.len() as u32);
        all.vertices.extend(mesh.vertices);
        all.indices.extend(mesh.indices.iter().map(|i| i + base));
        ranges[level] = first..all.indices.len() as u32;
    }
    (all, ranges)
}

fn model(kind: Kind) -> (Mesh, [Range<u32>; LEVELS.len()]) {
    let (layers, rest) = (kind.layers(), kind.rest());
    let levels = (LEVELS.iter().enumerate())
        .map(|(level, (coarse, ..))| sculpt(&layers, &rest, *coarse, level))
        .collect();
    joined(levels)
}

/// Breadth of a body along the axes of a joint.
fn girth(body: &Body, j: Joint) -> Vec3 {
    use Joint::*;
    let s = body.scale();
    let limb = s * body.limbs * (0.5 + 0.5 * body.build);
    match j {
        // Children have large heads.
        Head => Vec3::splat(s * (1.0 + 0.55 * (1.5 - body.height_m).max(0.0))),
        Root | Held | Neck | HandL | HandR | FootL | FootR | ToesL | ToesR => Vec3::splat(s),
        Pelvis | Spine | Chest | ClavicleL | ClavicleR => {
            Vec3::new(s * (0.4 + 0.6 * body.build), s * body.build, s)
        }
        _ => Vec3::new(limb, limb, s),
    }
}

impl FigureRenderer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        frame_bgl: &wgpu::BindGroupLayout,
        shadow_frame_bgl: &wgpu::BindGroupLayout,
    ) -> Self {
        let rows_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roshar figure bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let rows = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roshar figure joints"),
            size: wgpu::Extent3d {
                width: ROW as u32,
                height: MOST as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let rows_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("roshar figure bg"),
            layout: &rows_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &rows.create_view(&Default::default()),
                ),
            }],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar figure shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!("const JOINTS: i32 = {JOINTS};\nconst SLOTS: i32 = {SLOTS};\n{COMMON_WGSL}\n{FIGURE_WGSL}").into(),
            ),
        });
        let buffers = [
            wgpu::VertexBufferLayout {
                array_stride: size_of::<FigureVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Snorm8x4,
                    2 => Uint8x4,
                    3 => Unorm8x4,
                    4 => Uint8x4
                ],
            },
            wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![5 => Uint32],
            },
        ];
        let make = |shadow: bool| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("roshar figure layout"),
                bind_group_layouts: &[
                    Some(if shadow { shadow_frame_bgl } else { frame_bgl }),
                    Some(&rows_bgl),
                ],
                immediate_size: 0,
            });
            let targets = [Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("roshar figure pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(if shadow { "vs_shadow" } else { "vs_main" }),
                    buffers: &buffers,
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: (!shadow).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(if shadow {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::GreaterEqual
                    }),
                    stencil: Default::default(),
                    bias: if shadow {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 1.5,
                            clamp: 0.0,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: if shadow { 1 } else { SAMPLE_COUNT },
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                fragment: (!shadow).then_some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    targets: &targets,
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roshar figure instances"),
            size: (MOST * 2 * 4) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline: make(false),
            shadow_pipeline: make(true),
            rows,
            rows_bg,
            texels: Vec::new(),
            instances,
            models: HashMap::new(),
            unrest: Kind::ALL.map(|k| {
                k.rest()
                    .map(|x| Mat4::from_rotation_translation(x.rot, x.pos).inverse())
            }),
            posed: None,
            figures: Vec::new(),
            treads: Vec::new(),
            tracks: Vec::new(),
            ground: Ground::default(),
            draws: Vec::new(),
            shadows: Vec::new(),
            triangles: 0,
        }
    }

    /// Someone who is posed elsewhere, on top of all others.
    pub fn set_posed(&mut self, posed: Option<(Figure, Pose)>) {
        self.posed = posed;
    }

    /// The figures from now on. One that keeps its place in the list is followed from frame to frame.
    pub fn set(&mut self, all: [&[Figure]; 4]) {
        self.figures.clear();
        self.figures.extend(self.posed.map(|p| p.0));
        for some in all {
            self.figures.extend_from_slice(some);
        }
        self.tracks.resize_with(self.figures.len(), Track::default);
    }

    /// Where feet of giants came down after the first time and up to the second, as ways from `eye`, and their sizes.
    pub fn treads(&self, eye: DVec3, when: (f32, f32)) -> impl Iterator<Item = (Vec3, f32)> + '_ {
        (self.treads.iter())
            .filter(move |(t, ..)| *t > when.0 && *t <= when.1)
            .map(move |(_, at, size)| ((*at - eye).as_vec3(), *size))
    }

    /// Forget the ground, which has changed.
    pub fn set_world(&mut self) {
        self.ground = Ground::default();
    }

    /// Pose and place what is in view, and return how many that is. `focal_px` is the distance at which a metre is as
    /// large as a pixel, and shadows reach as far as `shadow_radius`.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &WorldPack,
        view: &View,
        frustum: &Frustum,
        focal_px: f32,
        shadow_radius: f32,
    ) -> usize {
        self.draws.clear();
        self.shadows.clear();
        self.ground.tidy();
        (self.treads).retain(|(t, ..)| (0.0..1.0).contains(&(view.time - t)));
        self.triangles = 0;
        // Of each figure: distance, index, level of detail and whether it is in view, not just its shadow.
        let mut seen: Vec<(f32, usize, usize, bool)> = Vec::new();
        for (i, f) in self.figures.iter().enumerate() {
            let flat = (f.state.pos - view.eye.truncate()).as_vec2();
            let height = f.body.height_m;
            if height * focal_px < LEAST_PX * flat.length() {
                continue;
            }
            let z = f
                .floor
                .map_or_else(|| self.ground.at(world, f.state.pos), |z| z as f64);
            let rel = flat.extend((z - view.eye.z) as f32 + 0.5 * height);
            let dist = rel.length().max(0.3);
            let px = height * focal_px / dist;
            let around = match (f.beast, f.thing) {
                (Some(b), _) => b.reach(),
                (_, Some(_)) => BRIDGE_M + 0.5,
                _ => height,
            };
            let visible = frustum.intersects_aabb(rel - around, rel + around);
            // Giants are heard before they are seen.
            let heard = matches!(f.beast, Some(Creature::Tarnback(_))) && dist < HEARD_M;
            if px < LEAST_PX || !(visible || heard || dist < shadow_radius) {
                continue;
            }
            let level = LEVELS
                .iter()
                .position(|l| px >= l.1)
                .unwrap_or(LEVELS.len() - 1);
            seen.push((dist, i, level, visible));
        }
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        seen.truncate(MOST);
        for (rank, s) in seen.iter_mut().enumerate() {
            let level = LEVELS.iter().position(|l| rank < l.2).unwrap_or(0);
            s.2 = s.2.max(level);
        }
        if seen.is_empty() {
            return 0;
        }

        self.texels.clear();
        for &(dist, i, level, _) in &seen {
            let (f, track) = (&self.figures[i], &mut self.tracks[i]);
            let dt = view.time - track.time;
            // Far figures move in small steps that nobody sees.
            // A beast's feet need all of its steps.
            let every = if f.beast.is_some() || f.thing.is_some() {
                0.0
            } else {
                [0.0, 0.0, 0.03, 0.06][level]
            };
            let moved = track
                .pose
                .is_none_or(|p| p.origin.truncate().distance(f.state.pos) > 1.0);
            if let (0, Some((_, pose))) = (i, self.posed) {
                (track.pose, track.time) = (Some(pose), view.time);
            } else if moved || !(0.0..every).contains(&dt) {
                let ground = |xy: DVec2| match f.floor {
                    Some(z) => z,
                    None => self.ground.at(world, xy) as f32,
                };
                // The ground cache is only reached from here.
                let ground = std::cell::RefCell::new(ground);
                let ground = |xy: DVec2| (ground.borrow_mut())(xy);
                track.pose = Some(if let Some((origin, rot)) = f.thing {
                    let joints = [Xf {
                        pos: Vec3::ZERO,
                        rot,
                    }; JOINTS];
                    Pose { origin, joints }
                } else if let Some(b) = &f.beast {
                    match b {
                        Creature::Bandback(b) => track.treader.follow(b, &ground, dt.max(0.0)),
                        Creature::Sheetwing(b) => sheetwing::pose(b),
                        Creature::Tarnback(b) => {
                            let pose = track.giant.follow(b, &ground, dt.max(0.0));
                            let near = track.giant.landed.drain(..).filter(|_| dist < HEARD_M);
                            self.treads.extend(near.map(|at| (view.time, at, b.size)));
                            pose
                        }
                    }
                } else if level < 2 && (0.0..0.5).contains(&dt) && !moved {
                    track.follower.follow(&f.state, &f.body, &ground, dt)
                } else {
                    track.follower = Follower::default();
                    pose(&f.state, &f.body, &ground)
                });
                track.time = view.time;
            }
            let Some(p) = &track.pose else { continue };
            // A pose that is a little old goes on with the figure.
            let origin = f.state.pos.extend(p.origin.z) - view.eye;
            let origin = origin.as_vec3();
            for j in Joint::ALL {
                let Xf { pos, rot } = p.joint(j);
                let girth = match (f.beast, f.thing) {
                    (Some(b), _) => Vec3::splat(b.size()),
                    (_, Some(_)) => Vec3::ONE,
                    _ => girth(&f.body, j),
                };
                let turn = Mat3::from_quat(rot) * Mat3::from_diagonal(girth);
                let unrest = &self.unrest[f.kind as usize][j as usize];
                let m = Mat4::from_mat3_translation(turn, origin + pos) * *unrest;
                let m = m.transpose();
                self.texels
                    .extend([m.x_axis, m.y_axis, m.z_axis].map(|v| v.to_array()));
            }
            let looks = &f.looks;
            self.texels
                .extend(looks.colours.map(|c| c.extend(0.0).to_array()));
            let seed = chance(f.state.seed, 77);
            let there = f.there as u8 as f32;
            self.texels.push([looks.pieces as f32, seed, there, 0.0]);
        }
        queue.write_texture(
            self.rows.as_image_copy(),
            bytemuck::cast_slice(&self.texels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((ROW * 16) as u32),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: ROW as u32,
                height: seen.len() as u32,
                depth_or_array_layers: 1,
            },
        );

        let mut instances: Vec<u32> = Vec::new();
        for kind in Kind::ALL {
            for level in 0..LEVELS.len() {
                for shadow in [false, true] {
                    let first = instances.len() as u32;
                    // Shadows are too coarse for the finest mesh.
                    let rows = seen
                        .iter()
                        .enumerate()
                        .filter(|(_, (dist, i, l, visible))| {
                            self.figures[*i].kind == kind
                                && if shadow {
                                    *dist < shadow_radius && (*l).max(1) == level
                                } else {
                                    *visible && *l == level
                                }
                        });
                    instances.extend(rows.map(|(row, _)| row as u32));
                    let range = first..instances.len() as u32;
                    if range.is_empty() {
                        continue;
                    }
                    let model = self.models.entry(kind).or_insert_with(|| {
                        let (mesh, levels) = model(kind);
                        let make = |label, contents, usage| {
                            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label,
                                contents,
                                usage,
                            })
                        };
                        Model {
                            vertices: make(
                                Some("roshar figure vertices"),
                                bytemuck::cast_slice(&mesh.vertices),
                                wgpu::BufferUsages::VERTEX,
                            ),
                            indices: make(
                                Some("roshar figure indices"),
                                bytemuck::cast_slice(&mesh.indices),
                                wgpu::BufferUsages::INDEX,
                            ),
                            levels,
                        }
                    });
                    let faces = model.levels[level].clone();
                    if shadow {
                        self.shadows.push((kind, faces, range));
                    } else {
                        self.triangles += faces.len() / 3 * range.len();
                        self.draws.push((kind, faces, range));
                    }
                }
            }
        }
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&instances));
        seen.iter().filter(|s| s.3).count()
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, frame_bg: &'a wgpu::BindGroup) {
        self.record(pass, frame_bg, &self.pipeline, &self.draws);
    }

    pub fn draw_shadow<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        frame_bg: &'a wgpu::BindGroup,
    ) {
        self.record(pass, frame_bg, &self.shadow_pipeline, &self.shadows);
    }

    fn record<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        frame_bg: &'a wgpu::BindGroup,
        pipeline: &'a wgpu::RenderPipeline,
        draws: &[(Kind, Range<u32>, Range<u32>)],
    ) {
        if draws.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, &self.rows_bg, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for (kind, faces, rows) in draws {
            let model = &self.models[kind];
            pass.set_vertex_buffer(0, model.vertices.slice(..));
            pass.set_index_buffer(model.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(faces.clone(), 0, rows.clone());
        }
    }
}

/// Heights at whole metres, as the finest terrain mesh has them.
#[derive(Default)]
pub(crate) struct Ground(HashMap<(i32, i32), f32>);

impl Ground {
    /// Straight between whole metres.
    pub fn at(&mut self, world: &WorldPack, xy: DVec2) -> f64 {
        let cell = xy.floor();
        let t = (xy - cell).as_vec2();
        let mut at = |dx: i32, dy: i32| {
            let key = (cell.x as i32 + dx, cell.y as i32 + dy);
            *self.0.entry(key).or_insert_with(|| {
                roshar_gen::footing(world, DVec2::new(key.0 as f64, key.1 as f64), false).0
            })
        };
        let south = at(0, 0) + (at(1, 0) - at(0, 0)) * t.x;
        let north = at(0, 1) + (at(1, 1) - at(0, 1)) * t.x;
        (south + (north - south) * t.y) as f64
    }

    /// Forget all, now and then, or it would grow for ever.
    fn tidy(&mut self) {
        if self.0.len() > 200_000 {
            self.0.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_are_closed_and_carried_by_their_joints() {
        for kind in Kind::ALL {
            let (mesh, levels) = model(kind);
            let count = levels.clone().map(|l| l.len() / 3);
            println!(
                "{kind:?}: {count:?} triangles, {} vertices",
                mesh.vertices.len()
            );
            if matches!(
                kind,
                Kind::Bandback | Kind::Tarnback | Kind::Sheetwing | Kind::Bridge
            ) {
                assert!(count[0] < 112_000 && count[3] < 7_000, "{count:?}");
                continue;
            }
            // This counts all pieces, though nobody has more than about two thirds of them.
            assert!(
                count[0] < 112_000 && count[3] < 3_000,
                "{kind:?}: {count:?}"
            );
            assert!(count.windows(2).all(|c| c[1] < c[0]));
            for v in &mesh.vertices {
                assert_eq!(v.weights.iter().map(|w| *w as u32).sum::<u32>(), 255);
                assert!(v.joints.iter().all(|j| (*j as usize) < JOINTS));
                assert!(v.position.iter().all(|x| x.is_finite()));
            }
            // Without a spear.
            let z = || {
                let own = |v: &&FigureVertex| v.joints[0] != Joint::Held as u8;
                mesh.vertices.iter().filter(own).map(|v| v.position[2])
            };
            let top = z().fold(f32::MIN, f32::max);
            let foot = z().fold(f32::MAX, f32::min);
            assert!(
                (1.70..1.95).contains(&top) && foot.abs() < 0.03,
                "{kind:?}: {foot} to {top}"
            );
        }
    }
}
