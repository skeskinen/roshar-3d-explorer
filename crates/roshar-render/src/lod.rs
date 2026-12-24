//! Terrain detail: which quadtree nodes to load and draw.
//!
//! One rule decides everything: a node splits while its texels would be wider than `tau` pixels at
//! its nearest point. There is no cap on the number of tiles; if the wanted set outgrows the GPU
//! slots, `tau` rises a little until it fits. Nodes outside the view follow the same rule at
//! `2 * tau`, so turning the camera finds a complete, only slightly coarser surround.
//!
//! Each level is replaced by its parent at a fixed distance, and every vertex and texel fades to
//! the parent before that distance, so a switch changes nothing on screen. A node whose texture has
//! not arrived is drawn as the matching part of its nearest loaded ancestor.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use glam::{DVec2, DVec3, Mat4, Vec3, Vec4};
use rayon::prelude::*;
use roshar_gen::{TILE_MAX_LOD, shadesmar, texel_m};
use roshar_pack::{Ground, NodeId, REGION_COLS, REGION_COUNT, RegionLod0, SceneArea, WorldPack};
use web_time::Instant;

use crate::{
    View,
    atlas::{MAX_SLOTS, SlotMap, TileAtlas},
    bake::{BakedTile, Baker, WorldMaps},
    stream::{BakePool, PoolStats},
};

/// Width of a texel in pixels up to which a node is drawn, when enough slots are available.
const TAU: f64 = 1.5;
/// `tau` rises above the first share of used slots and falls again below the second.
const SLOTS_HIGH: f64 = 0.94;
const SLOTS_LOW: f64 = 0.78;
/// Tiles outside the view may be this much coarser; more so while slots are scarce, so that what is
/// on screen stays sharp.
const SURROUND: f64 = 2.0;
const SURROUND_MAX: f64 = 4.0;
/// Tiles uploaded per interactive frame (about 0.25 MB each).
const UPLOADS_PER_FRAME: usize = 10;
/// Levels below the finest loaded ancestor that may be requested at once.
const MAX_JUMP: u8 = 3;
/// Tiles are requested for where the camera will be after this many seconds.
const LEAD_S: f64 = 0.6;
/// A tile that arrives late fades in from its parent.
const FADE_IN: Duration = Duration::from_millis(350);
/// Tiles baked and uploaded together while settling, which bounds staging memory.
const SETTLE_BATCH: usize = 24;

/// Memory and thread budget of terrain streaming.
#[derive(Clone, Copy, Debug)]
pub struct TerrainConfig {
    /// GPU tile slots of about 0.27 MB, at most 900; 450 suits phones and integrated graphics.
    pub slots: usize,
    /// Background baking threads.
    pub workers: usize,
}

impl Default for TerrainConfig {
    fn default() -> Self {
        // Leave half the machine to the render thread, object workers, driver and system.
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let workers = (cores / 2).saturating_sub(1).clamp(1, 8);
        // Browsers have no threads: there `Renderer::work` bakes.
        Self {
            slots: MAX_SLOTS,
            workers: if cfg!(target_arch = "wasm32") {
                0
            } else {
                workers
            },
        }
    }
}

/// Mesh resolution of a LOD 0 region, by how much shape it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lod0Tier {
    /// Open sea: 4 x 4 quads.
    Ocean4 = 0,
    /// Everything else: 32 x 32 quads, the grid LOD 1 fades to.
    Land32 = 1,
}

/// Reversed-Z infinite perspective view frustum in camera-relative coordinates (5 finite planes).
#[derive(Clone, Copy, Debug)]
pub struct Frustum {
    planes: [Vec4; 5],
}

impl Frustum {
    pub fn from_view_proj(m: Mat4) -> Self {
        let r0 = m.row(0);
        let r1 = m.row(1);
        let r2 = m.row(2);
        let r3 = m.row(3);
        // Reversed-Z infinite perspective has no finite far plane (`r2 = (0, 0, 0, near)`).
        let raw = [
            r3 + r0, // Left:   x >= -w
            r3 - r0, // Right:  x <=  w
            r3 + r1, // Bottom: y >= -w
            r3 - r1, // Top:    y <=  w
            r3 - r2, // Near (reversed-Z): z <= w
        ];
        let mut planes = [Vec4::W; 5];
        for i in 0..5 {
            let len = raw[i].truncate().length();
            planes[i] = if len > 1e-8 { raw[i] / len } else { Vec4::W };
        }
        Self { planes }
    }

    /// The four side planes of an orthographic or perspective projection; no near plane.
    pub fn sides(m: Mat4) -> Self {
        let mut f = Self::from_view_proj(m);
        f.planes[4] = Vec4::W;
        f
    }

    pub fn intersects_aabb(&self, min_rel: Vec3, max_rel: Vec3) -> bool {
        for p in &self.planes {
            let px = if p.x >= 0.0 { max_rel.x } else { min_rel.x };
            let py = if p.y >= 0.0 { max_rel.y } else { min_rel.y };
            let pz = if p.z >= 0.0 { max_rel.z } else { min_rel.z };
            if p.x * px + p.y * py + p.z * pz + p.w < -1.0 {
                return false;
            }
        }
        true
    }

    /// Conservative: `true` only when the whole box is inside every plane.
    pub fn contains_aabb(&self, min_rel: Vec3, max_rel: Vec3) -> bool {
        self.planes.iter().all(|p| {
            let far = Vec3::new(
                if p.x >= 0.0 { min_rel.x } else { max_rel.x },
                if p.y >= 0.0 { min_rel.y } else { max_rel.y },
                if p.z >= 0.0 { min_rel.z } else { max_rel.z },
            );
            p.truncate().dot(far) + p.w >= 0.0
        })
    }
}

