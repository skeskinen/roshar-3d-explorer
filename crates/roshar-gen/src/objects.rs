//! Buildings, boulders and plants on a fixed world grid, independent of terrain tiles.
//!
//! There is one placement of objects in the world. Every object has a distance beyond which it is not
//! worth drawing, and that distance alone decides which tier stores it: small things live in fine
//! cells that are only loaded nearby, landmarks in coarse cells loaded from far away. The tiers are
//! therefore disjoint subsets of the placement, each object is stored in exactly one cell, and
//! approaching it never swaps, moves or re-rolls it.

use glam::{DVec2, Quat, Vec3};
use roshar_pack::{
    FloraInstance, Material, NodeId, Scene, Shape, Solid, WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack,
};

use crate::{
    biology::{self, FLORA_BLOCK_M},
    geology::{self, BoulderKind},
    habitation::{self, EmitArea, ZoneHabContext},
    noise::{hash2, splitmix64, u64_to_f32},
    streams::corners,
};

/// Cell size and visibility range of one tier.
#[derive(Clone, Copy, Debug)]
pub struct ObjectTier {
    pub cell_m: f64,
    /// No object of this tier is visible beyond this distance.
    pub range_m: f32,
}

/// Finest first. Object ranges are `(previous range, range]`, except that plants and boulders are
/// assigned by kind: undergrowth and field stones to tier 0, trees and boulders to tier 1.
pub const OBJECT_TIERS: [ObjectTier; 5] = [
    ObjectTier {
        cell_m: 128.0,
        range_m: 600.0,
    },
    ObjectTier {
        cell_m: 512.0,
        range_m: 1_800.0,
    },
    ObjectTier {
        cell_m: 4_096.0,
        range_m: 7_000.0,
    },
    // Houses, until they are a pixel.
    ObjectTier {
        cell_m: 8_192.0,
        range_m: 16_000.0,
    },
    ObjectTier {
        cell_m: 32_768.0,
        range_m: 142_000.0,
    },
];

/// Tiers from this one on hold what stands in Shadesmar only, with the same cells and ranges again.
pub const THERE: u8 = OBJECT_TIERS.len() as u8;
/// Of both worlds together.
pub const TIER_COUNT: u8 = 2 * THERE;

/// Margin around a cell inside which spots, settlements and huts are known when placing objects.
const CONTEXT_PAD_M: f64 = 1_200.0;
/// Placement may query terrain this far outside its cell.
const QUERY_PAD_M: f64 = 4_000.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct CellId {
    /// Index into `OBJECT_TIERS`, plus `THERE` for Shadesmar.
    pub tier: u8,
    pub x: u32,
    pub y: u32,
}

impl CellId {
    pub fn tier_of(tier: u8) -> ObjectTier {
        OBJECT_TIERS[(tier % THERE) as usize]
    }
    /// Its objects stand in Shadesmar.
    pub fn is_there(self) -> bool {
        self.tier >= THERE
    }
    pub fn at(tier: u8, p: DVec2) -> Self {
        let s = Self::tier_of(tier).cell_m;
        let (w, h) = Self::grid(tier);
        Self {
            tier,
            x: ((p.x / s).max(0.0) as u32).min(w - 1),
            y: ((p.y / s).max(0.0) as u32).min(h - 1),
        }
    }
    /// Number of cells along x and y covering the world.
    pub fn grid(tier: u8) -> (u32, u32) {
        let s = Self::tier_of(tier).cell_m;
        (
            (WORLD_WIDTH_M / s).ceil() as u32,
            (WORLD_HEIGHT_M / s).ceil() as u32,
        )
    }
    pub fn size_m(self) -> f64 {
        Self::tier_of(self.tier).cell_m
    }
    pub fn origin_m(self) -> DVec2 {
        DVec2::new(self.x as f64, self.y as f64) * self.size_m()
    }
}

/// A solid with its position relative to the cell origin (`z` is world elevation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellSolid {
    pub solid: Solid,
    /// Distance at which the solid disappears.
    pub range_m: f32,
}

/// A plant with its position relative to the cell origin (`z` is world elevation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellPlant {
    pub plant: FloraInstance,
    /// Distance at which the plant has faded out completely.
    pub range_m: f32,
}

#[derive(Clone, Debug)]
pub struct ObjectCell {
    pub id: CellId,
    pub solids: Vec<CellSolid>,
    pub plants: Vec<CellPlant>,
    /// Vertical extent of everything in the cell (`min_z > max_z` when empty).
    pub min_z: f32,
    pub max_z: f32,
}

/// The tier of what is seen from everywhere.
const FARTHEST: u8 = THERE - 1;

/// How far a detail level is worth its triangles. The coarser ones hold what makes the outline of a place.
fn lod_range_m(min_lod: u8) -> f32 {
    match min_lod {
        0..=5 => 142_000.0,
        6 => 60_000.0,
        7 | 8 => 16_000.0,
        9 => 9_000.0,
        10 => 3_600.0,
        11 => 1_200.0,
        12 => 600.0,
        _ => 300.0,
    }
}

/// Visibility range of a building part or landmark: until all of it is a pixel or two, but not beyond
/// the range of its detail level.
fn solid_range_m(s: &Solid) -> f32 {
    if s.min_lod > 12 && s.half.length() < 1.3 {
        // There are many of them: until they are about four pixels high.
        return (s.half.length() * 450.0).clamp(90.0, lod_range_m(s.min_lod));
    }
    (s.half.length().max(1.0) * 2_000.0).clamp(600.0, lod_range_m(s.min_lod).max(600.0))
}

