//! Streams object cells (buildings, boulders, plants) around the camera, independently of terrain.
//!
//! Cells are built by background threads and only collected on the render thread. Each frame the
//! manager decides which cells are in range, hands the missing ones to the workers in priority order
//! (visible before hidden, near before far, then cells the camera is moving towards) and lists the
//! ready, visible ones for the solid and flora renderers.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use glam::{DVec2, DVec3, Vec3};
use rayon::prelude::*;
use roshar_gen::{CellId, ObjectCell, THERE, TIER_COUNT};
use roshar_pack::{SceneArea, WorldPack};
use web_time::Instant;

use crate::{
    View,
    flora::ReadyPlant,
    lod::Frustum,
    remote::{Reader, write},
    solids::ReadySolid,
};

#[cfg(not(target_arch = "wasm32"))]
const WORKERS: usize = 2;
/// Limits of the cell cache. Cells in use are never evicted.
const MAX_CELLS: usize = 2_048;
const MAX_BYTES: usize = 96 << 20;
/// Cells are requested this much beyond the range at which their first object appears.
const PREFETCH_MARGIN: f64 = 1.15;
/// Cells are requested for the position the camera will reach after this many seconds.
const LEAD_S: f64 = 1.0;
/// Plants of a cell that arrived late grow in over this time.
const GROW_IN: Duration = Duration::from_millis(400);
/// Unbuilt cells are assumed to lie within this distance of the macro elevation.
const UNKNOWN_Z_PAD_M: f64 = 1_500.0;
const SHADE_TOP_M: f64 = roshar_gen::shadesmar::TOP_M as f64;

/// An object cell converted to instance data with cell-relative positions.
pub(crate) struct ReadyCell {
    pub origin: DVec2,
    pub solids: Vec<ReadySolid>,
    pub plants: Vec<ReadyPlant>,
    min_z: f32,
    max_z: f32,
    /// Largest overhang of an object beyond the cell's footprint.
    reach: f32,
}

impl ReadyCell {
    pub fn new(cell: &ObjectCell) -> Self {
        let solids: Vec<_> = (cell.solids.iter())
            .map(|s| ReadySolid::new(s, cell.id.is_there()))
            .collect();
        let plants: Vec<_> = cell.plants.iter().map(ReadyPlant::new).collect();
        let reach = solids
            .iter()
            .map(|s| s.radius)
            .chain(plants.iter().map(|p| p.radius))
            .fold(0.0, f32::max);
        Self {
            origin: cell.id.origin_m(),
            solids,
            plants,
            min_z: cell.min_z,
            max_z: cell.max_z,
            reach,
        }
    }

    fn bytes(&self) -> usize {
        size_of_val(self.solids.as_slice())
            + size_of_val(self.plants.as_slice())
            + size_of::<Self>()
    }
}

/// A cell to draw this frame.
pub(crate) struct DrawCell {
    pub cell: Arc<ReadyCell>,
    /// Entirely inside the frustum, so its objects need no individual test.
    pub inside: bool,
    /// `0..1` growth of what is in a cell that arrived after it should have been visible.
    pub growth: f32,
}

pub(crate) enum Content {
    Ready(Arc<ReadyCell>),
    /// Not built because its ground lies too far below the camera; holds the ground's extent.
    OutOfReach(f32, f32),
}

impl Content {
    pub fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::OutOfReach(a, b) => write(&[*a, *b], out),
            Self::Ready(c) => {
                write(&[c.min_z, c.max_z, c.reach], out);
                write(&[c.origin], out);
                write(&c.solids, out);
                write(&c.plants, out);
            }
        }
    }

    pub fn read(from: &mut Reader) -> Option<Self> {
        Some(match from.list::<f32>()?[..] {
            [a, b] => Self::OutOfReach(a, b),
            [min_z, max_z, reach] => Self::Ready(Arc::new(ReadyCell {
                origin: from.array::<_, 1>()?[0],
                solids: from.list()?,
                plants: from.list()?,
                min_z,
                max_z,
                reach,
            })),
            _ => return None,
        })
    }
}

