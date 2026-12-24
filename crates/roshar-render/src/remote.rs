//! Making tiles and objects in another process, or the web worker of a browser: what is asked and
//! answered goes there and back as bytes. Programs with threads do not need this.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use roshar_gen::CellId;
use roshar_pack::{Era, NodeId, REGION_COLS, Tower, WorldPack};

use crate::bake::{BakedTile, Baker, WorldMaps, bake_tile, stitch_world};
use crate::objects::{Content, Request, build};

#[derive(Clone, Copy, Pod, Zeroable, PartialEq, Debug)]
#[repr(C)]
struct Job {
    /// 0: regions `x..y` for the maps of the world; 1: a tile; 2: a cell of objects.
    kind: u32,
    /// Level or tier.
    level: u32,
    x: u32,
    y: u32,
    /// Heights that a cell has to reach into; not a number if any will do.
    z_reach: [f32; 2],
    /// The scene that is on, plus one.
    scene: u32,
    tower: u32,
    unburnt: u32,
}

impl Job {
    fn new(kind: u32, level: u8, x: u32, y: u32, world: &WorldPack) -> Self {
        Self {
            kind,
            level: level as u32,
            x,
            y,
            z_reach: [f32::NAN; 2],
            scene: world.scene.map_or(0, |i| i as u32 + 1),
            tower: world.era.tower as u32,
            unburnt: world.era.unburnt as u32,
        }
    }
}

/// What was asked for, to go with its answer.
pub struct Ticket(pub(crate) Asked);

pub(crate) enum Asked {
    /// With the version of the world.
    Tile(NodeId, u64),
    Cell(CellId, Arc<WorldPack>),
}

pub(crate) fn tile_job(id: NodeId, world: &WorldPack) -> Vec<u8> {
    bytemuck::bytes_of(&Job::new(1, id.lod, id.x, id.y, world)).to_vec()
}

pub(crate) fn cell_job(request: &Request, world: &WorldPack) -> Vec<u8> {
    let id = request.id;
    let mut job = Job::new(2, id.tier, id.x, id.y, world);
    if let Some((lo, hi)) = request.z_reach {
        job.z_reach = [lo, hi];
    }
    bytemuck::bytes_of(&job).to_vec()
}

/// Jobs for the maps of the whole world, for `workers` to share.
pub fn map_jobs(world: &WorldPack, workers: usize) -> Vec<Vec<u8>> {
    let count = world.regions.len();
    // More parts than workers, since the sea is done sooner than the land.
    let parts = (workers * 4).clamp(1, count);
    (0..parts)
        .map(|i| {
            let (a, b) = (i * count / parts, (i + 1) * count / parts);
            bytemuck::bytes_of(&Job::new(0, 0, a as u32, b as u32, world)).to_vec()
        })
        .collect()
}

/// Put the answers to `map_jobs` together, in their order.
pub fn join_maps(answers: &[Vec<u8>]) -> Option<WorldMaps> {
    let mut tiles = Vec::new();
    for answer in answers {
        let mut from = Reader(answer);
        while !from.0.is_empty() {
            tiles.push(read_tile(&mut from)?);
        }
    }
    (tiles.len() == roshar_pack::REGION_COUNT).then(|| stitch_world(&tiles))
}

/// Answers jobs. There is one in every worker.
pub struct Workshop {
    world: Arc<WorldPack>,
    baker: Baker,
}

impl Workshop {
    pub fn new(world: Arc<WorldPack>) -> Self {
        Self {
            baker: Baker::new(world.clone()),
            world,
        }
    }

    /// The answer to a job; empty if it makes no sense.
    pub fn answer(&mut self, job: &[u8]) -> Vec<u8> {
        self.try_answer(job).unwrap_or_default()
    }

    fn try_answer(&mut self, job: &[u8]) -> Option<Vec<u8>> {
        let job: Job = bytemuck::try_pod_read_unaligned(job).ok()?;
        self.show(&job)?;
        let mut out = Vec::new();
        match job.kind {
            0 => {
                for i in job.x..job.y {
                    let id = NodeId::new(0, i % REGION_COLS, i / REGION_COLS);
                    write_tile(&bake_tile(&self.world, id, &|| false)?, &mut out);
                }
            }
            1 => {
                let id = NodeId::new(job.level as u8, job.x, job.y);
                write_tile(&self.baker.bake(id, &|| false)?, &mut out);
            }
            2 => {
                let [lo, hi] = job.z_reach;
                let request = Request {
                    id: CellId {
                        tier: job.level as u8,
                        x: job.x,
                        y: job.y,
                    },
                    z_reach: (!lo.is_nan()).then_some((lo, hi)),
                };
                build(&self.world, request).write(&mut out);
            }
            _ => return None,
        }
        Some(out)
    }

