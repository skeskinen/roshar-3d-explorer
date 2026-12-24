//! Headless offscreen wgpu 29 renderer for `roshar-view`.
//!
//! Opens a GPU device once without a window (`InstanceDescriptor::new_without_display_handle`),
//! initializes `roshar_render::Renderer` with 4x MSAA + reversed-Z `Depth32Float`,
//! settles all quadtree LODs before each capture, and reads resolved `Rgba8UnormSrgb`
//! pixels back to CPU memory for PNG export.

use std::{collections::HashMap, sync::Arc};

use anyhow::{Context, Result};
use roshar_pack::WorldPack;
use roshar_render::{
    DEPTH_CLEAR, DEPTH_FORMAT, FrameStats, Nearby, Renderer, SAMPLE_COUNT, View, Weather,
    figures::Figure, lod::TerrainConfig,
};
use roshar_ui::{Explorer, HudRenderer};

pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

struct Targets {
    msaa_color: Option<wgpu::Texture>,
    resolved: wgpu::Texture,
    depth: wgpu::Texture,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
}

pub struct HeadlessGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    /// Layers drawn by `render_interactive`.
    pub layers: u8,
    /// Pixels of the last captured frame that no layer covered completely.
    pub uncovered: usize,
    /// X, Y and resolved alpha at the least covered pixel.
    pub gap: Option<(u32, u32, u8)>,
    targets: HashMap<(u32, u32), Targets>,
    world: Arc<WorldPack>,
    hud: Option<HudRenderer>,
    adapter_name: String,
}

impl HeadlessGpu {
    /// Initialize headless wgpu device and upload the persistent `WorldPack` once.
    pub fn new(world: Arc<WorldPack>, terrain: TerrainConfig) -> Result<Self> {
        pollster::block_on(async {
            let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            let instance = wgpu::Instance::new(descriptor);
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                })
                .await
                .context(
                    "no usable graphics driver; without a GPU, install Mesa's software Vulkan \
                     driver (`apt install mesa-vulkan-drivers libvulkan1`)",
                )?;

            let info = adapter.get_info();
            let adapter_name = format!("{} ({:?})", info.name, info.backend);

            // The interactive viewer's limits, so that captures also validate those.
            let limits =
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("roshar-view headless device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: limits,
                    ..Default::default()
                })
                .await
                .context("failed to open headless wgpu device")?;

            let renderer =
                Renderer::with_terrain(&device, &queue, COLOR_FORMAT, world.clone(), terrain);
            Ok(Self {
                device,
                queue,
                renderer,
                layers: Renderer::ALL_LAYERS,
                uncovered: 0,
                gap: None,
                targets: HashMap::new(),
                world,
                hud: None,
                adapter_name,
            })
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    fn ensure_targets(&mut self, width: u32, height: u32) {
        self.targets.entry((width, height)).or_insert_with(|| {
            let extent = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };

            let msaa_color = if SAMPLE_COUNT > 1 {
                Some(self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("roshar-view msaa color"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: SAMPLE_COUNT,
                    dimension: wgpu::TextureDimension::D2,
                    format: COLOR_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                }))
            } else {
                None
            };

            let resolved = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("roshar-view resolved color"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: COLOR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });

