//! Draws a laid-out `ExplorerHud`: one pipeline, one vertex buffer, a font atlas and the minimap.

use std::path::{Path, PathBuf};

use bytemuck::{Pod, Zeroable};
use glam::DVec2;
use roshar_pack::{
    Biome, Ground, LOD0_COVER_SIDE, Layer, REGION_COLS, REGION_ROWS, WORLD_HEIGHT_M, WORLD_WIDTH_M,
    WorldPack,
};

use crate::{
    areas,
    hud::{ExplorerHud, Overlay},
    painter::HudVertex,
    places::PICTURE_SIZE,
    text::{ATLAS_SIDE, Fonts},
};

const MAP_W: u32 = REGION_COLS * LOD0_COVER_SIDE; // 640
const MAP_H: u32 = REGION_ROWS * LOD0_COVER_SIDE; // 384
/// Enough for about 10,000 glyphs.
const MAX_VERTS: usize = 65_536;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct HudUniform {
    screen_size: [f32; 2],
    overlay: Overlay,
}

pub struct HudRenderer {
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    vertex_buf: wgpu::Buffer,
    vertex_count: u32,
    picture_tex: wgpu::Texture,
    /// The file in `picture_tex`.
    picture: Option<PathBuf>,
    areas_tex: wgpu::Texture,
    /// The layer in `areas_tex`.
    areas: Option<Layer>,
}

impl HudRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        world: &WorldPack,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar hud shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("hud.wgsl").into()),
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roshar hud uniform"),
            size: std::mem::size_of::<HudUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let font_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roshar hud font atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIDE,
                height: ATLAS_SIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &font_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &Fonts::get().atlas,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ATLAS_SIDE),
                rows_per_image: Some(ATLAS_SIDE),
            },
            wgpu::Extent3d {
                width: ATLAS_SIDE,
                height: ATLAS_SIDE,
                depth_or_array_layers: 1,
            },
        );
        let font_view = font_tex.create_view(&Default::default());

        // 640 × 384 Roshar minimap baked straight from WorldPack! Below it that of Shadesmar.
        let mut map_pixels = build_minimap_rgba(world, minimap_color, [74, 162, 216]);
        map_pixels.extend(build_minimap_rgba(world, shadesmar_color, [38, 82, 98]));
        let map_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roshar hud minimap"),
            size: wgpu::Extent3d {
                width: MAP_W,
                height: MAP_H * 2,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &map_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &map_pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(MAP_W * 4),
                rows_per_image: Some(MAP_H * 2),
            },
            wgpu::Extent3d {
                width: MAP_W,
                height: MAP_H * 2,
                depth_or_array_layers: 1,
            },
        );
        let map_view = map_tex.create_view(&Default::default());

        let picture_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roshar hud picture"),
            size: wgpu::Extent3d {
                width: PICTURE_SIZE.0,
                height: PICTURE_SIZE.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let areas_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roshar hud map layer"),
            size: wgpu::Extent3d {
                width: areas::SIZE.0,
                height: areas::SIZE.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let areas_view = areas_tex.create_view(&Default::default());
        let picture_view = picture_tex.create_view(&Default::default());

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("roshar hud sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roshar hud bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("roshar hud bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&font_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&picture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&areas_view),
                },
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("roshar hud pipeline layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roshar hud pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<HudVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32x2,
                        2 => Float32x4,
                        3 => Float32x4
                    ],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roshar hud vertices"),
            size: (MAX_VERTS * std::mem::size_of::<HudVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            uniform_buf,
            bind_group,
            vertex_buf,
            vertex_count: 0,
            picture_tex,
            picture: None,
            areas_tex,
            areas: None,
        }
    }

    /// Upload the last layout of `hud`.
    pub fn prepare(&mut self, queue: &wgpu::Queue, hud: &ExplorerHud) {
        let u = HudUniform {
            screen_size: [hud.screen.0, hud.screen.1],
            overlay: hud.overlay,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
        if let Some(path) = &hud.picture
            && self.picture.as_ref() != Some(path)
        {
            self.load_picture(queue, path);
            self.picture = Some(path.clone());
        }
        if let Some((layer, pixels)) = &hud.areas
            && self.areas != Some(*layer)
        {
            write_pixels(queue, &self.areas_tex, pixels, areas::SIZE);
            self.areas = Some(*layer);
        }
        let verts = &hud.paint.verts[..hud.paint.verts.len().min(MAX_VERTS)];
        self.vertex_count = verts.len() as u32;
        if !verts.is_empty() {
            queue.write_buffer(&self.vertex_buf, 0, bytemuck::cast_slice(verts));
        }
    }

    /// A picture that can't be read is replaced by plain grey.
    fn load_picture(&self, queue: &wgpu::Queue, path: &Path) {
        let (width, height) = PICTURE_SIZE;
        let pixels = match image::open(path) {
            Ok(img) if (img.width(), img.height()) == PICTURE_SIZE => img.to_rgba8().into_raw(),
            Ok(img) => {
                let filter = image::imageops::FilterType::Triangle;
                (img.resize_exact(width, height, filter))
                    .to_rgba8()
                    .into_raw()
            }
            Err(err) => {
                eprintln!("{}: {err}", path.display());
                vec![90; (width * height * 4) as usize]
            }
        };
        write_pixels(queue, &self.picture_tex, &pixels, PICTURE_SIZE);
    }

    /// Draw over `target`, which already holds the finished scene.
    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("roshar hud pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if self.vertex_count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
            pass.draw(0..self.vertex_count, 0..1);
        }
    }
}

