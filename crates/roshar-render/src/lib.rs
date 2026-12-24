//! Device-independent wgpu renderer for Simulated Roshar.
//!
//! Reversed-Z infinite perspective and `f64` camera-relative transforms give orbital views
//! (3,500 km) and ground views (1.7 m) the same precision. Terrain is a quadtree of baked texture
//! tiles streamed by background threads (`bake`, `stream`, `atlas`), selected by their size on
//! screen (`lod`) and faded from level to level (`terrain`).
//!
//! WebGPU/WebGL2 floor: no compute shaders, no storage buffers, all 2D texture dimensions <= 2048,
//! instancing + uniforms + texture arrays.

mod atlas;
mod bake;
mod crowd;
mod effects;
mod falls;
pub mod figures;
mod flocks;
pub mod flora;
mod footways;
mod herd;
pub mod lod;
pub mod meshes;
mod objects;
pub mod obstacles;
pub mod remote;
pub mod sky;
pub mod solids;
mod stream;
pub mod terrain;
pub mod textures;
mod traffic;
pub mod water;
mod wild;

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{DVec2, DVec3, Mat4, Vec2, Vec3, Vec4};
use roshar_pack::{SceneLight, SceneSky, WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack};

use crate::{
    crowd::Crowd,
    effects::EffectRenderer,
    falls::FallRenderer,
    figures::{Figure, FigureRenderer},
    flora::FloraRenderer,
    lod::{Frustum, LodManager, Mode, Realm, TerrainConfig},
    meshes::MeshLibrary,
    objects::ObjectManager,
    obstacles::Obstacles,
    sky::SkyRenderer,
    solids::SolidRenderer,
    terrain::TerrainRenderer,
    textures::TextureSet,
    water::WaterRenderer,
};

pub use bake::WorldMaps;
pub use roshar_figure as figure;

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const DEPTH_CLEAR: f32 = 0.0;
pub const SAMPLE_COUNT: u32 = 4;

const SHADOW_SIZE: u32 = 2048;
const DETAIL_FOV: f32 = 50.0 * std::f32::consts::PI / 180.0;

/// Camera pose in Roshar world space (metres, `x` east, `y` north, `z` up).
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: DVec3,
    /// Heading, radians anticlockwise from east.
    pub yaw: f32,
    /// Radians above the horizon (`-FRAC_PI_2` looking straight down).
    pub pitch: f32,
    /// Vertical field of view, radians.
    pub fov: f32,
    pub aspect: f32,
    /// Wall clock seconds for water ripples, wind sway, and clouds.
    pub time: f32,
}

impl View {
    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cy * cp, sy * cp, sp)
    }

    pub fn right(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        Vec3::new(sy, -cy, 0.0)
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward()).normalize()
    }

    /// Camera-relative view matrix (never degenerates even at pitch = ±90° nadir/zenith).
    fn turn(&self) -> Mat4 {
        let f = self.forward();
        let r = self.right();
        let u = r.cross(f);
        Mat4::from_cols(
            Vec4::new(r.x, u.x, -f.x, 0.0),
            Vec4::new(r.y, u.y, -f.y, 0.0),
            Vec4::new(r.z, u.z, -f.z, 0.0),
            Vec4::new(0.0, 0.0, 0.0, 1.0),
        )
    }

    /// Reversed-Z infinite perspective matrix operating on camera-relative positions (`world - eye`).
    fn relative_view_proj(&self, near: f32) -> Mat4 {
        let aspect = self.aspect.max(0.05);
        let fov = self.fov.clamp(0.1, 2.6);
        Mat4::perspective_infinite_reverse_rh(fov, aspect, near) * self.turn()
    }

    fn detail_scale(&self) -> f32 {
        (self.fov * 0.5).tan() * self.aspect.min(1.0) / (DETAIL_FOV * 0.5).tan()
    }
}

/// Which storm `Weather::highstorm` tells the strength of.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Storm {
    #[default]
    High = 0,
    /// From the west, with red lightning.
    Ever = 1,
    /// Each from its own side.
    Both = 2,
}

/// Where Nomon stands in the sky, as in `sky.wgsl`.
const NOMON: Vec3 = Vec3::new(-0.42, -0.66, 0.62);

/// Lighting and atmospheric state on Roshar.
#[derive(Clone, Copy, Debug)]
pub struct Weather {
    pub sun: Vec3,
    pub sun_light: Vec3,
    pub sky_light: Vec3,
    pub haze: Vec3,
    pub haze_per_metre: f32,
    pub wind: Vec2,
    /// `0.0` clear Roshar sky, `1.0` approaching Highstorm wall from the east.
    pub highstorm: f32,
    /// Share of the sky behind a layer of cloud in the colour of the haze.
    pub overcast: f32,
    /// `1.0` with stars, moonlight and lamps in the windows.
    pub night: f32,
    pub storm: Storm,
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            sun: Vec3::new(0.64, -0.51, 0.58).normalize(),
            sun_light: Vec3::new(2.95, 2.68, 2.24),
            sky_light: Vec3::new(0.27, 0.385, 0.585),
            haze: Vec3::new(0.54, 0.68, 0.86),
            haze_per_metre: 0.0000075,
            wind: Vec2::new(-1.0, 0.12).normalize(),
            highstorm: 0.0,
            overcast: 0.0,
            night: 0.0,
            storm: Storm::High,
        }
    }
}