/// Distances at which levels change, for one screen resolution and texel size limit.
#[derive(Clone, Copy, Debug)]
pub struct Ranges {
    /// A node of level `i` splits when its nearest point is closer than `split[i]`.
    split: [f64; TILE_MAX_LOD as usize + 1],
    /// Fading to the parent starts at this share of the switching distance.
    fade_start: f64,
}

impl Ranges {
    pub fn new(focal_px: f64, tau: f64) -> Self {
        let mut split = [0.0; TILE_MAX_LOD as usize + 1];
        for (lod, s) in split.iter_mut().enumerate().take(TILE_MAX_LOD as usize) {
            *s = texel_m(lod as u8) * focal_px / tau;
        }
        // Beside a tile of the next coarser level, a tile may reach `parent edge * sqrt(2)` past its
        // switching distance. The coarser one must not have begun its own fade there.
        let parent_edge = 128.0 * tau / focal_px;
        let fade_start = (0.5 * (1.0 + 1.6 * parent_edge)).clamp(0.6, 0.96);
        Self { split, fade_start }
    }

    /// Start and end of the fade of a level to its parent. LOD 0 never fades.
    pub fn fade(&self, lod: u8) -> (f64, f64) {
        match lod {
            0 => (1e12, 2e12),
            _ => {
                let end = self.split[lod as usize - 1];
                (end * self.fade_start, end)
            }
        }
    }
}

/// Which world the terrain has the shape of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Realm {
    #[default]
    Physical,
    /// On the way from one to the other, tiles can have either shape.
    Between,
    Shadesmar,
}

impl Realm {
    /// Height range of a tile, from that in the physical world.
    fn bounds(self, lo: f32, hi: f32, water: bool) -> (f32, f32) {
        let top = if water { shadesmar::TOP_M } else { 0.0 };
        match self {
            Self::Physical => (lo, hi),
            Self::Between => (lo.min(0.0), hi.max(top)),
            Self::Shadesmar => (0.0, top),
        }
    }
}

/// What selection needs to know about a loaded tile.
#[derive(Clone, Copy, Debug)]
struct TileInfo {
    min_z: f32,
    max_z: f32,
    corners: [[u8; 4]; 4],
    has_water: bool,
    open_ocean: bool,
    cliffs: bool,
    arrived: Option<Instant>,
    /// Baked for a scene that is over, or before it began. Drawn until its replacement is there.
    stale: bool,
}

/// Where a drawn rectangle takes its data from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub id: NodeId,
    /// `None` for the world maps (LOD 0).
    pub slot: Option<usize>,
}

/// One terrain rectangle to draw.
#[derive(Clone, Copy, Debug)]
pub struct DrawTile {
    /// The rectangle; its size also gives the mesh density.
    pub id: NodeId,
    /// The node itself, or its nearest loaded ancestor.
    pub source: Source,
    /// Parent of the source, if loaded.
    pub parent: Option<Source>,
    pub corners: [[u8; 4]; 4],
    /// Water in the source and in its parent.
    pub water: [bool; 2],
    pub cliffs: bool,
    /// Least amount of fading to the parent, for tiles that just arrived.
    pub fade: f32,
    pub min_z: f32,
    pub max_z: f32,
    /// In the camera's view, as opposed to only casting shadows into it.
    pub seen: bool,
    pub tier: Option<Lod0Tier>,
}

#[derive(Clone, Debug)]
pub struct ActiveLodSet {
    pub tiles: Vec<DrawTile>,
    pub ranges: Ranges,
}

/// Streaming state of one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct LodStats {
    /// Visible leaves of the wanted quadtree, and how many of them are loaded.
    pub wanted: usize,
    pub exact: usize,
    /// Most levels any visible leaf is still short of.
    pub worst_lag: u8,
    /// Missing tiles in view, and all missing tiles including surround and motion lead.
    pub queued: usize,
    pub queued_all: usize,
    pub uploads: usize,
    pub upload_ms: f64,
    pub finest: u8,
    pub tau: f64,
    /// All nodes of the wanted quadtree that need a slot.
    pub tree: usize,
}

/// Node of the wanted quadtree, stored in depth-first order.
struct Node {
    id: NodeId,
    /// Index after this node's subtree.
    end: usize,
    leaf: bool,
    seen: bool,
    dist: f64,
    min_z: f32,
    max_z: f32,
    loaded: Option<usize>,
    /// Loaded, but to be baked again.
    stale: bool,
    /// Some descendant in the wanted tree is loaded.
    loaded_below: bool,
    /// Consecutive missing nodes from here upwards.
    missing: u8,
}

struct Walk<'a> {
    eye: DVec3,
    realm: Realm,
    frustum: &'a Frustum,
    ranges: Ranges,
    /// Range factor outside the view; 0 ignores everything outside.
    surround: f64,
    tiers: &'a [Lod0Tier],
    regions: &'a [(f32, f32, [[u8; 4]; 4])],
    tiles: &'a SlotMap<TileInfo>,
    nodes: Vec<Node>,
}

fn node_distance(id: NodeId, min_z: f32, max_z: f32, eye: DVec3) -> (f64, DVec3, DVec3) {
    let (o, s) = (id.origin_m(), id.size_m());
    let min = o.extend(min_z as f64);
    let max = DVec3::new(o.x + s, o.y + s, max_z as f64);
    (eye.distance(eye.clamp(min, max)), min, max)
}