/// Fill a texture with four bytes per pixel.
fn write_pixels(queue: &wgpu::Queue, tex: &wgpu::Texture, pixels: &[u8], size: (u32, u32)) {
    let (width, height) = size;
    queue.write_texture(
        tex.as_image_copy(),
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

/// Bake a crisp `640 × 384` north-up RGBA8 minimap texture directly from `WorldPack`.
fn build_minimap_rgba(
    world: &WorldPack,
    color: fn(Ground, Biome) -> [u8; 3],
    water: [u8; 3],
) -> Vec<u8> {
    let mut out = vec![0u8; (MAP_W * MAP_H * 4) as usize];
    let side = LOD0_COVER_SIDE as usize;
    for ry in 0..REGION_ROWS as usize {
        for rx in 0..REGION_COLS as usize {
            let reg = &world.regions[ry * REGION_COLS as usize + rx];
            for ly in 0..side {
                let gy_south = ry * side + ly;
                let py_north = (MAP_H as usize - 1) - gy_south;
                for lx in 0..side {
                    let gx = rx * side + lx;
                    let idx = ly * side + lx;
                    let g = reg.cover[idx];
                    let b = reg.biomes[idx];
                    let rgb = color(g, b);
                    let dst = (py_north * MAP_W as usize + gx) * 4;
                    out[dst] = rgb[0];
                    out[dst + 1] = rgb[1];
                    out[dst + 2] = rgb[2];
                    out[dst + 3] = 255;
                }
            }
        }
    }
    // Paint major verified rivers in subtle sky-blue lines
    for river in &world.rivers {
        for seg in river.points.windows(2) {
            let a = world_to_map(seg[0]);
            let b = world_to_map(seg[1]);
            let steps = ((b.0 - a.0).abs().max((b.1 - a.1).abs())).max(1) as usize;
            for s in 0..=steps {
                let t = s as f32 / steps as f32;
                let px = (a.0 as f32 + (b.0 - a.0) as f32 * t).round() as i32;
                let py = (a.1 as f32 + (b.1 - a.1) as f32 * t).round() as i32;
                if px >= 0 && px < MAP_W as i32 && py >= 0 && py < MAP_H as i32 {
                    let dst = (py as usize * MAP_W as usize + px as usize) * 4;
                    out[dst..dst + 3].copy_from_slice(&water);
                }
            }
        }
    }
    out
}

fn world_to_map(xy: DVec2) -> (i32, i32) {
    let x = ((xy.x / WORLD_WIDTH_M).clamp(0.0, 1.0) * (MAP_W - 1) as f64).round() as i32;
    let y_s = ((xy.y / WORLD_HEIGHT_M).clamp(0.0, 1.0) * (MAP_H - 1) as f64).round() as i32;
    (x, (MAP_H as i32 - 1) - y_s)
}

fn minimap_color(g: Ground, b: Biome) -> [u8; 3] {
    match g {
        Ground::Ocean => [14, 42, 74],
        Ground::PurelakeWater => [48, 198, 206],
        Ground::ShinGrass => match b {
            Biome::NightwatcherValley => [32, 128, 66],
            _ => [66, 152, 62],
        },
        Ground::Farmland => [136, 158, 86],
        Ground::Snow => [226, 234, 242],
        Ground::VolcanicRock => [74, 58, 56],
        Ground::SteppeSoil => [186, 142, 82],
        Ground::Sand => [206, 190, 146],
        Ground::ChasmRock => [118, 96, 84],
        Ground::HighlandRock => [132, 128, 122],
        Ground::Shale => [144, 134, 122],
        _ => match b {
            Biome::ShatteredPlains => [156, 128, 102],
            Biome::AimianRuins => [120, 112, 122],
            _ => [172, 158, 136],
        },
    }
}

/// Obsidian where there is water here, beads where there is land.
fn shadesmar_color(g: Ground, _: Biome) -> [u8; 3] {
    match g {
        Ground::Ocean | Ground::PurelakeWater => [22, 20, 30],
        Ground::Snow | Ground::HighlandRock => [28, 62, 82],
        _ => [48, 104, 120],
    }
}