/// Boulders are many, and look like the ground they lie on.
fn boulder_range_m(s: &Solid) -> f32 {
    (s.half.length().max(1.0) * 420.0).clamp(600.0, lod_range_m(s.min_lod).max(600.0))
}

/// Tall trees stay visible farther than low rockbuds (390-1080 m).
fn plant_range_m(f: &FloraInstance) -> f32 {
    480.0 * (0.65 + (f.height * 0.08).min(1.6))
}

/// Half thickness of the walls that still stand in a ruin. They stay in the cell of their house, even where they
/// are just across its border.
const RUIN_WALL_M: f32 = 0.28;

/// What a burnt house leaves of one of its parts (see `Builder::house` in `city`). All parts that
/// matter share their centre, so each decides for itself. Returns whether the part stays, and adds
/// the walls that still stand to `out`.
fn ruin_part(s: &mut Solid, xy: DVec2, share: f32, out: &mut Vec<Solid>) -> bool {
    // Huts and chimneys stand off the centre, and would be left in the air.
    let hut = s.material == Material::CremStone && s.min_lod == 10;
    let chimney = s.material == Material::FieldStone && s.min_lod == 11;
    if hut || chimney {
        return false;
    }
    // Palaces and sheds, which come in at another level, only fall with the whole city.
    let house = matches!(s.material, Material::Facade | Material::Lattice)
        && (s.min_lod == 8 || share > 0.9);
    let flat = s.shape == Shape::Box && s.material == Material::CremStone;
    let pitched = matches!(s.shape, Shape::GableRoof | Shape::HipRoof | Shape::Dome);
    let roof = s.min_lod == 8 && (flat || pitched);
    let q = (xy / 2.0).round();
    let mut state = hash2(0x5C0C, q.x as i64, q.y as i64);
    let mut unit = || {
        state = splitmix64(state);
        u64_to_f32(state)
    };
    if !(house || roof) || unit() >= share {
        return true;
    }
    if roof {
        return false;
    }
    let (foot, half) = (s.pos.z - s.half.z, s.half);
    let soot = 0.16 + 0.22 * unit();
    // The ground floor is full of rubble; above it stands what is left of the outer walls.
    let floor = (2.6 + 1.2 * unit()).min(half.z * 2.0);
    s.pos.z = foot + floor * 0.5;
    s.half.z = floor * 0.5;
    s.tint = s.tint.map(|c| c * soot);
    let tint = s.tint.map(|c| c * 1.25);
    const THICK: f32 = RUIN_WALL_M;
    for (axis, side) in [(0, -1.0), (0, 1.0), (1, -1.0), (1, 1.0f32)] {
        let along = if axis == 0 { half.y } else { half.x };
        let away = if axis == 0 { half.x } else { half.y };
        // Two stretches of each wall, broken off at different heights.
        for end in [-0.5f32, 0.5] {
            let up = (half.z * 2.0 - floor) * (unit() * 1.25 - 0.15).min(1.0);
            if up < 0.5 {
                continue;
            }
            let (l, w) = (end * along, side * (away - THICK));
            let (at, size) = if axis == 0 {
                (
                    Vec3::new(w, l, 0.0),
                    Vec3::new(THICK, along * 0.5, up * 0.5),
                )
            } else {
                (
                    Vec3::new(l, w, 0.0),
                    Vec3::new(along * 0.5, THICK, up * 0.5),
                )
            };
            let mut pos = s.pos + s.rot * at;
            pos.z = foot + floor + up * 0.5;
            out.push(Solid {
                pos,
                half: size,
                shape: Shape::Box,
                tint,
                ..*s
            });
        }
    }
    // A beam that came down.
    let lean = Quat::from_rotation_z(unit() * 6.3) * Quat::from_rotation_y(0.35 + 0.5 * unit());
    out.push(Solid {
        pos: s.pos + Vec3::Z * (floor * 0.5 + 0.8),
        rot: lean,
        half: Vec3::new(half.x.min(half.y) * 0.9, 0.16, 0.16),
        shape: Shape::Box,
        material: Material::Timber,
        tint: [0.14, 0.12, 0.11],
        min_lod: 11,
    });
    true
}

/// Everything needed to place objects in and query the final terrain around one area.
struct Placer<'a> {
    world: &'a WorldPack,
    area: EmitArea,
    anchors: Vec<geology::WarpAnchor>,
    /// Sites and spots of the padded area.
    wide: ZoneHabContext<'a>,
    /// The active scene, if it reaches into the area.
    scene: Option<&'a Scene>,
    /// Cities of the area that burnt down, with their centre, radius and share of ruins.
    burnt: Vec<(DVec2, f64, f32)>,
}

impl<'a> Placer<'a> {
    fn new(world: &'a WorldPack, origin: DVec2, size: f64) -> Self {
        let max = origin + DVec2::splat(size);
        let (ctx_pad, query_pad) = (DVec2::splat(CONTEXT_PAD_M), DVec2::splat(QUERY_PAD_M));
        let wide = ZoneHabContext::for_objects(world, origin - ctx_pad, max + ctx_pad);
        let burnt = (world.cities.iter())
            .filter(|c| c.style.burnt > 0.0 && !world.era_shown().stands(&c.settlement))
            .map(|c| {
                let radius = c.wall.iter().map(|p| p.length()).fold(0.0, f32::max);
                (c.center, radius as f64 + 250.0, c.style.burnt)
            })
            .filter(|&(c, r, _)| c.distance(c.clamp(origin, max)) < r)
            .collect();
        Self {
            world,
            area: EmitArea {
                origin,
                size,
                lod: roshar_pack::MAX_LOD,
            },
            anchors: geology::filter_warp_anchors(world, origin - query_pad, max + query_pad),
            wide,
            scene: (world.active_scene()).filter(|s| s.area().touches(origin, max)),
            burnt,
        }
    }

