//! Instanced multi-LOD Roshar flora renderer (`flora_fine` close-up, `flora_coarse` mid-range)
//! with Highstorm-reactive wind sway and alpha-cutout shadow casting.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use roshar_pack::FloraSpecies;

use crate::{
    DEPTH_FORMAT, SAMPLE_COUNT, View,
    lod::Frustum,
    meshes::{FloraVertex, MeshLibrary},
    objects::{DrawCell, distance_fade},
    textures::TextureSet,
};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const FLORA_WGSL: &str = include_str!("shaders/flora.wgsl");

/// Effective distance (metres, scaled by `detail_scale`) at which the coarse meshes take over.
const FINE_END_M: f32 = 130.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct FloraInst {
    pos_yaw: [f32; 4],
    scale_seed_fade: [f32; 4],
}

/// A plant ready for drawing, positioned relative to its cell.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct ReadyPlant {
    inst: FloraInst,
    pub radius: f32,
    range_m: f32,
    species: u32,
    unused: u32,
}

impl ReadyPlant {
    pub fn new(c: &roshar_gen::CellPlant) -> Self {
        let f = &c.plant;
        Self {
            inst: FloraInst {
                pos_yaw: [f.pos.x, f.pos.y, f.z, f.yaw],
                scale_seed_fade: [f.radius, f.height, f.seed as f32 / 65535.0, 1.0],
            },
            radius: (f.radius * 1.4).max(f.height * 0.6).max(1.0),
            range_m: c.range_m,
            species: f.species as u32,
            unused: 0,
        }
    }
}

impl ReadyPlant {
    /// The foot and radius of the trunk, if it has one that stops people.
    pub fn trunk(&self) -> Option<(Vec3, f32)> {
        const TREES: [(FloraSpecies, f32); 3] = [
            (FloraSpecies::StormTree, 0.12),
            (FloraSpecies::ShinOak, 0.055),
            (FloraSpecies::ShinPine, 0.055),
        ];
        let ([x, y, z, _], [radius, height, ..]) = (self.inst.pos_yaw, self.inst.scale_seed_fade);
        let (_, share) = (TREES.iter()).find(|t| t.0 as u32 == self.species)?;
        (height > 2.5).then(|| (Vec3::new(x, y, z), radius * share))
    }
}

impl FloraInst {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![
            4 => Float32x4,
            5 => Float32x4
        ],
    };
}

pub struct FloraRenderer {
    main_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    flora_bg: wgpu::BindGroup,
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    /// Fine and coarse instances per species.
    buckets: [[Vec<FloraInst>; FloraSpecies::COUNT]; 2],
    flat: Vec<FloraInst>,
    fine_ranges: [Range<u32>; FloraSpecies::COUNT],
    coarse_ranges: [Range<u32>; FloraSpecies::COUNT],
    total_instances: usize,
}