    /// Change to the scene and time that the job belongs to.
    fn show(&mut self, job: &Job) -> Option<()> {
        let scene = (job.scene as usize).checked_sub(1);
        let era = Era {
            tower: Tower::from_u8(job.tower as u8)?,
            unburnt: job.unburnt as u8,
        };
        if (self.world.scene, self.world.era) != (scene, era) {
            self.world = Arc::new(self.world.with_scene(scene).with_era(era));
            self.baker = self.baker.for_world(self.world.clone());
        }
        Some(())
    }
}

pub(crate) fn write<T: Pod>(items: &[T], out: &mut Vec<u8>) {
    out.extend((items.len() as u32).to_le_bytes());
    out.extend(bytemuck::cast_slice::<T, u8>(items));
}

/// Reads what `write` wrote, in the same order.
pub(crate) struct Reader<'a>(pub &'a [u8]);

impl Reader<'_> {
    pub fn list<T: Pod>(&mut self) -> Option<Vec<T>> {
        let (n, rest) = self.0.split_first_chunk()?;
        let bytes = (u32::from_le_bytes(*n) as usize).checked_mul(size_of::<T>())?;
        let (items, rest) = rest.split_at_checked(bytes)?;
        self.0 = rest;
        Some(bytemuck::pod_collect_to_vec(items))
    }

    pub fn array<T: Pod, const N: usize>(&mut self) -> Option<[T; N]> {
        self.list()?.try_into().ok()
    }
}

fn write_tile(t: &BakedTile, out: &mut Vec<u8>) {
    let flags = t.cliffs as u32 | (t.has_water as u32) << 1 | (t.open_ocean as u32) << 2;
    write(&[t.id.lod as u32, t.id.x, t.id.y, flags], out);
    write(&[t.min_z, t.max_z], out);
    write(&t.corners, out);
    for bytes in [&t.albedo, &t.normal, &t.ground, &t.aux, &t.water] {
        write(bytes, out);
    }
    write(&t.heights, out);
}

fn read_tile(from: &mut Reader) -> Option<BakedTile> {
    let [lod, x, y, flags] = from.array::<u32, 4>()?;
    let [min_z, max_z] = from.array()?;
    Some(BakedTile {
        id: NodeId::new(lod as u8, x, y),
        corners: from.array()?,
        albedo: from.list()?,
        normal: from.list()?,
        ground: from.list()?,
        aux: from.list()?,
        water: from.list()?,
        heights: from.list()?,
        min_z,
        max_z,
        cliffs: flags & 1 > 0,
        has_water: flags & 2 > 0,
        open_ocean: flags & 4 > 0,
    })
}

pub(crate) fn tile_answer(bytes: &[u8]) -> Option<BakedTile> {
    read_tile(&mut Reader(bytes))
}

pub(crate) fn cell_answer(bytes: &[u8]) -> Option<Content> {
    Content::read(&mut Reader(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bake::bake_world;
    use crate::real_world;
    use glam::DVec2;

    #[test]
    fn a_workshop_answers_as_a_thread_would() {
        let Some(world) = real_world() else { return };
        let then = Arc::new(world.with_scene(Some(0)));
        let place = world.scenes[0].place.center;
        let mut shop = Workshop::new(world.clone());
        for world in [&world, &then, &world] {
            let size = NodeId::new(9, 0, 0).size_m();
            let id = NodeId::new(9, (place.x / size) as u32, (place.y / size) as u32);
            let here = bake_tile(world, id, &|| false).unwrap();
            let there = tile_answer(&shop.answer(&tile_job(id, world))).unwrap();
            assert_eq!(there.id, id);
            assert!(there.albedo == here.albedo && there.ground == here.ground);
            assert!(there.corners == here.corners && there.heights.len() == here.heights.len());

            let request = Request {
                id: CellId::at(0, place + DVec2::splat(40.0)),
                z_reach: None,
            };
            let answer = shop.answer(&cell_job(&request, world));
            let mut again = Vec::new();
            build(world, request).write(&mut again);
            assert!(!answer.is_empty() && answer == again);
            let mut back = Vec::new();
            cell_answer(&answer).unwrap().write(&mut back);
            assert_eq!(answer, back);
            assert!(cell_answer(&answer[..answer.len() - 1]).is_none());
        }
        assert!(shop.answer(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn the_maps_of_the_world_can_be_shared_out() {
        let Some(world) = real_world() else { return };
        let mut shop = Workshop::new(world.clone());
        let answers: Vec<_> = (map_jobs(&world, 3).iter())
            .map(|j| shop.answer(j))
            .collect();
        let (joined, whole) = (join_maps(&answers).unwrap(), bake_world(&world));
        assert!(joined.albedo == whole.albedo && joined.heights == whole.heights);
        assert!(joined.aux == whole.aux && joined.regions == whole.regions);
        assert!(join_maps(&answers[1..]).is_none());
    }
}