struct Entry {
    content: Content,
    last_used: u64,
    /// Set when the cell should already have been visible when it arrived.
    late_since: Option<Instant>,
    /// Built for a scene that is over, or before it began. Drawn until its replacement is there.
    stale: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Request {
    pub id: CellId,
    /// Heights within range of the camera; `None` when the cell is certainly close enough.
    pub z_reach: Option<(f32, f32)>,
}

pub(crate) fn build(world: &WorldPack, r: Request) -> Content {
    if let Some((lo, hi)) = r.z_reach {
        let (a, b) = roshar_gen::object_cell_ground_span(world, r.id);
        if b < lo || a > hi {
            return Content::OutOfReach(a, b);
        }
    }
    Content::Ready(Arc::new(ReadyCell::new(&roshar_gen::generate_object_cell(
        world, r.id,
    ))))
}

#[derive(Default)]
struct Hub {
    /// What the workers build from.
    world: Option<Arc<WorldPack>>,
    /// Most important request last.
    wanted: Vec<Request>,
    in_flight: HashSet<CellId>,
    /// Finished cells, with the world they belong to.
    done: Vec<(CellId, Content, Arc<WorldPack>)>,
    shutdown: bool,
}

/// The most important cell to build, and what for. `None` when there is none and it should not
/// `wait`, or at the end.
fn take((lock, cv): &(Mutex<Hub>, Condvar), wait: bool) -> Option<(Request, Arc<WorldPack>)> {
    let mut h = lock.lock().ok()?;
    loop {
        if h.shutdown {
            return None;
        }
        if let Some(r) = h.wanted.pop() {
            if h.in_flight.insert(r.id)
                && let Some(world) = &h.world
            {
                return Some((r, world.clone()));
            }
        } else if !wait {
            return None;
        } else {
            h = cv.wait(h).ok()?;
        }
    }
}

/// Hand in a cell that was taken.
fn give(
    (lock, _): &(Mutex<Hub>, Condvar),
    id: CellId,
    content: Option<Content>,
    world: Arc<WorldPack>,
) {
    if let Ok(mut h) = lock.lock() {
        h.in_flight.remove(&id);
        h.done.extend(content.map(|c| (id, c, world)));
    }
}

/// Build the most important cell. False if there was none.
fn build_one(hub: &(Mutex<Hub>, Condvar), wait: bool) -> bool {
    let Some((request, world)) = take(hub, wait) else {
        return false;
    };
    let content = build(&world, request);
    give(hub, request.id, Some(content), world);
    true
}

pub(crate) struct ObjectManager {
    world: Arc<WorldPack>,
    cells: HashMap<CellId, Entry>,
    bytes: usize,
    hub: Arc<(Mutex<Hub>, Condvar)>,
    completed: Vec<(CellId, Content, Arc<WorldPack>)>,
    /// Areas that differ from what cells built earlier show.
    changed: Vec<SceneArea>,
    /// Cells of Shadesmar are wanted too.
    pub shadesmar: bool,
    frame: u64,
    /// Changes whenever the cached cells change.
    revision: u64,
    queued: usize,
    last_eye: Option<(DVec3, Instant)>,
    velocity: DVec3,
    draw: Vec<DrawCell>,
    growing: bool,
}

impl Drop for ObjectManager {
    fn drop(&mut self) {
        let (lock, cv) = &*self.hub;
        if let Ok(mut h) = lock.lock() {
            h.shutdown = true;
            cv.notify_all();
        }
    }
}

/// Distance from `p` to the box `[min, min + size] x [z0, z1]`.
fn box_distance(p: DVec3, min: DVec2, size: f64, z0: f64, z1: f64) -> f64 {
    let q = DVec3::new(
        p.x.clamp(min.x, min.x + size),
        p.y.clamp(min.y, min.y + size),
        p.z.clamp(z0, z1.max(z0)),
    );
    p.distance(q)
}

struct Selection {
    /// Requests with their priority; smaller is more urgent.
    missing: Vec<(f64, Request)>,
    /// How many of them should be on screen now.
    missing_visible: usize,
}

impl ObjectManager {
    pub fn new(world: Arc<WorldPack>) -> Self {
        let hub = Arc::new((
            Mutex::new(Hub {
                world: Some(world.clone()),
                ..Hub::default()
            }),
            Condvar::new(),
        ));
        #[cfg(not(target_arch = "wasm32"))]
        for i in 0..WORKERS {
            let hub = hub.clone();
            std::thread::Builder::new()
                .name(format!("roshar-objects-{i}"))
                .spawn(move || while build_one(&hub, true) {})
                .expect("spawn object worker");
        }
        Self {
            world,
            cells: HashMap::new(),
            bytes: 0,
            hub,
            completed: Vec::new(),
            changed: Vec::new(),
            shadesmar: false,
            frame: 0,
            revision: 0,
            queued: 0,
            last_eye: None,
            velocity: DVec3::ZERO,
            draw: Vec::new(),
            growing: false,
        }
    }