impl Weather {
    /// Dramatic approaching Highstorm stormwall from the east (`highstorm: 0.78`):
    /// eerie low raking pre-storm twilight with a towering boiling eastern wall and lightning.
    pub fn highstorm() -> Self {
        Self {
            sun: Vec3::new(-0.55, -0.28, 0.36).normalize(),
            sun_light: Vec3::new(0.82, 0.86, 1.02),
            sky_light: Vec3::new(0.18, 0.23, 0.36),
            haze: Vec3::new(0.14, 0.18, 0.26),
            haze_per_metre: 0.00013,
            wind: Vec2::new(-1.0, 0.06).normalize(),
            highstorm: 0.78,
            overcast: 0.0,
            night: 0.0,
            storm: Storm::High,
        }
    }

    /// The Everstorm: the other way round, out of the west, with red lightning in black clouds.
    pub fn everstorm() -> Self {
        Self {
            sun: Vec3::new(0.50, -0.34, 0.40).normalize(),
            sun_light: Vec3::new(0.66, 0.54, 0.51),
            sky_light: Vec3::new(0.155, 0.135, 0.145),
            haze: Vec3::new(0.105, 0.080, 0.086),
            haze_per_metre: 0.00011,
            wind: Vec2::new(1.0, 0.06).normalize(),
            highstorm: 0.78,
            overcast: 0.0,
            night: 0.0,
            storm: Storm::Ever,
        }
    }

    /// Where the Everstorm runs into a Highstorm.
    pub fn clash() -> Self {
        Self {
            sun: Vec3::new(0.10, -0.52, 0.60).normalize(),
            sun_light: Vec3::new(0.46, 0.44, 0.52),
            sky_light: Vec3::new(0.135, 0.135, 0.175),
            haze: Vec3::new(0.10, 0.09, 0.115),
            haze_per_metre: 0.00016,
            wind: Vec2::new(-0.3, 1.0).normalize(),
            highstorm: 0.86,
            storm: Storm::Both,
            ..Self::default()
        }
    }

    /// A clear night. The light comes from Nomon, the brightest of the three moons.
    pub fn night() -> Self {
        Self {
            sun: NOMON.normalize(),
            sun_light: Vec3::new(0.185, 0.255, 0.370),
            sky_light: Vec3::new(0.030, 0.042, 0.072),
            haze: Vec3::new(0.013, 0.021, 0.040),
            haze_per_metre: 0.000012,
            night: 1.0,
            ..Self::default()
        }
    }

    /// The light of Shadesmar: a small, cold sun that never moves, low over the south-west.
    pub fn shadesmar() -> Self {
        Self {
            sun: Vec3::new(-0.42, -0.70, 0.50).normalize(),
            sun_light: Vec3::new(1.30, 1.34, 1.50),
            sky_light: Vec3::new(0.15, 0.18, 0.26),
            haze: Vec3::new(0.026, 0.034, 0.062),
            haze_per_metre: 0.000006,
            wind: Vec2::NEG_X,
            highstorm: 0.0,
            overcast: 0.0,
            night: 0.0,
            storm: Storm::High,
        }
    }

    /// Part of the way to other weather.
    pub fn towards(&self, other: &Self, share: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * share;
        Self {
            sun: self.sun.lerp(other.sun, share),
            sun_light: self.sun_light.lerp(other.sun_light, share),
            sky_light: self.sky_light.lerp(other.sky_light, share),
            haze: self.haze.lerp(other.haze, share),
            haze_per_metre: mix(self.haze_per_metre, other.haze_per_metre),
            wind: self.wind.lerp(other.wind, share),
            highstorm: mix(self.highstorm, other.highstorm),
            overcast: mix(self.overcast, other.overcast),
            night: mix(self.night, other.night),
            // Of the one that has a storm, or the nearer one.
            storm: match (self.highstorm > 0.0, other.highstorm > 0.0) {
                (true, false) => self.storm,
                (false, true) => other.storm,
                _ if share < 0.5 => self.storm,
                _ => other.storm,
            },
        }
    }

    /// The weather of a scene.
    pub fn of_scene(light: &SceneLight) -> Self {
        let sky = match light.sky {
            SceneSky::Clear => Self::default(),
            SceneSky::Highstorm => Self::highstorm(),
            SceneSky::HighstormImpact => Self::highstorm_impact(),
            SceneSky::Everstorm => Self::everstorm(),
            SceneSky::Clash => Self::clash(),
            SceneSky::Night => Self::night(),
        };
        Self {
            sun: light.sun.unwrap_or(sky.sun).normalize_or(sky.sun),
            sun_light: light.sun_light.unwrap_or(sky.sun_light),
            sky_light: light.sky_light.unwrap_or(sky.sky_light),
            haze: light.haze.unwrap_or(sky.haze),
            haze_per_metre: light.haze_per_metre.unwrap_or(sky.haze_per_metre),
            overcast: light.clouds,
            ..sky
        }
    }

