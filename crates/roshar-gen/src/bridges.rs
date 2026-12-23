//! Portable bridges, laid from one rim of a chasm to the other.

use glam::{DVec2, Quat, Vec2, Vec3};
use roshar_pack::{Material, Shape, Solid, Strip};

/// Hands the parts of a bridge to `out`, relative to its spot and with absolute heights. `ground` is
/// the height of the terrain, relative to the spot too.
pub(crate) fn emit(
    bridge: &Strip,
    mut ground: impl FnMut(DVec2) -> f32,
    mut out: impl FnMut(Solid),
) {
    let d = bridge.to - bridge.from;
    let (x, length) = (d.normalize_or(Vec2::X), d.length());
    // Both ends lie on the highest ground under them.
    let mut end = |p: Vec2, inwards: Vec2| {
        let mut z = f32::MIN;
        for along in [0.0f32, 0.8, 1.6] {
            for side in [-1.0f32, 0.0, 1.0] {
                let q = p + inwards * along + x.perp() * side * bridge.half_m;
                z = z.max(ground(q.as_dvec2()));
            }
        }
        p.extend(z)
    };
    let (a, b) = (end(bridge.from, x), end(bridge.to, -x));
    let rot =
        Quat::from_rotation_z(d.y.atan2(d.x)) * Quat::from_rotation_y(-(b.z - a.z).atan2(length));
    let mut part = |at: Vec3, half: Vec3, shade: f32, min_lod: u8| {
        out(Solid {
            pos: (a + b) * 0.5 + rot * at,
            rot,
            half,
            shape: Shape::Box,
            material: Material::Timber,
            tint: [0.86, 0.72, 0.56].map(|c| c * shade),
            min_lod,
        });
    };
    let half = bridge.half_m;
    for side in [-1.0f32, -0.33, 0.33, 1.0] {
        let beam = Vec3::new(length * 0.5, 0.11, 0.16);
        part(Vec3::new(0.0, side * (half - 0.15), 0.16), beam, 0.62, 8);
    }
    let planks = (length / 0.62).round().max(1.0) as usize;
    for i in 0..planks {
        // Weathered, and not laid very straight.
        let odd = ((i * 7919) % 13) as f32 / 13.0;
        let at = ((i as f32 + 0.5) / planks as f32 - 0.5) * length;
        let plank = Vec3::new(
            length / planks as f32 * 0.47,
            half * (0.97 + 0.05 * odd),
            0.05,
        );
        part(
            Vec3::new(at, (odd - 0.5) * 0.08, 0.37),
            plank,
            0.78 + 0.30 * odd,
            9,
        );
    }
    // Rods to carry it by.
    for i in 0..(length / 2.4) as usize {
        let at = Vec3::new((i as f32 + 0.5) * 2.4 - length * 0.5, 0.0, 0.05);
        part(at, Vec3::new(0.05, half + 0.35, 0.05), 0.5, 11);
    }
}