    /// Build one cell here and now, for programs without threads. False if there was nothing to do.
    pub fn work(&self) -> bool {
        build_one(&self.hub, false)
    }

    /// Take the most important cell to be built elsewhere. It has to be handed in with `give`.
    pub fn take(&self) -> Option<(Request, Arc<WorldPack>)> {
        take(&self.hub, false)
    }

    pub fn give(&self, id: CellId, content: Option<Content>, world: Arc<WorldPack>) {
        give(&self.hub, id, content, world);
    }

    /// Continue with another version of the world that differs in these areas only.
    /// Cells there are built again, but stay in the picture until then.
    pub fn set_world(&mut self, world: Arc<WorldPack>, changed: &[SceneArea]) {
        self.world = world.clone();
        if let Ok(mut h) = self.hub.0.lock() {
            h.world = Some(world);
            h.wanted.clear();
        }
        for area in changed {
            if !self.changed.contains(area) {
                self.changed.push(*area);
            }
        }
        for (id, e) in &mut self.cells {
            e.stale |= touched(&self.changed, *id);
        }
    }

    /// The cells over a rectangle, once all are built, and those around it that are.
    pub fn cells_over(&self, lo: DVec2, hi: DVec2, pad: f64) -> Option<Vec<Arc<ReadyCell>>> {
        self.cells_of(false, lo, hi, pad)
    }

    /// The same for either world.
    pub fn cells_of(
        &self,
        there: bool,
        lo: DVec2,
        hi: DVec2,
        pad: f64,
    ) -> Option<Vec<Arc<ReadyCell>>> {
        let mut out = Vec::new();
        for tier in 0..THERE {
            let tier = if there { tier + THERE } else { tier };
            let (a, b) = (CellId::at(tier, lo), CellId::at(tier, hi - 0.01));
            let (c, d) = (CellId::at(tier, lo - pad), CellId::at(tier, hi + pad));
            for y in c.y..=d.y {
                for x in c.x..=d.x {
                    match self.cells.get(&CellId { tier, x, y }) {
                        Some(e) if !e.stale => {
                            if let Content::Ready(cell) = &e.content {
                                out.push(cell.clone());
                            }
                        }
                        _ if (a.x..=b.x).contains(&x) && (a.y..=b.y).contains(&y) => return None,
                        _ => {}
                    }
                }
            }
        }
        Some(out)
    }

    /// Cells to draw, valid until the next `update`.
    pub fn draw_cells(&self) -> &[DrawCell] {
        &self.draw
    }
    /// Identifies the drawn content; `None` while it changes with time.
    pub fn revision(&self) -> Option<u64> {
        (!self.growing).then_some(self.revision)
    }
    pub fn cached(&self) -> usize {
        self.cells.len()
    }
    /// Cells that should be visible now but are not built yet.
    pub fn queued(&self) -> usize {
        self.queued
    }