impl Walk<'_> {
    fn run(&mut self) {
        for i in 0..REGION_COUNT as u32 {
            let (lo, hi, _) = self.regions[i as usize];
            self.visit(NodeId::new(0, i % REGION_COLS, i / REGION_COLS), lo, hi, 0);
        }
    }

    /// Returns whether this node or a descendant is loaded.
    fn visit(&mut self, id: NodeId, lo: f32, hi: f32, missing: u8) -> bool {
        let info = self.tiles.get(id);
        let (lo, hi) = info.map_or((lo, hi), |(_, t)| (t.min_z, t.max_z));
        let water = info.is_none_or(|(_, t)| t.has_water);
        let (min_z, max_z) = self.realm.bounds(lo, hi, water);
        let (dist, min, max) = node_distance(id, min_z, max_z, self.eye);
        let seen = self
            .frustum
            .intersects_aabb((min - self.eye).as_vec3(), (max - self.eye).as_vec3());
        if !seen && self.surround == 0.0 {
            return false;
        }
        let loaded = info.map(|(slot, _)| slot);
        let missing = if id.lod == 0 || loaded.is_some() {
            0
        } else {
            missing + 1
        };
        let index = self.nodes.len();
        self.nodes.push(Node {
            id,
            end: 0,
            leaf: true,
            seen,
            dist,
            min_z,
            max_z,
            loaded,
            stale: info.is_some_and(|(_, t)| t.stale),
            loaded_below: false,
            missing,
        });
        let reach = self.ranges.split[id.lod as usize] * if seen { 1.0 } else { self.surround };
        let flat_sea = match id.lod {
            // The sea is all hills in Shadesmar.
            _ if self.realm != Realm::Physical => false,
            0 => self.tiers[id.region_index()] == Lod0Tier::Ocean4 && self.eye.z > 80_000.0,
            // Islands and reefs only appear from LOD 7 on.
            7.. => info.is_some_and(|(_, t)| t.open_ocean),
            _ => false,
        };
        if dist < reach && !flat_sea {
            // The children are not known yet; they may stick out of the parent's height range.
            let pad = (texel_m(id.lod) * 1.5) as f32;
            let mut below = false;
            for child in id.children() {
                below |= self.visit(child, lo - pad, hi + pad, missing);
            }
            self.nodes[index].leaf = self.nodes.len() == index + 1;
            self.nodes[index].loaded_below = below;
        }
        self.nodes[index].end = self.nodes.len();
        loaded.is_some() || self.nodes[index].loaded_below
    }

    /// Urgency of a missing node: how many times too coarse the picture is without it.
    fn urgency(&self, n: &Node) -> f64 {
        self.ranges.split[n.id.lod as usize - 1] / n.dist.max(1.0)
    }
}

/// A child's padded height bounds can enter the view even when its
/// parent's provisional bounds miss. Resolve the first unknown on each
/// visible path, then repeat the walk with the measured heights.
fn missing_parents(nodes: &[Node]) -> Vec<NodeId> {
    nodes
        .iter()
        .enumerate()
        .filter(|(i, n)| {
            (n.missing == 1 || n.stale) && nodes[*i..n.end].iter().any(|child| child.seen)
        })
        .map(|(_, n)| n.id)
        .collect()
}

/// Choose a repeatable texel limit for a still or the first frame of a flight.
/// Each split consumes four slots. For every candidate in the full-detail
/// walk, find the largest tau that would still request that split.
fn settled_tau(nodes: &[Node], slots: usize, focal_px: f64) -> f64 {
    let low = (SLOTS_LOW * slots as f64 / 4.0) as usize;
    let high = (SLOTS_HIGH * slots as f64 / 4.0) as usize;
    let mut cutoffs = Vec::with_capacity(nodes.len() / 4);
    let mut path = [f64::INFINITY; TILE_MAX_LOD as usize + 1];
    // Walk is depth first. A split cannot survive any of its ancestors.
    for n in nodes.iter().filter(|n| !n.leaf) {
        let i = n.id.lod as usize;
        let px = texel_m(n.id.lod) * focal_px / n.dist;
        // Outside the frustum, invert tau / surround(tau) = px.
        let cutoff = if n.seen {
            px
        } else {
            (px * TAU / SURROUND).sqrt().max(px / SURROUND_MAX)
        };
        path[i + 1] = cutoff.min(path[i]);
        cutoffs.push(path[i + 1]);
    }
    if cutoffs.len() <= low {
        return TAU;
    }
    cutoffs.sort_unstable_by(|a, b| b.total_cmp(a));
    // Average split distances across the same range of occupancy used in
    // flight. Picking one cutoff makes a single frustum crossing shift the
    // morph distances of the entire scene. Zero-distance boxes contribute
    // zero here, even with the eye inside several tiles at a corner.
    let sum = (low..=high)
        .map(|i| 1.0 / cutoffs.get(i).copied().unwrap_or(TAU))
        .sum::<f64>();
    let tau = (high - low + 1) as f64 / sum;
    // At a tie, stay on the side that fits despite rounding in the walk.
    (tau * (1.0 + 1e-10)).clamp(TAU, focal_px.max(TAU))
}

