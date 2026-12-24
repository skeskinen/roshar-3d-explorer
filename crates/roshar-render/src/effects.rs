//! Smoke, fire, embers, dust and glowing Light: billboards that the vertex shader moves by the time
//! alone. Fires and glows also light the ground, walls and plants near them.

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3};
use roshar_pack::{Effect, EffectKind, WorldPack};

use crate::{DEPTH_FORMAT, SAMPLE_COUNT, View, lod::Frustum};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const EFFECTS_WGSL: &str = include_str!("shaders/effects.wgsl");

/// Particles drawn at once; the nearest effects come first.
const MAX_PARTICLES: usize = 8_192;
/// Smaller than this many pixels, an effect is not drawn.
const MIN_PX: f32 = 1.5;
/// Lights that surfaces are lit by, as in `Frame` in common.wgsl.
pub const LIGHTS: usize = 12;
const HALO: f32 = 9.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Particle {
    foot: [f32; 3],
    radius: f32,
    height: f32,
    kind: f32,
    phase: f32,
    seed: f32,
    tint: [f32; 3],
    density: f32,
}

/// Position relative to the camera and size, then colour.
pub type Light = ([f32; 4], [f32; 4]);

struct Placed {
    at: DVec3,
    effect: Effect,
    seed: f32,
}

pub struct EffectRenderer {
    pipeline: wgpu::RenderPipeline,
    placed: Vec<Placed>,
    particles: Vec<Particle>,
    buffer: wgpu::Buffer,
}

fn place(world: &WorldPack) -> Vec<Placed> {
    let mut out = Vec::new();
    for spot in world.all_spots() {
        for e in &spot.effects {
            let xy = spot.center + e.pos.truncate().as_dvec2();
            let ground = roshar_gen::sample_height(world, xy);
            out.push(Placed {
                at: xy.extend((ground + e.pos.z) as f64),
                effect: *e,
                seed: (out.len() as f32 * 0.618_034).fract(),
            });
        }
    }
    out
}

/// Particles of an effect seen close by.
fn full_count(e: &Effect) -> f32 {
    let spread = e.radius_m / e.height_m;
    match e.kind {
        EffectKind::Smoke => 34.0,
        EffectKind::Fire => (14.0 + 60.0 * spread * spread).min(110.0),
        EffectKind::Embers => (18.0 + e.radius_m * 6.0).min(90.0),
        EffectKind::Dust => (6.0 + 1.6 * spread * spread).min(60.0),
        EffectKind::Stormlight | EffectKind::Voidlight => 14.0,
        EffectKind::Lightning => 1.0,
        EffectKind::Spren => (8.0 + e.radius_m * 1.5).min(70.0),
        // Several deep all the way round.
        EffectKind::Storm => (e.radius_m / e.height_m * 52.0).min(400.0),
    }
}

/// Brightness of lightning, as `flash` in effects.wgsl. `seed` is its phase as well.
fn flash(seed: f32, time: f32) -> f32 {
    let age = (time / (1.7 + 1.9 * seed) + seed).fract();
    // One flash that fades and never flickers, for the sake of photosensitive people.
    (1.0 - age / 0.13).max(0.0).sqrt()
}

/// How many flashes there were until `time`.
fn flashes(seed: f32, time: f32) -> f32 {
    (time / (1.7 + 1.9 * seed) + seed).floor()
}

fn density(e: &Effect) -> f32 {
    e.strength
        * match e.kind {
            EffectKind::Smoke => 0.42,
            EffectKind::Dust => 0.20,
            EffectKind::Storm => 0.62,
            _ => 1.0,
        }
}

/// Colour of the light that it casts, and its size.
fn light(e: &Effect, seed: f32, time: f32) -> Option<(Vec3, f32)> {
    let size = e.radius_m.max(e.height_m * 0.4);
    let t = time + seed * 97.0;
    let flicker = 1.0 + 0.10 * (t * 9.1).sin() * (t * 5.3).cos() + 0.06 * (t * 17.7).sin();
    let pulse = 1.0 + 0.06 * (t * 2.1).sin();
    let colour = match e.kind {
        EffectKind::Fire => Vec3::new(5.0, 1.75, 0.38) * flicker,
        EffectKind::Stormlight => Vec3::from_array(e.tint).powf(1.25) * 5.0 * pulse,
        EffectKind::Voidlight => Vec3::new(0.55, 0.07, 1.5) * pulse,
        EffectKind::Lightning => {
            let colour = Vec3::from_array(e.tint) * 3.0 * flash(seed, time);
            return Some((colour * e.strength, e.height_m * 0.09));
        }
        _ => return None,
    };
    Some((colour * e.strength, size))
}