    fn insert(&mut self, id: CellId, content: Content, late_since: Option<Instant>, stale: bool) {
        if let Content::Ready(c) = &content {
            self.bytes += c.bytes();
        }
        let entry = Entry {
            content,
            last_used: self.frame,
            late_since,
            stale,
        };
        if let Some(Entry {
            content: Content::Ready(c),
            ..
        }) = self.cells.insert(id, entry)
        {
            self.bytes -= c.bytes();
        }
        self.revision += 1;
    }

    /// Select, request and list cells for this frame. With `blocking` everything visible is built
    /// before returning, for headless captures; otherwise this never generates anything itself.
    pub fn update(
        &mut self,
        view: &View,
        frustum: &Frustum,
        detail_scale: f32,
        shadow_radius: f64,
        blocking: bool,
    ) {
        self.frame += 1;
        let now = Instant::now();
        self.track_motion(view.eye, now);

        // A worker can be descheduled while it holds the lock. In a live
        // frame we can drain or refresh the queue on the next update.
        fn acquire(lock: &Mutex<Hub>, blocking: bool) -> Option<std::sync::MutexGuard<'_, Hub>> {
            if blocking {
                lock.lock().ok()
            } else {
                lock.try_lock().ok()
            }
        }
        let mut done = std::mem::take(&mut self.completed);
        if let Some(mut h) = acquire(&self.hub.0, blocking) {
            std::mem::swap(&mut done, &mut h.done);
        }
        for (id, content, world) in done.drain(..) {
            // The previous frame's list tells whether the cell was already missed on screen.
            let late = !blocking && self.queued > 0 && !self.cells.contains_key(&id);
            // Whatever a worker began before the last change of the world is out of date as well.
            let stale = !Arc::ptr_eq(&world, &self.world) && touched(&self.changed, id);
            if stale && self.cells.contains_key(&id) {
                continue;
            }
            self.insert(id, content, late.then_some(now), stale);
        }

        self.completed = done;
        let mut selection = self.select(view, frustum, detail_scale, shadow_radius, now);
        if blocking {
            // Ground extents of unbuilt cells are guesses; one more pass can reveal further cells.
            for _ in 0..4 {
                if selection.missing_visible == 0 {
                    break;
                }
                let world = &self.world;
                let built: Vec<_> = selection
                    .missing
                    .par_iter()
                    .filter(|(p, _)| *p < 1.0)
                    .map(|(_, r)| (r.id, build(world, *r)))
                    .collect();
                for (id, content) in built {
                    self.insert(id, content, None, false);
                }
                selection = self.select(view, frustum, detail_scale, shadow_radius, now);
            }
        }
        self.queued = selection.missing_visible;

        selection.missing.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (lock, cv) = &*self.hub;
        if let Some(mut h) = acquire(lock, blocking) {
            let h = &mut *h;
            h.wanted.clear();
            // Results that arrived since the drain above must not be requested again.
            h.wanted.extend(
                selection.missing.iter().map(|(_, r)| *r).filter(|r| {
                    !h.in_flight.contains(&r.id) && !h.done.iter().any(|d| d.0 == r.id)
                }),
            );
            if !h.wanted.is_empty() {
                cv.notify_all();
            }
        }
        self.evict();
    }

    fn track_motion(&mut self, eye: DVec3, now: Instant) {
        if let Some((last, t)) = self.last_eye {
            let dt = now.duration_since(t).as_secs_f64();
            if dt > 1e-4 {
                let v = (eye - last) / dt;
                let k = (dt / 0.15).min(1.0);
                self.velocity += (v - self.velocity) * k;
            }
        }
        self.last_eye = Some((eye, now));
    }