    /// Take away what is gone in the scene, and gut the houses that burnt.
    fn hide(&self, solids: &mut Vec<Solid>) {
        let at = |s: &Solid| self.area.origin + s.pos.truncate().as_dvec2();
        for &(center, radius, share) in &self.burnt {
            let mut broken = Vec::new();
            solids.retain_mut(|s| {
                let xy = at(s);
                if xy.distance(center) > radius {
                    return true;
                }
                // Where all has burnt, nothing made of wood or cloth is left.
                (share < 0.9 || !matches!(s.material, Material::Timber | Material::Canvas))
                    && ruin_part(s, xy, share, &mut broken)
            });
            solids.append(&mut broken);
        }
        let Some(scene) = self.scene else { return };
        solids.retain(|s| !scene.hides(at(s), false));
        if scene.ruin.is_empty() {
            return;
        }
        let mut broken = Vec::new();
        solids.retain_mut(|s| {
            let xy = at(s);
            let share = scene.ruined(xy);
            share <= 0.0 || ruin_part(s, xy, share, &mut broken)
        });
        solids.append(&mut broken);
    }

    /// Architecture with `min_lod <= lod`.
    fn solids(&self, lod: u8) -> Vec<Solid> {
        let mut out = Vec::new();
        let area = EmitArea { lod, ..self.area };
        let mut height = |xy| {
            let geo = geology::geo_sample_fast(self.world, xy, &self.anchors);
            let spots = self.wide.spots.iter().copied();
            habitation::flattened_height(xy, geo.height, spots, |_| {})
        };
        habitation::emit_habitation_solids(self.world, area, &self.wide, &mut height, &mut out);
        crate::chasm_floor::emit(self.world, area, &mut height, &mut out);
        if self.world.nations.len() >= 10 {
            crate::valley::emit(area, &mut height, &mut out);
        }
        self.hide(&mut out);
        if let Some(scene) = self.scene {
            habitation::emit_spot(&scene.place, area, &mut height, &mut out);
        }
        out
    }

    fn boulders(&self, kind: BoulderKind) -> Vec<Solid> {
        let max = self.area.origin + DVec2::splat(self.area.size);
        let ctx = self.wide.narrowed(self.area.origin, max);
        let mut out = Vec::new();
        geology::scatter_boulders(
            self.world,
            self.area,
            kind,
            |xy| {
                let geo = geology::geo_sample_fast(self.world, xy, &self.anchors);
                let hab = habitation::apply_habitation_mod(xy, &geo, &ctx);
                (geo, hab.height, hab.cleared)
            },
            &mut out,
        );
        self.hide(&mut out);
        out
    }

    /// Trees or undergrowth of the area, block by block, relative to the area's origin.
    fn plants(&self, trees: bool) -> Vec<FloraInstance> {
        let n = (self.area.size / FLORA_BLOCK_M).round() as u32;
        let mut out = Vec::new();
        for by in 0..n {
            for bx in 0..n {
                let offset = DVec2::new(bx as f64, by as f64) * FLORA_BLOCK_M;
                let origin = self.area.origin + offset;
                let max = origin + DVec2::splat(FLORA_BLOCK_M);
                // Row plants query the lattice centre up to half a lattice cell outside the block.
                let pad = DVec2::splat(16.0);
                let ctx = self.wide.narrowed(origin - pad, max + pad);
                let block = EmitArea {
                    origin,
                    size: FLORA_BLOCK_M,
                    lod: self.area.lod,
                };
                let mut query = |xy| {
                    let geo = geology::geo_sample_fast(self.world, xy, &self.anchors);
                    let hab = habitation::apply_habitation_mod(xy, &geo, &ctx);
                    (geo, hab.height, hab.ground, hab.cleared)
                };
                let first = out.len();
                if trees {
                    biology::scatter_trees(self.world, block, &mut query, &mut out);
                } else {
                    biology::scatter_undergrowth(self.world, block, &mut query, &mut out);
                }
                for f in &mut out[first..] {
                    f.pos += offset.as_vec2();
                }
            }
        }
        if let Some(scene) = self.scene {
            out.retain(|f| !scene.hides(self.area.origin + f.pos.as_dvec2(), true));
        }
        out
    }
}

/// Everything built in a square, relative to its corner and with heights of the world.
pub(crate) fn architecture(world: &WorldPack, origin: DVec2, size: f64) -> Vec<Solid> {
    Placer::new(world, origin, size).solids(roshar_pack::MAX_LOD)
}

