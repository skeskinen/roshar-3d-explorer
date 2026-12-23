//! GPU storage of baked terrain tiles.
//!
//! WebGL2 floor: no texture side exceeds 2048, one colour layer holds 15 x 15 tiles, heights and
//! material ids are only read with `textureLoad`. The whole-world LOD 0 maps live in separate
//! textures and are always resident.

use roshar_pack::NodeId;

use crate::bake::{
    AUX_SIDE, BakedTile, COLOR_MIPS, COLOR_SIDE, MESH_SIDE, WATER_SIDE, WorldMaps, world_map_size,
};

/// Tiles along each side of a colour layer.
const COLOR_COLS: u32 = 15;
const COLOR_LAYER_SIDE: u32 = COLOR_COLS * COLOR_SIDE + 8;
const SLOTS_PER_LAYER: u32 = COLOR_COLS * COLOR_COLS;
/// Tiles per row of the smaller single-layer atlases.
const AUX_COLS: u32 = 30;
const WATER_COLS: u32 = 56;
const HEIGHT_COLS: u32 = 31;
/// Most tiles the single-layer atlases can hold.
pub const MAX_SLOTS: usize = (AUX_COLS * AUX_COLS) as usize;

pub struct TileAtlas {
    pub slots: usize,
    albedo: wgpu::Texture,
    normal: wgpu::Texture,
    ground: wgpu::Texture,
    aux: wgpu::Texture,
    water: wgpu::Texture,
    height: wgpu::Texture,
    world: [wgpu::Texture; 5],
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    (width, height): (u32, u32),
    layers: u32,
    mips: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn write(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    mip_level: u32,
    origin: (u32, u32, u32),
    (width, height): (u32, u32),
    data: &[u8],
) {
    let origin = wgpu::Origin3d {
        x: origin.0,
        y: origin.1,
        z: origin.2,
    };
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level,
            origin,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(data.len() as u32 / height),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

impl TileAtlas {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slots: usize,
        world: &WorldMaps,
    ) -> Self {
        use wgpu::TextureFormat::*;
        let slots = slots.clamp(64, MAX_SLOTS);
        let n = slots as u32;
        // The GL backend turns single-layer textures into non-arrays, so there are at least two.
        let layers = n.div_ceil(SLOTS_PER_LAYER).max(2);
        let color = |label, format| {
            texture(
                device,
                label,
                (COLOR_LAYER_SIDE, COLOR_LAYER_SIDE),
                layers,
                COLOR_MIPS,
                format,
            )
        };
        let flat = |label, cols: u32, side: u32, format| {
            texture(
                device,
                label,
                (cols * side, n.div_ceil(cols) * side),
                1,
                1,
                format,
            )
        };
        let map = |label, step, format, data: &[u8]| {
            let size = world_map_size(step);
            let t = texture(device, label, size, 1, 1, format);
            write(queue, &t, 0, (0, 0, 0), size, data);
            t
        };
        Self {
            slots,
            albedo: color("roshar tile colour", Rgba8UnormSrgb),
            normal: color("roshar tile normals", Rgba8Unorm),
            ground: flat("roshar tile materials", AUX_COLS, AUX_SIDE, R8Uint),
            aux: flat("roshar tile shores", AUX_COLS, AUX_SIDE, Rgba8Unorm),
            water: flat("roshar tile water", WATER_COLS, WATER_SIDE, Rgba8Unorm),
            height: flat("roshar tile heights", HEIGHT_COLS, MESH_SIDE, Rg32Float),
            world: [
                map("roshar world colour", 1, Rgba8UnormSrgb, &world.albedo),
                map("roshar world normals", 1, Rgba8Unorm, &world.normal),
                map("roshar world shores", 2, Rgba8Unorm, &world.aux),
                map("roshar world water", 4, Rgba8Unorm, &world.water),
                map(
                    "roshar world heights",
                    2,
                    Rg32Float,
                    bytemuck::cast_slice(&world.heights),
                ),
            ],
        }
    }

    /// Views in the order of the shader bindings: tile colour, normals, materials, shores, water,
    /// heights, then the same without materials for the world.
    pub fn views(&self) -> [wgpu::TextureView; 11] {
        let array = |t: &wgpu::Texture| {
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        let flat = |t: &wgpu::Texture| t.create_view(&Default::default());
        [
            array(&self.albedo),
            array(&self.normal),
            flat(&self.ground),
            flat(&self.aux),
            flat(&self.water),
            flat(&self.height),
            flat(&self.world[0]),
            flat(&self.world[1]),
            flat(&self.world[2]),
            flat(&self.world[3]),
            flat(&self.world[4]),
        ]
    }

    /// Bytes of video memory.
    pub fn bytes(&self) -> u64 {
        let own = [
            &self.albedo,
            &self.normal,
            &self.ground,
            &self.aux,
            &self.water,
            &self.height,
        ];
        own.into_iter()
            .chain(&self.world)
            .map(|t| {
                let texel = t.format().block_copy_size(None).unwrap_or(4) as u64;
                let base = t.width() as u64 * t.height() as u64 * t.depth_or_array_layers() as u64;
                (0..t.mip_level_count())
                    .map(|m| (base >> (2 * m)) * texel)
                    .sum::<u64>()
            })
            .sum()
    }

    /// Record all ten plane and mip copies in the frame encoder. The belt
    /// reuses mapped buffers across frames, avoiding a driver allocation
    /// per write on a burst of tiles after a camera jump.
    pub fn upload(
        &self,
        staging: &mut wgpu::util::StagingBelt,
        encoder: &mut wgpu::CommandEncoder,
        slot: usize,
        tile: &BakedTile,
    ) {
        let mut copy = |texture: &wgpu::Texture, mip_level, (x, y, z), side: u32, data: &[u8]| {
            let row = data.len() as u32 / side;
            let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let size = wgpu::BufferSize::new((stride * side) as u64).unwrap();
            let src = staging.allocate(size, wgpu::BufferSize::new(wgpu::MAP_ALIGNMENT).unwrap());
            {
                let mut mapped = src.get_mapped_range_mut();
                for (i, bytes) in data.chunks_exact(row as usize).enumerate() {
                    let start = i * stride as usize;
                    mapped
                        .slice(start..start + bytes.len())
                        .copy_from_slice(bytes);
                }
            }
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: src.buffer(),
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: src.offset(),
                        bytes_per_row: Some(stride),
                        rows_per_image: Some(side),
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level,
                    origin: wgpu::Origin3d { x, y, z },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
            );
        };
        let slot = slot as u32;
        let (layer, cell) = (slot / SLOTS_PER_LAYER, slot % SLOTS_PER_LAYER);
        let (cx, cy) = (cell % COLOR_COLS, cell / COLOR_COLS);
        for (texture, data) in [(&self.albedo, &tile.albedo), (&self.normal, &tile.normal)] {
            let mut offset = 0;
            for mip in 0..COLOR_MIPS {
                let side = COLOR_SIDE >> mip;
                let len = (side * side * 4) as usize;
                copy(
                    texture,
                    mip,
                    (cx * side, cy * side, layer),
                    side,
                    &data[offset..offset + len],
                );
                offset += len;
            }
        }
        let mut flat = |texture, cols: u32, side: u32, data: &[u8]| {
            let origin = (slot % cols * side, slot / cols * side, 0);
            copy(texture, 0, origin, side, data);
        };
        flat(&self.ground, AUX_COLS, AUX_SIDE, &tile.ground);
        flat(&self.aux, AUX_COLS, AUX_SIDE, &tile.aux);
        flat(&self.water, WATER_COLS, WATER_SIDE, &tile.water);
        flat(
            &self.height,
            HEIGHT_COLS,
            MESH_SIDE,
            bytemuck::cast_slice(&tile.heights),
        );
    }
}

/// Which node each slot holds, with least-recently-used eviction.
#[derive(Default)]
pub struct SlotMap<T> {
    slots: Vec<Option<(NodeId, u64, T)>>,
    by_id: std::collections::HashMap<NodeId, usize>,
    free: Vec<usize>,
}

impl<T> SlotMap<T> {
    pub fn new(n: usize) -> Self {
        Self {
            slots: (0..n).map(|_| None).collect(),
            by_id: Default::default(),
            free: (0..n).rev().collect(),
        }
    }
    pub fn len(&self) -> usize {
        self.by_id.len()
    }
    pub fn get(&self, id: NodeId) -> Option<(usize, &T)> {
        let &i = self.by_id.get(&id)?;
        self.slots[i].as_ref().map(|s| (i, &s.2))
    }
    pub fn for_each(&mut self, mut f: impl FnMut(NodeId, &mut T)) {
        (self.slots.iter_mut().flatten()).for_each(|(id, _, v)| f(*id, v));
    }
    pub fn touch(&mut self, id: NodeId, frame: u64) {
        if let Some(&i) = self.by_id.get(&id)
            && let Some(s) = &mut self.slots[i]
        {
            s.1 = frame;
        }
    }
    /// Put `id` into a free slot or that of the tile unused for longest. Tiles used in `frame` stay;
    /// `None` when every slot is in use.
    pub fn insert(&mut self, id: NodeId, frame: u64, value: T) -> Option<usize> {
        let slot = self
            .by_id
            .get(&id)
            .copied()
            .or_else(|| self.free.pop())
            .or_else(|| {
                let oldest =
                    |s: &(usize, &Option<(NodeId, u64, T)>)| s.1.as_ref().map_or(0, |s| s.1);
                let (i, s) = self.slots.iter().enumerate().min_by_key(oldest)?;
                (s.as_ref()?.1 < frame).then_some(i)
            })?;
        if let Some((old, ..)) = self.slots[slot].replace((id, frame, value)) {
            self.by_id.remove(&old);
        }
        self.by_id.insert(id, slot);
        Some(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textures_respect_webgl2_limits() {
        let limits = wgpu::Limits::downlevel_webgl2_defaults();
        let max = limits.max_texture_dimension_2d;
        assert!(COLOR_LAYER_SIDE <= max);
        assert!((MAX_SLOTS as u32).div_ceil(SLOTS_PER_LAYER) <= limits.max_texture_array_layers);
        let n = MAX_SLOTS as u32;
        for (cols, side) in [
            (AUX_COLS, AUX_SIDE),
            (WATER_COLS, WATER_SIDE),
            (HEIGHT_COLS, MESH_SIDE),
        ] {
            assert!(cols * side <= max && n.div_ceil(cols) * side <= max);
        }
        assert!(world_map_size(1).0 <= max);
        // Mip levels must start on whole texels.
        assert_eq!(COLOR_SIDE % (1 << (COLOR_MIPS - 1)), 0);
    }

    #[test]
    fn slots_evict_the_oldest_and_never_a_tile_in_use() {
        let id = |x| NodeId::new(3, x, 0);
        let mut m = SlotMap::new(2);
        assert_eq!(m.insert(id(1), 1, ()), Some(0));
        assert_eq!(m.insert(id(2), 1, ()), Some(1));
        assert_eq!(m.insert(id(3), 1, ()), None);
        m.touch(id(1), 2);
        assert_eq!(m.insert(id(3), 2, ()), Some(1));
        assert!(m.get(id(2)).is_none() && m.get(id(1)).is_some());
        assert_eq!(m.len(), 2);
    }
}
