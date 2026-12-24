//! Instanced renderer for architectural solids, rocks, and macro landmarks
//! (Urithiru spire, city silhouettes, warcamps, shepherd huts, Oathgate rings).

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Quat, Vec3, Vec4};
use roshar_gen::dressed;
use roshar_pack::{Material, Shape, Solid, TOWER_AREA, Tower, WorldPack};

use crate::{
    DEPTH_FORMAT, SAMPLE_COUNT, View,
    crowd::Block,
    lod::Frustum,
    meshes::{MeshLibrary, NEAR_ROCK, SOLID_MESHES, SolidVertex},
    objects::{DrawCell, distance_fade, sphere_visible},
    textures::TextureSet,
};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const SOLID_WGSL: &str = include_str!("shaders/solid.wgsl");

/// In place of a material: the layer after theirs, see `surfaces::boulder`.
const BOULDER: f32 = Material::COUNT as f32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct SolidInst {
    pos_mat: [f32; 4],
    rot: [f32; 4],
    half_uv: [f32; 4],
    tint_emissive: [f32; 4],
}

/// A solid ready for drawing, positioned relative to its cell.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct ReadySolid {
    inst: SolidInst,
    pub radius: f32,
    range_m: f32,
    shape: u16,
    shrinks: u16,
    /// How far below its centre the ground is, for what shrinks.
    sinks: f32,
}

impl ReadySolid {
    /// `there` says that it stands in Shadesmar.
    pub fn new(c: &roshar_gen::CellSolid, there: bool) -> Self {
        let s = &c.solid;
        let mut inst = SolidInst::new(s, s.pos);
        inst.pos_mat[3] += if there { 128.0 } else { 0.0 };
        let shrinks = roshar_gen::solid_shrinks_with_distance(s);
        Self {
            inst,
            radius: s.half.length().max(1.0) * 1.15,
            range_m: c.range_m,
            shape: s.shape as u16,
            shrinks: shrinks as u16,
            sinks: if shrinks { 0.36 } else { 1.0 }
                * ((s.rot.normalize().inverse() * Vec3::Z).abs()).dot(s.half),
        }
    }

    pub fn block_pos(&self) -> Vec3 {
        Vec4::from_array(self.inst.pos_mat).truncate()
    }

    /// What it is to someone on foot.
    pub fn block(&self) -> Block {
        let material = self.inst.pos_mat[3] as i32 & 31;
        Block {
            pos: self.block_pos(),
            rot: Quat::from_array(self.inst.rot),
            half: Vec4::from_array(self.inst.half_uv).truncate(),
            shape: Shape::ALL[self.shape as usize],
            material: match material as f32 == BOULDER {
                true => Material::FieldStone,
                false => Material::ALL[(material as usize).min(Material::COUNT - 1)],
            },
        }
    }
}

impl SolidInst {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![
            3 => Float32x4,
            4 => Float32x4,
            5 => Float32x4,
            6 => Float32x4
        ],
    };
}

pub struct SolidRenderer {
    main_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    surface_bg: wgpu::BindGroup,
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    buckets: [Vec<SolidInst>; SOLID_MESHES],
    flat: Vec<SolidInst>,
    shape_ranges: [Range<u32>; SOLID_MESHES],
    total_instances: usize,
}