/// Build one object cell. Deterministic, and independent of every other cell.
pub fn generate_object_cell(world: &WorldPack, id: CellId) -> ObjectCell {
    let tier = CellId::tier_of(id.tier);
    let (origin, size) = (id.origin_m(), id.size_m());
    let mut cell = ObjectCell {
        id,
        solids: Vec::new(),
        plants: Vec::new(),
        min_z: f32::MAX,
        max_z: f32::MIN,
    };
    if id.is_there() {
        cell.solids = solids_there(world, id);
        cell.measure();
        return cell;
    }
    // Only canonical settlements and authored spots own anything visible beyond 16 km.
    if id.tier == FARTHEST && !has_canonical_site(world, origin, size) {
        return cell;
    }

    let placer = Placer::new(world, origin, size);
    // Detail levels whose range ends before this tier begins cannot contribute.
    let nearest = if id.tier == 0 {
        0.0
    } else {
        OBJECT_TIERS[id.tier as usize - 1].range_m
    };
    let lod = (0..=roshar_pack::MAX_LOD)
        .rev()
        .find(|&l| lod_range_m(l) > nearest)
        .unwrap();
    for solid in placer.solids(lod) {
        let range_m = solid_range_m(&solid);
        if range_m > nearest && range_m <= tier.range_m {
            cell.solids.push(CellSolid { solid, range_m });
        }
    }
    let boulders = match id.tier {
        0 => Some(BoulderKind::Fine),
        1 => Some(BoulderKind::Coarse),
        2 => Some(BoulderKind::SeaStack),
        _ => None,
    };
    if let Some(kind) = boulders {
        cell.solids
            .extend(placer.boulders(kind).into_iter().map(|solid| CellSolid {
                solid,
                range_m: boulder_range_m(&solid).min(tier.range_m),
            }));
    }
    if id.tier <= 1 {
        cell.plants.extend(
            placer
                .plants(id.tier == 1)
                .into_iter()
                .map(|plant| CellPlant {
                    plant,
                    range_m: plant_range_m(&plant).min(tier.range_m),
                }),
        );
    }

    cell.measure();
    cell
}

/// Mean linear colour of each material's texture (kept in step with the renderer's `textures/surfaces.rs`).
pub const MATERIAL_RGB: [[f32; 3]; Material::COUNT] = [
    [0.368, 0.322, 0.248],
    [0.089, 0.092, 0.100],
    [0.762, 0.708, 0.601],
    [0.211, 0.115, 0.050],
    [0.143, 0.159, 0.176],
    [0.728, 0.703, 0.636],
    [0.356, 0.210, 0.072],
    [0.303, 0.278, 0.230],
    [0.625, 0.365, 0.168],
    [0.557, 0.774, 0.925],
    [0.462, 0.421, 0.358],
    [0.385, 0.203, 0.131],
    [0.097, 0.117, 0.134],
    [0.224, 0.213, 0.161],
    [0.504, 0.404, 0.285],
    [0.563, 0.505, 0.399],
    [0.470, 0.470, 0.470],
];

/// Levels of terrain tiles that show what is built as colours of the ground: from where they are
/// looked at, houses are a pixel or not drawn any more.
pub const PAINTED_LODS: std::ops::RangeInclusive<u8> = 3..=9;

/// What is built on the ground of a square of `side x side` texels, as seen from a height far away:
/// its mean colour, and in the last place the share of the texel that it hides. `None` where nothing is.
pub fn built_colours(
    world: &WorldPack,
    min: DVec2,
    texel: f64,
    side: usize,
) -> Option<Vec<[f32; 4]>> {
    // Long walls and rocks may lie across the edge, and every tile has to know of them.
    let pad = 420.0 + texel;
    let (origin, size) = (min - pad, side as f64 * texel + 2.0 * pad);
    // Lone farms are too small for a level whose texels are wider than they are. Each building is
    // judged by its own place, since the next tile may not have known of a farm at the edge.
    let coarse = texel > 40.0;
    let named = if coarse {
        places_with_names(world, origin, size)
    } else {
        Vec::new()
    };
    if coarse && named.is_empty() {
        return None;
    }
    let mut solids = Placer::new(world, origin, size).solids(if coarse { 8 } else { 9 });
    if coarse {
        solids.retain(|s| {
            let p = origin + s.pos.truncate().as_dvec2();
            named.iter().any(|(c, r)| c.distance_squared(p) < r * r)
        });
    }
    if solids.is_empty() {
        return None;
    }
    let area = (texel * texel) as f32;
    let mut out = vec![[0.0f32; 4]; side * side];
    for s in &solids {
        if s.material == Material::StormlightGlass {
            continue;
        }
        let tex = MATERIAL_RGB[s.material as usize];
        let rgb: [f32; 3] = std::array::from_fn(|k| tex[k] * s.tint[k]);
        // Its middle in texels, and the half axes as they lie on the ground.
        let at = (s.pos.truncate().as_dvec2() - pad) / texel - 0.5;
        let (a, b) = (s.rot * Vec3::X * s.half.x, s.rot * Vec3::Y * s.half.y);
        let up = s.rot * Vec3::Z * s.half.z;
        let axes = [a, b, up].map(|v| v.truncate() / texel as f32);
        // The two that span most of it.
        let [mut u, mut v] = [axes[0], axes[1]];
        if axes[2].length() > u.length().min(v.length()) {
            *(if u.length() < v.length() {
                &mut u
            } else {
                &mut v
            }) = axes[2];
        }
        let hides = 4.0 * u.perp_dot(v).abs() * area;
        let n = [u, v].map(|v| ((v.length() * 2.0).ceil() as i32).clamp(1, 64));
        let share = hides / area / (n[0] * n[1]) as f32;
        for i in 0..n[0] * n[1] {
            let k = |i: i32, n: i32| (2 * i + 1) as f32 / n as f32 - 1.0;
            let p = at + (u * k(i % n[0], n[0]) + v * k(i / n[0], n[1])).as_dvec2();
            for ((x, y), w) in corners(p) {
                if (0..side as i64).contains(&x) && (0..side as i64).contains(&y) {
                    let o = &mut out[y as usize * side + x as usize];
                    let w = w * share;
                    o.iter_mut().zip(rgb).for_each(|(o, c)| *o += c * w);
                    o[3] += w;
                }
            }
        }
    }
    for o in &mut out {
        if o[3] > 0.0 {
            let k = 1.0 / o[3];
            o[..3].iter_mut().for_each(|c| *c *= k);
            // The parts of a house lie above each other, but what stands between the houses is hidden
            // behind them as well.
            o[3] = o[3].min(1.0);
        }
    }
    Some(out)
}

