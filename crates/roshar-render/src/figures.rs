//! People: skinned meshes, instanced, posed by `roshar_figure`.
//!
//! The joints of every figure in view are a row of a small float texture that the vertex shader reads, since storage
//! buffers do not exist in WebGL2.

mod people;
mod sculpt;

use std::{collections::HashMap, ops::Range};

use glam::{DVec2, Mat3, Mat4, Vec3};
use roshar_figure::{Body, Follower, JOINTS, Joint, Pose, State, Xf, pose};
use roshar_pack::WorldPack;
use wgpu::util::DeviceExt;

use crate::{DEPTH_FORMAT, SAMPLE_COUNT, View, lod::Frustum};
use sculpt::{FigureVertex, Layer, Mesh, sculpt};

pub use people::{piece, slot};

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const FIGURE_WGSL: &str = include_str!("shaders/figure.wgsl");

/// Colours of a figure.
pub const SLOTS: usize = 12;
/// Texels of a row: three for each joint, then the colours, then the pieces it has.
const ROW: usize = JOINTS * 3 + SLOTS + 1;
/// Figures drawn at once.
const MOST: usize = 1024;
/// How much larger the cells of the meshes are at each level of detail, the height on screen, in pixels, down to
/// which it is used, and how many figures may have it or a finer one, the nearest first.
const LEVELS: [(f32, f32, usize); 4] = [
    (1.0, 420.0, 6),
    (2.0, 170.0, 40),
    (3.6, 60.0, 200),
    (6.5, 0.0, MOST),
];
/// Smaller ones are not drawn.
const LEAST_PX: f32 = 2.5;

/// Which body and clothes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Townsman,
}

impl Kind {
    pub const ALL: [Kind; 1] = [Kind::Townsman];

