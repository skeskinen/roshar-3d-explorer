//! Draws the terrain rectangles chosen by `lod` with instanced grid meshes: 64 x 64 quads where
//! relief can be seen, 32 x 32 on regional levels, 4 x 4 for level sea.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use roshar_gen::shadesmar;
use wgpu::util::DeviceExt;

use crate::{
    DEPTH_FORMAT, SAMPLE_COUNT, View,
    lod::{ActiveLodSet, DrawTile, Frustum, Lod0Tier, LodManager, Source},
    textures::TextureSet,
};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const TERRAIN_WGSL: &str = include_str!("shaders/terrain.wgsl");

/// Quads per edge of the three meshes.
const MESH_QUADS: [u32; 3] = [64, 32, 4];

/// Levels up to this one are seen from at least 40 km away, where the height error of a 32-quad mesh
/// is far below a pixel.
const COARSE_LOD: u8 = 5;

fn mesh_for(t: &DrawTile) -> usize {
    if t.tier == Some(Lod0Tier::Ocean4) || t.min_z == t.max_z {
        2
    } else {
        (t.id.lod <= COARSE_LOD) as usize
    }
}

const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: 16,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x4],
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Instance {
    offset_size_skirt: [f32; 4],
    local_fade: [f32; 4],
    own: [f32; 4],
    parent: [f32; 4],
    state: [f32; 4],
    corners: [[u8; 4]; 4],
}

impl Instance {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![
            1 => Float32x4,
            2 => Float32x4,
            3 => Float32x4,
            4 => Float32x4,
            5 => Float32x4,
            6 => Unorm8x4,
            7 => Unorm8x4,
            8 => Unorm8x4,
            9 => Unorm8x4
        ],
    };
}

struct GridMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

pub struct TerrainRenderer {
    main_pipeline: wgpu::RenderPipeline,
    cliff_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    maps: wgpu::BindGroup,
    meshes: [GridMesh; 3],
    instances: wgpu::Buffer,
    capacity: usize,
    /// Instance ranges per mesh for the main pass, and of streamed tiles per shadow cascade.
    main: [Range<u32>; 3],
    cliffs: Range<u32>,
    /// Tiles with cliffs in the far cascade.
    cliff_shadow: Range<u32>,
    shadow: [Range<u32>; 2],
}

