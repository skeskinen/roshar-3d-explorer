//! Procedural array textures for Roshar terrain, architecture, and flora.
//!
//! Zero external image
//! downloads; every ground cover, stone/crem/timber/bronze surface, and flora
//! bark/foliage layer is synthesized deterministically on CPU at load time
//! and uploaded as mipmapped `texture_2d_array`s.

mod flora;
mod ground;
mod surfaces;

use roshar_pack::{FloraSpecies, Ground, Material};

pub const GROUND_TEX_SIZE: u32 = 256;
pub const SURFACE_TEX_SIZE: u32 = 256;
pub const FLORA_TEX_SIZE: u32 = 256;

/// Number of layers in `flora_array`: bark + foliage per species (2 × FloraSpecies::COUNT).
pub const FLORA_ARRAY_LAYERS: usize = FloraSpecies::COUNT * 2;

pub(crate) type Rgb = [f32; 3];

pub struct TextureSet {
    pub ground_array: wgpu::TextureView,
    pub ground_normal_array: wgpu::TextureView,
    pub surface_array: wgpu::TextureView,
    pub flora_array: wgpu::TextureView,
    pub linear_sampler: wgpu::Sampler,
    pub material_sampler: wgpu::Sampler,
}

/// Mean linear RGB color for each ground material (used for orbital / distant tinting).
/// Calibrated directly to the synthesized `ground_array` layers so LOD transitions are seamless.
pub fn ground_mean_rgb(ground: Ground) -> [f32; 3] {
    ground::mean_linear_rgb(ground)
}

/// Mean linear RGB color for each Roshar flora species (used for distant canopy shells).
/// Calibrated directly to the synthesized `flora_array` foliage layers.
pub fn flora_mean_rgb(species: FloraSpecies) -> [f32; 3] {
    flora::mean_linear_rgb(species)
}

/// Relative brightness of the ground textures projected over a 32 m patch.
pub(crate) struct GrainMip {
    pub side: usize,
    pub layers: Vec<Vec<f32>>,
}

static GRAIN: std::sync::OnceLock<Vec<GrainMip>> = std::sync::OnceLock::new();

fn grain_level(texel: f32) -> usize {
    ((texel * GROUND_TEX_SIZE as f32 / 32.0).log2().round() as usize)
        .min(GROUND_TEX_SIZE.ilog2() as usize)
}

fn first_grain_level() -> usize {
    grain_level(roshar_gen::texel_m(roshar_gen::TILE_MAX_LOD) as f32)
}

fn extract_grain(mips: &[Vec<Vec<u8>>]) -> Vec<GrainMip> {
    // Only keep the mip levels a tile can reach. At 0.5 m per texel this starts at 64x64.
    (first_grain_level()..mips[0].len())
        .map(|level| GrainMip {
            side: (GROUND_TEX_SIZE >> level) as usize,
            layers: mips
                .iter()
                .map(|chain| {
                    let mean = srgb_u8_to_linear(chain.last().expect("mips")[1]).max(1e-3);
                    chain[level]
                        .chunks_exact(4)
                        .map(|p| srgb_u8_to_linear(p[1]) / mean)
                        .collect()
                })
                .collect(),
        })
        .collect()
}

pub(crate) fn ground_grain(texel: f32) -> Option<&'static GrainMip> {
    if texel >= 8.0 {
        return None;
    }
    // CPU-only tile bakes can also run without an initialized renderer.
    let mips = GRAIN.get_or_init(|| extract_grain(&generate_ground_mips()));
    Some(&mips[grain_level(texel).saturating_sub(first_grain_level())])
}

