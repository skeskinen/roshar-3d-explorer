//! Procedural 3D meshes for Roshar architecture, rocks, and flora.
//!
//! Compact vertex buffers built procedurally at startup and instanced across the world.

mod flora;
mod shapes;
mod shin_trees;

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};
use roshar_pack::{FloraSpecies, Shape};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct SolidVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

impl SolidVertex {
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x2
        ],
    };
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct FloraVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// `[0]`: layer index into `TextureSet::flora_array`, `[1]`: wind sway weight `0..1`.
    pub layer_and_sway: [f32; 2],
}

impl FloraVertex {
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x2,
            3 => Float32x2
        ],
    };
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MeshRange {
    pub first_index: u32,
    pub index_count: u32,
}

/// Number of `MeshLibrary::shapes`.
pub(crate) const SOLID_MESHES: usize = Shape::COUNT + 1;
/// The finer mesh of `Shape::Rock` in it.
pub(crate) const NEAR_ROCK: usize = Shape::COUNT;

pub struct MeshLibrary {
    pub solid_vb: wgpu::Buffer,
    pub solid_ib: wgpu::Buffer,
    /// By `Shape`, and after them a boulder for close by.
    pub shapes: [MeshRange; SOLID_MESHES],
    pub flora_vb: wgpu::Buffer,
    pub flora_ib: wgpu::Buffer,
    pub flora_fine: [MeshRange; FloraSpecies::COUNT],
    pub flora_coarse: [MeshRange; FloraSpecies::COUNT],
}

pub fn build_meshes(device: &wgpu::Device) -> MeshLibrary {
    let (solid_verts, solid_idxs, shape_ranges) = build_solid_geometry();
    let (flora_verts, flora_idxs, flora_fine, flora_coarse) = build_flora_geometry();

    let solid_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("roshar solid vertex buffer"),
        contents: bytemuck::cast_slice(&solid_verts),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let solid_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("roshar solid index buffer"),
        contents: bytemuck::cast_slice(&solid_idxs),
        usage: wgpu::BufferUsages::INDEX,
    });
    let flora_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("roshar flora vertex buffer"),
        contents: bytemuck::cast_slice(&flora_verts),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let flora_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("roshar flora index buffer"),
        contents: bytemuck::cast_slice(&flora_idxs),
        usage: wgpu::BufferUsages::INDEX,
    });

    MeshLibrary {
        solid_vb,
        solid_ib,
        shapes: shape_ranges,
        flora_vb,
        flora_ib,
        flora_fine,
        flora_coarse,
    }
}

pub(crate) fn build_solid_geometry() -> (Vec<SolidVertex>, Vec<u32>, [MeshRange; SOLID_MESHES]) {
    let mut builder = SolidBuilder::default();
    let mut ranges = [MeshRange::default(); SOLID_MESHES];

    for shape in Shape::ALL {
        let first_index = builder.indices.len() as u32;
        shapes::append_shape(&mut builder, shape);
        let index_count = builder.indices.len() as u32 - first_index;
        ranges[shape as usize] = MeshRange {
            first_index,
            index_count,
        };
    }

    let first_index = builder.indices.len() as u32;
    shapes::build_rock(&mut builder, 3);
    ranges[NEAR_ROCK] = MeshRange {
        first_index,
        index_count: builder.indices.len() as u32 - first_index,
    };

    (builder.vertices, builder.indices, ranges)
}

pub(crate) fn build_flora_geometry() -> (
    Vec<FloraVertex>,
    Vec<u32>,
    [MeshRange; FloraSpecies::COUNT],
    [MeshRange; FloraSpecies::COUNT],
) {
    let mut builder = FloraBuilder::default();
    let mut fine = [MeshRange::default(); FloraSpecies::COUNT];
    let mut coarse = [MeshRange::default(); FloraSpecies::COUNT];

    for species in FloraSpecies::ALL {
        let first_fine = builder.indices.len() as u32;
        flora::append_species(&mut builder, species, true);
        fine[species as usize] = MeshRange {
            first_index: first_fine,
            index_count: builder.indices.len() as u32 - first_fine,
        };

        let first_coarse = builder.indices.len() as u32;
        flora::append_species(&mut builder, species, false);
        coarse[species as usize] = MeshRange {
            first_index: first_coarse,
            index_count: builder.indices.len() as u32 - first_coarse,
        };
    }

    (builder.vertices, builder.indices, fine, coarse)
}