/// How `LodManager::update` obtains missing tiles.
pub enum Mode<'a> {
    /// Background threads only; never blocks.
    Stream(&'a mut wgpu::CommandEncoder),
    /// Bake everything visible before returning, for complete headless captures.
    Settle(&'a wgpu::Device),
}

#[derive(Default)]
struct Motion {
    last: Option<(DVec3, f32, Instant)>,
    velocity: DVec3,
    yaw_rate: f32,
}

impl Motion {
    fn update(&mut self, view: &View, now: Instant) {
        if let Some((eye, yaw, t)) = self.last {
            let dt = now.duration_since(t).as_secs_f64();
            if dt > 1e-4 {
                let k = (dt / 0.12).min(1.0);
                self.velocity += ((view.eye - eye) / dt - self.velocity) * k;
                let turn = (view.yaw - yaw + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                self.yaw_rate += (turn / dt as f32 - self.yaw_rate) * k as f32;
            }
        }
        self.last = Some((view.eye, view.yaw, now));
    }

    /// The view expected shortly, if it differs enough to matter.
    fn ahead(&self, view: &View) -> Option<View> {
        let step = self.velocity * LEAD_S;
        let turn = (self.yaw_rate * LEAD_S as f32).clamp(-0.8, 0.8);
        (step.length() > 0.5 || turn.abs() > 0.05).then(|| View {
            eye: view.eye + step,
            yaw: view.yaw + turn,
            ..*view
        })
    }
}

/// A tile and the version of the world it was baked from.
type Baked = (BakedTile, u64);

/// Whether one of the areas reaches into the tile or the ground just around it, which its edges and
/// normals are taken from.
pub(crate) fn touched(areas: &[SceneArea], id: NodeId) -> bool {
    let (min, size) = (id.origin_m(), id.size_m());
    let pad = DVec2::splat(size / 16.0);
    (areas.iter()).any(|s| s.touches(min - pad, min + DVec2::splat(size) + pad))
}

pub struct LodManager {
    pub realm: Realm,
    baker: Arc<Baker>,
    /// The same one, where the workers look for it.
    shared: Arc<Mutex<Arc<Baker>>>,
    /// Areas that differ from what tiles baked earlier show.
    changed: Vec<SceneArea>,
    tiers: Vec<Lod0Tier>,
    regions: Vec<(f32, f32, [[u8; 4]; 4])>,
    pub atlas: TileAtlas,
    staging: wgpu::util::StagingBelt,
    tiles: SlotMap<TileInfo>,
    pool: BakePool<Baked>,
    uploaded: Vec<Baked>,
    frame: u64,
    tau: f64,
    motion: Motion,
    stats: LodStats,
}

impl LodManager {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: Arc<WorldPack>,
        config: TerrainConfig,
        maps: WorldMaps,
    ) -> Self {
        let atlas = TileAtlas::new(device, queue, config.slots, &maps);
        let baker = Arc::new(Baker::new(world.clone()).with_regions(&maps));
        let shared = Arc::new(Mutex::new(baker.clone()));
        let worker = shared.clone();
        Self {
            realm: Realm::default(),
            tiers: world.regions.iter().map(classify_region_tier).collect(),
            regions: maps.regions,
            tiles: SlotMap::new(atlas.slots),
            atlas,
            staging: wgpu::util::StagingBelt::new(device.clone(), 512 * 1024),
            uploaded: Vec::with_capacity(UPLOADS_PER_FRAME),
            pool: BakePool::new(config.workers, move |id, cancel, spare: Option<Baked>| {
                let spare = spare.map(|s| s.0);
                let baker = worker.lock().ok()?.clone();
                let tile = baker.bake_reusing(id, spare, &|| {
                    cancel.load(std::sync::atomic::Ordering::Relaxed)
                })?;
                Some((tile, baker.version))
            }),
            baker,
            shared,
            changed: Vec::new(),
            frame: 0,
            tau: TAU,
            motion: Motion::default(),
            stats: LodStats::default(),
        }
    }

    /// Continue with another version of the world that differs in these areas only.
    /// Tiles there are baked again, but stay in the picture until then.
    pub fn set_world(&mut self, world: Arc<WorldPack>, changed: &[SceneArea]) {
        self.baker = Arc::new(self.baker.for_world(world));
        if let Ok(mut shared) = self.shared.lock() {
            *shared = self.baker.clone();
        }
        for area in changed {
            if !self.changed.contains(area) {
                self.changed.push(*area);
            }
        }
        let changed = &self.changed;
        self.tiles.for_each(|id, t| t.stale |= touched(changed, id));
    }

    pub fn stats(&self) -> LodStats {
        self.stats
    }
    /// The most urgent tile, to be baked elsewhere from this version of the world.
    pub fn take(&self) -> Option<(NodeId, u64, &WorldPack)> {
        let id = self.pool.take()?;
        Some((id, self.baker.version, &self.baker.world))
    }

    pub fn give(&self, id: NodeId, tile: Option<BakedTile>, version: u64) {
        self.pool.give(id, tile.map(|t| (t, version)));
    }

    /// Bake one tile here and now, for programs without threads.
    pub fn work(&self) -> bool {
        self.pool.work()
    }

    pub fn pool_stats(&self) -> PoolStats {
        self.pool.stats()
    }
    pub fn loaded(&self) -> usize {
        self.tiles.len()
    }

    fn store(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        tile: &BakedTile,
        arrived: Option<Instant>,
        stale: bool,
    ) -> bool {
        let info = TileInfo {
            min_z: tile.min_z,
            max_z: tile.max_z,
            corners: tile.corners,
            has_water: tile.has_water,
            open_ocean: tile.open_ocean,
            cliffs: tile.cliffs,
            arrived,
            stale,
        };
        let slot = self.tiles.insert(tile.id, self.frame, info);
        if let Some(slot) = slot {
            self.atlas.upload(&mut self.staging, encoder, slot, tile);
        }
        slot.is_some()
    }

    fn walk<'a>(
        &'a self,
        eye: DVec3,
        frustum: &'a Frustum,
        focal_px: f64,
        surround: f64,
    ) -> Walk<'a> {
        let mut w = Walk {
            eye,
            realm: self.realm,
            frustum,
            ranges: Ranges::new(focal_px, self.tau),
            surround,
            tiers: &self.tiers,
            regions: &self.regions,
            tiles: &self.tiles,
            nodes: Vec::with_capacity(2048),
        };
        w.run();
        w
    }

    /// Range factor for nodes outside the view.
    fn surround(&self) -> f64 {
        1.0 / (SURROUND * self.tau / TAU).min(SURROUND_MAX)
    }

    fn touch(&mut self, ids: impl Iterator<Item = NodeId>) {
        ids.for_each(|id| self.tiles.touch(id, self.frame));
    }

    /// Select the terrain for `view`. `near` is the near plane used for `frustum`, `focal_px` the
    /// number of pixels one unit covers at distance one.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        queue: &wgpu::Queue,
        view: &View,
        frustum: &Frustum,
        near: f32,
        focal_px: f64,
        shadow_radius: f64,
        mode: Mode,
    ) -> ActiveLodSet {
        self.frame += 1;
        let now = Instant::now();
        let mut stats = LodStats::default();
        let streaming = matches!(mode, Mode::Stream(_));
        // The previous frame's encoder has been submitted. Reuse its
        // staging buffers as soon as the device finishes the copies.
        self.staging.recall();
        match mode {
            Mode::Settle(device) => self.settle(device, queue, view, frustum, focal_px),
            Mode::Stream(encoder) => {
                let t = Instant::now();
                let mut batch = std::mem::take(&mut self.uploaded);
                if self.pool.try_exchange(&mut batch, UPLOADS_PER_FRAME) {
                    for (tile, version) in &batch {
                        // Whatever a worker began before the last change of the world is out of
                        // date as well.
                        let stale =
                            *version != self.baker.version && touched(&self.changed, tile.id);
                        let known = self.tiles.get(tile.id).is_some();
                        if stale && known {
                            continue;
                        }
                        // A replacement needs no fading in.
                        let arrived = (!known).then_some(now);
                        stats.uploads += self.store(encoder, tile, arrived, stale) as usize;
                    }
                }
                self.uploaded = batch;
                self.staging.finish();
                stats.upload_ms = t.elapsed().as_secs_f64() * 1e3;
            }
        }
        self.motion.update(view, now);

        // After a jump the wanted set can be far too large; workers should not start on tiles that a
        // slowly rising `tau` would drop again.
        for _ in 0..4 {
            let nodes = self
                .walk(view.eye, frustum, focal_px, self.surround())
                .nodes;
            let tree = nodes.iter().filter(|n| n.id.lod > 0).count();
            if tree as f64 <= 1.1 * self.atlas.slots as f64 || !self.adapt_tau(tree, 0.25) {
                break;
            }
        }
        let walk = self.walk(view.eye, frustum, focal_px, self.surround());
        let ranges = walk.ranges;
        let mut wanted: Vec<(u8, f64, NodeId)> = Vec::new();
        for n in walk
            .nodes
            .iter()
            .filter(|n| (n.loaded.is_none() || n.stale) && n.id.lod > 0)
        {
            stats.queued += n.seen as usize;
            if n.missing <= MAX_JUMP {
                wanted.push((if n.seen { 0 } else { 2 }, walk.urgency(n), n.id));
            }
        }
        let nodes = walk.nodes;
        stats.tree = nodes.iter().filter(|n| n.id.lod > 0).count();
        let tiles = self.list(&nodes, shadow_radius, now, &mut stats);
        self.touch(nodes.iter().map(|n| n.id));

        // The small adaptation below applies to the next frame.
        stats.tau = self.tau;
        if streaming {
            let mut in_use = stats.tree;
            if let Some(ahead) = self.motion.ahead(view) {
                let f = Frustum::from_view_proj(ahead.relative_view_proj(near));
                let w = self.walk(ahead.eye, &f, focal_px, 0.0);
                let known: std::collections::HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
                let mut touched = Vec::new();
                for n in w
                    .nodes
                    .iter()
                    .filter(|n| n.id.lod > 0 && !known.contains(&n.id))
                {
                    in_use += 1;
                    if n.loaded.is_some() {
                        touched.push(n.id);
                    } else if n.missing <= MAX_JUMP {
                        wanted.push((1, w.urgency(n), n.id));
                    }
                }
                self.touch(touched.into_iter());
            }
            wanted.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
            stats.queued_all = wanted.len();
            // Never bake more than there is room for, or tiles would push each other out forever.
            let used = in_use - wanted.len().min(in_use);
            wanted.truncate(self.atlas.slots.saturating_sub(used));
            let ids: Vec<NodeId> = wanted.iter().map(|w| w.2).collect();
            self.pool.try_publish(&ids);
            self.adapt_tau(stats.tree, 0.02);
        }
        self.stats = stats;
        ActiveLodSet { tiles, ranges }
    }

    /// Move `tau` towards a wanted set that fits the slots. Returns whether it had to rise.
    fn adapt_tau(&mut self, tree: usize, rate: f64) -> bool {
        let share = tree as f64 / self.atlas.slots as f64;
        if share > SLOTS_HIGH {
            self.tau *= (share / SLOTS_HIGH)
                .sqrt()
                .min(1.0 + rate)
                .max(1.0 + 0.2 * rate);
            true
        } else {
            if share < SLOTS_LOW {
                self.tau = (self.tau * (1.0 - 0.5 * rate)).max(TAU);
            }
            false
        }
    }

    /// Bake and upload until everything in view is loaded.
    fn settle(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &View,
        frustum: &Frustum,
        focal_px: f64,
    ) {
        // Loading refines height bounds, which can move nodes into or out of view.
        for _ in 0..64 {
            self.tau = TAU;
            let mut nodes = self
                .walk(view.eye, frustum, focal_px, self.surround())
                .nodes;
            self.tau = settled_tau(&nodes, self.atlas.slots, focal_px);
            if self.tau > TAU {
                nodes = self
                    .walk(view.eye, frustum, focal_px, self.surround())
                    .nodes;
            }
            let missing = missing_parents(&nodes);
            if missing.is_empty() {
                break;
            }
            // Only pin the current walk. The previous one may have
            // overestimated the bounds and requested different tiles.
            self.frame += 1;
            self.touch(nodes.iter().map(|n| n.id));
            for batch in missing.chunks(SETTLE_BATCH) {
                let baker = &self.baker;
                let baked: Vec<BakedTile> = batch
                    .par_iter()
                    .filter_map(|&id| baker.bake(id, &|| false))
                    .collect();
                let mut encoder = device.create_command_encoder(&Default::default());
                for tile in &baked {
                    self.store(&mut encoder, tile, None, false);
                }
                self.staging.finish();
                queue.submit([encoder.finish()]);
                self.staging.recall();
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
            }
        }
    }

    /// Rectangles to draw for a wanted tree.
    fn list(
        &self,
        nodes: &[Node],
        shadow_radius: f64,
        now: Instant,
        stats: &mut LodStats,
    ) -> Vec<DrawTile> {
        let mut out = Vec::with_capacity(512);
        // Nodes to visit with their nearest loaded ancestor.
        let mut stack: Vec<(usize, Source)> = Vec::new();
        let mut root = 0;
        while root < nodes.len() {
            stack.push((
                root,
                Source {
                    id: nodes[root].id,
                    slot: None,
                },
            ));
            root = nodes[root].end;
        }
        while let Some((i, above)) = stack.pop() {
            let n = &nodes[i];
            if !n.seen && n.dist > shadow_radius {
                continue;
            }
            let source = match n.loaded {
                Some(slot) => Source {
                    id: n.id,
                    slot: Some(slot),
                },
                None => above,
            };
            if !n.leaf && n.loaded_below {
                let mut child = i + 1;
                while child < n.end {
                    stack.push((child, source));
                    child = nodes[child].end;
                }
                continue;
            }
            if n.seen {
                for leaf in nodes[i..n.end].iter().filter(|l| l.leaf && l.seen) {
                    stats.wanted += 1;
                    stats.exact += (leaf.id == source.id) as usize;
                    stats.worst_lag = stats.worst_lag.max(leaf.id.lod - source.id.lod);
                }
                stats.finest = stats.finest.max(source.id.lod);
            }
            out.push(self.draw_tile(n, source, now));
        }
        out
    }

    fn draw_tile(&self, n: &Node, source: Source, now: Instant) -> DrawTile {
        let parent = source.id.parent().and_then(|id| match id.lod {
            0 => Some(Source { id, slot: None }),
            _ => self.tiles.get(id).map(|(slot, _)| Source {
                id,
                slot: Some(slot),
            }),
        });
        // Regions may always contain water; tiles know.
        let water =
            |s: Source| s.slot.is_none() || self.tiles.get(s.id).is_some_and(|t| t.1.has_water);
        let info = source
            .slot
            .and_then(|_| self.tiles.get(source.id))
            .map(|t| t.1);
        let age = info.and_then(|t| t.arrived).map(|t| now.duration_since(t));
        DrawTile {
            id: n.id,
            source,
            parent,
            corners: info.map_or(self.regions[source.id.region_index()].2, |t| t.corners),
            water: [water(source), parent.is_some_and(water)],
            cliffs: info.is_some_and(|t| t.cliffs),
            fade: age.map_or(0.0, |a| {
                1.0 - (a.as_secs_f32() / FADE_IN.as_secs_f32()).min(1.0)
            }),
            min_z: n.min_z,
            max_z: n.max_z,
            seen: n.seen,
            tier: (n.id.lod == 0).then(|| match self.realm {
                Realm::Physical => self.tiers[n.id.region_index()],
                _ => Lod0Tier::Land32,
            }),
        }
    }
}