    /// Full Highstorm stormwall impact (`highstorm: 1.0`):
    /// oppressive bruised twilight overhead, fierce eastern wind, torrential slanted rain,
    /// drenched glistening stone/roofs, retracted Roshar flora, and blazing Stormlight windows.
    pub fn highstorm_impact() -> Self {
        Self {
            sun: Vec3::new(-0.35, -0.20, 0.48).normalize(),
            sun_light: Vec3::new(0.38, 0.46, 0.68),
            sky_light: Vec3::new(0.11, 0.15, 0.25),
            haze: Vec3::new(0.09, 0.12, 0.18),
            haze_per_metre: 0.00025,
            wind: Vec2::new(-1.0, 0.04).normalize(),
            highstorm: 1.0,
            overcast: 0.0,
            night: 0.0,
            storm: Storm::High,
        }
    }
}

/// What there is to hear around someone, apart from the land itself. Ways lead from the listener.
#[derive(Clone, Debug, Default)]
pub struct Nearby {
    /// How many people, each counting less the further away they are, and where most of them are.
    pub people: f32,
    pub towards: Vec2,
    /// The loudest waterfall and its height.
    pub fall: Option<(Vec3, f32)>,
    /// Fires and how wide they are.
    pub fires: Vec<(Vec3, f32)>,
    pub lightning: Vec<Vec3>,
    /// Where something heavy trod, and how large it is.
    pub treads: Vec<(Vec3, f32)>,
    /// Where something called in the air, and where shafts met in a fight.
    pub cries: Vec<Vec3>,
    pub blows: Vec<Vec3>,
}

/// Per-frame LOD & rendering diagnostics.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub lod0_regions_drawn: usize,
    pub detail_nodes_drawn: usize,
    /// Finest level on screen.
    pub max_lod_active: u8,
    pub terrain_triangles: u64,
    pub shadow_cascades: usize,
    pub solid_instances: usize,
    pub flora_instances: usize,
    /// People, and their triangles.
    pub figures: usize,
    pub figure_triangles: usize,
    /// Of smoke, fire and the like.
    pub particles: usize,
    /// Terrain tiles in video memory, and how many fit.
    pub cached_zones: usize,
    pub terrain_slots: usize,
    /// Visible terrain leaves that the view calls for, and how many of those are loaded.
    pub tiles_wanted: usize,
    pub tiles_exact: usize,
    /// Most levels any visible leaf is short of its target.
    pub worst_lod_lag: u8,
    /// Missing tiles in view.
    pub streaming_queued: usize,
    /// Missing tiles including the surround and those needed soon.
    pub streaming_queued_all: usize,
    pub tile_uploads: usize,
    pub tile_upload_ms: f32,
    /// Largest texel on screen in pixels that is currently aimed for.
    pub texel_px: f32,
    /// Terrain tiles baked and abandoned by background threads since the start, and their CPU time.
    pub tiles_baked: u64,
    pub tiles_cancelled: u64,
    pub tile_cpu_ms: f64,
    pub object_cells: usize,
    /// Object cells that should be visible but are still being built.
    pub object_cells_queued: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FrameUniform {
    view_proj: [[f32; 4]; 4],
    view_proj_inv: [[f32; 4]; 4],
    shadow: [[[f32; 4]; 4]; 2],
    sun_dir_alt: [f32; 4],
    sun_light_c0: [f32; 4],
    sky_light_c1: [f32; 4],
    haze_density: [f32; 4],
    wind_time_storm: [f32; 4],
    eye_z_shadow: [f32; 4],
    world_uv_eye: [f32; 4],
    cascade_scale: [f32; 4],
    lod_eye: [f32; 4],
    realm: [f32; 4],
    extra: [f32; 4],
    light_at: [[f32; 4]; effects::LIGHTS],
    light_rgb: [[f32; 4]; effects::LIGHTS],
}

#[derive(Clone, Copy, PartialEq)]
struct InstanceKey {
    eye: DVec3,
    angles: [f32; 4],
    shadow_radius: f64,
    revision: u64,
}

pub struct Renderer {
    world: Arc<WorldPack>,
    weather: Weather,
    /// 0 in the physical world, 1 in Shadesmar.
    realm: f32,
    _textures: TextureSet,
    meshes: MeshLibrary,

    frame_buf: wgpu::Buffer,
    frame_bg: wgpu::BindGroup,
    shadow_frame_bufs: [wgpu::Buffer; 2],
    shadow_frame_bgs: [wgpu::BindGroup; 2],
    _shadow_tex: wgpu::Texture,
    shadow_layer_views: [wgpu::TextureView; 2],

    lod: LodManager,
    objects: ObjectManager,
    /// Camera and object revision of the current instance buffers.
    instance_key: Option<InstanceKey>,
    instance_counts: (usize, usize),
    sky: SkyRenderer,
    water: WaterRenderer,
    falls: FallRenderer,
    effects: EffectRenderer,
    terrain: TerrainRenderer,
    solids: SolidRenderer,
    flora: FloraRenderer,
    figures: FigureRenderer,
    /// Those that were asked for, and the people of the towns.
    guests: Vec<Figure>,
    crowd: Crowd,
    wild: wild::Wild,
    flocks: flocks::Flocks,
    settled_next: bool,
    ground_next: bool,
    detail_eye: Option<DVec3>,
}

