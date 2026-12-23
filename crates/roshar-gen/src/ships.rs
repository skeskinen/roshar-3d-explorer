//! Ships on the sea, built from a few numbers (`Ship`).

use glam::{Quat, Vec3};
use roshar_pack::{Material, SEA_LEVEL_M, Shape, Ship, Solid};

/// Hands the parts of a ship to `out`, relative to its spot and with absolute heights.
pub(crate) fn emit(ship: &Ship, mut out: impl FnMut(Solid)) {
    let turn = Quat::from_rotation_z(ship.yaw);
    let l = ship.length_m;
    let mut part = |at: Vec3, rot: Quat, half: Vec3, shape, material, tint, min_lod| {
        let p = turn * at;
        out(Solid {
            pos: Vec3::new(ship.pos.x + p.x, ship.pos.y + p.y, SEA_LEVEL_M + p.z),
            rot: turn * rot,
            half,
            shape,
            material,
            tint,
            min_lod,
        });
    };
    let (wood, still) = (Material::Timber, Quat::IDENTITY);
    // Two fifths of the hull are under water.
    let (deep, beam) = (l * 0.105, l * 0.135);
    let hull = Vec3::new(l * 0.5, beam, deep);
    part(
        Vec3::Z * deep * 0.35,
        still,
        hull,
        Shape::Hull,
        wood,
        [0.62, 0.48, 0.38],
        5,
    );
    let cabin = Vec3::new(l * 0.085, beam * 0.62, deep * 0.42);
    let at = Vec3::new(-l * 0.33, 0.0, deep * 1.15);
    part(at, still, cabin, Shape::Box, wood, [0.80, 0.64, 0.48], 9);
    let sprit = Vec3::new(l * 0.13, l * 0.006, l * 0.006);
    let up = Quat::from_rotation_y(-0.35);
    let at = Vec3::new(l * 0.58, 0.0, deep * 1.75);
    part(at, up, sprit, Shape::Box, wood, [0.6; 3], 9);
    // Place along the ship and height of each mast.
    for (x, tall) in [(0.20, 0.72), (-0.06, 0.82), (-0.30, 0.58)] {
        let (x, tall) = (x * l, tall * l);
        let mast = Vec3::new(l * 0.010, l * 0.006, tall * 0.5);
        part(
            Vec3::new(x, 0.0, tall * 0.5),
            still,
            mast,
            Shape::Cylinder,
            wood,
            [0.66; 3],
            7,
        );
        for (from, to, wide) in [(0.24, 0.60, 0.22), (0.63, 0.92, 0.16)] {
            let yard = Vec3::new(l * 0.005, l * wide, l * 0.005);
            let at = Vec3::new(x + l * 0.012, 0.0, tall * to);
            part(at, still, yard, Shape::Box, wood, [0.58; 3], 9);
            let (z0, z1) = (tall * from, tall * to);
            if ship.sails {
                let half = Vec3::new(l * 0.035, l * wide * 0.94, (z1 - z0) * 0.5);
                let at = Vec3::new(x + l * 0.05, 0.0, (z0 + z1) * 0.5);
                part(at, still, half, Shape::Sail, Material::Canvas, ship.tint, 5);
            } else {
                let half = Vec3::new(l * 0.011, l * wide * 0.9, l * 0.010);
                let at = Vec3::new(x + l * 0.016, 0.0, z1 - l * 0.012);
                part(at, still, half, Shape::Box, Material::Canvas, ship.tint, 8);
            }
        }
    }
}