impl TerrainRenderer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        frame_bgl: &wgpu::BindGroupLayout,
        shadow_frame_bgl: &wgpu::BindGroupLayout,
        lod: &LodManager,
        textures: &TextureSet,
    ) -> Self {
        use wgpu::{ShaderStages as Stage, TextureSampleType as Type, TextureViewDimension as Dim};
        let filtered = Type::Float { filterable: true };
        let raw = Type::Float { filterable: false };
        // In shader binding order: 11 maps, then the 2 detail texture arrays.
        let kinds = [
            (Stage::FRAGMENT, filtered, Dim::D2Array),
            (Stage::FRAGMENT, filtered, Dim::D2Array),
            (Stage::FRAGMENT, Type::Uint, Dim::D2),
            (Stage::VERTEX_FRAGMENT, filtered, Dim::D2),
            (Stage::FRAGMENT, filtered, Dim::D2),
            (Stage::VERTEX, raw, Dim::D2),
            (Stage::FRAGMENT, filtered, Dim::D2),
            (Stage::FRAGMENT, filtered, Dim::D2),
            (Stage::VERTEX_FRAGMENT, filtered, Dim::D2),
            (Stage::FRAGMENT, filtered, Dim::D2),
            (Stage::VERTEX, raw, Dim::D2),
            (Stage::FRAGMENT, filtered, Dim::D2Array),
            (Stage::FRAGMENT, filtered, Dim::D2Array),
        ];
        let mut entries: Vec<wgpu::BindGroupLayoutEntry> = kinds
            .iter()
            .enumerate()
            .map(
                |(i, &(visibility, sample_type, view_dimension))| wgpu::BindGroupLayoutEntry {
                    binding: i as u32,
                    visibility,
                    ty: wgpu::BindingType::Texture {
                        sample_type,
                        view_dimension,
                        multisampled: false,
                    },
                    count: None,
                },
            )
            .collect();
        entries.extend([13, 14].map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: Stage::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        }));
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roshar terrain bgl"),
            entries: &entries,
        });

        let tile_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("roshar tile sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });
        let views = lod.atlas.views();
        let maps = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("roshar terrain maps"),
            layout: &bgl,
            entries: &views
                .iter()
                .chain([&textures.ground_array, &textures.ground_normal_array])
                .map(wgpu::BindingResource::TextureView)
                .chain(
                    [&tile_sampler, &textures.material_sampler].map(wgpu::BindingResource::Sampler),
                )
                .enumerate()
                .map(|(i, resource)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource,
                })
                .collect::<Vec<_>>(),
        });

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar terrain shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{COMMON_WGSL}\n{}\n{TERRAIN_WGSL}", shadesmar::wgsl()).into(),
            ),
        });
        let pipeline = |label, frame: &wgpu::BindGroupLayout, shadow: bool, two_sided: bool| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(frame), Some(&bgl)],
                immediate_size: 0,
            });
            let targets = [Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(if shadow { "vs_shadow" } else { "vs_main" }),
                    buffers: &[VERTEX_LAYOUT, Instance::LAYOUT],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: (!two_sided).then_some(wgpu::Face::Back),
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
                            slope_scale: 2.0,
                            clamp: 0.0,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: if shadow { 1 } else { SAMPLE_COUNT },
                    ..Default::default()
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

        let capacity = 2048;
        Self {
            main_pipeline: pipeline("roshar terrain", frame_bgl, false, false),
            cliff_pipeline: pipeline("roshar cliffs", frame_bgl, false, true),
            shadow_pipeline: pipeline("roshar terrain shadow", shadow_frame_bgl, true, false),
            maps,
            meshes: MESH_QUADS.map(|quads| grid_mesh(device, quads)),
            instances: instance_buffer(device, capacity),
            capacity,
            main: Default::default(),
            cliffs: 0..0,
            cliff_shadow: 0..0,
            shadow: Default::default(),
        }
    }

    /// Upload the instances for a frame; `cascades` are the active shadow matrices. Returns the
    /// number of triangles in the main pass.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &View,
        active: &ActiveLodSet,
        cascades: &[Mat4],
    ) -> u64 {
        // Skirts hide the seams a tile makes while it, or a neighbour, is still loading or fading
        // in, and beside cliffs. Otherwise they only cover rounding at T-junctions.
        let streaming = active
            .tiles
            .iter()
            .any(|t| t.fade > 0.0 || t.source.id != t.id);
        // Near tiles first, so the depth test rejects what they hide.
        let mut order: Vec<(f64, &DrawTile)> = active
            .tiles
            .iter()
            .map(|t| {
                let centre = t.id.origin_m() + t.id.size_m() * 0.5;
                (
                    centre.distance(view.eye.truncate()) - t.id.size_m() * 0.5,
                    t,
                )
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut all: Vec<Instance> = Vec::with_capacity(order.len() * 2);
        let mut push = |tiles: &mut dyn Iterator<Item = &DrawTile>| {
            let start = all.len() as u32;
            all.extend(tiles.map(|t| instance(t, view, active, streaming)));
            start..all.len() as u32
        };
        // Nearly edge-on cliff triangles can leave uncovered MSAA samples
        // at folds. Draw both faces only on steep, full-resolution meshes.
        let cliff = |t: &DrawTile| t.cliffs && mesh_for(t) == 0;
        self.cliffs = push(&mut order.iter().map(|o| o.1).filter(|t| t.seen && cliff(t)));
        for (mesh, range) in self.main.iter_mut().enumerate() {
            let wanted = |t: &&DrawTile| t.seen && mesh_for(t) == mesh && !cliff(t);
            *range = push(&mut order.iter().map(|o| o.1).filter(wanted));
        }
        self.shadow = Default::default();
        self.cliff_shadow = 0..0;
        for (layer, &m) in cascades.iter().enumerate() {
            let sides = Frustum::sides(m);
            let casts = |t: &&DrawTile| {
                let min = (t.id.origin_m().extend(t.min_z as f64) - view.eye).as_vec3();
                let size = glam::Vec3::new(
                    t.id.size_m() as f32,
                    t.id.size_m() as f32,
                    t.max_z - t.min_z,
                );
                t.tier.is_none() && sides.intersects_aabb(min, min + size)
            };
            let fine = |t: &&DrawTile| layer == 1 && t.cliffs;
            let tiles = || order.iter().map(|o| o.1).filter(casts);
            self.shadow[layer] = push(&mut tiles().filter(|t| !fine(t)));
            if layer == 1 {
                self.cliff_shadow = push(&mut tiles().filter(fine));
            }
        }

        if all.len() > self.capacity {
            self.capacity = all.len().next_power_of_two();
            self.instances = instance_buffer(device, self.capacity);
        }
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&all));
        let triangles =
            |(r, m): (&Range<u32>, &GridMesh)| r.len() as u64 * m.index_count as u64 / 3;
        self.main
            .iter()
            .zip(&self.meshes)
            .map(triangles)
            .sum::<u64>()
            + triangles((&self.cliffs, &self.meshes[0]))
    }

    fn draw_range<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, mesh: usize, range: &Range<u32>) {
        if !range.is_empty() {
            let mesh = &self.meshes[mesh];
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
            pass.draw_indexed(0..mesh.index_count, 0, range.clone());
        }
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, frame_bg: &'a wgpu::BindGroup) {
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, &self.maps, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        if !self.cliffs.is_empty() {
            pass.set_pipeline(&self.cliff_pipeline);
            self.draw_range(pass, 0, &self.cliffs);
        }
        pass.set_pipeline(&self.main_pipeline);
        for (mesh, range) in self.main.iter().enumerate() {
            self.draw_range(pass, mesh, range);
        }
    }

    pub fn draw_shadow<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        shadow_frame_bg: &'a wgpu::BindGroup,
        cascade: usize,
    ) {
        pass.set_pipeline(&self.shadow_pipeline);
        pass.set_bind_group(0, shadow_frame_bg, &[]);
        pass.set_bind_group(1, &self.maps, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        // The far cascade's texels are wider than the fine mesh's quads. Beside a cliff the coarse mesh
        // would still stand out in front of the fine one, and shade its foot in teeth.
        self.draw_range(pass, cascade, &self.shadow[cascade]);
        if cascade == 1 {
            self.draw_range(pass, 0, &self.cliff_shadow);
        }
    }
}

fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("roshar terrain instances"),
        size: (capacity * size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Depth of a tile's skirts, in quads. High cliffs need deep ones too: their foot and their top are so
/// far apart that a tile can begin to fade beside one of the next finer level.
pub(crate) fn skirt_quads(deep: bool) -> f32 {
    if deep { 4.0 } else { 0.5 }
}

fn instance(t: &DrawTile, view: &View, active: &ActiveLodSet, streaming: bool) -> Instance {
    let (origin, size) = (t.id.origin_m(), t.id.size_m());
    let rel = origin - view.eye.truncate();
    let local = origin.rem_euclid(glam::DVec2::splat(4096.0));
    // Position of the rectangle inside a source, in units of that source (regions for the world).
    let place = |s: Source| {
        let shift = t.id.lod - s.id.lod;
        let scale = 1.0 / (1u32 << shift) as f64;
        let (x, y) = (t.id.x as f64 * scale, t.id.y as f64 * scale);
        match s.slot {
            Some(slot) => {
                let (x, y) = (x - s.id.x as f64, y - s.id.y as f64);
                [slot as f32, x as f32, y as f32, scale as f32]
            }
            None => [-1.0, x as f32, y as f32, scale as f32],
        }
    };
    let (start, end) = active.ranges.fade(t.source.id.lod);
    let quad = size as f32 / MESH_QUADS[0] as f32;
    let skirt = quad * skirt_quads(streaming || t.cliffs);
    Instance {
        offset_size_skirt: [rel.x as f32, rel.y as f32, size as f32, skirt],
        local_fade: [local.x as f32, local.y as f32, start as f32, end as f32],
        own: place(t.source),
        parent: t.parent.map_or([0.0; 4], place),
        state: [
            t.fade,
            t.parent.is_some() as u32 as f32,
            (t.water[0] || t.water[1]) as u32 as f32,
            0.0,
        ],
        corners: t.corners,
    }
}

/// A grid over the unit square with skirts, quads split from south-west to north-east.
fn grid_mesh(device: &wgpu::Device, quads: u32) -> GridMesh {
    let (vertices, indices) = grid_geometry(quads);
    let buffer = |contents, usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("roshar terrain grid"),
            contents,
            usage,
        })
    };
    GridMesh {
        vertices: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
        indices: buffer(bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX),
        index_count: indices.len() as u32,
    }
}

fn grid_geometry(quads: u32) -> (Vec<[f32; 4]>, Vec<u16>) {
    let n = quads as u16 + 1;
    let at = |i: u16| i as f32 / quads as f32;
    let mut vertices: Vec<[f32; 4]> = (0..n * n)
        .map(|i| [at(i % n), at(i / n), 0.0, 0.0])
        .collect();
    let mut indices = Vec::new();
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let a = y * n + x;
            let (b, c, d) = (a + 1, a + n, a + n + 1);
            indices.extend([a, b, d, a, d, c]);
        }
    }
    // Anticlockwise around the tile, so every skirt faces outwards.
    let last = n - 1;
    let edges: [&dyn Fn(u16) -> u16; 4] = [
        &|i| i,
        &|i| i * n + last,
        &|i| last * n + (last - i),
        &|i| (last - i) * n,
    ];
    for edge in edges {
        let base = vertices.len() as u16;
        for i in 0..n {
            let [x, y, ..] = vertices[edge(i) as usize];
            vertices.push([x, y, 1.0, 0.0]);
        }
        for i in 0..last {
            let (t0, t1, s0, s1) = (edge(i), edge(i + 1), base + i, base + i + 1);
            indices.extend([t0, s0, s1, t0, s1, t1]);
        }
    }
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_faces_up_and_skirts_face_outwards() {
        for quads in MESH_QUADS {
            let (v, i) = grid_geometry(quads);
            assert!(v.len() <= u16::MAX as usize);
            for t in i.chunks(3) {
                let p = |k: usize| {
                    let [x, y, s, _] = v[t[k] as usize];
                    glam::Vec3::new(x, y, -s)
                };
                let n = (p(1) - p(0)).cross(p(2) - p(0));
                assert!(n.length() > 0.0);
                if n.z == 0.0 {
                    let mid = (p(0) + p(1) + p(2)) / 3.0 - glam::Vec3::new(0.5, 0.5, 0.0);
                    assert!(n.dot(glam::Vec3::new(mid.x, mid.y, 0.0)) > 0.0);
                } else {
                    assert!(n.z > 0.0);
                }
            }
        }
    }
}