impl ObjectCell {
    /// Find its vertical extent.
    fn measure(&mut self) {
        for s in &self.solids {
            let r = s.solid.half.length();
            self.min_z = self.min_z.min(s.solid.pos.z - r);
            self.max_z = self.max_z.max(s.solid.pos.z + r);
        }
        for p in &self.plants {
            self.min_z = self.min_z.min(p.plant.z - 0.5);
            self.max_z = self.max_z.max(p.plant.z + p.plant.height + 0.5);
        }
    }
}

/// The part of Shadesmar in one of its cells.
fn solids_there(world: &WorldPack, id: CellId) -> Vec<CellSolid> {
    let (origin, size) = (id.origin_m(), id.size_m());
    let tier = id.tier - THERE;
    let farthest = OBJECT_TIERS[tier as usize].range_m;
    let nearest = match tier {
        0 => 0.0,
        t => OBJECT_TIERS[t as usize - 1].range_m,
    };
    let sites = crate::land::land(world).beyond(world);
    let mut out = Vec::new();
    for site in sites {
        if site
            .center
            .distance(site.center.clamp(origin, origin + size))
            > site.reach_m
        {
            continue;
        }
        for solid in &site.solids {
            let p = site.center + solid.pos.truncate().as_dvec2() - origin;
            let range_m = solid_range_m(solid);
            let inside = p.min_element() >= 0.0 && p.max_element() < size;
            if inside && range_m > nearest && range_m <= farthest {
                let pos = p.as_vec2().extend(solid.pos.z);
                let solid = Solid { pos, ..*solid };
                out.push(CellSolid { solid, range_m });
            }
        }
    }
    if tier <= 1 {
        for solid in crate::beyond::plants(world, sites, origin, size, tier == 1) {
            // They shrink at the end of their range, so it can be short.
            let range_m = (solid.half.length() * 260.0).clamp(120.0, farthest);
            out.push(CellSolid { solid, range_m });
        }
    }
    out
}

/// Middle and radius of the towns, camps and authored spots that reach into a square.
fn places_with_names(world: &WorldPack, origin: DVec2, size: f64) -> Vec<(DVec2, f64)> {
    let towns = (world.settlements.iter()).map(|s| {
        (
            s.pos,
            1.2 * habitation::town_radius_m(world, s) as f64 + 200.0,
        )
    });
    let camps =
        (crate::land::land(world).camps.iter()).map(|c| (c.plan.center, c.radius_m as f64 + 200.0));
    let spots = (world.all_spots()).map(|s| (s.center, s.radius_m as f64 + 60.0));
    (towns.chain(camps).chain(spots))
        .filter(|&(c, r)| c.distance(c.clamp(origin, origin + size)) < r)
        .collect()
}

fn has_canonical_site(world: &WorldPack, origin: DVec2, size: f64) -> bool {
    let near = |p: DVec2, r: f64| {
        p.x + r >= origin.x
            && p.x - r <= origin.x + size
            && p.y + r >= origin.y
            && p.y - r <= origin.y + size
    };
    world
        .settlements
        .iter()
        .any(|s| near(s.pos, s.kind.radius_m() as f64 * 1.7 + 200.0))
        || world.all_spots().any(|s| {
            near(s.center, s.radius_m as f64 + 60.0)
                || s.solids
                    .iter()
                    .any(|q| near(s.center + q.pos.truncate().as_dvec2(), 0.0))
        })
}

/// Approximate vertical extent of the ground in a cell, from five terrain samples. Much cheaper than
/// building the cell; used to skip cells far below a high camera.
pub fn object_cell_ground_span(world: &WorldPack, id: CellId) -> (f32, f32) {
    if id.is_there() {
        return (-20.0, crate::shadesmar::TOP_M + 40.0);
    }
    let (o, s) = (id.origin_m(), id.size_m());
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for (u, v) in [
        (0.5, 0.5),
        (0.15, 0.15),
        (0.85, 0.15),
        (0.15, 0.85),
        (0.85, 0.85),
    ] {
        // Nothing stands on the deep sea floor.
        let h = crate::sample_height(world, o + DVec2::new(u, v) * s).max(-30.0);
        lo = lo.min(h);
        hi = hi.max(h);
    }
    let margin = 60.0 + 0.5 * (hi - lo) + 0.15 * s as f32;
    (lo - margin, hi + margin)
}

/// All objects standing inside a terrain node, with positions relative to its origin. For tools that
/// analyse a site; rendering uses cells directly.
pub fn objects_in_node(world: &WorldPack, node: NodeId) -> (Vec<Solid>, Vec<FloraInstance>) {
    let (origin, size) = (node.origin_m(), node.size_m());
    let area = EmitArea {
        origin,
        size,
        lod: node.lod,
    };
    let (mut solids, mut plants) = (Vec::new(), Vec::new());
    for tier in 0..OBJECT_TIERS.len() as u8 {
        let a = CellId::at(tier, origin);
        let b = CellId::at(tier, origin + DVec2::splat(size - 1e-3));
        for y in a.y..=b.y {
            for x in a.x..=b.x {
                let cell = generate_object_cell(world, CellId { tier, x, y });
                let shift = cell.id.origin_m() - origin;
                for mut s in cell.solids.into_iter().map(|s| s.solid) {
                    let p = shift + s.pos.truncate().as_dvec2();
                    if area.contains(origin + p) {
                        s.pos = p.as_vec2().extend(s.pos.z);
                        solids.push(s);
                    }
                }
                for mut f in cell.plants.into_iter().map(|p| p.plant) {
                    let p = shift + f.pos.as_dvec2();
                    if area.contains(origin + p) {
                        f.pos = p.as_vec2();
                        plants.push(f);
                    }
                }
            }
        }
    }
    (solids, plants)
}