    fn select(
        &mut self,
        view: &View,
        frustum: &Frustum,
        detail_scale: f32,
        shadow_radius: f64,
        now: Instant,
    ) -> Selection {
        self.draw.clear();
        self.growing = false;
        let mut out = Selection {
            missing: Vec::new(),
            missing_visible: 0,
        };
        let eye = view.eye;
        let zoom = (detail_scale as f64).clamp(0.25, 1.0);
        let tiers = if self.shadesmar { TIER_COUNT } else { THERE };
        for tier in 0..tiers {
            let t = CellId::tier_of(tier);
            // Middle and half of the heights where something of an unbuilt cell may be.
            let guess = |middle: DVec2| match tier < THERE {
                true => (
                    self.world.sample_macro_height(middle) as f64,
                    UNKNOWN_Z_PAD_M,
                ),
                false => (SHADE_TOP_M * 0.5, SHADE_TOP_M * 0.5 + 40.0),
            };
            let base = t.range_m as f64;
            // Narrow fields of view see farther, but only along the view direction.
            let range = base / zoom;
            if eye.z - 9_000.0 > range {
                continue;
            }
            let lead_v = self.velocity * LEAD_S;
            // Too fast to be there long enough: let coarser tiers carry the view.
            let lead = if lead_v.length() < base * 4.0 {
                eye + lead_v
            } else {
                eye
            };
            let reach = DVec2::splat(range * PREFETCH_MARGIN);
            let (lo, hi) = (
                eye.min(lead).truncate() - reach,
                eye.max(lead).truncate() + reach,
            );
            let (w, h) = CellId::grid(tier);
            if hi.x < 0.0 || hi.y < 0.0 || lo.x > w as f64 * t.cell_m || lo.y > h as f64 * t.cell_m
            {
                continue;
            }
            let (a, b) = (CellId::at(tier, lo), CellId::at(tier, hi));
            for y in a.y..=b.y {
                for x in a.x..=b.x {
                    let id = CellId { tier, x, y };
                    let origin = id.origin_m();
                    // Cheap horizontal reject before any lookup.
                    let flat = |p: DVec3| box_distance(p, origin, t.cell_m, p.z, p.z);
                    let (flat_eye, flat_lead) = (flat(eye), flat(lead));
                    if flat_eye > range * PREFETCH_MARGIN && flat_lead > base {
                        continue;
                    }
                    let entry = self.cells.get_mut(&id);
                    let (z0, z1, pad) = match entry.as_deref() {
                        Some(Entry {
                            content: Content::Ready(c),
                            stale,
                            ..
                        }) => {
                            // Something may stand in the empty cell now, about on the ground.
                            if c.min_z > c.max_z && *stale {
                                let (m, pad) = guess(origin + DVec2::splat(t.cell_m * 0.5));
                                (m - pad, m + pad, 20.0)
                            } else if c.min_z > c.max_z {
                                entry.unwrap().last_used = self.frame;
                                continue;
                            } else {
                                (c.min_z as f64, c.max_z as f64, c.reach as f64)
                            }
                        }
                        Some(Entry {
                            content: Content::OutOfReach(a, b),
                            ..
                        }) => (*a as f64, *b as f64, 20.0),
                        None => {
                            let (m, pad) = guess(origin + DVec2::splat(t.cell_m * 0.5));
                            (m - pad, m + pad, 20.0)
                        }
                    };
                    let dist = box_distance(eye, origin, t.cell_m, z0, z1);
                    let seen = dist <= shadow_radius.min(base) || {
                        let min = (origin - DVec2::splat(pad)).extend(z0) - eye;
                        let max = (origin + DVec2::splat(t.cell_m + pad)).extend(z1) - eye;
                        frustum.intersects_aabb(min.as_vec3(), max.as_vec3())
                    };
                    let in_range = dist <= if seen { range } else { base };
                    let soon = dist <= base * PREFETCH_MARGIN
                        || box_distance(lead, origin, t.cell_m, z0, z1) <= base;
                    if !in_range && !soon {
                        continue;
                    }
                    let visible = in_range && seen;
                    match entry {
                        Some(e) => {
                            e.last_used = self.frame;
                            match &e.content {
                                Content::Ready(cell) => {
                                    if e.stale {
                                        out.missing_visible += visible as usize;
                                        out.missing.push((
                                            priority(visible, in_range, dist, range),
                                            Request { id, z_reach: None },
                                        ));
                                    }
                                    if visible && cell.min_z <= cell.max_z {
                                        let growth = e.late_since.map_or(1.0, |t| {
                                            now.duration_since(t).as_secs_f32()
                                                / GROW_IN.as_secs_f32()
                                        });
                                        if growth >= 1.0 {
                                            e.late_since = None;
                                        } else {
                                            self.growing = true;
                                        }
                                        let min = (origin - DVec2::splat(pad)).extend(z0) - eye;
                                        let max = (origin + DVec2::splat(t.cell_m + pad))
                                            .extend(z1)
                                            - eye;
                                        self.draw.push(DrawCell {
                                            cell: cell.clone(),
                                            inside: frustum
                                                .contains_aabb(min.as_vec3(), max.as_vec3()),
                                            growth: growth.clamp(0.0, 1.0),
                                        });
                                    }
                                    continue;
                                }
                                // In reach by its known ground extent: build it now.
                                Content::OutOfReach(..) => {}
                            }
                            out.missing_visible += visible as usize;
                            out.missing.push((
                                priority(visible, in_range, dist, range),
                                Request { id, z_reach: None },
                            ));
                        }
                        None => {
                            // Heights within range of the camera at this horizontal distance.
                            let r = range * PREFETCH_MARGIN;
                            let dz = (r * r - flat_eye * flat_eye).max(0.0).sqrt()
                                + (lead.z - eye.z).abs();
                            let macro_h = (z0 + z1) * 0.5;
                            let unsure = tier % THERE <= 1 && (eye.z - macro_h).abs() > base * 0.5;
                            let z_reach =
                                unsure.then_some(((eye.z - dz) as f32, (eye.z + dz) as f32));
                            out.missing_visible += visible as usize;
                            out.missing.push((
                                priority(visible, in_range, dist, range),
                                Request { id, z_reach },
                            ));
                        }
                    }
                }
            }
        }
        out
    }