impl Renderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        world: Arc<WorldPack>,
    ) -> Self {
        Self::with_terrain(device, queue, format, world, TerrainConfig::default())
    }

    /// `new` with an explicit terrain memory and thread budget.
    pub fn with_terrain(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        world: Arc<WorldPack>,
        config: TerrainConfig,
    ) -> Self {
        let maps = bake::bake_world(&world);
        Self::with_maps(device, queue, format, world, config, maps)
    }

    /// `with_terrain` with maps of the world made elsewhere, see `remote::map_jobs`.
    pub fn with_maps(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        world: Arc<WorldPack>,
        config: TerrainConfig,
        maps: WorldMaps,
    ) -> Self {
        let textures = textures::build_textures(device, queue);
        let meshes = meshes::build_meshes(device);

        // 2-cascade depth-only shadow map (2048 × 2048 × 2 layers, Depth32Float)
        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roshar shadow cascades"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 2,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });

        let shadow_array_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("roshar shadow array view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let shadow_layer_views = std::array::from_fn(|layer| {
            shadow_tex.create_view(&wgpu::TextureViewDescriptor {
                label: Some("roshar shadow layer view"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer as u32,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });

        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("roshar shadow sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roshar frame bgl"),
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
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let shadow_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roshar shadow frame bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roshar frame uniform"),
            size: size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("roshar frame bg"),
            layout: &frame_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });

        let shadow_frame_bufs = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("roshar shadow frame uniform"),
                size: size_of::<FrameUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let shadow_frame_bgs = std::array::from_fn(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("roshar shadow frame bg"),
                layout: &shadow_frame_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: shadow_frame_bufs[i].as_entire_binding(),
                }],
            })
        });

        let lod = LodManager::new(device, queue, world.clone(), config, maps);
        let objects = ObjectManager::new(world.clone());
        let sky = SkyRenderer::new(device, format, &frame_bgl);
        let water = WaterRenderer::new(device, format, &frame_bgl);
        let falls = FallRenderer::new(device, format, &frame_bgl, &world);
        let effects = EffectRenderer::new(device, format, &frame_bgl, &world);
        let terrain = TerrainRenderer::new(
            device,
            format,
            &frame_bgl,
            &shadow_frame_bgl,
            &lod,
            &textures,
        );
        let solids = SolidRenderer::new(device, format, &frame_bgl, &shadow_frame_bgl, &textures);
        let flora = FloraRenderer::new(device, format, &frame_bgl, &shadow_frame_bgl, &textures);

        let figures = FigureRenderer::new(device, format, &frame_bgl, &shadow_frame_bgl);

        Self {
            world,
            weather: Weather::default(),
            realm: 0.0,
            _textures: textures,
            meshes,
            frame_buf,
            frame_bg,
            shadow_frame_bufs,
            shadow_frame_bgs,
            _shadow_tex: shadow_tex,
            shadow_layer_views,
            lod,
            objects,
            instance_key: None,
            instance_counts: (0, 0),
            sky,
            water,
            falls,
            effects,
            terrain,
            solids,
            flora,
            figures,
            guests: Vec::new(),
            crowd: Crowd::new(),
            wild: wild::Wild::default(),
            flocks: flocks::Flocks::default(),
            settled_next: false,
            ground_next: false,
            detail_eye: None,
        }
    }

    /// Choose terrain detail as if the camera stood at `eye`, while still drawing from the real
    /// camera. Rendering one pose with the previous and the current eye isolates detail changes from
    /// camera motion.
    pub fn set_detail_eye(&mut self, eye: Option<DVec3>) {
        self.detail_eye = eye;
    }

    pub fn set_weather(&mut self, weather: Weather) {
        self.weather = weather;
    }

    /// Show another version of the world made by `WorldPack::with_scene` or `with_era`. Only what is in
    /// the area of the old and the new scene, or differs between the eras, is made again, in the
    /// background.
    pub fn set_world(&mut self, world: &Arc<WorldPack>) {
        if Arc::ptr_eq(world, &self.world) {
            return;
        }
        let changed: Vec<_> = [&self.world, world]
            .into_iter()
            .filter_map(|w| w.active_scene().map(|s| s.area()))
            .chain(self.world.era_shown().changes(world.era_shown()))
            .collect();
        self.world = world.clone();
        if !changed.is_empty() {
            self.lod.set_world(world.clone(), &changed);
            self.objects.set_world(world.clone(), &changed);
            self.effects.set_world(world);
            self.figures.set_world();
            self.crowd.set_world();
            self.wild.set_world();
            self.flocks.set_world();
        }
    }

    /// People to show, from now on. One that keeps its place in the list is followed from frame to frame.
    pub fn set_figures(&mut self, figures: &[Figure]) {
        // At once, so that others put in their place do not go on with their steps.
        self.figures.set([figures, &[], &[], &[]]);
        self.guests = figures.to_vec();
    }

    /// The one figure whose pose its owner makes, or nobody. The people of the towns walk around it.
    pub fn set_walker(&mut self, walker: Option<(figures::Figure, roshar_figure::Pose)>) {
        self.crowd.guest = walker.map(|(f, _)| f.state.pos);
        self.figures.set_posed(walker);
    }

    /// What is near the camera and makes a sound, with the lightning since a time until that of the view.
    pub fn nearby(&self, view: &View, since: f32) -> Nearby {
        const FAR_M: f64 = 8_000.0;
        if self.realm > 0.5 {
            return Nearby::default();
        }
        let eye = view.eye;
        let mut near = Nearby {
            fall: self.falls.loudest(eye),
            lightning: (self.effects)
                // Nothing late, if nobody listened for a while.
                .lightning(eye, FAR_M, (since.max(view.time - 0.5), view.time))
                .collect(),
            fires: self.effects.fires(eye, 400.0).collect(),
            blows: (self.crowd)
                .blows(eye, (since.max(view.time - 0.5), view.time))
                .collect(),
            cries: (self.flocks)
                .cries(eye, (since.max(view.time - 0.5), view.time))
                .collect(),
            treads: (self.figures)
                .treads(eye, (since.max(view.time - 0.5), view.time))
                .collect(),
            ..Nearby::default()
        };
        for f in self.guests.iter().chain(&self.crowd.figures) {
            if f.beast.is_some() || f.thing.is_some() {
                continue;
            }
            // Only the way along the ground: they are there because that is near.
            let way = (f.state.pos - eye.truncate()).as_vec2();
            let share = 1.0 / (1.0 + way.length_squared() / 64.0);
            near.people += share;
            near.towards += way.normalize_or_zero() * share;
        }
        near
    }

    /// What someone on foot at `mid` can walk on and run into, once all of that is loaded.
    pub fn obstacles(&self, mid: DVec2, shadesmar: bool) -> Option<Obstacles> {
        Obstacles::loaded(&self.objects, mid, shadesmar)
    }

    pub fn weather(&self) -> Weather {
        self.weather
    }

    /// How far the way from the physical world (0) into Shadesmar (1) has gone.
    pub fn set_realm(&mut self, share: f32) {
        self.realm = share.clamp(0.0, 1.0);
        self.lod.realm = match self.realm {
            0.0 => Realm::Physical,
            1.0 => Realm::Shadesmar,
            _ => Realm::Between,
        };
    }

    /// Bytes of video memory used by terrain maps.
    pub fn terrain_bytes(&self) -> u64 {
        self.lod.atlas.bytes()
    }

    /// Make the next `prepare` bake and upload everything it needs before returning, for complete
    /// headless captures.
    pub fn settle(&mut self) {
        self.settled_next = true;
    }

    /// Something that is missing, for a `remote::Workshop` to make. Every ticket has to come back with
    /// the answer to its job.
    pub fn take_job(&mut self) -> Option<(remote::Ticket, Vec<u8>)> {
        use remote::{Asked, Ticket, cell_job, tile_job};
        // In turn, so that neither the ground nor what stands on it waits for all of the other.
        self.ground_next = !self.ground_next;
        for ground in [self.ground_next, !self.ground_next] {
            if ground && let Some((id, version, world)) = self.lod.take() {
                return Some((Ticket(Asked::Tile(id, version)), tile_job(id, world)));
            }
            if !ground && let Some((request, world)) = self.objects.take() {
                let job = cell_job(&request, &world);
                return Some((Ticket(Asked::Cell(request.id, world)), job));
            }
        }
        None
    }

    pub fn finish_job(&mut self, ticket: remote::Ticket, answer: &[u8]) {
        use remote::{Asked, cell_answer, tile_answer};
        match ticket.0 {
            Asked::Tile(id, version) => self.lod.give(id, tile_answer(answer), version),
            Asked::Cell(id, world) => self.objects.give(id, cell_answer(answer), world),
        }
    }

    /// Build tiles and objects that are missing for about this long. Only for programs without threads, between
    /// two frames; elsewhere there is nothing to do.
    pub fn work(&mut self, budget: std::time::Duration) {
        let start = web_time::Instant::now();
        let mut busy = true;
        while busy && start.elapsed() < budget {
            busy = self.objects.work();
            if start.elapsed() < budget {
                busy |= self.lod.work();
            }
        }
    }

    /// Update quadtree LOD selection, upload per-frame uniforms & shadow cascades.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &View,
        width: u32,
        height: u32,
    ) -> FrameStats {
        let stats = self.prepare_uploads(device, queue, encoder, view, width, height);
        for layer in 0..stats.shadow_cascades {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("roshar shadow cascade pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_layer_views[layer],
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            self.terrain
                .draw_shadow(&mut pass, &self.shadow_frame_bgs[layer], layer);
            self.solids
                .draw_shadow(&mut pass, &self.shadow_frame_bgs[layer], &self.meshes);
            if layer == 0 {
                self.figures
                    .draw_shadow(&mut pass, &self.shadow_frame_bgs[layer]);
                self.flora
                    .draw_shadow(&mut pass, &self.shadow_frame_bgs[layer], &self.meshes);
            }
        }
        stats
    }

    /// Select detail, upload tiles, and prepare draw data without rendering.
    /// Submit this encoder before preparing the next frame, even when no
    /// drawing is needed (the headless streaming benchmark).
    pub fn prepare_uploads(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &View,
        width: u32,
        height: u32,
    ) -> FrameStats {
        let mut view = *view;
        if width > 0 && height > 0 {
            view.aspect = width as f32 / height as f32;
        }

        let alt = self.camera_altitude(&view);
        // It grows dark first.
        let dark = (self.realm * 2.2).min(1.0);
        let dark = dark * dark * (3.0 - 2.0 * dark);
        let weather = self.weather.towards(&Weather::shadesmar(), dark);
        let near = dynamic_near(alt);
        let view_proj = view.relative_view_proj(near);
        let view_proj_inv = view_proj.inverse();
        let frustum = Frustum::from_view_proj(view_proj);
        let detail_scale = view.detail_scale();

        let (c0_end, c1_end) = shadow_cascade_ends(alt);
        let c1_end = c1_end.max(roshar_gen::shade_reach_m(view.eye));
        let shadows_active = alt < 15_000.0;
        let shadow_strength = if shadows_active {
            1.0 - ((alt as f32 - 10_000.0) / 5_000.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let shadow_radius = if shadows_active { c1_end as f64 } else { 0.0 };

        let settle = std::mem::take(&mut self.settled_next);
        let focal_px = height.max(1) as f64 * 0.5 / (view.fov as f64 * 0.5).tan();
        let detail_view = View {
            eye: self.detail_eye.unwrap_or(view.eye),
            ..view
        };
        let active = self.lod.update(
            queue,
            &detail_view,
            &frustum,
            near,
            focal_px,
            shadow_radius,
            if settle {
                Mode::Settle(device)
            } else {
                Mode::Stream(encoder)
            },
        );

        // Build 2 camera-relative texel-snapped shadow cascade matrices
        let sun_dir = weather
            .sun
            .normalize_or(Vec3::new(0.5, -0.4, 0.7).normalize());
        let (shadow_mat0, texel0, depth_scale0) = build_cascade_matrix(&view, sun_dir, c0_end);
        let (shadow_mat1, texel1, depth_scale1) = build_cascade_matrix(&view, sun_dir, c1_end);
        let cascades = [shadow_mat0, shadow_mat1];
        let terrain_triangles = self.terrain.prepare(
            device,
            queue,
            &view,
            &active,
            if shadows_active { &cascades } else { &[] },
        );
        self.objects.shadesmar = self.realm > 0.0;
        self.objects
            .update(&view, &frustum, detail_scale, shadow_radius, settle);
        // Instances are camera-relative, so they stay valid while neither camera nor cells change.
        let key = self.objects.revision().map(|revision| InstanceKey {
            eye: view.eye,
            angles: [view.yaw, view.pitch, view.fov, view.aspect],
            shadow_radius,
            revision,
        });
        if key.is_none() || key != self.instance_key {
            self.instance_key = key;
            let cells = self.objects.draw_cells();
            self.instance_counts = (
                self.solids.prepare(
                    device,
                    queue,
                    &self.world,
                    &view,
                    &frustum,
                    cells,
                    detail_scale,
                    shadow_radius,
                ),
                self.flora.prepare(
                    device,
                    queue,
                    &view,
                    &frustum,
                    cells,
                    detail_scale,
                    if shadows_active { c0_end as f64 } else { 0.0 },
                ),
            );
        }
        let (solid_instances, flora_instances) = self.instance_counts;
        if self.realm == 0.0 {
            let settled = settle;
            self.crowd.update(
                &self.world,
                &self.objects,
                &mut self.figures.ground,
                view.eye,
                &weather,
                view.time,
                settled,
            );
            self.wild
                .update(&self.world, view.eye, &weather, view.time, settled);
            self.flocks
                .update(&self.world, view.eye, &weather, view.time, settled);
        } else {
            self.crowd.figures.clear();
            self.wild.figures.clear();
            self.flocks.figures.clear();
        }
        // Groups in the open change less often than people, so they come before them.
        (self.figures).set([
            &self.guests,
            &self.wild.figures,
            &self.crowd.figures,
            // Their pose does not depend on the one before.
            &self.flocks.figures,
        ]);
        let figures = self.figures.prepare(
            device,
            queue,
            &self.world,
            &view,
            &frustum,
            focal_px as f32,
            if shadows_active { c0_end } else { 0.0 },
        );
        self.water.prepare(queue, &view);
        self.falls.prepare(queue, &view, &frustum);
        let lights = self
            .effects
            .prepare(queue, &view, &frustum, focal_px as f32);
        let light = |i: usize| lights.get(i).copied().unwrap_or_default();

        // The shader thins clear air with height; a storm's murk thins with the camera's altitude.
        let alt_f = alt as f32;
        let murk = (weather.highstorm * 2.0).clamp(0.0, 1.0);
        let eff_haze = weather.haze_per_metre / (1.0 + murk * (alt_f / 12_000.0).powf(1.65));

        let wind = weather.wind.normalize_or(Vec2::NEG_X);
        let eye_u = (view.eye.x / WORLD_WIDTH_M) as f32;
        let eye_v = (view.eye.y / WORLD_HEIGHT_M) as f32;

        let main_uniform = FrameUniform {
            view_proj: view_proj.to_cols_array_2d(),
            view_proj_inv: view_proj_inv.to_cols_array_2d(),
            shadow: [
                shadow_mat0.to_cols_array_2d(),
                shadow_mat1.to_cols_array_2d(),
            ],
            sun_dir_alt: [sun_dir.x, sun_dir.y, sun_dir.z, alt_f],
            sun_light_c0: [
                weather.sun_light.x,
                weather.sun_light.y,
                weather.sun_light.z,
                c0_end,
            ],
            sky_light_c1: [
                weather.sky_light.x,
                weather.sky_light.y,
                weather.sky_light.z,
                c1_end,
            ],
            haze_density: [weather.haze.x, weather.haze.y, weather.haze.z, eff_haze],
            wind_time_storm: [wind.x, wind.y, view.time, weather.highstorm.clamp(0.0, 1.0)],
            eye_z_shadow: [
                view.eye.z as f32,
                shadow_strength,
                1.0 / SHADOW_SIZE as f32,
                detail_scale,
            ],
            world_uv_eye: [
                eye_u,
                eye_v,
                (1.0 / WORLD_WIDTH_M) as f32,
                (1.0 / WORLD_HEIGHT_M) as f32,
            ],
            cascade_scale: [texel0, texel1, depth_scale0, depth_scale1],
            lod_eye: (detail_view.eye - view.eye)
                .as_vec3()
                .extend(0.0)
                .to_array(),
            realm: [self.realm, (alt_f * 1.2).max(150.0), dark, weather.night],
            extra: [
                lights.len() as f32,
                weather.storm as u8 as f32,
                1.0 / focal_px as f32,
                weather.overcast,
            ],
            light_at: std::array::from_fn(|i| light(i).0),
            light_rgb: std::array::from_fn(|i| light(i).1),
        };
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&main_uniform));

        // Stage shadow uniforms only while the cascades are active.
        if shadows_active {
            for (layer, &mat) in cascades.iter().enumerate() {
                let mut shadow_u = main_uniform;
                shadow_u.view_proj = mat.to_cols_array_2d();
                queue.write_buffer(
                    &self.shadow_frame_bufs[layer],
                    0,
                    bytemuck::bytes_of(&shadow_u),
                );
            }
        }

        let (lod, pool) = (self.lod.stats(), self.lod.pool_stats());
        let drawn = |region: bool| {
            active
                .tiles
                .iter()
                .filter(|t| t.seen && t.tier.is_some() == region)
                .count()
        };
        FrameStats {
            lod0_regions_drawn: drawn(true),
            detail_nodes_drawn: drawn(false),
            max_lod_active: lod.finest,
            terrain_triangles,
            shadow_cascades: if shadows_active { cascades.len() } else { 0 },
            solid_instances,
            flora_instances,
            figures,
            figure_triangles: self.figures.triangles,
            particles: self.effects.count(),
            cached_zones: self.lod.loaded(),
            terrain_slots: self.lod.atlas.slots,
            tiles_wanted: lod.wanted,
            tiles_exact: lod.exact,
            worst_lod_lag: lod.worst_lag,
            streaming_queued: lod.queued,
            streaming_queued_all: lod.queued_all,
            tile_uploads: lod.uploads,
            tile_upload_ms: lod.upload_ms as f32,
            texel_px: lod.tau as f32,
            tiles_baked: pool.baked,
            tiles_cancelled: pool.cancelled,
            tile_cpu_ms: pool.busy_ms,
            object_cells: self.objects.cached(),
            object_cells_queued: self.objects.queued(),
        }
    }

    /// Record world draw passes into the host's main MSAA color + reversed-Z depth pass.
    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        self.draw_layers(pass, Self::ALL_LAYERS);
    }

    /// Bit per layer in `draw_layers`: terrain, solids and people, flora, water, sky, effects.
    pub const ALL_LAYERS: u8 = 0b11_1111;

    /// `draw` restricted to a layer mask, so profiling can attribute GPU cost.
    pub fn draw_layers<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, mask: u8) {
        // Draw opaque world geometry first so early-Z skips covered sky pixels
        if mask & 1 != 0 {
            self.terrain.draw(pass, &self.frame_bg);
        }
        if mask & 2 != 0 {
            self.solids.draw(pass, &self.frame_bg, &self.meshes);
            self.figures.draw(pass, &self.frame_bg);
        }
        if mask & 4 != 0 {
            self.flora.draw(pass, &self.frame_bg, &self.meshes);
        }
        if mask & 8 != 0 {
            self.water.draw(pass, &self.frame_bg);
        }
        if mask & 16 != 0 {
            self.sky.draw(pass, &self.frame_bg);
        }
        // Translucent, so after everything it may stand in front of.
        if mask & 8 != 0 {
            self.falls.draw(pass, &self.frame_bg);
        }
        if mask & 32 != 0 {
            self.effects.draw(pass, &self.frame_bg);
        }
    }

    fn camera_altitude(&self, view: &View) -> f64 {
        let xy = view.eye.truncate();
        let ground = roshar_gen::shadesmar::ground_between(&self.world, xy, self.realm);
        (view.eye.z - ground).max(0.5)
    }
}