/// Loose stones and glass plants can shrink away at the end of their range without looking odd; walls cannot.
pub fn solid_shrinks_with_distance(s: &Solid) -> bool {
    matches!(s.shape, Shape::Rock | Shape::Fronds | Shape::Coral)
        || (s.shape == Shape::Bulb && s.material == Material::Prism)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use crate::tests::real_world;
    use rayon::prelude::*;

    /// Kind, world position and a size that identifies the object.
    type Obj = (u32, [f64; 3], f32);
    fn solid_obj(origin: DVec2, s: &Solid) -> Obj {
        let p = origin + s.pos.truncate().as_dvec2();
        let kind = 1000 + s.shape as u32 * 256 + s.material as u32 + s.min_lod as u32 * 65_536;
        (kind, [p.x, p.y, s.pos.z as f64], s.half.length())
    }
    fn plant_obj(origin: DVec2, f: &FloraInstance) -> Obj {
        let p = origin + f.pos.as_dvec2();
        (
            f.species as u32,
            [p.x, p.y, f.z as f64],
            f.height + f.yaw + f.seed as f32,
        )
    }

    /// Every object of `a` must pair up with exactly one of `b` within 2 cm, and vice versa.
    fn assert_same(label: &str, a: &[Obj], b: &[Obj]) {
        let key = |p: &[f64; 3]| ((p[0] * 2.0).floor() as i64, (p[1] * 2.0).floor() as i64);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, o) in b.iter().enumerate() {
            grid.entry(key(&o.1)).or_default().push(i);
        }
        let mut used = vec![false; b.len()];
        let mut missing = Vec::new();
        for o in a {
            let (kx, ky) = key(&o.1);
            let hit = (-1..=1)
                .flat_map(|dy| (-1..=1).map(move |dx| (kx + dx, ky + dy)))
                .filter_map(|k| grid.get(&k))
                .flatten()
                .copied()
                .find(|&i| {
                    !used[i]
                        && b[i].0 == o.0
                        && (b[i].2 - o.2).abs() < 1e-3
                        && (0..3).all(|k| (b[i].1[k] - o.1[k]).abs() < 0.02)
                });
            match hit {
                Some(i) => used[i] = true,
                None => missing.push(*o),
            }
        }
        let extra: Vec<_> = b
            .iter()
            .zip(&used)
            .filter(|(_, u)| !**u)
            .map(|(o, _)| *o)
            .collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{label}: {} of {} missing (e.g. {:?}), {} extra (e.g. {:?})",
            missing.len(),
            a.len(),
            missing.first(),
            extra.len(),
            extra.first()
        );
    }

    fn test_sites(world: &WorldPack) -> Vec<(String, DVec2)> {
        let mut v: Vec<_> = world
            .settlements
            .iter()
            .map(|s| (s.name.clone(), s.pos))
            .collect();
        // City edges and warcamp rims, where few cells contain the settlement centre.
        v.extend(world.settlements.iter().map(|s| {
            let r = s.kind.radius_m() as f64 * 0.74;
            (
                format!("{} edge", s.name),
                s.pos + DVec2::new(r * 0.8, r * 0.6),
            )
        }));
        v.extend(world.spots.iter().map(|s| (s.name.clone(), s.center)));
        // Road crossings of rivers, villages along roads, and open country of every biome.
        for r in &world.roads {
            v.extend(
                r.points
                    .iter()
                    .step_by(r.points.len() / 12 + 1)
                    .map(|p| (r.name.clone(), *p)),
            );
        }
        let mut crossings = Vec::new();
        for (r, q) in world
            .roads
            .iter()
            .flat_map(|r| r.points.windows(2).map(move |s| (r, s)))
        {
            for s in world.rivers.iter().flat_map(|v| v.points.windows(2)) {
                let (a, b, c) = (q[1] - q[0], s[1] - s[0], s[0] - q[0]);
                let det = a.perp_dot(b);
                let (t, u) = (c.perp_dot(b) / det, c.perp_dot(a) / det);
                if (0.0..1.0).contains(&t) && (0.0..1.0).contains(&u) {
                    crossings.push((format!("{} river crossing", r.name), q[0] + a * t));
                }
            }
        }
        let skip = crossings.len() / 60 + 1;
        v.extend(crossings.into_iter().step_by(skip));
        for i in 0..70 {
            let p = DVec2::new((i % 10) as f64 + 0.43, (i / 10) as f64 + 0.57);
            v.push((
                format!("grid {i}"),
                p / DVec2::new(10.0, 7.0) * DVec2::new(WORLD_WIDTH_M, WORLD_HEIGHT_M),
            ));
        }
        v
    }

    /// The cells of all tiers together hold the whole placement: nothing is missing, duplicated or
    /// moved relative to one placement generated for a differently aligned, larger area.
    #[test]
    fn tiers_partition_one_placement_without_gaps_or_duplicates() {
        let Some(world) = real_world() else { return };
        let (mut solids, mut plants) = (0, 0);
        // `OBJECT_TEST_STRIDE=1` checks every site (about 3 min).
        let stride = std::env::var("OBJECT_TEST_STRIDE").map_or(20, |s| s.parse().unwrap());
        for (name, p) in test_sites(world).into_iter().step_by(stride) {
            // A 512 m window across a cell corner of the two finest tiers.
            let win =
                ((p / 512.0).floor() * 512.0 - DVec2::splat(256.0)).max(DVec2::splat(4_096.0));
            let inside = |o: &Obj| {
                let q = DVec2::new(o.1[0], o.1[1]) - win;
                q.min_element() > 0.03 && q.max_element() < 512.0 - 0.03
            };
            let mut cells = Vec::new();
            for tier in 0..THERE {
                let (a, b) = (
                    CellId::at(tier, win),
                    CellId::at(tier, win + DVec2::splat(511.0)),
                );
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        let cell = generate_object_cell(world, CellId { tier, x, y });
                        let o = cell.id.origin_m();
                        for s in &cell.solids {
                            let q = s.solid.pos.truncate();
                            let h = s.solid.half;
                            let ruin = s.solid.material == Material::Facade
                                && (h.x == RUIN_WALL_M || h.y == RUIN_WALL_M);
                            let slack = if ruin { 15.0 } else { 0.01 };
                            assert!(
                                q.min_element() >= -slack
                                    && q.max_element() <= cell.id.size_m() as f32 + slack,
                                "{name}: {:?} outside {:?}",
                                s.solid,
                                cell.id
                            );
                            assert!(s.range_m <= OBJECT_TIERS[tier as usize].range_m);
                            assert!(tier == 0 || s.range_m >= 600.0);
                            cells.push(solid_obj(o, &s.solid));
                        }
                        for f in &cell.plants {
                            let q = f.plant.pos;
                            assert!(
                                q.min_element() >= -0.01
                                    && q.max_element() <= cell.id.size_m() as f32 + 0.01
                            );
                            assert!(f.range_m <= OBJECT_TIERS[tier as usize].range_m);
                            cells.push(plant_obj(o, &f.plant));
                        }
                    }
                }
            }
            cells.retain(inside);

            let origin = win - DVec2::new(384.0, 640.0);
            let whole = Placer::new(world, origin, 1_536.0);
            let mut all: Vec<Obj> = whole
                .solids(roshar_pack::MAX_LOD)
                .iter()
                .map(|s| solid_obj(origin, s))
                .collect();
            for kind in [
                BoulderKind::Coarse,
                BoulderKind::Fine,
                BoulderKind::SeaStack,
            ] {
                all.extend(whole.boulders(kind).iter().map(|s| solid_obj(origin, s)));
            }
            for trees in [false, true] {
                all.extend(whole.plants(trees).iter().map(|f| plant_obj(origin, f)));
            }
            all.retain(inside);
            solids += all.iter().filter(|o| o.0 >= 1000).count();
            plants += all.iter().filter(|o| o.0 < 1000).count();
            assert_same(&name, &all, &cells);
        }
        println!("checked {solids} solids and {plants} plants");
        assert!(solids > 3_000 && plants > 30_000);
    }

    /// What the ground shows of a town is the same from either side of a tile's edge, and it covers it.
    #[test]
    fn towns_are_painted_on_distant_ground_without_seams() {
        let Some(world) = real_world() else { return };
        let town = world.settlements.iter().find(|s| s.name == "Kholinar");
        let middle = (town.unwrap().pos / 512.0).round() * 512.0;
        for texel in [8.0, 32.0, 128.0] {
            let side = 48;
            let at = |shift: f64| middle + DVec2::new(shift - 24.0, -24.0) * texel;
            let of = |min| built_colours(world, min, texel, side).unwrap();
            let (left, right) = (of(at(0.0)), of(at(16.0)));
            for y in 0..side {
                for x in 16..side {
                    let (a, b) = (left[y * side + x], right[y * side + x - 16]);
                    for (a, b) in a.iter().zip(b) {
                        assert!((a - b).abs() < 1e-3, "{texel} m at {x}, {y}: {a} and {b}");
                    }
                }
            }
            let near = |k: usize| k.abs_diff(24) as f64 * texel < 600.0;
            let inner = (0..side * side).filter(|k| near(k % side) && near(k / side));
            let (n, sum) = inner.fold((0, 0.0), |(n, s), k| (n + 1, s + left[k][3]));
            assert!(
                sum / n as f32 > 0.5,
                "{texel} m: {} covered",
                sum / n as f32
            );
        }
    }

    #[test]
    fn houses_are_seen_until_they_are_about_a_pixel() {
        let Some(world) = real_world() else { return };
        let town = world.settlements.iter().find(|s| s.name == "Kholinar");
        let cell = generate_object_cell(world, CellId::at(3, town.unwrap().pos));
        let houses = (cell.solids.iter()).filter(|s| s.solid.material == Material::Facade);
        assert!(houses.clone().count() > 1_000);
        for s in houses {
            // At 1080 lines and 55 degrees a pixel is a thousandth of the distance.
            let pixels = 2.0 * s.solid.half.length() / (s.range_m * 0.001);
            assert!(pixels < 6.0 && s.range_m > 7_000.0, "{s:?}");
        }
    }

    #[test]
    fn cells_are_deterministic_and_large_landmarks_reach_far() {
        let Some(world) = real_world() else { return };
        for s in world.settlements.iter().step_by(4) {
            for tier in 0..THERE {
                let id = CellId::at(tier, s.pos);
                let (a, b) = (
                    generate_object_cell(world, id),
                    generate_object_cell(world, id),
                );
                assert_eq!(a.solids, b.solids);
                assert_eq!(a.plants, b.plants);
            }
        }
        // Authored solids keep at least the range they had when terrain tiles carried them.
        let (mut found, mut total) = (0, 0);
        for sp in &world.spots {
            for q in sp
                .solids
                .iter()
                .filter(|q| q.min_lod <= 7 && q.half.length() > 17.0)
            {
                total += 1;
                let p = sp.center + q.pos.truncate().as_dvec2();
                let cell = generate_object_cell(world, CellId::at(FARTHEST, p));
                let near = generate_object_cell(world, CellId::at(FARTHEST - 1, p));
                found += [cell, near].iter().any(|cell| {
                    cell.solids.iter().any(|c| {
                        c.solid.half == q.half
                            && c.range_m >= (q.half.length() * 420.0).min(14_000.0)
                            && (cell.id.origin_m() + c.solid.pos.truncate().as_dvec2()).distance(p)
                                < 0.1
                    })
                }) as usize;
            }
        }
        assert_eq!(found, total);
        assert!(total > 0);
    }

    #[test]
    fn burnt_houses_lose_their_roofs_and_nothing_floats() {
        let Some(world) = real_world() else { return };
        let Some(i) = (world.scenes.iter()).position(|s| !s.ruin.is_empty()) else {
            return;
        };
        let then = world.with_scene(Some(i));
        let scene = then.active_scene().unwrap();
        // The parts of a house share a centre; they lie in the cells of the fourth tier, or the third.
        let houses = |world: &WorldPack| {
            let (mut bodies, mut roofs) = (HashMap::new(), Vec::new());
            for (tier, k) in (2..4).flat_map(|tier| (0..9).map(move |k| (tier, k))) {
                let middle = CellId::at(tier, scene.center());
                let (x, y) = (middle.x + k % 3 - 1, middle.y + k / 3 - 1);
                let cell = generate_object_cell(world, CellId { tier, x, y });
                for s in cell.solids.iter().map(|s| s.solid) {
                    let at = cell.id.origin_m() + s.pos.truncate().as_dvec2();
                    if scene.ruined(at) == 0.0 {
                        continue;
                    }
                    let key = (at * 10.0).round().as_i64vec2();
                    let pitched = matches!(s.shape, Shape::GableRoof | Shape::HipRoof);
                    if s.material == Material::Facade && s.half.min_element() > 1.0 {
                        bodies.insert(key, s.pos.z + s.half.z);
                    } else if pitched && s.material == Material::StormRoof {
                        roofs.push((key, s.pos.z - s.half.z));
                    }
                }
            }
            (bodies, roofs)
        };
        let ((before, mut all), (bodies, mut roofs)) = (houses(world), houses(&then));
        // Barns have no town house below their roof.
        let on_house = |r: &(glam::I64Vec2, f32)| before.contains_key(&r.0);
        all.retain(on_house);
        roofs.retain(on_house);
        assert!(
            roofs.len() > all.len() / 4 && roofs.len() < all.len() * 3 / 4,
            "{} of {} roofs left",
            roofs.len(),
            all.len()
        );
        for (key, foot) in roofs {
            let top: Option<&f32> = bodies.get(&key);
            assert!(
                top.is_some_and(|t| (t - foot).abs() < 0.1),
                "a roof at {foot} on {top:?}"
            );
        }
    }

    #[test]
    fn a_scene_changes_its_area_and_nothing_else() {
        let Some(world) = real_world() else { return };
        crate::prepare_world(world).unwrap();
        for (i, scene) in world.scenes.iter().enumerate() {
            let then = world.with_scene(Some(i));
            let again = then.with_scene(None);
            let (area, mut gone, mut new) = (scene.area(), 0, 0);
            for tier in 0..OBJECT_TIERS.len() as u8 {
                let size = OBJECT_TIERS[tier as usize].cell_m;
                // Some cells across the area and beyond its edge.
                let reach = area.radius_m + 1.5 * size;
                let steps = ((2.0 * reach / size).ceil() as i32).min(14);
                let cells = (0..=steps * steps).into_par_iter().map(|k| {
                    let (u, v) = ((k % (steps + 1)) as f64, (k / (steps + 1)) as f64);
                    let at = DVec2::new(u, v) / steps as f64 * 2.0 - 1.0;
                    let id = CellId::at(tier, area.center + at * reach);
                    let now = generate_object_cell(world, id);
                    let was = generate_object_cell(&then, id);
                    let min = id.origin_m();
                    if !area.touches(min, min + DVec2::splat(size)) {
                        assert_eq!(now.solids, was.solids, "{id:?}");
                        assert_eq!(now.plants, was.plants, "{id:?}");
                    }
                    let lost = (now.solids.iter())
                        .filter(|s| !was.solids.contains(s))
                        .count();
                    let added = (was.solids.iter())
                        .filter(|s| !now.solids.contains(s))
                        .count();
                    let back = generate_object_cell(&again, id);
                    assert_eq!(
                        (now.solids, now.plants),
                        (back.solids, back.plants),
                        "{id:?}"
                    );
                    (lost, added)
                });
                let (lost, added) = cells.reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
                gone += lost;
                new += added;
            }
            println!("{}: {gone} solids gone, {new} new", scene.event);
            assert!(new > 0, "{} adds nothing", scene.event);
        }
    }
}