impl FloraRenderer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        frame_bgl: &wgpu::BindGroupLayout,
        shadow_frame_bgl: &wgpu::BindGroupLayout,
        textures: &TextureSet,
    ) -> Self {
        let flora_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roshar flora bgl"),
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

        let flora_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("roshar flora bg"),
            layout: &flora_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&textures.flora_array),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&textures.material_sampler),
                },
            ],
        });

        let source = format!("{COMMON_WGSL}\n{FLORA_WGSL}");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar flora shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let main_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("roshar flora main layout"),
            bind_group_layouts: &[Some(frame_bgl), Some(&flora_bgl)],
            immediate_size: 0,
        });

        let main_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roshar flora main pipeline"),
            layout: Some(&main_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[FloraVertex::LAYOUT, FloraInst::LAYOUT],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None, // Double-sided fronds, leaves & tendrils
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
            label: Some("roshar flora shadow layout"),
            bind_group_layouts: &[Some(shadow_frame_bgl), Some(&flora_bgl)],
            immediate_size: 0,
        });

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roshar flora shadow pipeline"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_shadow"),
                buffers: &[FloraVertex::LAYOUT, FloraInst::LAYOUT],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.5,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_shadow"),
                targets: &[],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let inst_cap = 16384;
        let inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roshar flora instances"),
            size: (inst_cap * size_of::<FloraInst>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            main_pipeline,
            shadow_pipeline,
            flora_bg,
            inst_buf,
            inst_cap,
            buckets: Default::default(),
            flat: Vec::new(),
            fine_ranges: std::array::from_fn(|_| 0..0),
            coarse_ranges: std::array::from_fn(|_| 0..0),
            total_instances: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &View,
        frustum: &Frustum,
        cells: &[DrawCell],
        detail_scale: f32,
        shadow_radius: f64,
    ) -> usize {
        // Kept between frames: growing fresh vectors costs more than filling them.
        let [mut fine_buckets, mut coarse_buckets] = std::mem::take(&mut self.buckets);
        fine_buckets
            .iter_mut()
            .chain(&mut coarse_buckets)
            .for_each(Vec::clear);

        let dscale = detail_scale.max(0.25);

        for dc in cells {
            let offset = (dc.cell.origin.extend(0.0) - view.eye).as_vec3();
            for f in &dc.cell.plants {
                let p = f.inst.pos_yaw;
                let rel = offset + Vec3::new(p[0], p[1], p[2]);
                let dist = rel.length();
                let eff_dist = dist * dscale;
                // Plants grow out of the ground as they come into range.
                let fade = distance_fade(eff_dist, f.range_m) * dc.growth;
                if fade < 0.03 {
                    continue;
                }
                let mut inst = f.inst;
                if !dc.inside && dist > shadow_radius as f32 {
                    let (r, height) = (f.radius, inst.scale_seed_fade[1]);
                    let min_b = Vec3::new(rel.x - r, rel.y - r, rel.z - 0.5);
                    let max_b = Vec3::new(rel.x + r, rel.y + r, rel.z + height + 0.5);
                    if !frustum.intersects_aabb(min_b, max_b) {
                        continue;
                    }
                }
                (inst.pos_yaw[0], inst.pos_yaw[1], inst.pos_yaw[2]) = (rel.x, rel.y, rel.z);
                inst.scale_seed_fade[0] *= fade;
                inst.scale_seed_fade[1] *= fade;
                inst.scale_seed_fade[3] = fade;
                if eff_dist < FINE_END_M {
                    fine_buckets[f.species as usize].push(inst);
                } else {
                    coarse_buckets[f.species as usize].push(inst);
                }
            }
        }

        let total: usize = fine_buckets.iter().map(|b| b.len()).sum::<usize>()
            + coarse_buckets.iter().map(|b| b.len()).sum::<usize>();
        self.total_instances = total;
        if total == 0 {
            for r in &mut self.fine_ranges {
                *r = 0..0;
            }
            for r in &mut self.coarse_ranges {
                *r = 0..0;
            }
            self.buckets = [fine_buckets, coarse_buckets];
            return 0;
        }

        if total > self.inst_cap {
            self.inst_cap = total.next_power_of_two();
            self.inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("roshar flora instances"),
                size: (self.inst_cap * size_of::<FloraInst>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }

        let flat = &mut self.flat;
        flat.clear();
        for (i, b) in fine_buckets.iter().enumerate() {
            let start = flat.len() as u32;
            flat.extend_from_slice(b);
            let end = flat.len() as u32;
            self.fine_ranges[i] = start..end;
        }
        for (i, b) in coarse_buckets.iter().enumerate() {
            let start = flat.len() as u32;
            flat.extend_from_slice(b);
            let end = flat.len() as u32;
            self.coarse_ranges[i] = start..end;
        }
        queue.write_buffer(&self.inst_buf, 0, bytemuck::cast_slice(flat));
        self.buckets = [fine_buckets, coarse_buckets];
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
        pass.set_bind_group(1, &self.flora_bg, &[]);
        pass.set_vertex_buffer(0, meshes.flora_vb.slice(..));
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        pass.set_index_buffer(meshes.flora_ib.slice(..), wgpu::IndexFormat::Uint32);

        for (i, range) in self.fine_ranges.iter().enumerate() {
            if range.is_empty() {
                continue;
            }
            let mesh = meshes.flora_fine[i];
            if mesh.index_count > 0 {
                pass.draw_indexed(
                    mesh.first_index..mesh.first_index + mesh.index_count,
                    0,
                    range.clone(),
                );
            }
        }
        for (i, range) in self.coarse_ranges.iter().enumerate() {
            if range.is_empty() {
                continue;
            }
            let mesh = meshes.flora_coarse[i];
            if mesh.index_count > 0 {
                pass.draw_indexed(
                    mesh.first_index..mesh.first_index + mesh.index_count,
                    0,
                    range.clone(),
                );
            }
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
        pass.set_bind_group(1, &self.flora_bg, &[]);
        pass.set_vertex_buffer(0, meshes.flora_vb.slice(..));
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        pass.set_index_buffer(meshes.flora_ib.slice(..), wgpu::IndexFormat::Uint32);

        for (i, range) in self.fine_ranges.iter().enumerate() {
            if range.is_empty() {
                continue;
            }
            let mesh = meshes.flora_fine[i];
            if mesh.index_count > 0 {
                pass.draw_indexed(
                    mesh.first_index..mesh.first_index + mesh.index_count,
                    0,
                    range.clone(),
                );
            }
        }
        for (i, range) in self.coarse_ranges.iter().enumerate() {
            if range.is_empty() {
                continue;
            }
            let mesh = meshes.flora_coarse[i];
            if mesh.index_count > 0 {
                pass.draw_indexed(
                    mesh.first_index..mesh.first_index + mesh.index_count,
                    0,
                    range.clone(),
                );
            }
        }
    }
}
