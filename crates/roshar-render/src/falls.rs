//! Waterfalls and hand-placed streams: translucent sheets of `roshar_gen::waterfalls`, with
//! billboards of spray at their feet.

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3};
use roshar_gen::Waterfall;
use roshar_pack::WorldPack;

use crate::{DEPTH_FORMAT, SAMPLE_COUNT, View, lod::Frustum};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const FALLS_WGSL: &str = include_str!("shaders/falls.wgsl");

/// Falls are dropped where their height would be about a pixel.
const SIGHT_PER_METRE: f32 = 900.0;
/// Vertices drawn at once; the nearest falls come first.
const MAX_VERTS: usize = 24_000;
const MAX_INDICES: usize = MAX_VERTS * 6;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Vert {
    rel_pos: [f32; 3],
    /// Water: metres across, seconds under way. Spray: corner of the billboard.
    uv: [f32; 2],
    /// Foam, or minus one minus a random phase for spray.
    foam: f32,
    alpha: f32,
}

impl Vert {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x2,
            2 => Float32,
            3 => Float32
        ],
    };
}

pub struct FallRenderer {
    pipeline: wgpu::RenderPipeline,
    falls: Vec<Waterfall>,
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
}

impl FallRenderer {
    /// The way to the waterfall that sounds loudest at `eye`, and its height.
    pub fn loudest(&self, eye: DVec3) -> Option<(Vec3, f32)> {
        let falls = self.falls.iter().filter(|f| f.drop_m > 1.0);
        let ways = falls.map(|f| {
            // To the foot, where it strikes.
            let foot = f.anchor + (f.mist.first()).map_or(DVec3::ZERO, |m| m.0.as_dvec3());
            ((foot - eye).as_vec3(), f.drop_m)
        });
        ways.filter(|(way, _)| way.length() < 12_000.0)
            .min_by(|a, b| (a.0.length() / a.1).total_cmp(&(b.0.length() / b.1)))
    }

    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        frame_bgl: &wgpu::BindGroupLayout,
        world: &WorldPack,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar waterfall shader"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON_WGSL}\n{FALLS_WGSL}").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("roshar waterfall layout"),
            bind_group_layouts: &[Some(frame_bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roshar waterfall pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[Vert::LAYOUT],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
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
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let buffer = |label, size: usize, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            pipeline,
            falls: roshar_gen::waterfalls(world),
            vb: buffer(
                "roshar waterfall vb",
                MAX_VERTS * size_of::<Vert>(),
                wgpu::BufferUsages::VERTEX,
            ),
            ib: buffer(
                "roshar waterfall ib",
                MAX_INDICES * 4,
                wgpu::BufferUsages::INDEX,
            ),
            index_count: 0,
        }
    }

    pub fn prepare(&mut self, queue: &wgpu::Queue, view: &View, frustum: &Frustum) {
        let mut seen: Vec<(f32, Vec3, &Waterfall)> = (self.falls.iter())
            .filter_map(|f| {
                let rel = (f.anchor - view.eye).as_vec3();
                let dist = (rel.length() - f.reach_m).max(0.0);
                let r = Vec3::splat(f.reach_m);
                let far = f.drop_m.max(3.0) * SIGHT_PER_METRE;
                (dist < far && frustum.intersects_aabb(rel - r, rel + r)).then_some((dist, rel, f))
            })
            .collect();
        self.index_count = 0;
        if seen.is_empty() {
            return;
        }
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut budget = MAX_VERTS;
        seen.retain(|(_, _, f)| {
            let n = f.verts.len() + f.mist.len() * 4;
            let fits = n <= budget;
            budget -= if fits { n } else { 0 };
            fits
        });
        let (right, up) = (view.right(), view.right().cross(view.forward()));
        let (mut verts, mut indices) = (Vec::new(), Vec::new());
        // Far to near, the spray of a fall over its water.
        for (_, rel, f) in seen.iter().rev() {
            let base = verts.len() as u32;
            verts.extend(f.verts.iter().map(|v| Vert {
                rel_pos: (*rel + v.pos).to_array(),
                uv: [v.across, v.age],
                foam: v.foam,
                alpha: v.alpha,
            }));
            let cols = f.cols as u32;
            for a in 0..f.verts.len() as u32 - cols {
                if a % cols != cols - 1 {
                    let [a, b] = [base + a, base + a + cols];
                    indices.extend_from_slice(&[a, a + 1, b + 1, a, b + 1, b]);
                }
            }
            for (k, (at, radius)) in f.mist.iter().enumerate() {
                let base = verts.len() as u32;
                let middle = *rel + *at + Vec3::Z * radius * 0.35;
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    verts.push(Vert {
                        rel_pos: (middle + (right * x + up * y) * *radius).to_array(),
                        uv: [x, y],
                        foam: -1.0 - (k as f32 * 0.618).fract(),
                        alpha: 1.0,
                    });
                }
                indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
            }
        }
        debug_assert!(indices.len() <= MAX_INDICES);
        queue.write_buffer(&self.vb, 0, bytemuck::cast_slice(&verts));
        queue.write_buffer(&self.ib, 0, bytemuck::cast_slice(&indices));
        self.index_count = indices.len() as u32;
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, frame_bg: &'a wgpu::BindGroup) {
        if self.index_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_vertex_buffer(0, self.vb.slice(..));
        pass.set_index_buffer(self.ib.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}