fn classify_region_tier(reg: &RegionLod0) -> Lod0Tier {
    let open_sea = reg.max_z <= 0.0 && reg.cover.iter().all(|&g| g == Ground::Ocean);
    if open_sea {
        Lod0Tier::Ocean4
    } else {
        Lod0Tier::Land32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bake::on_triangles;
    use std::collections::HashMap;

    /// Selection state without a GPU: everything a view wants is baked and marked as loaded.
    struct Scene {
        baker: Baker,
        tiers: Vec<Lod0Tier>,
        regions: Vec<(f32, f32, [[u8; 4]; 4])>,
        tiles: SlotMap<TileInfo>,
        baked: HashMap<NodeId, BakedTile>,
    }

    const FOCAL: f64 = 1386.0; // 1440 pixels at 55 degrees

    impl Scene {
        fn new() -> Option<Self> {
            let world = crate::real_world()?;
            Some(Self {
                tiers: world.regions.iter().map(classify_region_tier).collect(),
                regions: crate::bake::bake_world(&world).regions,
                baker: Baker::new(world),
                tiles: SlotMap::new(4000),
                baked: HashMap::new(),
            })
        }

        fn walk<'a>(&'a self, eye: DVec3, frustum: &'a Frustum, ranges: Ranges) -> Vec<Node> {
            let (tiers, regions, tiles) = (&self.tiers[..], &self.regions[..], &self.tiles);
            let surround = 1.0 / SURROUND;
            let mut w = Walk {
                eye,
                realm: Realm::Physical,
                frustum,
                ranges,
                surround,
                tiers,
                regions,
                tiles,
                nodes: vec![],
            };
            w.run();
            w.nodes
        }

        /// The fully loaded tree for a view.
        fn settle(&mut self, view: &View, ranges: Ranges) -> Vec<Node> {
            let frustum = Frustum::from_view_proj(view.relative_view_proj(0.15));
            loop {
                let nodes = self.walk(view.eye, &frustum, ranges);
                let missing: Vec<NodeId> = nodes
                    .iter()
                    .filter(|n| n.missing == 1)
                    .map(|n| n.id)
                    .collect();
                if missing.is_empty() {
                    return nodes;
                }
                let new: Vec<BakedTile> = missing
                    .par_iter()
                    .map(|&id| self.baker.bake(id, &|| false).unwrap())
                    .collect();
                for t in new {
                    let info = TileInfo {
                        min_z: t.min_z,
                        max_z: t.max_z,
                        corners: t.corners,
                        has_water: t.has_water,
                        open_ocean: t.open_ocean,
                        cliffs: t.cliffs,
                        arrived: None,
                        stale: false,
                    };
                    self.tiles.insert(t.id, 1, info).unwrap();
                    self.baked.insert(t.id, t);
                }
            }
        }

        /// Height the vertex shader produces at a point of a loaded tile, and its fade.
        fn drawn(&self, id: NodeId, xy: DVec2, eye: DVec3, ranges: &Ranges) -> (f32, f64) {
            let q = (xy - id.origin_m()) / id.size_m() * 64.0;
            let base = q.floor().min(DVec2::splat(63.0)).max(DVec2::ZERO);
            let f = (q - base).as_vec2();
            let (start, end) = ranges.fade(id.lod);
            let corner = |dx: usize, dy: usize| {
                let (x, y) = (base.x as usize + dx, base.y as usize + dy);
                let [own, parent] = self.baked[&id].heights[y * 65 + x];
                let at = id.origin_m() + DVec2::new(x as f64, y as f64) * (id.size_m() / 64.0);
                let fade = ((eye.distance(at.extend(parent as f64)) - start) / (end - start))
                    .clamp(0.0, 1.0);
                (own + (parent - own) * fade as f32, fade)
            };
            let c = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
            let fade = c.iter().map(|c| c.1).fold(0.0, f64::max);
            (on_triangles(c.map(|c| c.0), f.x, f.y), fade)
        }
    }

    fn views(world: &WorldPack) -> Vec<View> {
        [
            ("kholinar", 60.0, -0.2),
            ("urithiru", 900.0, -0.5),
            ("narak", 12_000.0, -0.7),
        ]
        .iter()
        .map(|&(name, up, pitch)| {
            let s = world
                .settlements
                .iter()
                .find(|s| s.name.to_lowercase().contains(name))
                .unwrap();
            let z = roshar_gen::sample_height(world, s.pos) as f64 + up;
            View {
                eye: s.pos.extend(z),
                yaw: 0.7,
                pitch,
                fov: 0.96,
                aspect: 1.78,
                time: 0.0,
            }
        })
        .collect()
    }

    #[test]
    fn settle_loads_an_unseen_parent_of_a_visible_child() {
        let node = |lod, x, end, seen| Node {
            id: NodeId::new(lod, x, 0),
            end,
            seen,
            missing: lod,
            dist: 0.0,
            min_z: 0.0,
            max_z: 10.0,
            loaded: None,
            stale: false,
            loaded_below: false,
            leaf: lod == 2,
        };
        let nodes = [
            node(1, 0, 2, false),
            node(2, 0, 2, false),
            node(1, 1, 4, false),
            node(2, 2, 4, true),
            node(1, 2, 5, true),
        ];
        assert_eq!(missing_parents(&nodes), [nodes[2].id, nodes[4].id]);
    }

    #[test]
    fn settled_split_limits_fit_both_atlas_budgets() {
        let tiers = [Lod0Tier::Land32; REGION_COUNT];
        let regions = vec![(-100., 2_500., [[0; 4]; 4]); REGION_COUNT];
        for slots in [450, 900] {
            let tiles = SlotMap::new(slots);
            for z in [2., 200., 20_000., 3_000_000.] {
                let view = View {
                    eye: DVec3::new(2_624_182.8, 1_118_038.6, z),
                    yaw: 0.7,
                    pitch: -0.5,
                    fov: 0.96,
                    aspect: 1.78,
                    time: 0.,
                };
                let frustum = Frustum::from_view_proj(view.relative_view_proj(0.15));
                for focal in [510., FOCAL] {
                    let walk = |tau| {
                        let mut w = Walk {
                            eye: view.eye,
                            realm: Realm::Physical,
                            frustum: &frustum,
                            ranges: Ranges::new(focal, tau),
                            surround: 1.0 / (SURROUND * tau / TAU).min(SURROUND_MAX),
                            tiers: &tiers,
                            regions: &regions,
                            tiles: &tiles,
                            nodes: vec![],
                        };
                        w.run();
                        w.nodes
                    };
                    let full = walk(TAU);
                    let tau = settled_tau(&full, slots, focal);
                    let count = walk(tau).iter().filter(|n| n.id.lod > 0).count();
                    assert!(tau.is_finite() && tau >= TAU);
                    assert!(count <= slots, "needed {count}/{slots} at {z} m, tau {tau}");
                    if full.len() <= REGION_COUNT + (SLOTS_LOW * slots as f64) as usize {
                        assert_eq!(tau, TAU);
                    }
                }
            }
        }
    }

    #[test]
    fn leaves_cover_the_view_once_within_the_texel_limit() {
        let Some(mut scene) = Scene::new() else {
            return;
        };
        let tau = 4.0;
        let ranges = Ranges::new(FOCAL, tau);
        for view in views(&scene.baker.world) {
            let nodes = scene.settle(&view, ranges);
            let leaves: Vec<&Node> = nodes.iter().filter(|n| n.leaf && n.seen).collect();
            for l in &leaves {
                let px = texel_m(l.id.lod) * FOCAL / l.dist.max(1e-3);
                assert!(
                    l.id.lod == TILE_MAX_LOD || px <= tau + 1e-9,
                    "{:?} is {px} px",
                    l.id
                );
                // A node is only there because its parent was too coarse.
                if let Some(p) = l.id.parent() {
                    let (lo, hi) = scene
                        .tiles
                        .get(p)
                        .map_or((l.min_z, l.max_z), |t| (t.1.min_z, t.1.max_z));
                    let d = node_distance(p, lo, hi, view.eye).0;
                    assert!(p.lod == 0 || texel_m(p.lod) * FOCAL / d.max(1e-3) > tau);
                }
            }
            for (i, a) in leaves.iter().enumerate() {
                let end = |n: NodeId| n.origin_m() + n.size_m();
                for b in &leaves[i + 1..] {
                    let (lo, hi) = (
                        a.id.origin_m().max(b.id.origin_m()),
                        end(a.id).min(end(b.id)),
                    );
                    assert!(
                        lo.x >= hi.x || lo.y >= hi.y,
                        "{:?} overlaps {:?}",
                        a.id,
                        b.id
                    );
                }
            }
            // Ground points in view, spread evenly over distance octaves
            for i in 0..4000 {
                let (a, d) = (i as f64 * 2.399963, 30.0 * 1.003f64.powi(i));
                let p = view.eye.truncate() + DVec2::from_angle(a) * d;
                let covers = |n: &&&Node| {
                    let o = n.id.origin_m();
                    p.cmpge(o).all() && p.cmplt(o + n.id.size_m()).all()
                };
                let n = leaves.iter().filter(covers).count();
                let frustum = Frustum::from_view_proj(view.relative_view_proj(0.15));
                let ground = roshar_gen::sample_height(&scene.baker.world, p).max(0.0);
                let rel = (p.extend(ground as f64) - view.eye).as_vec3();
                let inside = p.min_element() > 0.0 && p.x < 5_242_880.0 && p.y < 3_145_728.0;
                if inside && frustum.contains_aabb(rel, rel) {
                    assert_eq!(n, 1, "{p} is drawn {n} times");
                }
            }
        }
    }

    /// Along every border between drawn tiles, both sides must be at the same height although their
    /// levels differ: the finer one has fully faded to its parent and the coarser not yet begun.
    #[test]
    fn drawn_heights_are_continuous_across_level_borders() {
        let Some(mut scene) = Scene::new() else {
            return;
        };
        for tau in [1.5, 4.0] {
            let ranges = Ranges::new(FOCAL, tau);
            let view = views(&scene.baker.world).swap_remove(if tau < 2.0 { 2 } else { 1 });
            let nodes = scene.settle(&view, ranges);
            let leaves: Vec<NodeId> = nodes
                .iter()
                .filter(|n| n.leaf && n.seen && n.id.lod > 0)
                .map(|n| n.id)
                .collect();
            let (mut checked, mut mixed, mut fading) = (0, 0, 0);
            for &a in &leaves {
                for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
                    let step = DVec2::new(dx, dy);
                    let across = a.origin_m() + a.size_m() * 0.5 + step * (a.size_m() * 0.5 + 1e-3);
                    // The neighbour at least as coarse as `a`
                    let Some(&b) = leaves.iter().find(|b| {
                        let o = b.origin_m();
                        b.lod <= a.lod
                            && across.cmpgt(o).all()
                            && across.cmplt(o + b.size_m()).all()
                    }) else {
                        continue;
                    };
                    let along = DVec2::new(dy.abs(), dx.abs());
                    let start = a.origin_m() + step.max(DVec2::ZERO) * a.size_m();
                    for i in 0..=64 {
                        let p = start + along * (a.size_m() * i as f64 / 64.0);
                        let (za, _) = scene.drawn(a, p, view.eye, &ranges);
                        let (zb, fade) = scene.drawn(b, p, view.eye, &ranges);
                        // Ranges are made for tiles that are wider than tall. Where a cliff is
                        // higher, the coarser tile can have begun to fade at its foot; there the
                        // skirt of the upper side has to hide the step.
                        let tall = |id: NodeId| {
                            let t = &scene.baked[&id];
                            (t.max_z - t.min_z) as f64 > id.size_m()
                        };
                        let skirt = if fade > 0.0 && (tall(a) || tall(b)) {
                            let upper = if za > zb { a } else { b };
                            let deep = scene.baked[&upper].cliffs;
                            (upper.size_m() / 64.0) as f32 * crate::terrain::skirt_quads(deep)
                        } else {
                            0.0
                        };
                        assert!(
                            (za - zb).abs() < 2e-3 + za.abs() * 1e-6 + skirt,
                            "{a:?} {za} | {b:?} {zb} at {i}"
                        );
                        checked += 1;
                        mixed += (a.lod != b.lod) as usize;
                        fading += (fade > 0.0) as usize;
                    }
                }
            }
            println!(
                "tau {tau}: {checked} border vertices, {mixed} between levels, {fading} while fading"
            );
            assert!(mixed > 1000);
        }
    }

    /// Buildings stand on the exact ground; what is drawn under them must be close to that.
    #[test]
    fn ground_under_objects_matches_within_pixels() {
        let Some(mut scene) = Scene::new() else {
            return;
        };
        let world = scene.baker.world.clone();
        let ranges = Ranges::new(FOCAL, 4.0);
        for d in [60.0, 300.0, 1_000.0, 2_500.0, 6_000.0] {
            let mut errors: Vec<f64> = Vec::new();
            let lod = (0..=TILE_MAX_LOD)
                .find(|&l| ranges.split[l as usize] <= d)
                .unwrap();
            for s in world.settlements.iter().step_by(2) {
                let cell =
                    roshar_gen::generate_object_cell(&world, roshar_gen::CellId::at(1, s.pos));
                for solid in cell.solids.iter() {
                    let p = DVec2::new(solid.solid.pos.x as f64, solid.solid.pos.y as f64)
                        + cell.id.origin_m();
                    let size = NodeId::new(lod, 0, 0).size_m();
                    let id = NodeId::new(lod, (p.x / size) as u32, (p.y / size) as u32);
                    if !scene.baked.contains_key(&id) {
                        let t = scene.baker.bake(id, &|| false).unwrap();
                        scene.baked.insert(id, t);
                    }
                    // The exact ground at a texel beside the object
                    let texel = (p / 2.0).floor() * 4.0;
                    let at = texel * texel_m(12);
                    let origin = (texel.x as i64, texel.y as i64);
                    let truth = roshar_gen::sample_surface(&world, 12, origin, (1, 1), &|| false)
                        .unwrap()
                        .z[0];
                    let eye = at.extend(truth as f64) + DVec3::new(0.0, -d * 0.9, d * 0.436);
                    let (z, _) = scene.drawn(id, at, eye, &ranges);
                    errors.push((z - truth).abs() as f64 * FOCAL / d);
                }
            }
            errors.sort_by(f64::total_cmp);
            let pct = |q: f64| errors[((errors.len() - 1) as f64 * q) as usize];
            println!(
                "{d:>6} m (LOD {lod}): {} objects, ground off by {:.2} px median, {:.2} p95, {:.2} p99",
                errors.len(),
                pct(0.5),
                pct(0.95),
                pct(0.99)
            );
            assert!(pct(0.5) < 1.0);
        }
    }
}