// ---------------------------------------------------------------------------
// Shared procedural geometry builders
// ---------------------------------------------------------------------------

#[derive(Default)]
pub(crate) struct SolidBuilder {
    pub vertices: Vec<SolidVertex>,
    pub indices: Vec<u32>,
}

impl SolidBuilder {
    /// Ensure every triangle from `from` onwards is wound CCW toward its vertex normals.
    pub fn fix_winding(&mut self, from: usize) {
        for tri in self.indices[from..].chunks_exact_mut(3) {
            let p0 = Vec3::from(self.vertices[tri[0] as usize].position);
            let p1 = Vec3::from(self.vertices[tri[1] as usize].position);
            let p2 = Vec3::from(self.vertices[tri[2] as usize].position);
            let n_sum = Vec3::from(self.vertices[tri[0] as usize].normal)
                + Vec3::from(self.vertices[tri[1] as usize].normal)
                + Vec3::from(self.vertices[tri[2] as usize].normal);
            if (p1 - p0).cross(p2 - p0).dot(n_sum) < 0.0 {
                tri.swap(1, 2);
            }
        }
    }

    pub fn push_tri(&mut self, a: Vec3, b: Vec3, c: Vec3, normal: Vec3, uvs: [Vec2; 3]) {
        let from = self.indices.len();
        let base = self.vertices.len() as u32;
        let n = normal.normalize_or(Vec3::Z);
        for (p, uv) in [(a, uvs[0]), (b, uvs[1]), (c, uvs[2])] {
            self.vertices.push(SolidVertex {
                position: p.into(),
                normal: n.into(),
                uv: uv.into(),
            });
        }
        self.indices.extend([base, base + 1, base + 2]);
        self.fix_winding(from);
    }

    pub fn push_quad(&mut self, corners: [Vec3; 4], normal: Vec3, uvs: [Vec2; 4]) {
        let from = self.indices.len();
        let base = self.vertices.len() as u32;
        let n = normal.normalize_or(Vec3::Z);
        for (p, uv) in corners.into_iter().zip(uvs) {
            self.vertices.push(SolidVertex {
                position: p.into(),
                normal: n.into(),
                uv: uv.into(),
            });
        }
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        self.fix_winding(from);
    }

    /// Quad with a normal for every corner.
    pub fn push_smooth_quad(&mut self, corners: [Vec3; 4], normals: [Vec3; 4], uvs: [Vec2; 4]) {
        let from = self.vertices.len();
        self.push_quad(corners, normals[0], uvs);
        for (v, n) in self.vertices[from..].iter_mut().zip(normals) {
            v.normal = n.into();
        }
    }