fn dynamic_near(alt: f64) -> f32 {
    (alt * 0.0005).clamp(0.15, 2500.0) as f32
}

fn shadow_cascade_ends(alt: f64) -> (f32, f32) {
    let c0 = (alt as f32 * 0.95).clamp(90.0, 2200.0);
    let c1 = (c0 * 5.5).clamp(550.0, 14000.0);
    (c0, c1)
}

/// Build a camera-relative orthographic shadow cascade matrix with world-space texel snapping.
fn build_cascade_matrix(view: &View, sun_dir: Vec3, cascade_end: f32) -> (Mat4, f32, f32) {
    let light_fwd = -sun_dir.normalize();
    let up_hint = if light_fwd.z.abs() > 0.97 {
        Vec3::Y
    } else {
        Vec3::Z
    };
    let light_right = light_fwd.cross(up_hint).normalize();
    let light_up = light_right.cross(light_fwd).normalize();

    let light_view = Mat4::look_to_rh(Vec3::ZERO, light_fwd, light_up);
    let radius = cascade_end * 0.65;
    let center_rel = view.forward() * (cascade_end * 0.40);

    // Snap cascade XY center in world-space light coordinates so shadows never swim
    let texel_m = (2.0 * radius) / SHADOW_SIZE as f32;
    let texel_d = texel_m as f64;
    let world_center = view.eye + center_rel.as_dvec3();
    let lr_d = light_right.as_dvec3();
    let lu_d = light_up.as_dvec3();
    let wx = world_center.dot(lr_d);
    let wy = world_center.dot(lu_d);
    let snap_dx = ((wx / texel_d).floor() * texel_d - wx) as f32;
    let snap_dy = ((wy / texel_d).floor() * texel_d - wy) as f32;

    let c_ls = (light_view * center_rel.extend(1.0)).truncate();
    let cx = c_ls.x + snap_dx;
    let cy = c_ls.y + snap_dy;

    let depth_pad = radius * 2.5 + 3500.0;
    let near = -(c_ls.z + depth_pad);
    let far = -(c_ls.z - depth_pad);
    let proj = Mat4::orthographic_rh(
        cx - radius,
        cx + radius,
        cy - radius,
        cy + radius,
        near,
        far,
    );
    let depth_scale = 1.0 / (2.0 * depth_pad);
    (proj * light_view, texel_m, depth_scale)
}