    fn evict(&mut self) {
        if self.cells.len() <= MAX_CELLS && self.bytes <= MAX_BYTES {
            return;
        }
        let mut old: Vec<(u64, CellId)> = self
            .cells
            .iter()
            .filter(|(_, e)| e.last_used < self.frame)
            .map(|(id, e)| (e.last_used, *id))
            .collect();
        old.sort_unstable();
        // Free a tenth at a time so the scan stays rare.
        for (_, id) in old {
            if self.cells.len() <= MAX_CELLS * 9 / 10 && self.bytes <= MAX_BYTES / 10 * 9 {
                break;
            }
            if let Some(Entry {
                content: Content::Ready(c),
                ..
            }) = self.cells.remove(&id)
            {
                self.bytes -= c.bytes();
            }
        }
        self.revision += 1;
    }
}

/// Whether one of the areas reaches into the cell.
fn touched(areas: &[SceneArea], id: CellId) -> bool {
    let (min, size) = (id.origin_m(), id.size_m());
    (areas.iter()).any(|s| s.touches(min, min + DVec2::splat(size)))
}

/// `0..1` on screen, `1..2` in range but not on screen, `2..` only expected soon. Nearest first.
fn priority(visible: bool, in_range: bool, dist: f64, range: f64) -> f64 {
    let class = if visible {
        0.0
    } else if in_range {
        1.0
    } else {
        2.0
    };
    class + (dist / range).min(0.999)
}

/// `1` well inside `range`, falling to `0` over its last fifth.
#[inline]
pub(crate) fn distance_fade(dist: f32, range: f32) -> f32 {
    ((range - dist) * 5.0 / range).clamp(0.0, 1.0)
}