            let depth = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("roshar-view reversed-z depth"),
                size: extent,
                mip_level_count: 1,
                sample_count: SAMPLE_COUNT,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });

            let bytes_per_row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("roshar-view readback"),
                size: (bytes_per_row * height) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });

            Targets {
                msaa_color,
                resolved,
                depth,
                readback,
                bytes_per_row,
            }
        });
    }

    /// See `Renderer::set_realm`. Kept for all following pictures.
    pub fn set_realm(&mut self, share: f32) {
        self.renderer.set_realm(share);
    }

    /// See `Renderer::set_figures`. Kept for all following pictures.
    pub fn set_figures(&mut self, figures: &[Figure]) {
        // These have nothing to do with those before them.
        self.renderer.set_figures(&[]);
        self.renderer.set_figures(figures);
    }

    /// See `Renderer::set_world`. Kept for all following pictures.
    pub fn set_world(&mut self, world: &Arc<WorldPack>) {
        self.renderer.set_world(world);
    }

    /// Settle all quadtree LODs for `view`, render a full MSAA reversed-Z frame,
    /// and return RGBA8 pixels (top-to-bottom) together with `FrameStats`.
    pub fn render(
        &mut self,
        view: &View,
        weather: Weather,
        width: u32,
        height: u32,
    ) -> Result<(Vec<u8>, FrameStats)> {
        self.renderer.set_weather(weather);
        self.renderer.settle();
        self.render_interactive(view, width, height)
    }

    /// What is around the explorer to be heard, with everything loaded.
    pub fn nearby(&mut self, explorer: &Explorer) -> Nearby {
        self.set_realm(explorer.realm.share);
        self.set_world(&explorer.world);
        self.renderer.set_walker(explorer.walker());
        self.renderer.set_weather(explorer.weather());
        self.renderer.settle();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let (width, height) = explorer.size;
        let view = &explorer.view;
        (self.renderer).prepare_uploads(
            &self.device,
            &self.queue,
            &mut encoder,
            view,
            width,
            height,
        );
        self.queue.submit(Some(encoder.finish()));
        self.renderer.nearby(view, explorer.heard_until())
    }

    /// `render` the explorer's view with its interface on top, as the window shows it.
    pub fn render_explorer(
        &mut self,
        explorer: &mut Explorer,
        weather: Weather,
    ) -> Result<(Vec<u8>, FrameStats)> {
        self.set_realm(explorer.realm.share);
        self.set_world(&explorer.world);
        self.renderer.set_walker(explorer.walker());
        self.renderer.set_weather(weather);
        self.renderer.settle();
        let (width, height) = explorer.size;
        let view = explorer.view;
        self.render_frame(&view, width, height, Some(explorer))
    }

    /// One frame exactly as the interactive viewer draws it (whatever has streamed in so far),
    /// with readback.
    pub fn render_interactive(
        &mut self,
        view: &View,
        width: u32,
        height: u32,
    ) -> Result<(Vec<u8>, FrameStats)> {
        self.render_frame(view, width, height, None)
    }

    fn render_frame(
        &mut self,
        view: &View,
        width: u32,
        height: u32,
        explorer: Option<&mut Explorer>,
    ) -> Result<(Vec<u8>, FrameStats)> {
        self.ensure_targets(width, height);

        let targets = &self.targets[&(width, height)];
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("roshar-view frame encoder"),
            });

        let stats =
            self.renderer
                .prepare(&self.device, &self.queue, &mut encoder, view, width, height);

        let resolved_view = targets
            .resolved
            .create_view(&wgpu::TextureViewDescriptor::default());
        let msaa_view = targets
            .msaa_color
            .as_ref()
            .map(|tex| tex.create_view(&wgpu::TextureViewDescriptor::default()));
        let depth_view = targets
            .depth
            .create_view(&wgpu::TextureViewDescriptor::default());

        {
            let color_attachment = match msaa_view.as_ref() {
                Some(msaa) => wgpu::RenderPassColorAttachment {
                    view: msaa,
                    depth_slice: None,
                    resolve_target: Some(&resolved_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.015,
                            g: 0.03,
                            b: 0.06,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                },
                None => wgpu::RenderPassColorAttachment {
                    view: &resolved_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.015,
                            g: 0.03,
                            b: 0.06,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                },
            };

            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("roshar-view main pass"),
                color_attachments: &[Some(color_attachment)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(DEPTH_CLEAR),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            self.renderer.draw_layers(&mut pass, self.layers);
        }

        if let Some(explorer) = explorer {
            let hud = self.hud.get_or_insert_with(|| {
                HudRenderer::new(&self.device, &self.queue, COLOR_FORMAT, &self.world)
            });
            explorer.last_stats = stats;
            explorer.layout(None);
            hud.prepare(&self.queue, &explorer.hud);
            hud.draw(&mut encoder, &resolved_view);
        }

        encoder.copy_texture_to_buffer(
            targets.resolved.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &targets.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(targets.bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit([encoder.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        targets
            .readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("GPU device poll failed")?;
        rx.recv()
            .context("readback map callback dropped")?
            .context("failed to map readback buffer")?;

        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        {
            let mapped = targets.readback.slice(..).get_mapped_range();
            let row_bytes = (width * 4) as usize;
            for row in mapped
                .chunks(targets.bytes_per_row as usize)
                .take(height as usize)
            {
                pixels.extend_from_slice(&row[..row_bytes]);
            }
        }
        targets.readback.unmap();

        self.uncovered = 0;
        self.gap = None;
        for (i, px) in pixels.chunks_exact_mut(4).enumerate() {
            if px[3] < 255 {
                self.uncovered += 1;
                if self.gap.is_none_or(|(_, _, a)| a > px[3]) {
                    self.gap = Some((i as u32 % width, i as u32 / width, px[3]));
                }
                px[3] = 255;
            }
        }

        Ok((pixels, stats))
    }

    pub fn terrain_mb(&self) -> f64 {
        self.renderer.terrain_bytes() as f64 / 1e6
    }

    pub fn set_detail_eye(&mut self, eye: Option<glam::DVec3>) {
        self.renderer.set_detail_eye(eye);
    }

    /// Load everything the next frame needs before drawing it.
    pub fn settle(&mut self) {
        self.renderer.settle();
    }

    /// Same camera, tile uploads, and instance preparation as the interactive
    /// path. Submit the transfers without encoding shadow or scene draws.
    pub fn bench_prepare(&mut self, view: &View, width: u32, height: u32) -> Result<BenchFrame> {
        let start = std::time::Instant::now();
        let mut enc = self.device.create_command_encoder(&Default::default());
        let stats =
            self.renderer
                .prepare_uploads(&self.device, &self.queue, &mut enc, view, width, height);
        let prepare_ms = start.elapsed().as_secs_f64() * 1000.0;
        self.queue.submit([enc.finish()]);
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(BenchFrame {
            prepare_ms,
            shadow_ms: 0.0,
            main_ms: 0.0,
            stats,
        })
    }

    /// One interactive (non-settling) frame with no readback, for `--bench-fly`.
    /// Shadow/upload work and the main pass are submitted and waited on separately, so the
    /// GPU numbers are serialized wall times (an upper bound on true pass time).
    pub fn bench_frame(
        &mut self,
        view: &View,
        width: u32,
        height: u32,
        layers: u8,
    ) -> Result<BenchFrame> {
        self.ensure_targets(width, height);
        let targets = &self.targets[&(width, height)];
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;

        let t = std::time::Instant::now();
        let mut enc = self.device.create_command_encoder(&Default::default());
        let stats = self
            .renderer
            .prepare(&self.device, &self.queue, &mut enc, view, width, height);
        let prepare_ms = ms(t);

        let t = std::time::Instant::now();
        self.queue.submit([enc.finish()]);
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let shadow_ms = ms(t);

        let resolved = targets.resolved.create_view(&Default::default());
        let msaa = targets
            .msaa_color
            .as_ref()
            .map(|t| t.create_view(&Default::default()));
        let depth = targets.depth.create_view(&Default::default());
        let t = std::time::Instant::now();
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("roshar-view bench pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa.as_ref().unwrap_or(&resolved),
                    depth_slice: None,
                    resolve_target: msaa.as_ref().map(|_| &resolved),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(DEPTH_CLEAR),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.renderer.draw_layers(&mut pass, layers);
        }
        self.queue.submit([enc.finish()]);
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(BenchFrame {
            prepare_ms,
            shadow_ms,
            main_ms: ms(t),
            stats,
        })
    }
}

pub struct BenchFrame {
    pub prepare_ms: f64,
    pub shadow_ms: f64,
    pub main_ms: f64,
    pub stats: FrameStats,
}

#[cfg(test)]
mod tests {
    use super::*;
    use roshar_ui::scene::scene_view;

    #[test]
    fn nothing_of_a_scene_is_left_in_the_picture() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../world/build/roshar.world"
        );
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let world = Arc::new(roshar_pack::codec::decode_world(&bytes).unwrap());
        roshar_gen::prepare_world(&world).unwrap();
        // Without any graphics driver there is nothing to see.
        let Ok(mut gpu) = HeadlessGpu::new(Arc::clone(&world), TerrainConfig::default()) else {
            return;
        };
        let started = std::time::Instant::now();
        let then = Arc::new(world.with_scene(Some(0)));
        println!("another world takes {:?}", started.elapsed());
        let view = scene_view(&world, &world.scenes[0], 16.0 / 9.0, 0.0);
        let mut shoot = |world: &Arc<WorldPack>, at_once: bool| {
            gpu.set_world(world);
            if at_once {
                let picture = gpu.render(&view, Weather::default(), 320, 180);
                return picture.unwrap().0;
            }
            // Like the window: frame by frame, while it is made in the background.
            for _ in 0..2_000 {
                let (picture, stats) = gpu.render_interactive(&view, 320, 180).unwrap();
                if stats.streaming_queued + stats.object_cells_queued == 0 {
                    return picture;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("it never finished");
        };
        let before = shoot(&world, true);
        let scene = shoot(&then, true);
        assert!(scene != before, "the scene shows nothing");
        assert!(
            shoot(&world, true) == before,
            "something of the scene is left"
        );
        assert!(shoot(&then, false) == scene, "streamed in, it differs");
        assert!(
            shoot(&world, false) == before,
            "something is left after streaming"
        );
    }
}