impl SolidRenderer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        frame_bgl: &wgpu::BindGroupLayout,
        shadow_frame_bgl: &wgpu::BindGroupLayout,
        textures: &TextureSet,
    ) -> Self {
        let surface_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roshar solid surface bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let surface_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("roshar solid surface bg"),
            layout: &surface_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&textures.surface_array),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&textures.material_sampler),
                },
            ],
        });

        let source = format!("{COMMON_WGSL}\n{SOLID_WGSL}");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar solid shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let main_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("roshar solid main layout"),
            bind_group_layouts: &[Some(frame_bgl), Some(&surface_bgl)],
            immediate_size: 0,
        });

        let main_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roshar solid main pipeline"),
            layout: Some(&main_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[SolidVertex::LAYOUT, SolidInst::LAYOUT],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("roshar solid shadow layout"),
            bind_group_layouts: &[Some(shadow_frame_bgl)],
            immediate_size: 0,
        });

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roshar solid shadow pipeline"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_shadow"),
                buffers: &[SolidVertex::LAYOUT, SolidInst::LAYOUT],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.8,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: None,
            multiview_mask: None,
            cache: None,
        });

        let inst_cap = 8192;
        let inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roshar solid instances"),
            size: (inst_cap * size_of::<SolidInst>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            main_pipeline,
            shadow_pipeline,
            surface_bg,
            inst_buf,
            inst_cap,
            buckets: std::array::from_fn(|_| Vec::new()),
            flat: Vec::new(),
            shape_ranges: std::array::from_fn(|_| 0..0),
            total_instances: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &WorldPack,
        view: &View,
        frustum: &Frustum,
        cells: &[DrawCell],
        detail_scale: f32,
        shadow_radius: f64,
    ) -> usize {
        // Kept between frames: growing fresh vectors costs more than filling them.
        let mut buckets = std::mem::take(&mut self.buckets);
        buckets.iter_mut().for_each(Vec::clear);

        // 1. Always-visible macro landmarks (Urithiru spire, major city silhouettes!)
        for lm in &world.landmarks {
            let state = match lm.pos.truncate() == TOWER_AREA.center {
                true => world.era_shown().tower,
                false => Tower::Awake,
            };
            for s in &lm.solids {
                let Some(s) = &dressed(s, state) else {
                    continue;
                };
                // Handle both relative-to-landmark and absolute-world solid positions defensively
                let world_pos = if s.pos.truncate().length() > 100_000.0
                    && lm.pos.truncate().length() > 100_000.0
                {
                    s.pos.as_dvec3()
                } else {
                    lm.pos + s.pos.as_dvec3()
                };
                push_landmark(&mut buckets, s, world_pos, view.eye, frustum, shadow_radius);
            }
        }

        // 2. Solids of the visible object cells. Narrow fields of view extend their range.
        let scale = detail_scale.clamp(0.25, 1.0);
        for dc in cells {
            // Cell offsets below 150 km keep better than 2 cm precision, and far less nearby.
            let offset = (dc.cell.origin.extend(0.0) - view.eye).as_vec3();
            for s in &dc.cell.solids {
                let p = s.inst.pos_mat;
                let rel = offset + Vec3::new(p[0], p[1], p[2]);
                let dist = rel.length();
                if dist * scale > s.range_m {
                    continue;
                }
                if !dc.inside
                    && dist > shadow_radius as f32 + s.radius
                    && !sphere_visible(frustum, rel, s.radius)
                {
                    continue;
                }
                let mut inst = s.inst;
                (inst.pos_mat[0], inst.pos_mat[1], inst.pos_mat[2]) = (rel.x, rel.y, rel.z);
                // Stones and plants stand alone, and get smaller from farther on than the parts of houses.
                let left = distance_fade(dist * scale, s.range_m);
                let fade = if s.shrinks > 0 {
                    left
                } else {
                    (left * 1.7).min(1.0)
                } * dc.growth;
                if fade < 1.0 {
                    // Sink the centre along with the size so it stays on the ground.
                    inst.pos_mat[2] -= s.sinks * (1.0 - fade);
                    inst.half_uv[..3].iter_mut().for_each(|h| *h *= fade);
                }
                let near = s.shape == Shape::Rock as u16
                    && s.inst.pos_mat[3] % 64.0 == BOULDER
                    && dist * scale < s.radius * 14.0;
                buckets[if near { NEAR_ROCK } else { s.shape as usize }].push(inst);
            }
        }

        // Flatten buckets into one contiguous GPU instance buffer
        let total: usize = buckets.iter().map(|b| b.len()).sum();
        self.total_instances = total;
        if total == 0 {
            for r in &mut self.shape_ranges {
                *r = 0..0;
            }
            self.buckets = buckets;
            return 0;
        }

        if total > self.inst_cap {
            self.inst_cap = total.next_power_of_two();
            self.inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("roshar solid instances"),
                size: (self.inst_cap * size_of::<SolidInst>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }

        let flat = &mut self.flat;
        flat.clear();
        for (i, b) in buckets.iter().enumerate() {
            let start = flat.len() as u32;
            flat.extend_from_slice(b);
            let end = flat.len() as u32;
            self.shape_ranges[i] = start..end;
        }
        queue.write_buffer(&self.inst_buf, 0, bytemuck::cast_slice(flat));
        self.buckets = buckets;
        total
    }

    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        frame_bg: &'a wgpu::BindGroup,
        meshes: &'a MeshLibrary,
    ) {
        if self.total_instances == 0 {
            return;
        }
        pass.set_pipeline(&self.main_pipeline);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, &self.surface_bg, &[]);
        pass.set_vertex_buffer(0, meshes.solid_vb.slice(..));
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        pass.set_index_buffer(meshes.solid_ib.slice(..), wgpu::IndexFormat::Uint32);

        for (i, range) in self.shape_ranges.iter().enumerate() {
            if range.is_empty() {
                continue;
            }
            let mesh = meshes.shapes[i];
            if mesh.index_count == 0 {
                continue;
            }
            pass.draw_indexed(
                mesh.first_index..mesh.first_index + mesh.index_count,
                0,
                range.clone(),
            );
        }
    }

    pub fn draw_shadow<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        shadow_frame_bg: &'a wgpu::BindGroup,
        meshes: &'a MeshLibrary,
    ) {
        if self.total_instances == 0 {
            return;
        }
        pass.set_pipeline(&self.shadow_pipeline);
        pass.set_bind_group(0, shadow_frame_bg, &[]);
        pass.set_vertex_buffer(0, meshes.solid_vb.slice(..));
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        pass.set_index_buffer(meshes.solid_ib.slice(..), wgpu::IndexFormat::Uint32);

        for (i, range) in self.shape_ranges.iter().enumerate() {
            if range.is_empty() {
                continue;
            }
            let mesh = meshes.shapes[i];
            if mesh.index_count == 0 {
                continue;
            }
            pass.draw_indexed(
                mesh.first_index..mesh.first_index + mesh.index_count,
                0,
                range.clone(),
            );
        }
    }
}