/// The compiled pack, when it has been built. All tests share it: loading takes seconds.
#[cfg(test)]
fn real_world() -> Option<Arc<WorldPack>> {
    static WORLD: std::sync::OnceLock<Option<Arc<WorldPack>>> = std::sync::OnceLock::new();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../world/build/roshar.world"
    );
    WORLD
        .get_or_init(|| {
            let world = roshar_pack::codec::decode_world(&std::fs::read(path).ok()?).unwrap();
            roshar_gen::prepare_world(&world).unwrap();
            Some(Arc::new(world))
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn view_nadir_has_no_nans() {
        let view = View {
            eye: DVec3::new(2_600_000.0, 1_500_000.0, 3_500_000.0),
            yaw: FRAC_PI_2,
            pitch: -FRAC_PI_2,
            fov: 60_f32.to_radians(),
            aspect: 16.0 / 9.0,
            time: 0.0,
        };
        let near = dynamic_near(3_500_000.0);
        assert!((1000.0..=2500.0).contains(&near));
        let vp = view.relative_view_proj(near);
        assert!(vp.to_cols_array().iter().all(|v| v.is_finite()));

        // A point directly below camera should project inside frustum
        let frustum = Frustum::from_view_proj(vp);
        assert!(frustum.intersects_aabb(
            Vec3::new(-1000.0, -1000.0, -3_500_000.0),
            Vec3::new(1000.0, 1000.0, -3_490_000.0),
        ));
    }

    #[test]
    fn dynamic_near_scales_from_ground_to_orbit() {
        assert!((dynamic_near(1.7) - 0.15).abs() < 1e-5);
        assert!((dynamic_near(45.0) - 0.15).abs() < 1e-5);
        assert!(dynamic_near(35_000.0) > 10.0 && dynamic_near(35_000.0) < 25.0);
        assert!(dynamic_near(3_500_000.0) > 1500.0 && dynamic_near(3_500_000.0) <= 2500.0);
    }

    #[test]
    fn shadow_cascade_matrix_is_finite_and_in_range() {
        let view = View {
            eye: DVec3::new(4_100_000.0, 1_700_000.0, 350.0),
            yaw: 0.4,
            pitch: -0.3,
            fov: 55_f32.to_radians(),
            aspect: 16.0 / 9.0,
            time: 1.0,
        };
        let sun = Weather::default().sun;
        let (mat, texel, depth_scale) = build_cascade_matrix(&view, sun, 120.0);
        assert!(mat.to_cols_array().iter().all(|v| v.is_finite()));
        assert!(texel > 0.0 && depth_scale > 0.0);
        // Camera-relative origin (0,0,0) should land inside [0..1] depth
        let p = mat * Vec4::new(0.0, 0.0, 0.0, 1.0);
        assert!(
            p.z > 0.0 && p.z < 1.0,
            "origin z in shadow clip was {}",
            p.z
        );
    }

    #[test]
    fn weather_highstorm_presets_have_distinct_intensities() {
        let clear = Weather::default();
        let approaching = Weather::highstorm();
        let impact = Weather::highstorm_impact();
        assert_eq!(clear.highstorm, 0.0);
        assert!((approaching.highstorm - 0.78).abs() < 1e-5);
        assert!((impact.highstorm - 1.0).abs() < 1e-5);
        assert!(impact.haze_per_metre > approaching.haze_per_metre);
        assert!(impact.sun_light.length() < approaching.sun_light.length());
    }
}