    /// Axis-aligned box `[min.x..max.x] × [min.y..max.y] × [min.z..max.z]`.
    pub fn push_aabb(&mut self, min: Vec3, max: Vec3, uv_scale: f32) {
        let (x0, y0, z0) = (min.x, min.y, min.z);
        let (x1, y1, z1) = (max.x, max.y, max.z);
        let sx = (x1 - x0) * 0.5 * uv_scale;
        let sy = (y1 - y0) * 0.5 * uv_scale;
        let sz = (z1 - z0) * 0.5 * uv_scale;

        // +X (East)
        self.push_quad(
            [
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, y1, z1),
                Vec3::new(x1, y0, z1),
            ],
            Vec3::X,
            [
                Vec2::new(0.0, sz),
                Vec2::new(sy, sz),
                Vec2::new(sy, 0.0),
                Vec2::new(0.0, 0.0),
            ],
        );
        // -X (West)
        self.push_quad(
            [
                Vec3::new(x0, y1, z0),
                Vec3::new(x0, y0, z0),
                Vec3::new(x0, y0, z1),
                Vec3::new(x0, y1, z1),
            ],
            Vec3::NEG_X,
            [
                Vec2::new(0.0, sz),
                Vec2::new(sy, sz),
                Vec2::new(sy, 0.0),
                Vec2::new(0.0, 0.0),
            ],
        );
        // +Y (North)
        self.push_quad(
            [
                Vec3::new(x1, y1, z0),
                Vec3::new(x0, y1, z0),
                Vec3::new(x0, y1, z1),
                Vec3::new(x1, y1, z1),
            ],
            Vec3::Y,
            [
                Vec2::new(0.0, sz),
                Vec2::new(sx, sz),
                Vec2::new(sx, 0.0),
                Vec2::new(0.0, 0.0),
            ],
        );
        // -Y (South)
        self.push_quad(
            [
                Vec3::new(x0, y0, z0),
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y0, z1),
                Vec3::new(x0, y0, z1),
            ],
            Vec3::NEG_Y,
            [
                Vec2::new(0.0, sz),
                Vec2::new(sx, sz),
                Vec2::new(sx, 0.0),
                Vec2::new(0.0, 0.0),
            ],
        );
        // +Z (Top)
        self.push_quad(
            [
                Vec3::new(x0, y0, z1),
                Vec3::new(x1, y0, z1),
                Vec3::new(x1, y1, z1),
                Vec3::new(x0, y1, z1),
            ],
            Vec3::Z,
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(sx, 0.0),
                Vec2::new(sx, sy),
                Vec2::new(0.0, sy),
            ],
        );
        // -Z (Bottom)
        self.push_quad(
            [
                Vec3::new(x0, y1, z0),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, y0, z0),
                Vec3::new(x0, y0, z0),
            ],
            Vec3::NEG_Z,
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(sx, 0.0),
                Vec2::new(sx, sy),
                Vec2::new(0.0, sy),
            ],
        );
    }

    /// Upright tapered frustum / cylinder centered on Z axis.
    #[expect(
        clippy::too_many_arguments,
        reason = "The two ends have independent heights, radii and caps"
    )]
    pub fn push_frustum(
        &mut self,
        z0: f32,
        z1: f32,
        r0: f32,
        r1: f32,
        segments: u32,
        cap_bottom: bool,
        cap_top: bool,
        uv_wrap: f32,
    ) {
        let from = self.indices.len();
        let base = self.vertices.len() as u32;
        let dz = z1 - z0;
        let dr = r0 - r1;
        let slope_len = (dz * dz + dr * dr).sqrt().max(1e-5);
        let nr = dz / slope_len;
        let nz = dr / slope_len;

        for i in 0..=segments {
            let frac = i as f32 / segments as f32;
            let ang = frac * std::f32::consts::TAU;
            let (s, c) = ang.sin_cos();
            let normal = Vec3::new(c * nr, s * nr, nz).normalize_or(Vec3::X);
            let u = frac * uv_wrap;
            self.vertices.push(SolidVertex {
                position: [c * r0, s * r0, z0],
                normal: normal.into(),
                uv: [u, 1.0],
            });
            self.vertices.push(SolidVertex {
                position: [c * r1, s * r1, z1],
                normal: normal.into(),
                uv: [u, 0.0],
            });
        }
        for i in 0..segments {
            let a = base + i * 2;
            let b = a + 1;
            let c = a + 2;
            let d = a + 3;
            self.indices.extend([a, c, d, a, d, b]);
        }
        self.fix_winding(from);

        if cap_top && r1 > 1e-4 {
            self.push_disc(z1, r1, segments, true);
        }
        if cap_bottom && r0 > 1e-4 {
            self.push_disc(z0, r0, segments, false);
        }
    }

    /// Flat circular disc cap at `z` with normal `+Z` (if `up`) or `-Z`.
    pub fn push_disc(&mut self, z: f32, radius: f32, segments: u32, up: bool) {
        let from = self.indices.len();
        let center = self.vertices.len() as u32;
        let normal = if up { Vec3::Z } else { Vec3::NEG_Z };
        self.vertices.push(SolidVertex {
            position: [0.0, 0.0, z],
            normal: normal.into(),
            uv: [0.5, 0.5],
        });
        for i in 0..=segments {
            let ang = (i as f32 / segments as f32) * std::f32::consts::TAU;
            let (s, c) = ang.sin_cos();
            self.vertices.push(SolidVertex {
                position: [c * radius, s * radius, z],
                normal: normal.into(),
                uv: [0.5 + 0.5 * c, 0.5 + 0.5 * s],
            });
        }
        for i in 0..segments {
            let a = center + 1 + i;
            let b = center + 2 + i;
            if up {
                self.indices.extend([center, a, b]);
            } else {
                self.indices.extend([center, b, a]);
            }
        }
        self.fix_winding(from);
    }

    /// Flat circular annulus ring from `r_inner` to `r_outer` at height `z`.
    pub fn push_annulus(&mut self, z: f32, r_inner: f32, r_outer: f32, segments: u32, up: bool) {
        let from = self.indices.len();
        let base = self.vertices.len() as u32;
        let normal = if up { Vec3::Z } else { Vec3::NEG_Z };
        for i in 0..=segments {
            let frac = i as f32 / segments as f32;
            let ang = frac * std::f32::consts::TAU;
            let (s, c) = ang.sin_cos();
            self.vertices.push(SolidVertex {
                position: [c * r_inner, s * r_inner, z],
                normal: normal.into(),
                uv: [
                    0.5 + 0.5 * c * (r_inner / r_outer),
                    0.5 + 0.5 * s * (r_inner / r_outer),
                ],
            });
            self.vertices.push(SolidVertex {
                position: [c * r_outer, s * r_outer, z],
                normal: normal.into(),
                uv: [0.5 + 0.5 * c, 0.5 + 0.5 * s],
            });
        }
        for i in 0..segments {
            let a = base + i * 2;
            let b = a + 1;
            let c = a + 2;
            let d = a + 3;
            if up {
                self.indices.extend([a, b, d, a, d, c]);
            } else {
                self.indices.extend([a, d, b, a, c, d]);
            }
        }
        self.fix_winding(from);
    }

    /// Inward-facing cylinder wall (for recessed inner rims like Oathgate ring).
    pub fn push_inner_cylinder(
        &mut self,
        z0: f32,
        z1: f32,
        radius: f32,
        segments: u32,
        uv_wrap: f32,
    ) {
        let from = self.indices.len();
        let base = self.vertices.len() as u32;
        for i in 0..=segments {
            let frac = i as f32 / segments as f32;
            let ang = frac * std::f32::consts::TAU;
            let (s, c) = ang.sin_cos();
            let normal = Vec3::new(-c, -s, 0.0);
            let u = frac * uv_wrap;
            self.vertices.push(SolidVertex {
                position: [c * radius, s * radius, z0],
                normal: normal.into(),
                uv: [u, 1.0],
            });
            self.vertices.push(SolidVertex {
                position: [c * radius, s * radius, z1],
                normal: normal.into(),
                uv: [u, 0.0],
            });
        }
        for i in 0..segments {
            let a = base + i * 2;
            let b = a + 1;
            let c = a + 2;
            let d = a + 3;
            self.indices.extend([a, d, c, a, b, d]);
        }
        self.fix_winding(from);
    }
}