    fn layers(self) -> Vec<Layer> {
        match self {
            Kind::Townsman => people::townsman(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Looks {
    /// Linear colours, by `slot`.
    pub colours: [Vec3; SLOTS],
    /// Bit `1 << n` for every piece `n` that it has, see `piece`.
    pub pieces: u32,
}

/// A colour as painters give it.
fn rgb(hex: u32) -> Vec3 {
    let c = |shift: u32| ((hex >> shift & 255) as f32 / 255.0).powf(2.2);
    Vec3::new(c(16), c(8), c(0))
}

/// Evenly spread over `0..1`, another one for every `k`.
fn chance(seed: u32, k: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / (1 << 24) as f32
}

fn pick(from: &[u32], seed: u32, k: u32) -> Vec3 {
    let c = rgb(from[(chance(seed, k) * from.len() as f32) as usize]);
    c * (0.88 + 0.24 * chance(seed, k + 100))
}

impl Looks {
    /// A townsman with tan skin and dark hair, in plain clothes.
    pub fn townsman(seed: u32) -> Self {
        let skin = pick(&[0x9E7258, 0x94684E, 0xA87E64, 0x86604A], seed, 1);
        let hair = pick(&[0x231B17, 0x2A211C, 0x1D1816, 0x3A2C22], seed, 2);
        let mut colours = [Vec3::splat(0.2); SLOTS];
        colours[slot::SKIN as usize] = skin;
        colours[slot::LIPS as usize] = skin * Vec3::new(0.86, 0.62, 0.62);
        colours[slot::HAIR as usize] = hair;
        colours[slot::SHIRT as usize] = pick(
            &[0xA39A86, 0x8A7E68, 0x5F6B70, 0x6E4A3A, 0x515A45, 0x94897A],
            seed,
            3,
        );
        colours[slot::TROUSERS as usize] = pick(&[0x4A4238, 0x5C4F3E, 0x3A3D42, 0x6B5C46], seed, 4);
        colours[slot::LEATHER as usize] = pick(&[0x4A2F1C, 0x38261A, 0x5B3C24], seed, 5);
        colours[slot::SHOES as usize] = pick(&[0x3B2A1E, 0x2C211A, 0x54402E], seed, 6);
        colours[slot::TRIM as usize] = pick(&[0x5A4636, 0x3E4650, 0x6E6250, 0x4A3A44], seed, 10);
        colours[slot::METAL as usize] = rgb(0xA08050);
        colours[slot::WHITE as usize] = rgb(0xC8C0B6);
        colours[slot::IRIS as usize] = pick(&[0x3A2415, 0x2C1B10, 0x4A3018], seed, 7);
        let hair = if chance(seed, 8) < 0.7 {
            piece::SHORT_HAIR
        } else {
            piece::LONG_HAIR
        };
        let beard = if chance(seed, 9) < 0.35 {
            1 << piece::BEARD
        } else {
            0
        };
        Self {
            colours,
            pieces: 1 << hair | beard,
        }
    }
}

/// Someone somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    pub kind: Kind,
    pub body: Body,
    pub looks: Looks,
    pub state: State,
    /// Height of the floor it stands on, if that is not the ground.
    pub floor: Option<f32>,
}

impl Figure {
    pub fn townsman(state: State) -> Self {
        let seed = state.seed;
        let body = Body {
            height_m: 1.72 + 0.17 * (chance(seed, 20) + chance(seed, 21)),
            build: 0.94 + 0.14 * chance(seed, 22),
            limbs: 0.94 + 0.16 * chance(seed, 23),
        };
        Self {
            kind: Kind::Townsman,
            body,
            looks: Looks::townsman(seed),
            state,
            floor: None,
        }
    }
}

struct Model {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    levels: [Range<u32>; LEVELS.len()],
}

/// What is kept of a figure from frame to frame.
#[derive(Default)]
struct Track {
    follower: Follower,
    pose: Option<Pose>,
    /// View time and stride of `pose`.
    time: f32,
}

pub struct FigureRenderer {
    pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    rows: wgpu::Texture,
    rows_bg: wgpu::BindGroup,
    texels: Vec<[f32; 4]>,
    instances: wgpu::Buffer,
    models: HashMap<Kind, Model>,
    /// How to get from the resting body to the joint, by joint.
    unrest: [Mat4; JOINTS],
    figures: Vec<Figure>,
    tracks: Vec<Track>,
    /// Ground at whole metres, as the finest terrain mesh has it.
    ground: HashMap<(i32, i32), f32>,
    draws: Vec<(Kind, Range<u32>, Range<u32>)>,
    shadows: Vec<(Kind, Range<u32>, Range<u32>)>,
    pub triangles: usize,
}

fn joined(meshes: Vec<Mesh>) -> (Mesh, [Range<u32>; LEVELS.len()]) {
    let mut all = Mesh::default();
    let mut ranges = std::array::from_fn(|_| 0..0);
    for (level, mesh) in meshes.into_iter().enumerate() {
        let (base, first) = (all.vertices.len() as u32, all.indices.len() as u32);
        all.vertices.extend(mesh.vertices);
        all.indices.extend(mesh.indices.iter().map(|i| i + base));
        ranges[level] = first..all.indices.len() as u32;
    }
    (all, ranges)
}

fn model(kind: Kind) -> (Mesh, [Range<u32>; LEVELS.len()]) {
    let (layers, rest) = (kind.layers(), people::rest());
    let levels = (LEVELS.iter().enumerate())
        .map(|(level, (coarse, ..))| sculpt(&layers, &rest, *coarse, level))
        .collect();
    joined(levels)
}

/// Breadth of a body along the axes of a joint.
fn girth(body: &Body, j: Joint) -> Vec3 {
    use Joint::*;
    let s = body.scale();
    let limb = s * body.limbs * (0.5 + 0.5 * body.build);
    match j {
        Root | Held | Neck | Head | HandL | HandR | FootL | FootR | ToesL | ToesR => Vec3::splat(s),
        Pelvis | Spine | Chest | ClavicleL | ClavicleR => {
            Vec3::new(s * (0.4 + 0.6 * body.build), s * body.build, s)
        }
        _ => Vec3::new(limb, limb, s),
    }
}

impl FigureRenderer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        frame_bgl: &wgpu::BindGroupLayout,
        shadow_frame_bgl: &wgpu::BindGroupLayout,
    ) -> Self {
        let rows_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roshar figure bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let rows = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roshar figure joints"),
            size: wgpu::Extent3d {
                width: ROW as u32,
                height: MOST as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let rows_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("roshar figure bg"),
            layout: &rows_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &rows.create_view(&Default::default()),
                ),
            }],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roshar figure shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!("const JOINTS: i32 = {JOINTS};\nconst SLOTS: i32 = {SLOTS};\n{COMMON_WGSL}\n{FIGURE_WGSL}").into(),
            ),
        });
        let buffers = [
            wgpu::VertexBufferLayout {
                array_stride: size_of::<FigureVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Snorm8x4,
                    2 => Uint8x4,
                    3 => Unorm8x4,
                    4 => Uint8x4
                ],
            },
            wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![5 => Uint32],
            },
        ];
        let make = |shadow: bool| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("roshar figure layout"),
                bind_group_layouts: &[
                    Some(if shadow { shadow_frame_bgl } else { frame_bgl }),
                    Some(&rows_bgl),
                ],
                immediate_size: 0,
            });
            let targets = [Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("roshar figure pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(if shadow { "vs_shadow" } else { "vs_main" }),
                    buffers: &buffers,
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: (!shadow).then_some(wgpu::Face::Back),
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
                            slope_scale: 1.5,
                            clamp: 0.0,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: if shadow { 1 } else { SAMPLE_COUNT },
                    mask: !0,
                    alpha_to_coverage_enabled: false,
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
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roshar figure instances"),
            size: (MOST * 2 * 4) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline: make(false),
            shadow_pipeline: make(true),
            rows,
            rows_bg,
            texels: Vec::new(),
            instances,
            models: HashMap::new(),
            unrest: people::rest().map(|x| Mat4::from_rotation_translation(x.rot, x.pos).inverse()),
            figures: Vec::new(),
            tracks: Vec::new(),
            ground: HashMap::new(),
            draws: Vec::new(),
            shadows: Vec::new(),
            triangles: 0,
        }
    }

    /// The figures from now on. One that keeps its place in the list is followed from frame to frame.
    pub fn set(&mut self, figures: &[Figure]) {
        self.figures.clear();
        self.figures.extend_from_slice(figures);
        self.tracks.resize_with(figures.len(), Track::default);
    }

    /// Forget the ground, which has changed.
    pub fn set_world(&mut self) {
        self.ground.clear();
    }

    /// Pose and place what is in view, and return how many that is. `focal_px` is the distance at which a metre is as
    /// large as a pixel, and shadows reach as far as `shadow_radius`.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &WorldPack,
        view: &View,
        frustum: &Frustum,
        focal_px: f32,
        shadow_radius: f32,
    ) -> usize {
        self.draws.clear();
        self.shadows.clear();
        self.triangles = 0;
        // Of each figure: distance, index, level of detail and whether it is in view, not just its shadow.
        let mut seen: Vec<(f32, usize, usize, bool)> = Vec::new();
        for (i, f) in self.figures.iter().enumerate() {
            let flat = (f.state.pos - view.eye.truncate()).as_vec2();
            let height = f.body.height_m;
            if height * focal_px < LEAST_PX * flat.length() {
                continue;
            }
            let z = f.floor.map_or_else(
                || height_at(&mut self.ground, world, f.state.pos),
                |z| z as f64,
            );
            let rel = flat.extend((z - view.eye.z) as f32 + 0.5 * height);
            let dist = rel.length().max(0.3);
            let px = height * focal_px / dist;
            let visible = frustum.intersects_aabb(rel - height, rel + height);
            if px < LEAST_PX || !(visible || dist < shadow_radius) {
                continue;
            }
            let level = LEVELS
                .iter()
                .position(|l| px >= l.1)
                .unwrap_or(LEVELS.len() - 1);
            seen.push((dist, i, level, visible));
        }
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        seen.truncate(MOST);
        for (rank, s) in seen.iter_mut().enumerate() {
            let level = LEVELS.iter().position(|l| rank < l.2).unwrap_or(0);
            s.2 = s.2.max(level);
        }
        if seen.is_empty() {
            return 0;
        }

        self.texels.clear();
        for &(_, i, level, _) in &seen {
            let (f, track) = (&self.figures[i], &mut self.tracks[i]);
            let dt = view.time - track.time;
            // Far figures move in small steps that nobody sees.
            let every = [0.0, 0.0, 0.03, 0.06][level];
            let moved = track
                .pose
                .is_none_or(|p| p.origin.truncate().distance(f.state.pos) > 1.0);
            if moved || !(0.0..every).contains(&dt) {
                let ground = |xy: DVec2| match f.floor {
                    Some(z) => z,
                    None => height_at(&mut self.ground, world, xy) as f32,
                };
                // The ground cache is only reached from here.
                let ground = std::cell::RefCell::new(ground);
                let ground = |xy: DVec2| (ground.borrow_mut())(xy);
                track.pose = Some(if level < 2 && (0.0..0.5).contains(&dt) && !moved {
                    track.follower.follow(&f.state, &f.body, &ground, dt)
                } else {
                    track.follower = Follower::default();
                    pose(&f.state, &f.body, &ground)
                });
                track.time = view.time;
            }
            let Some(p) = &track.pose else { continue };
            // A pose that is a little old goes on with the figure.
            let origin = f.state.pos.extend(p.origin.z) - view.eye;
            let origin = origin.as_vec3();
            for j in Joint::ALL {
                let Xf { pos, rot } = p.joint(j);
                let turn = Mat3::from_quat(rot) * Mat3::from_diagonal(girth(&f.body, j));
                let m = Mat4::from_mat3_translation(turn, origin + pos) * self.unrest[j as usize];
                let m = m.transpose();
                self.texels
                    .extend([m.x_axis, m.y_axis, m.z_axis].map(|v| v.to_array()));
            }
            let looks = &f.looks;
            self.texels
                .extend(looks.colours.map(|c| c.extend(0.0).to_array()));
            let seed = chance(f.state.seed, 77);
            self.texels.push([looks.pieces as f32, seed, 0.0, 0.0]);
        }
        queue.write_texture(
            self.rows.as_image_copy(),
            bytemuck::cast_slice(&self.texels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((ROW * 16) as u32),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: ROW as u32,
                height: seen.len() as u32,
                depth_or_array_layers: 1,
            },
        );

        let mut instances: Vec<u32> = Vec::new();
        for kind in Kind::ALL {
            for level in 0..LEVELS.len() {
                for shadow in [false, true] {
                    let first = instances.len() as u32;
                    // Shadows are too coarse for the finest mesh.
                    let rows = seen
                        .iter()
                        .enumerate()
                        .filter(|(_, (dist, i, l, visible))| {
                            self.figures[*i].kind == kind
                                && if shadow {
                                    *dist < shadow_radius && (*l).max(1) == level
                                } else {
                                    *visible && *l == level
                                }
                        });
                    instances.extend(rows.map(|(row, _)| row as u32));
                    let range = first..instances.len() as u32;
                    if range.is_empty() {
                        continue;
                    }
                    let model = self.models.entry(kind).or_insert_with(|| {
                        let (mesh, levels) = model(kind);
                        let make = |label, contents, usage| {
                            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label,
                                contents,
                                usage,
                            })
                        };
                        Model {
                            vertices: make(
                                Some("roshar figure vertices"),
                                bytemuck::cast_slice(&mesh.vertices),
                                wgpu::BufferUsages::VERTEX,
                            ),
                            indices: make(
                                Some("roshar figure indices"),
                                bytemuck::cast_slice(&mesh.indices),
                                wgpu::BufferUsages::INDEX,
                            ),
                            levels,
                        }
                    });
                    let faces = model.levels[level].clone();
                    if shadow {
                        self.shadows.push((kind, faces, range));
                    } else {
                        self.triangles += faces.len() / 3 * range.len();
                        self.draws.push((kind, faces, range));
                    }
                }
            }
        }
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&instances));
        seen.iter().filter(|s| s.3).count()
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, frame_bg: &'a wgpu::BindGroup) {
        self.record(pass, frame_bg, &self.pipeline, &self.draws);
    }

    pub fn draw_shadow<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        frame_bg: &'a wgpu::BindGroup,
    ) {
        self.record(pass, frame_bg, &self.shadow_pipeline, &self.shadows);
    }

    fn record<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        frame_bg: &'a wgpu::BindGroup,
        pipeline: &'a wgpu::RenderPipeline,
        draws: &[(Kind, Range<u32>, Range<u32>)],
    ) {
        if draws.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, &self.rows_bg, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for (kind, faces, rows) in draws {
            let model = &self.models[kind];
            pass.set_vertex_buffer(0, model.vertices.slice(..));
            pass.set_index_buffer(model.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(faces.clone(), 0, rows.clone());
        }
    }
}