/// Whether the sphere around a camera-relative position touches the frustum.
#[inline]
pub(crate) fn sphere_visible(frustum: &Frustum, rel: Vec3, radius: f32) -> bool {
    let r = Vec3::splat(radius);
    frustum.intersects_aabb(rel - r, rel + r)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::real_world;

    fn view(eye: DVec3) -> View {
        View {
            eye,
            yaw: 0.7,
            pitch: -0.15,
            fov: 0.9,
            aspect: 1.6,
            time: 0.0,
        }
    }
    fn update(m: &mut ObjectManager, v: &View, blocking: bool) {
        m.update(
            v,
            &Frustum::from_view_proj(v.relative_view_proj(0.1)),
            1.0,
            300.0,
            blocking,
        );
    }
    fn drawn(m: &ObjectManager) -> Vec<(u64, u64, usize, usize)> {
        let mut v: Vec<_> = m
            .draw_cells()
            .iter()
            .map(|d| {
                (
                    d.cell.origin.x.to_bits(),
                    d.cell.origin.y.to_bits(),
                    d.cell.solids.len(),
                    d.cell.plants.len(),
                )
            })
            .collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn background_streaming_converges_to_the_blocking_result() {
        let Some(world) = real_world() else { return };
        for s in world.settlements.iter().step_by(9) {
            let z = roshar_gen::sample_height(&world, s.pos) as f64;
            let v = view(s.pos.extend(z + 25.0));
            let mut blocking = ObjectManager::new(world.clone());
            update(&mut blocking, &v, true);
            assert_eq!(blocking.queued(), 0, "{}", s.name);

            let mut streaming = ObjectManager::new(world.clone());
            let start = Instant::now();
            loop {
                update(&mut streaming, &v, false);
                if streaming.queued() == 0 {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(30),
                    "{} never finished",
                    s.name
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(drawn(&blocking), drawn(&streaming), "{}", s.name);
        }
    }

    #[test]
    fn cache_stays_bounded_over_a_long_flight() {
        let Some(world) = real_world() else { return };
        let mut m = ObjectManager::new(world.clone());
        let start = DVec2::new(2_350_000.0, 1_105_000.0);
        for i in 0..24 {
            let p = start + DVec2::new(i as f64 * 900.0, 0.0);
            let z = roshar_gen::sample_height(&world, p) as f64;
            update(&mut m, &view(p.extend(z + 40.0)), true);
            assert_eq!(m.queued(), 0);
            let bytes: usize = m
                .cells
                .values()
                .map(|e| {
                    if let Content::Ready(c) = &e.content {
                        c.bytes()
                    } else {
                        0
                    }
                })
                .sum();
            assert_eq!(bytes, m.bytes);
            assert!(
                m.cells.len() <= MAX_CELLS && bytes <= MAX_BYTES,
                "{} cells, {bytes} bytes",
                m.cells.len()
            );
        }
    }

    #[test]
    fn a_scene_streams_in_and_leaves_no_trace() {
        let Some(world) = real_world() else { return };
        roshar_gen::prepare_world(&world).unwrap();
        let Some(scene) = world.scenes.first() else {
            return;
        };
        let area = scene.area();
        let z = roshar_gen::sample_height(&world, area.center) as f64;
        let v = view(area.center.extend(z + 60.0));
        let then = Arc::new(world.with_scene(Some(0)));
        let all = |world: &Arc<WorldPack>| {
            let mut m = ObjectManager::new(world.clone());
            update(&mut m, &v, true);
            drawn(&m)
        };
        let (ordinary, changed) = (all(&world), all(&then));
        assert_ne!(ordinary, changed);
        // Cells with something in them both before and after.
        let place = |v: &[(u64, u64, usize, usize)]| -> std::collections::HashSet<(u64, u64)> {
            v.iter().map(|c| (c.0, c.1)).collect()
        };
        let both = &place(&ordinary) & &place(&changed);
        assert!(both.len() > 20);
        for blocking in [true, false] {
            let mut m = ObjectManager::new(world.clone());
            update(&mut m, &v, true);
            for (world, expected) in [(&then, &changed), (&world, &ordinary)] {
                m.set_world(world.clone(), &[area]);
                let start = Instant::now();
                loop {
                    update(&mut m, &v, blocking);
                    // The old cell stays until the new one is there.
                    assert!(both.is_subset(&place(&drawn(&m))));
                    if m.queued() == 0 {
                        break;
                    }
                    assert!(start.elapsed() < Duration::from_secs(30), "never finished");
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(&drawn(&m), expected);
            }
        }
    }
}