impl EffectRenderer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        frame_bgl: &wgpu::BindGroupLayout,
        world: &WorldPack,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar effect shader"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON_WGSL}\n{EFFECTS_WGSL}").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("roshar effect layout"),
            bind_group_layouts: &[Some(frame_bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roshar effect pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: size_of::<Particle>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4,
                        1 => Float32x4,
                        2 => Float32x4
                    ],
                }],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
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
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roshar effect particles"),
            size: (MAX_PARTICLES * size_of::<Particle>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            placed: place(world),
            particles: Vec::new(),
            buffer,
        }
    }

    pub fn set_world(&mut self, world: &WorldPack) {
        self.placed = place(world);
    }

    /// Particles of the current frame.
    /// Fires within `reach` of `eye`: the way there and how wide they are.
    pub fn fires(&self, eye: DVec3, reach: f64) -> impl Iterator<Item = (Vec3, f32)> {
        self.near(eye, reach, EffectKind::Fire)
            .map(move |p| ((p.at - eye).as_vec3(), p.effect.radius_m))
    }

    /// The ways to lightning that flashed after one time and until another.
    pub fn lightning(
        &self,
        eye: DVec3,
        reach: f64,
        (from, to): (f32, f32),
    ) -> impl Iterator<Item = Vec3> {
        self.near(eye, reach, EffectKind::Lightning)
            .filter(move |p| flashes(p.seed, to) > flashes(p.seed, from))
            .map(move |p| (p.at - eye).as_vec3())
    }

    fn near(&self, eye: DVec3, reach: f64, kind: EffectKind) -> impl Iterator<Item = &Placed> {
        let near = move |p: &&Placed| p.effect.kind == kind && p.at.distance(eye) < reach;
        self.placed.iter().filter(near)
    }

    pub fn count(&self) -> usize {
        self.particles.len()
    }

    /// `focal_px` is the distance at which a metre is as large as a pixel.
    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        view: &View,
        frustum: &Frustum,
        focal_px: f32,
    ) -> Vec<Light> {
        self.particles.clear();
        let mut seen: Vec<(f32, Vec3, f32, &Placed)> = (self.placed.iter())
            .filter_map(|p| {
                let e = &p.effect;
                let rel = (p.at - view.eye).as_vec3();
                // With the wind, its billboards and its halo.
                let wide = e.radius_m * 2.5 + e.height_m * 1.4;
                let (lo, hi) = (rel - Vec3::splat(wide), rel + Vec3::splat(wide));
                let dist = (rel.length() - e.radius_m).max(1.0);
                let px = e.height_m.max(e.radius_m * 2.0) / dist * focal_px;
                (px > MIN_PX && frustum.intersects_aabb(lo, hi)).then_some((dist, rel, px, p))
            })
            .collect();
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut budget = MAX_PARTICLES;
        // Fewer of them far away; the last one fades in and out with the distance.
        let count = |e: &Effect, px: f32| {
            (full_count(e) * (px / 110.0).sqrt().clamp(0.16, 1.0)).max(full_count(e).min(3.0))
        };
        seen.retain(|&(_, _, px, p)| {
            let n = count(&p.effect, px).ceil() as usize + 1;
            let fits = n <= budget;
            budget -= if fits { n } else { 0 };
            fits
        });
        for &(_, rel, px, p) in seen.iter().rev() {
            let e = &p.effect;
            let base = Particle {
                foot: rel.to_array(),
                radius: e.radius_m,
                height: e.height_m,
                kind: e.kind as u8 as f32,
                phase: 0.0,
                seed: p.seed,
                tint: e.tint,
                density: density(e),
            };
            // Appearing small, it fades in.
            let near = ((px - MIN_PX) / MIN_PX).min(1.0);
            if let Some((colour, _)) = light(e, p.seed, view.time) {
                self.particles.push(Particle {
                    kind: HALO,
                    tint: (colour * 0.036).to_array(),
                    density: near,
                    ..base
                });
            }
            let n = count(e, px);
            for i in 0..n.ceil() as usize {
                let turn = (i as f32 * 0.618_034 + p.seed).fract();
                self.particles.push(Particle {
                    phase: turn,
                    seed: if e.kind == EffectKind::Lightning {
                        p.seed
                    } else {
                        (i as f32 * 0.754_877_7 + p.seed * 7.0).fract()
                    },
                    density: base.density * near * (n - i as f32).min(1.0),
                    ..base
                });
            }
        }
        if !self.particles.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.particles));
        }
        lights(&self.placed, view)
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, frame_bg: &'a wgpu::BindGroup) {
        if self.particles.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..6, 0..self.particles.len() as u32);
    }
}