pub fn build_textures(device: &wgpu::Device, queue: &wgpu::Queue) -> TextureSet {
    let ground_mips = generate_ground_mips();
    // Otherwise the first close-up tile would generate the entire ground array again
    // while all the other fine tile workers wait on the same lock.
    GRAIN.get_or_init(|| extract_grain(&ground_mips));
    let ground_normal_mips = generate_ground_normal_mips();
    let surface_mips = generate_surface_mips();
    let flora_mips = generate_flora_mips();

    let ground_array = upload_array_texture(
        device,
        queue,
        "roshar ground array",
        GROUND_TEX_SIZE,
        GROUND_TEX_SIZE,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        &ground_mips,
    );
    let ground_normal_array = upload_array_texture(
        device,
        queue,
        "roshar ground normal array",
        GROUND_TEX_SIZE,
        GROUND_TEX_SIZE,
        wgpu::TextureFormat::Rgba8Unorm,
        &ground_normal_mips,
    );
    let surface_array = upload_array_texture(
        device,
        queue,
        "roshar surface array",
        SURFACE_TEX_SIZE,
        SURFACE_TEX_SIZE,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        &surface_mips,
    );
    let flora_array = upload_array_texture(
        device,
        queue,
        "roshar flora array",
        FLORA_TEX_SIZE,
        FLORA_TEX_SIZE,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        &flora_mips,
    );

    let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("roshar linear clamp sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });

    let material_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("roshar material repeat sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: 4,
        ..Default::default()
    });

    TextureSet {
        ground_array,
        ground_normal_array,
        surface_array,
        flora_array,
        linear_sampler,
        material_sampler,
    }
}

pub(crate) fn generate_ground_mips() -> Vec<Vec<Vec<u8>>> {
    let size = GROUND_TEX_SIZE as usize;
    par_map(&Ground::ALL, |&g| {
        let base = ground::generate(g, size);
        build_mips(base, size, size, false)
    })
}

pub(crate) fn generate_ground_normal_mips() -> Vec<Vec<Vec<u8>>> {
    let size = GROUND_TEX_SIZE as usize;
    par_map(&Ground::ALL, |&g| {
        let base = ground::generate_normal_roughness(g, size);
        build_normal_mips(base, size, size)
    })
}

pub(crate) fn generate_surface_mips() -> Vec<Vec<Vec<u8>>> {
    let size = SURFACE_TEX_SIZE as usize;
    let mut layers = par_map(&Material::ALL, |&m| {
        let base = surfaces::generate(m, size);
        build_mips(base, size, size, false)
    });
    // `BOULDER`, after those of the materials.
    layers.push(build_mips(surfaces::boulder(size), size, size, false));
    layers
}

pub(crate) fn generate_flora_mips() -> Vec<Vec<Vec<u8>>> {
    let size = FLORA_TEX_SIZE as usize;
    let jobs: Vec<(FloraSpecies, bool)> = FloraSpecies::ALL
        .into_iter()
        .flat_map(|s| [(s, false), (s, true)])
        .collect();
    par_map(&jobs, |&(species, is_foliage)| {
        let base = if is_foliage {
            flora::generate_foliage(species, size)
        } else {
            flora::generate_bark(species, size)
        };
        build_mips(base, size, size, is_foliage)
    })
}

fn array_layers(width: u32, height: u32, wanted: u32) -> u32 {
    let wanted = wanted.max(1);
    if wanted == 1 || (width == height && wanted.is_multiple_of(6)) {
        wanted + 1
    } else {
        wanted
    }
}

fn upload_array_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    layers: &[Vec<Vec<u8>>],
) -> wgpu::TextureView {
    let mip_level_count = width.max(height).ilog2() + 1;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: array_layers(width, height, layers.len() as u32),
        },
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    for (layer_idx, chain) in layers.iter().enumerate() {
        let mut w = width;
        let mut h = height;
        for (mip, pixels) in chain.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer_idx as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
    }

    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(label),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// Shared procedural noise, color, stroke, and mipmap primitives
// ---------------------------------------------------------------------------

pub(crate) fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

pub(crate) fn unit(x: u32) -> f32 {
    (hash(x) >> 8) as f32 / (1u32 << 24) as f32
}

