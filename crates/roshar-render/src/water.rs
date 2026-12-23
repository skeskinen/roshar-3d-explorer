//! Endless outer ocean horizon skirt surrounding Roshar's 5,242 km × 3,145 km world bounds.
//!
//! Ensures orbital and coastal views never show a sharp map rectangle floating in space;
//! interior oceans and the Purelake are shaded directly inside `terrain.wgsl` with full
//! bathymetry, animated ripples, Fresnel sky reflection, and sun glints.

use bytemuck::{Pod, Zeroable};
use glam::DVec2;
use roshar_pack::{SEA_LEVEL_M, WORLD_HEIGHT_M, WORLD_WIDTH_M};
use wgpu::util::DeviceExt;

use crate::{DEPTH_FORMAT, SAMPLE_COUNT, View};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const WATER_WGSL: &str = include_str!("shaders/water.wgsl");

/// How far beyond Roshar's map border the outer ocean skirt reaches (metres).
const SKIRT_EXTENT_M: f64 = 6_500_000.0;
const SUBDIVS: usize = 6;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct OceanVert {
    rel_pos: [f32; 3],
    edge_fade: f32,
}

impl OceanVert {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32
        ],
    };
}

/// Static world-space coordinates for the outer ocean ring (updated to camera-relative f32 each frame).
struct WorldVert {
    xy: DVec2,
    edge_fade: f32,
}

pub struct WaterRenderer {
    pipeline: wgpu::RenderPipeline,
    world_verts: Vec<WorldVert>,
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
}

impl WaterRenderer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        frame_bgl: &wgpu::BindGroupLayout,
    ) -> Self {
        let source = format!("{COMMON_WGSL}\n{WATER_WGSL}");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar outer ocean shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("roshar outer ocean layout"),
            bind_group_layouts: &[Some(frame_bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roshar outer ocean pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[OceanVert::LAYOUT],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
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

        let (world_verts, indices) = build_outer_ocean_ring();
        let init_verts = vec![OceanVert::zeroed(); world_verts.len()];
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("roshar outer ocean vb"),
            contents: bytemuck::cast_slice(&init_verts),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("roshar outer ocean ib"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            pipeline,
            world_verts,
            vb,
            ib,
            index_count: indices.len() as u32,
        }
    }

    pub fn prepare(&self, queue: &wgpu::Queue, view: &View) {
        let mut gpu_verts = Vec::with_capacity(self.world_verts.len());
        let z_rel = (SEA_LEVEL_M as f64 - view.eye.z) as f32;
        for wv in &self.world_verts {
            let rel_x = (wv.xy.x - view.eye.x) as f32;
            let rel_y = (wv.xy.y - view.eye.y) as f32;
            gpu_verts.push(OceanVert {
                rel_pos: [rel_x, rel_y, z_rel],
                edge_fade: wv.edge_fade,
            });
        }
        queue.write_buffer(&self.vb, 0, bytemuck::cast_slice(&gpu_verts));
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, frame_bg: &'a wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_vertex_buffer(0, self.vb.slice(..));
        pass.set_index_buffer(self.ib.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

fn build_outer_ocean_ring() -> (Vec<WorldVert>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();

    let mut add_strip = |x0: f64, y0: f64, x1: f64, y1: f64, fade_fn: fn(f64, f64) -> f32| {
        let base = verts.len() as u32;
        let stride = (SUBDIVS + 1) as u32;
        for iy in 0..=SUBDIVS {
            let ty = iy as f64 / SUBDIVS as f64;
            let y = y0 + (y1 - y0) * ty;
            for ix in 0..=SUBDIVS {
                let tx = ix as f64 / SUBDIVS as f64;
                let x = x0 + (x1 - x0) * tx;
                verts.push(WorldVert {
                    xy: DVec2::new(x, y),
                    edge_fade: fade_fn(x, y),
                });
            }
        }
        for iy in 0..SUBDIVS as u32 {
            for ix in 0..SUBDIVS as u32 {
                let a = base + iy * stride + ix;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                indices.extend_from_slice(&[a, b, d, a, d, c]);
            }
        }
    };

    let fade = |x: f64, y: f64| -> f32 {
        let dx = if x < 0.0 {
            -x
        } else if x > WORLD_WIDTH_M {
            x - WORLD_WIDTH_M
        } else {
            0.0
        };
        let dy = if y < 0.0 {
            -y
        } else if y > WORLD_HEIGHT_M {
            y - WORLD_HEIGHT_M
        } else {
            0.0
        };
        let d = (dx * dx + dy * dy).sqrt();
        ((d / SKIRT_EXTENT_M).clamp(0.0, 1.0) as f32).powf(1.8)
    };

    let w = WORLD_WIDTH_M;
    let h = WORLD_HEIGHT_M;
    let p = SKIRT_EXTENT_M;

    // West, East, South, North strips surrounding [0..w] x [0..h] without overlap
    add_strip(-p, -p, 0.0, h + p, fade);
    add_strip(w, -p, w + p, h + p, fade);
    add_strip(0.0, -p, w, 0.0, fade);
    add_strip(0.0, h, w, h + p, fade);

    (verts, indices)
}