/// Height of the ground, straight between whole metres.
fn height_at(known: &mut HashMap<(i32, i32), f32>, world: &WorldPack, xy: DVec2) -> f64 {
    let cell = xy.floor();
    let t = (xy - cell).as_vec2();
    let mut at = |dx: i32, dy: i32| {
        let key = (cell.x as i32 + dx, cell.y as i32 + dy);
        *known.entry(key).or_insert_with(|| {
            roshar_gen::sample_height(world, DVec2::new(key.0 as f64, key.1 as f64))
        })
    };
    let south = at(0, 0) + (at(1, 0) - at(0, 0)) * t.x;
    let north = at(0, 1) + (at(1, 1) - at(0, 1)) * t.x;
    (south + (north - south) * t.y) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_are_closed_and_carried_by_their_joints() {
        for kind in Kind::ALL {
            let (mesh, levels) = model(kind);
            let count = levels.clone().map(|l| l.len() / 3);
            println!(
                "{kind:?}: {count:?} triangles, {} vertices",
                mesh.vertices.len()
            );
            assert!(count[0] < 90_000 && count[3] < 3_000, "{kind:?}: {count:?}");
            assert!(count.windows(2).all(|c| c[1] < c[0]));
            for v in &mesh.vertices {
                assert_eq!(v.weights.iter().map(|w| *w as u32).sum::<u32>(), 255);
                assert!(v.joints.iter().all(|j| (*j as usize) < JOINTS));
                assert!(v.position.iter().all(|x| x.is_finite()));
            }
            let z = |v: &FigureVertex| v.position[2];
            let top = mesh.vertices.iter().map(z).fold(f32::MIN, f32::max);
            let foot = mesh.vertices.iter().map(z).fold(f32::MAX, f32::min);
            assert!(
                (1.70..1.95).contains(&top) && foot.abs() < 0.03,
                "{kind:?}: {foot} to {top}"
            );
        }
    }
}