/// The lights that matter most to the camera. The weakest fade out against the first one that is
/// left out, so that none ever switches on or off.
fn lights(placed: &[Placed], view: &View) -> Vec<Light> {
    let mut all: Vec<(f32, Vec3, Vec3, f32)> = (placed.iter())
        .filter_map(|p| {
            let (colour, size) = light(&p.effect, p.seed, view.time)?;
            let up = DVec3::Z * p.effect.height_m as f64 * 0.5;
            let rel = (p.at + up - view.eye).as_vec3();
            let weight = size / rel.length().max(size);
            (weight > 0.002).then_some((weight, rel, colour, size))
        })
        .collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let floor = all.get(LIGHTS).map_or(0.002, |l| l.0);
    all.truncate(LIGHTS);
    (all.iter())
        .map(|&(weight, rel, colour, size)| {
            let share = (4.0 * (1.0 - floor / weight)).min(1.0);
            (
                rel.extend(size).to_array(),
                (colour * share).extend(0.0).to_array(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fire(at: DVec3) -> Placed {
        Placed {
            at,
            effect: Effect {
                kind: EffectKind::Fire,
                pos: Vec3::ZERO,
                radius_m: 3.0,
                height_m: 6.0,
                strength: 1.0,
                tint: [0.0; 3],
            },
            seed: 0.0,
        }
    }

    #[test]
    fn lights_never_switch() {
        // More fires than lights, and a camera that runs past them.
        let placed: Vec<_> = (0..40)
            .map(|i| fire(DVec3::new(i as f64 * 17.0, (i % 5) as f64 * 9.0, 0.0)))
            .collect();
        let seen = |x: f64| {
            let view = View {
                eye: DVec3::new(x, -20.0, 5.0),
                yaw: 0.0,
                pitch: 0.0,
                fov: 1.0,
                aspect: 1.5,
                time: 3.0,
            };
            let lights = lights(&placed, &view);
            assert_eq!(lights.len(), LIGHTS);
            let mut red = [0.0; 40];
            for (at, rgb) in lights {
                let world = at[0] as f64 + x;
                red[(world / 17.0).round() as usize] = rgb[0];
            }
            red
        };
        let mut last = seen(0.0);
        for step in 1..2_600 {
            let now = seen(step as f64 * 0.25);
            for (a, b) in last.iter().zip(now) {
                assert!((a - b).abs() < 0.5, "{a} to {b} at step {step}");
            }
            last = now;
        }
    }

    #[test]
    fn the_shader_has_the_same_lights() {
        assert_eq!(
            COMMON_WGSL
                .matches(&format!("array<vec4<f32>, {LIGHTS}>"))
                .count(),
            2
        );
        for (kind, name) in [
            (EffectKind::Smoke, "SMOKE"),
            (EffectKind::Fire, "FIRE"),
            (EffectKind::Embers, "EMBERS"),
            (EffectKind::Dust, "DUST"),
            (EffectKind::Stormlight, "STORMLIGHT"),
            (EffectKind::Voidlight, "VOIDLIGHT"),
            (EffectKind::Lightning, "LIGHTNING"),
            (EffectKind::Spren, "SPREN"),
            (EffectKind::Storm, "STORM"),
        ] {
            let line = format!("const {name}: u32 = {}u;", kind as u8);
            assert!(EFFECTS_WGSL.contains(&line), "{line}");
        }
    }
}