fn push_landmark(
    buckets: &mut [Vec<SolidInst>; SOLID_MESHES],
    s: &Solid,
    world_pos: DVec3,
    eye: DVec3,
    frustum: &Frustum,
    shadow_radius: f64,
) {
    let rel_d = world_pos - eye;
    let dist = rel_d.length();
    let bound_r = s.half.length().max(1.0) as f64;
    if dist > (bound_r * 2600.0).max(120_000.0) {
        return;
    }
    let rel = rel_d.as_vec3();
    if dist > shadow_radius + bound_r && !sphere_visible(frustum, rel, bound_r as f32 * 1.15) {
        return;
    }
    buckets[s.shape as usize].push(SolidInst::new(s, rel));
}

impl SolidInst {
    fn new(s: &Solid, pos: Vec3) -> Self {
        let max_dim = s.half.x.max(s.half.y).max(s.half.z);
        let uv_scale = (max_dim * 0.25).clamp(1.0, 24.0);
        let emissive = if s.material == Material::StormlightGlass {
            1.0
        } else {
            0.0
        };
        let q = s.rot.normalize();
        // Masonry on a boulder would look like a wall: it is stone of the same colour.
        let whole = match (s.shape, s.material) {
            (Shape::Rock, Material::CremStone) => Some(Vec3::new(0.42, 0.37, 0.29)),
            (Shape::Rock, Material::DarkAshlar) => Some(Vec3::new(0.10, 0.10, 0.105)),
            (Shape::Rock, Material::FieldStone) => Some(Vec3::new(0.27, 0.245, 0.205)),
            _ => None,
        };
        let tint = Vec3::from(s.tint) * whole.unwrap_or(Vec3::ONE);
        let mat_packed = whole.map_or(s.material as u8 as f32, |_| BOULDER)
            + if s.shape == Shape::Cylinder {
                64.0
            } else {
                0.0
            };
        Self {
            pos_mat: [pos.x, pos.y, pos.z, mat_packed],
            rot: [q.x, q.y, q.z, q.w],
            // Panes, which let light through, are told from walls of glass by the sign.
            half_uv: [
                s.half.x,
                s.half.y,
                s.half.z,
                if s.shape == Shape::Pane {
                    -uv_scale
                } else {
                    uv_scale
                },
            ],
            tint_emissive: [tint.x, tint.y, tint.z, emissive],
        }
    }
}