/// Seamless periodic value noise repeating every `period[0]` across and `period[1]` up.
pub(crate) fn stretched_noise(u: f32, v: f32, period: [u32; 2], seed: u32) -> f32 {
    let axis = |t: f32, cells: u32, salt: u32| {
        let cells = cells.max(1);
        let x = t * cells as f32;
        let k = x.floor() as i32;
        let a = k.rem_euclid(cells as i32) as u32;
        let b = if a + 1 == cells { 0 } else { a + 1 };
        let f = x - k as f32;
        (
            a.wrapping_mul(salt),
            b.wrapping_mul(salt),
            f * f * (3.0 - 2.0 * f),
        )
    };
    let (west, east, s) = axis(u, period[0], 0x9e37_79b9);
    let (south, north, t) = axis(v, period[1], 0x85eb_ca6b);
    let row = |y| {
        let left = unit(west ^ y ^ seed);
        let right = unit(east ^ y ^ seed);
        left + (right - left) * s
    };
    let lo = row(south);
    lo + (row(north) - lo) * t
}

pub(crate) fn fbm(u: f32, v: f32, period: u32, octaves: u32, seed: u32) -> f32 {
    stretched_fbm(u, v, [period, period], octaves, seed)
}

pub(crate) fn stretched_fbm(u: f32, v: f32, period: [u32; 2], octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    for octave in 0..octaves {
        let p = [period[0] << octave, period[1] << octave];
        sum += weight * stretched_noise(u, v, p, seed.wrapping_add(octave * 131));
        total += weight;
        weight *= 0.5;
    }
    sum / total
}

pub(crate) fn ridged_fbm(u: f32, v: f32, period: [u32; 2], octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    for octave in 0..octaves {
        let p = [period[0] << octave, period[1] << octave];
        let n = stretched_noise(u, v, p, seed.wrapping_add(octave * 197));
        let ridge = 1.0 - (n * 2.0 - 1.0).abs();
        sum += weight * ridge * ridge;
        total += weight;
        weight *= 0.5;
    }
    sum / total
}