#[derive(Default)]
pub(crate) struct FloraBuilder {
    pub vertices: Vec<FloraVertex>,
    pub indices: Vec<u32>,
}

impl FloraBuilder {
    pub fn fix_winding(&mut self, from: usize) {
        for tri in self.indices[from..].chunks_exact_mut(3) {
            let p0 = Vec3::from(self.vertices[tri[0] as usize].position);
            let p1 = Vec3::from(self.vertices[tri[1] as usize].position);
            let p2 = Vec3::from(self.vertices[tri[2] as usize].position);
            let n_sum = Vec3::from(self.vertices[tri[0] as usize].normal)
                + Vec3::from(self.vertices[tri[1] as usize].normal)
                + Vec3::from(self.vertices[tri[2] as usize].normal);
            if (p1 - p0).cross(p2 - p0).dot(n_sum) < 0.0 {
                tri.swap(1, 2);
            }
        }
    }

    /// Add a tapered stem/branch tube segment from `a` (radius `ra`) to `b` (radius `rb`).
    #[expect(
        clippy::too_many_arguments,
        reason = "Each stem endpoint has its own position, radius and sway"
    )]
    pub fn push_tube(
        &mut self,
        a: Vec3,
        b: Vec3,
        ra: f32,
        rb: f32,
        sides: u32,
        layer: f32,
        sway_a: f32,
        sway_b: f32,
        cap_top: bool,
    ) {
        let axis = (b - a).normalize_or(Vec3::Z);
        let helper = if axis.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let side = axis.cross(helper).normalize();
        let fwd = axis.cross(side);

        let from = self.indices.len();
        let base = self.vertices.len() as u32;
        for i in 0..=sides {
            let frac = i as f32 / sides as f32;
            let ang = frac * std::f32::consts::TAU;
            let out = side * ang.cos() + fwd * ang.sin();
            self.vertices.push(FloraVertex {
                position: (a + out * ra).into(),
                normal: out.normalize_or(Vec3::Z).into(),
                uv: [frac, 1.0],
                layer_and_sway: [layer, sway_a.clamp(0.0, 1.0)],
            });
            self.vertices.push(FloraVertex {
                position: (b + out * rb).into(),
                normal: out.normalize_or(Vec3::Z).into(),
                uv: [frac, 0.0],
                layer_and_sway: [layer, sway_b.clamp(0.0, 1.0)],
            });
        }
        for i in 0..sides {
            let i0 = base + i * 2;
            let i1 = i0 + 1;
            let i2 = i0 + 2;
            let i3 = i0 + 3;
            self.indices.extend([i0, i2, i3, i0, i3, i1]);
        }
        self.fix_winding(from);

        if cap_top && rb > 1e-4 {
            let cap_from = self.indices.len();
            let center = self.vertices.len() as u32;
            self.vertices.push(FloraVertex {
                position: b.into(),
                normal: axis.into(),
                uv: [0.5, 0.5],
                layer_and_sway: [layer, sway_b.clamp(0.0, 1.0)],
            });
            for i in 0..=sides {
                let ang = (i as f32 / sides as f32) * std::f32::consts::TAU;
                let out = side * ang.cos() + fwd * ang.sin();
                self.vertices.push(FloraVertex {
                    position: (b + out * rb).into(),
                    normal: axis.into(),
                    uv: [0.5 + 0.5 * ang.cos(), 0.5 + 0.5 * ang.sin()],
                    layer_and_sway: [layer, sway_b.clamp(0.0, 1.0)],
                });
            }
            for i in 0..sides {
                self.indices
                    .extend([center, center + 1 + i, center + 2 + i]);
            }
            self.fix_winding(cap_from);
        }
    }

    /// Add a two-sided foliage card quad (visible from both sides) with outward/upward crown normals.
    pub fn push_card(
        &mut self,
        corners: [Vec3; 4],
        normals: [Vec3; 4],
        uvs: [[f32; 2]; 4],
        sways: [f32; 4],
        layer: f32,
    ) {
        let base = self.vertices.len() as u32;
        for i in 0..4 {
            self.vertices.push(FloraVertex {
                position: corners[i].into(),
                normal: normals[i].normalize_or(Vec3::Z).into(),
                uv: uvs[i],
                layer_and_sway: [layer, sways[i].clamp(0.0, 1.0)],
            });
        }
        // Single quad (2 tris); flora pipeline renders double-sided (`cull_mode: None`)
        // and flips `normal` on backfaces, avoiding any coplanar overlap or Z-fighting.
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Convenience: two-sided rectangular foliage card centered at `center`,
    /// spanning `±half_w` along `across` and `±half_h` along `up`.
    #[expect(
        clippy::too_many_arguments,
        reason = "The card frame, crown normal and sway endpoints vary independently"
    )]
    pub fn push_centered_card(
        &mut self,
        center: Vec3,
        across: Vec3,
        up: Vec3,
        crown_heart: Vec3,
        layer: f32,
        sway_bottom: f32,
        sway_top: f32,
    ) {
        let c0 = center - across - up;
        let c1 = center + across - up;
        let c2 = center + across + up;
        let c3 = center - across + up;
        let norm_at = |p: Vec3| {
            let out = (p - crown_heart).normalize_or(Vec3::Z);
            (out * 0.65 + Vec3::Z * 0.45).normalize_or(Vec3::Z)
        };
        self.push_card(
            [c0, c1, c2, c3],
            [norm_at(c0), norm_at(c1), norm_at(c2), norm_at(c3)],
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            [sway_bottom, sway_bottom, sway_top, sway_top],
            layer,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_solid_shapes_are_valid_unit_scaled_meshes() {
        let (verts, idxs, ranges) = build_solid_geometry();
        for shape in Shape::ALL {
            let r = ranges[shape as usize];
            assert!(r.index_count >= 12, "shape {shape:?} has too few indices");
            assert_eq!(
                r.index_count % 3,
                0,
                "shape {shape:?} non-triangle index count"
            );
            let slice = &idxs[r.first_index as usize..(r.first_index + r.index_count) as usize];
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = Vec3::splat(f32::NEG_INFINITY);
            for &idx in slice {
                let v = verts[idx as usize];
                let p = Vec3::from(v.position);
                let n = Vec3::from(v.normal);
                assert!(p.is_finite(), "shape {shape:?} non-finite position");
                assert!(n.is_finite(), "shape {shape:?} non-finite normal");
                assert!(
                    (n.length() - 1.0).abs() < 1e-3,
                    "shape {shape:?} non-unit normal len={}",
                    n.length()
                );
                assert!(v.uv[0].is_finite() && v.uv[1].is_finite());
                min = min.min(p);
                max = max.max(p);
            }
            assert!(
                min.min_element() >= -1.15 && max.max_element() <= 1.15,
                "shape {shape:?} out of unit bounds: min={min:?} max={max:?}"
            );
            assert!(
                (max - min).min_element() > 0.5,
                "shape {shape:?} collapsed axis: min={min:?} max={max:?}"
            );
        }
    }

    #[test]
    fn all_flora_species_have_valid_fine_and_coarse_lods() {
        let (verts, idxs, fine, coarse) = build_flora_geometry();
        for species in FloraSpecies::ALL {
            let bark_layer = (species as usize * 2) as f32;
            let fol_layer = (species as usize * 2 + 1) as f32;

            let rf = fine[species as usize];
            let rc = coarse[species as usize];
            assert!(
                rc.index_count > 0 && rf.index_count > rc.index_count,
                "species {species:?} fine ({}) should exceed coarse ({})",
                rf.index_count,
                rc.index_count
            );

            for (label, range) in [("fine", rf), ("coarse", rc)] {
                assert_eq!(range.index_count % 3, 0);
                let slice = &idxs
                    [range.first_index as usize..(range.first_index + range.index_count) as usize];
                let mut min_z = f32::INFINITY;
                let mut max_z = f32::NEG_INFINITY;
                let mut max_r = 0.0f32;
                let mut saw_foliage = false;

                for &idx in slice {
                    let v = verts[idx as usize];
                    let p = Vec3::from(v.position);
                    let n = Vec3::from(v.normal);
                    assert!(p.is_finite() && n.is_finite());
                    assert!(
                        (n.length() - 1.0).abs() < 1e-3,
                        "flora {species:?} {label} non-unit normal"
                    );
                    let layer = v.layer_and_sway[0];
                    let sway = v.layer_and_sway[1];
                    assert!(
                        (layer - bark_layer).abs() < 1e-4 || (layer - fol_layer).abs() < 1e-4,
                        "flora {species:?} {label} unexpected layer {layer}"
                    );
                    if (layer - fol_layer).abs() < 1e-4 {
                        saw_foliage = true;
                    }
                    assert!(
                        (0.0..=1.0).contains(&sway),
                        "flora {species:?} {label} invalid sway {sway}"
                    );
                    min_z = min_z.min(p.z);
                    max_z = max_z.max(p.z);
                    max_r = max_r.max(p.truncate().length());
                }
                assert!(
                    saw_foliage,
                    "flora {species:?} {label} missing foliage layer"
                );
                assert!(
                    (-0.08..=0.05).contains(&min_z),
                    "flora {species:?} {label} foot z={min_z:.3} not near 0"
                );
                assert!(
                    (0.75..=1.10).contains(&max_z),
                    "flora {species:?} {label} height z={max_z:.3} not near 1.0"
                );
                assert!(
                    (0.25..=1.08).contains(&max_r),
                    "flora {species:?} {label} radius={max_r:.3} out of expected range"
                );
                if matches!(species, FloraSpecies::ShinOak | FloraSpecies::ShinPine) {
                    let tris = range.index_count / 3;
                    if label == "fine" {
                        assert!(
                            (400..=900).contains(&tris),
                            "flora {species:?} fine tris={tris} outside [400, 900]"
                        );
                    } else {
                        assert!(
                            (100..=240).contains(&tris),
                            "flora {species:?} coarse tris={tris} outside [100, 240]"
                        );
                    }
                }
            }
        }
    }
}