/// Seamless periodic 2D Voronoi returning `(edge_dist, cell_dist, cell_tone, cell_hash)`.
/// `edge_dist` is `sqrt(second) - sqrt(first)` (0 right on cell boundaries).
pub(crate) fn voronoi(
    u: f32,
    v: f32,
    cells: [u32; 2],
    jitter: f32,
    seed: u32,
) -> (f32, f32, f32, u32) {
    let gx = u.rem_euclid(1.0) * cells[0] as f32;
    let gy = v.rem_euclid(1.0) * cells[1] as f32;
    let ix = gx.floor() as i32;
    let iy = gy.floor() as i32;

    let mut d1 = f32::INFINITY;
    let mut d2 = f32::INFINITY;
    let mut best_tone = 0.5;
    let mut best_key = 0u32;

    for dy in -1..=1 {
        let ny = (iy + dy).rem_euclid(cells[1] as i32) as u32;
        for dx in -1..=1 {
            let nx = (ix + dx).rem_euclid(cells[0] as i32) as u32;
            let key = seed ^ nx.wrapping_mul(0x9e37_79b9) ^ ny.wrapping_mul(0x85eb_ca6b);
            let ox = 0.5 + (unit(key) - 0.5) * jitter;
            let oy = 0.5 + (unit(key.wrapping_add(17)) - 0.5) * jitter;
            let cx = (ix + dx) as f32 + ox;
            let cy = (iy + dy) as f32 + oy;
            let d = (cx - gx) * (cx - gx) + (cy - gy) * (cy - gy);
            if d < d1 {
                d2 = d1;
                d1 = d;
                best_tone = unit(key.wrapping_add(53));
                best_key = key;
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    let f1 = d1.sqrt();
    let f2 = d2.sqrt();
    (f2 - f1, f1, best_tone, best_key)
}

pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

pub(crate) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

pub(crate) fn scaled(c: Rgb, k: f32) -> Rgb {
    [
        (c[0] * k).clamp(0.0, 1.0),
        (c[1] * k).clamp(0.0, 1.0),
        (c[2] * k).clamp(0.0, 1.0),
    ]
}

pub(crate) fn step(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn srgb_u8_to_linear(v: u8) -> f32 {
    let s = v as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_to_srgb_u8(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let s = if l <= 0.0031308 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

pub(crate) fn opaque(size: usize, texel: impl Fn(f32, f32) -> Rgb) -> Vec<u8> {
    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        let v = (y as f32 + 0.5) / size as f32;
        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            let c = texel(u, v);
            out.extend([
                (c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                (c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                (c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                255,
            ]);
        }
    }
    out
}

/// Seamless-wrapping painterly fleck/pebble/blade stroke.
pub(crate) fn fleck(
    tile: &mut [u8],
    size: usize,
    centre: [f32; 2],
    angle: f32,
    extent: [f32; 2],
    colour: Rgb,
) {
    let [x, y] = centre;
    let [length, width] = extent;
    let (s, c) = angle.sin_cos();
    let dx = length * c.abs() + width * s.abs() + 1.0;
    let dy = length * s.abs() + width * c.abs() + 1.0;
    let taper = if width < 1.0 { 0.75 } else { 0.32 };
    let sz_i = size as i32;
    for iy in (y - dy).floor() as i32..=(y + dy).ceil() as i32 {
        let wy = iy.rem_euclid(sz_i) as usize;
        for ix in (x - dx).floor() as i32..=(x + dx).ceil() as i32 {
            let (u, v) = (ix as f32 - x, iy as f32 - y);
            let along = (c * u + s * v) / length.max(0.25);
            let across = c * v - s * u;
            let edge = (width * (1.0 - taper * along.abs()) - across.abs())
                .min((1.0 - along.abs()) * length);
            if edge <= -0.5 {
                continue;
            }
            let wx = ix.rem_euclid(sz_i) as usize;
            let at = (wy * size + wx) * 4;
            let light = 1.0 + 0.16 * (u - v) / length.max(0.5);
            let amount = (edge + 0.5).min(1.0);
            for k in 0..3 {
                let base = tile[at + k] as f32;
                let target = (colour[k] * 255.0 * light).clamp(0.0, 255.0);
                tile[at + k] = (base + (target - base) * amount).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Square RGBA canvas built from soft strokes and tapered leaf marks.
pub(crate) struct Canvas {
    size: usize,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    pub(crate) fn new(size: usize) -> Self {
        Self {
            size,
            pixels: vec![[0.0; 4]; size * size],
        }
    }

    pub(crate) fn stroke(&mut self, a: [f32; 2], b: [f32; 2], width: f32, colour: Rgb) {
        self.mark(a, b, width, colour, false);
    }

    pub(crate) fn leaf(&mut self, a: [f32; 2], b: [f32; 2], width: f32, colour: Rgb) {
        self.mark(a, b, width, colour, true);
    }

    fn mark(&mut self, a: [f32; 2], b: [f32; 2], width: f32, colour: Rgb, leaf: bool) {
        let s = self.size as f32;
        let (ax, ay, bx, by, w) = (a[0] * s, a[1] * s, b[0] * s, b[1] * s, (width * s).max(0.6));
        let pad = w * 0.7 + 1.5;
        let (x0, x1) = (ax.min(bx) - pad, ax.max(bx) + pad);
        let (y0, y1) = (ay.min(by) - pad, ay.max(by) + pad);
        let (dx, dy) = (bx - ax, by - ay);
        let length2 = (dx * dx + dy * dy).max(1e-6);
        let y_start = y0.max(0.0) as usize;
        let y_end = (y1.min(s - 1.0).max(0.0) as usize).min(self.size - 1);
        let x_start = x0.max(0.0) as usize;
        let x_end = (x1.min(s - 1.0).max(0.0) as usize).min(self.size - 1);
        for py in y_start..=y_end {
            for px in x_start..=x_end {
                let (qx, qy) = (px as f32 + 0.5 - ax, py as f32 + 0.5 - ay);
                let t = ((qx * dx + qy * dy) / length2).clamp(0.0, 1.0);
                let d = ((qx - dx * t).powi(2) + (qy - dy * t).powi(2)).sqrt();
                let radius = if leaf {
                    w * t * (1.0 - t) * (2.9 - 1.65 * t)
                } else {
                    w * 0.5
                };
                let cover = (radius + 0.9 - d).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                let col = if leaf {
                    let shade = if dx * qy < dy * qx { 0.85 } else { 1.02 };
                    scaled(colour, shade + 0.16 * t)
                } else {
                    colour
                };
                let pixel = &mut self.pixels[py * self.size + px];
                for c in 0..3 {
                    pixel[c] = pixel[c] * (1.0 - cover) + col[c] * cover;
                }
                pixel[3] = pixel[3] * (1.0 - cover) + cover;
            }
        }
    }

    /// Straight alpha output with uncovered texels filled with `fill` (sRGB)
    /// so bilinear filtering and mipmaps never bleed dark borders.
    pub(crate) fn finish(self, fill: Rgb) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.size * self.size * 4);
        for p in self.pixels {
            let a = p[3].clamp(0.0, 1.0);
            for i in 0..3 {
                let c = (p[i] + fill[i] * (1.0 - a)).clamp(0.0, 1.0);
                out.push((c * 255.0 + 0.5) as u8);
            }
            out.push((a * 255.0 + 0.5) as u8);
        }
        out
    }
}

/// Linear-space 2×2 box downsampler for sRGB RGBA8 mipmaps.
/// When `preserve_alpha_coverage` is true (foliage cards), weights RGB by alpha
/// and gently boosts mid-alpha coverage so distant canopies don't thin away.
fn halved(pixels: &[u8], width: usize, height: usize, preserve_alpha_coverage: bool) -> Vec<u8> {
    let w = (width / 2).max(1);
    let h = (height / 2).max(1);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let sy0 = (y * 2).min(height - 1);
        let sy1 = (y * 2 + 1).min(height - 1);
        for x in 0..w {
            let sx0 = (x * 2).min(width - 1);
            let sx1 = (x * 2 + 1).min(width - 1);
            let idxs = [
                (sy0 * width + sx0) * 4,
                (sy0 * width + sx1) * 4,
                (sy1 * width + sx0) * 4,
                (sy1 * width + sx1) * 4,
            ];
            let dst = (y * w + x) * 4;
            if preserve_alpha_coverage {
                let mut sum_rgb = [0.0f32; 3];
                let mut sum_w = 0.0f32;
                let mut raw_rgb = [0.0f32; 3];
                let mut sum_a = 0.0f32;
                for &i in &idxs {
                    let a = pixels[i + 3] as f32 / 255.0;
                    sum_a += a;
                    for c in 0..3 {
                        let lin = srgb_u8_to_linear(pixels[i + c]);
                        raw_rgb[c] += lin;
                        sum_rgb[c] += lin * a;
                    }
                    sum_w += a;
                }
                for c in 0..3 {
                    let lin = if sum_w > 1e-4 {
                        sum_rgb[c] / sum_w
                    } else {
                        raw_rgb[c] * 0.25
                    };
                    out[dst + c] = linear_to_srgb_u8(lin);
                }
                let avg_a = sum_a * 0.25;
                let boosted_a = if avg_a > 0.12 {
                    (avg_a * 1.12).min(1.0)
                } else {
                    avg_a
                };
                out[dst + 3] = (boosted_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            } else {
                for c in 0..3 {
                    let mut sum = 0.0f32;
                    for &i in &idxs {
                        sum += srgb_u8_to_linear(pixels[i + c]);
                    }
                    out[dst + c] = linear_to_srgb_u8(sum * 0.25);
                }
                let sum_a: u32 = idxs.iter().map(|&i| pixels[i + 3] as u32).sum();
                out[dst + 3] = ((sum_a + 2) / 4) as u8;
            }
        }
    }
    out
}

pub(crate) fn build_mips(
    mut pixels: Vec<u8>,
    width: usize,
    height: usize,
    preserve_alpha_coverage: bool,
) -> Vec<Vec<u8>> {
    let mips = width.max(height).ilog2() as usize + 1;
    let mut chain = Vec::with_capacity(mips);
    let (mut w, mut h) = (width, height);
    for _ in 0..mips.saturating_sub(1) {
        let next = halved(&pixels, w, h, preserve_alpha_coverage);
        chain.push(pixels);
        pixels = next;
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    chain.push(pixels);
    chain
}

/// Linear 2×2 box downsampler for tangent-space normal + roughness maps (`Rgba8Unorm`).
/// Unpacks RGB normals, averages in linear space, renormalizes to unit length, and averages
/// linear roughness in the alpha channel.
fn halved_normal(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let w = (width / 2).max(1);
    let h = (height / 2).max(1);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let sy0 = (y * 2).min(height - 1);
        let sy1 = (y * 2 + 1).min(height - 1);
        for x in 0..w {
            let sx0 = (x * 2).min(width - 1);
            let sx1 = (x * 2 + 1).min(width - 1);
            let idxs = [
                (sy0 * width + sx0) * 4,
                (sy0 * width + sx1) * 4,
                (sy1 * width + sx0) * 4,
                (sy1 * width + sx1) * 4,
            ];
            let mut nx = 0.0f32;
            let mut ny = 0.0f32;
            let mut nz = 0.0f32;
            let mut rough = 0.0f32;
            for &i in &idxs {
                nx += pixels[i] as f32 / 255.0 * 2.0 - 1.0;
                ny += pixels[i + 1] as f32 / 255.0 * 2.0 - 1.0;
                nz += pixels[i + 2] as f32 / 255.0 * 2.0 - 1.0;
                rough += pixels[i + 3] as f32 / 255.0;
            }
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            if len > 1e-5 {
                nx /= len;
                ny /= len;
                nz /= len;
            } else {
                nx = 0.0;
                ny = 0.0;
                nz = 1.0;
            }
            let dst = (y * w + x) * 4;
            out[dst] = ((nx * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[dst + 1] = ((ny * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[dst + 2] = ((nz * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[dst + 3] = ((rough * 0.25).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
    out
}

pub(crate) fn build_normal_mips(mut pixels: Vec<u8>, width: usize, height: usize) -> Vec<Vec<u8>> {
    let mips = width.max(height).ilog2() as usize + 1;
    let mut chain = Vec::with_capacity(mips);
    let (mut w, mut h) = (width, height);
    for _ in 0..mips.saturating_sub(1) {
        let next = halved_normal(&pixels, w, h);
        chain.push(pixels);
        pixels = next;
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    chain.push(pixels);
    chain
}

/// Compute exact linear-space mean RGB of an sRGB RGBA8 image (alpha-weighted if any alpha < 255).
#[cfg(test)]
pub(crate) fn measure_linear_mean(pixels: &[u8], alpha_weighted: bool) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    let mut w_total = 0.0f64;
    for px in pixels.chunks_exact(4) {
        let w = if alpha_weighted {
            px[3] as f64 / 255.0
        } else {
            1.0
        };
        if w <= 0.0 {
            continue;
        }
        for c in 0..3 {
            sum[c] += srgb_u8_to_linear(px[c]) as f64 * w;
        }
        w_total += w;
    }
    let inv = if w_total > 0.0 { 1.0 / w_total } else { 0.0 };
    [
        (sum[0] * inv) as f32,
        (sum[1] * inv) as f32,
        (sum[2] * inv) as f32,
    ]
}

fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, 6)
            .min(items.len());
        if workers <= 1 {
            return items.iter().map(f).collect();
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut slots: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
        let out = std::sync::Mutex::new(&mut slots);
        std::thread::scope(|scope| {
            let f = &f;
            let next = &next;
            let out = &out;
            for _ in 0..workers {
                scope.spawn(move || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            break;
                        };
                        let result = f(item);
                        out.lock().unwrap()[i] = Some(result);
                    }
                });
            }
        });
        slots.into_iter().map(|s| s.unwrap()).collect()
    }
    #[cfg(target_arch = "wasm32")]
    {
        items.iter().map(f).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seam_error(pixels: &[u8], size: usize) -> f32 {
        let mut h_diff = 0.0f32;
        let mut v_diff = 0.0f32;
        for y in 0..size {
            let l = (y * size) * 4;
            let r = (y * size + (size - 1)) * 4;
            for c in 0..3 {
                h_diff += (pixels[l + c] as f32 - pixels[r + c] as f32).abs();
            }
        }
        for x in 0..size {
            let t = x * 4;
            let b = ((size - 1) * size + x) * 4;
            for c in 0..3 {
                v_diff += (pixels[t + c] as f32 - pixels[b + c] as f32).abs();
            }
        }
        let denom = (size * 3) as f32 * 255.0;
        (h_diff / denom).max(v_diff / denom)
    }

    #[test]
    fn ground_layers_dimensions_mips_seams_and_means() {
        let mips = generate_ground_mips();
        GRAIN.get_or_init(|| extract_grain(&mips));
        for lod in 0..=roshar_gen::TILE_MAX_LOD {
            let t = roshar_gen::texel_m(lod) as f32;
            let Some(grain) = ground_grain(t) else {
                assert!(t >= 8.0);
                continue;
            };
            assert!(t < 8.0);
            let side = (32.0 / t) as usize;
            assert_eq!(grain.side, side);
            for (layer, chain) in mips.iter().enumerate() {
                let rgba = chain
                    .iter()
                    .find(|buf| buf.len() == 4 * side * side)
                    .unwrap();
                let mean = srgb_u8_to_linear(chain.last().unwrap()[1]).max(1e-3);
                let expected = rgba.chunks_exact(4).map(|p| srgb_u8_to_linear(p[1]) / mean);
                assert!(
                    grain.layers[layer].iter().copied().eq(expected),
                    "mip at LOD {lod}"
                );
            }
        }
        assert_eq!(mips.len(), Ground::COUNT);
        let expected_mips = GROUND_TEX_SIZE.ilog2() as usize + 1;
        for (i, chain) in mips.iter().enumerate() {
            let g = Ground::ALL[i];
            assert_eq!(chain.len(), expected_mips, "ground {g:?} mip count");
            let mut s = GROUND_TEX_SIZE as usize;
            for (level, buf) in chain.iter().enumerate() {
                assert_eq!(buf.len(), s * s * 4, "ground {g:?} mip {level} size");
                s = (s / 2).max(1);
            }
            let seam = seam_error(&chain[0], GROUND_TEX_SIZE as usize);
            assert!(seam < 0.14, "ground {g:?} seam error too high: {seam:.4}");
            let measured = measure_linear_mean(&chain[0], false);
            let reported = ground_mean_rgb(g);
            for c in 0..3 {
                let err = (measured[c] - reported[c]).abs();
                assert!(
                    err < 0.005,
                    "ground {g:?} channel {c}: measured={measured:?} reported={reported:?} err={err:.4}"
                );
            }
        }
    }

    #[test]
    fn ground_normal_layers_dimensions_mips_unit_normals_and_roughness() {
        let mips = generate_ground_normal_mips();
        assert_eq!(mips.len(), Ground::COUNT);
        let expected_mips = GROUND_TEX_SIZE.ilog2() as usize + 1;
        for (i, chain) in mips.iter().enumerate() {
            let g = Ground::ALL[i];
            assert_eq!(chain.len(), expected_mips, "normal {g:?} mip count");
            let mut s = GROUND_TEX_SIZE as usize;
            for (level, buf) in chain.iter().enumerate() {
                assert_eq!(buf.len(), s * s * 4, "normal {g:?} mip {level} size");
                for px in buf.chunks_exact(4) {
                    let nx = px[0] as f32 / 255.0 * 2.0 - 1.0;
                    let ny = px[1] as f32 / 255.0 * 2.0 - 1.0;
                    let nz = px[2] as f32 / 255.0 * 2.0 - 1.0;
                    let len = (nx * nx + ny * ny + nz * nz).sqrt();
                    assert!(
                        (len - 1.0).abs() < 0.045,
                        "normal {g:?} mip {level} non-unit len={len:.4}"
                    );
                    assert!(nz > 0.05, "normal {g:?} mip {level} inverted z={nz:.4}");
                }
                s = (s / 2).max(1);
            }
            let seam = seam_error(&chain[0], GROUND_TEX_SIZE as usize);
            assert!(seam < 0.16, "normal {g:?} seam error too high: {seam:.4}");

            // Check non-flat relief on textured terrain and calibrated roughness
            let mut xy_energy = 0.0f64;
            let mut rough_sum = 0.0f64;
            let n_px = (GROUND_TEX_SIZE * GROUND_TEX_SIZE) as f64;
            for px in chain[0].chunks_exact(4) {
                let nx = px[0] as f64 / 255.0 * 2.0 - 1.0;
                let ny = px[1] as f64 / 255.0 * 2.0 - 1.0;
                xy_energy += (nx * nx + ny * ny).sqrt();
                rough_sum += px[3] as f64 / 255.0;
            }
            let mean_tilt = xy_energy / n_px;
            let mean_rough = rough_sum / n_px;
            if !g.is_water() {
                assert!(
                    mean_tilt > 0.04,
                    "normal {g:?} too flat: mean_tilt={mean_tilt:.4}"
                );
            }
            let (r_lo, r_hi) = match g {
                Ground::Ocean | Ground::PurelakeWater => (0.10, 0.25),
                Ground::ChasmRock => (0.22, 0.55),
                Ground::Snow | Ground::Cobble | Ground::Sand | Ground::Foundation => (0.35, 0.72),
                Ground::VolcanicRock => (0.45, 0.80),
                _ => (0.70, 0.96),
            };
            assert!(
                (r_lo..=r_hi).contains(&mean_rough),
                "normal {g:?} roughness={mean_rough:.3} outside [{r_lo}, {r_hi}]"
            );
        }
    }

    #[test]
    fn surface_layers_dimensions_mips_and_seams() {
        let mips = generate_surface_mips();
        assert_eq!(mips.len(), Material::COUNT + 1);
        let expected_mips = SURFACE_TEX_SIZE.ilog2() as usize + 1;
        for (i, chain) in mips.iter().enumerate() {
            let m = Material::ALL.get(i);
            assert_eq!(chain.len(), expected_mips, "material {m:?} mip count");
            assert_eq!(
                chain[0].len(),
                (SURFACE_TEX_SIZE * SURFACE_TEX_SIZE * 4) as usize
            );
            let seam = seam_error(&chain[0], SURFACE_TEX_SIZE as usize);
            assert!(seam < 0.18, "material {m:?} seam error too high: {seam:.4}");
        }
    }

    #[test]
    fn flora_layers_dimensions_mips_alpha_and_means() {
        let mips = generate_flora_mips();
        assert_eq!(mips.len(), FLORA_ARRAY_LAYERS);
        let expected_mips = FLORA_TEX_SIZE.ilog2() as usize + 1;
        for &species in &FloraSpecies::ALL {
            let bark_chain = &mips[species as usize * 2];
            let fol_chain = &mips[species as usize * 2 + 1];
            assert_eq!(bark_chain.len(), expected_mips);
            assert_eq!(fol_chain.len(), expected_mips);
            // Bark should be fully opaque and seamlessly tileable
            assert!(bark_chain[0].chunks_exact(4).all(|px| px[3] == 255));
            let bark_seam = seam_error(&bark_chain[0], FLORA_TEX_SIZE as usize);
            assert!(
                bark_seam < 0.16,
                "flora bark {species:?} seam error too high: {bark_seam:.4}"
            );
            // Foliage card should have meaningful opaque coverage (not blank, not solid wall)
            let opaque_px = fol_chain[0]
                .chunks_exact(4)
                .filter(|px| px[3] >= 128)
                .count();
            let cov = opaque_px as f32 / (FLORA_TEX_SIZE * FLORA_TEX_SIZE) as f32;
            assert!(
                (0.18..=0.92).contains(&cov),
                "flora foliage {species:?} coverage out of range: {cov:.3}"
            );
            let measured = measure_linear_mean(&fol_chain[0], true);
            let reported = flora_mean_rgb(species);
            for c in 0..3 {
                let err = (measured[c] - reported[c]).abs();
                assert!(
                    err < 0.005,
                    "flora {species:?} channel {c}: measured={measured:?} reported={reported:?} err={err:.4}"
                );
            }
        }
    }
}
