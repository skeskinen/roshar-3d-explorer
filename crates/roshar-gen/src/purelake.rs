//! Villages that stand in the shallow water of the Purelake. From The Way of Kings: people wade everywhere, the floors
//! of their houses are under water like everything else, and for a storm the boats go into clefts of rock. Ours: that
//! the houses look like rockbuds, a ribbed shell over a round wall, and all the gear around them.

use std::f32::consts::{FRAC_PI_2, TAU};

use glam::{DVec2, Quat, Vec2, Vec3};
use roshar_pack::{Material, Shape, Solid};

use crate::{
    geology::EmitArea,
    habitation::{SiteInfo, stilt_plots},
    hydrology::PURELAKE_WATER_Z as WATER,
    noise::{splitmix64, u64_to_f32},
};

const WOOD: [f32; 3] = [0.80, 0.70, 0.56];
const SHELLS: [[f32; 3]; 5] = [
    [0.90, 0.80, 0.66],
    [0.84, 0.66, 0.52],
    [0.74, 0.76, 0.62],
    [0.92, 0.86, 0.76],
    [0.80, 0.70, 0.66],
];
const CLOTH: [[f32; 3]; 4] = [
    [0.90, 0.48, 0.30],
    [0.94, 0.78, 0.36],
    [0.30, 0.62, 0.66],
    [0.88, 0.84, 0.74],
];

struct Village {
    /// With `pos.xy` relative to the middle of the village.
    solids: Vec<Solid>,
    roll: u64,
}

/// How far from its middle a village has anything.
pub(crate) fn reach_m(site: &SiteInfo) -> f64 {
    site.radius_m as f64 * 0.75 + 30.0
}

pub(crate) fn emit(site: &SiteInfo, node: EmitArea, out: &mut Vec<Solid>) {
    let to_node = site.pos - node.origin_m();
    let far = (to_node - node.size_m() * 0.5).abs().max_element();
    if node.lod < 7 || far > node.size_m() * 0.5 + reach_m(site) {
        return;
    }
    for s in build(site) {
        let p = to_node + s.pos.truncate().as_dvec2();
        let inside = p.min_element() >= 0.0 && p.max_element() < node.size_m();
        if inside && s.min_lod <= node.lod {
            out.push(Solid {
                pos: p.as_vec2().extend(s.pos.z),
                ..s
            });
        }
    }
}

fn build(site: &SiteInfo) -> Vec<Solid> {
    let mut v = Village {
        solids: Vec::new(),
        roll: site.seed as u64,
    };
    let plots: Vec<(DVec2, u64, u64)> = stilt_plots(site).collect();
    for (i, &(p, h, _)) in plots.iter().enumerate() {
        let c = (p - site.pos).as_vec2();
        v.roll = h;
        if i == 0 {
            v.inn(c);
            continue;
        }
        let door = (-c).to_angle() + v.range(-0.7, 0.7);
        let r = v.range(3.5, 4.9);
        v.house(c, r, door);
        match v.unit() {
            t if t < 0.34 => v.rack(c + Vec2::from_angle(door + 1.9) * (r + 3.6), door),
            t if t < 0.70 => v.raft(c + Vec2::from_angle(door - 1.7) * (r + 3.8), door),
            _ => v.floats(c + Vec2::from_angle(door + 2.4) * (r + 3.0)),
        }
        // Flat stones to sit on and to put things on before the door.
        for k in 0..2 {
            let q = c + Vec2::from_angle(door + 0.35 * (k * 2 - 1) as f32) * (r + 1.9);
            let half = Vec3::new(v.range(0.6, 1.0), v.range(0.5, 0.8), 0.45);
            let turn = v.range(0.0, TAU);
            v.put(
                q,
                WATER - 0.1,
                turn,
                half,
                Shape::Rock,
                Material::FieldStone,
                [0.8; 3],
                10,
            );
        }
    }
    v.roll = splitmix64(site.seed as u64);
    let reach = site.radius_m * 0.48;
    v.weir(Vec2::from_angle(2.5) * (reach + 4.0), 2.5);
    v.weir(Vec2::from_angle(-2.3) * (reach + 2.0), -2.3);
    if site.is_canonical {
        v.clefts(Vec2::new(reach + 14.0, 0.0));
    }
    v.solids
}

impl Village {
    fn unit(&mut self) -> f32 {
        self.roll = splitmix64(self.roll);
        u64_to_f32(self.roll)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    fn pick(&mut self, from: &[[f32; 3]]) -> [f32; 3] {
        from[(self.unit() * from.len() as f32) as usize % from.len()]
    }

    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        p: Vec2,
        z: f32,
        yaw: f32,
        half: Vec3,
        shape: Shape,
        material: Material,
        tint: [f32; 3],
        min_lod: u8,
    ) {
        self.solids.push(Solid {
            pos: p.extend(z),
            rot: Quat::from_rotation_z(yaw),
            half,
            shape,
            material,
            tint,
            min_lod,
        });
    }

    /// Upright and round, from `z0` to `z1` above the water.
    #[allow(clippy::too_many_arguments)]
    fn round(
        &mut self,
        p: Vec2,
        (z0, z1): (f32, f32),
        (r0, r1): (f32, f32),
        material: Material,
        tint: [f32; 3],
        min_lod: u8,
    ) {
        let half = Vec3::new(r0, r1, (z1 - z0) * 0.5);
        let z = WATER + (z0 + z1) * 0.5;
        self.put(p, z, 0.0, half, Shape::Cylinder, material, tint, min_lod);
    }

    fn pole(&mut self, p: Vec2, high: f32) {
        self.round(p, (-0.8, high), (0.09, 0.06), Material::Timber, WOOD, 9);
    }

    /// One shell over a round wall that leans outwards, on a ring of stone that shows above the water.
    fn shell(&mut self, c: Vec2, r: f32, wall: f32, tint: [f32; 3]) {
        let stone = [0.78, 0.76, 0.72];
        self.round(
            c,
            (-0.9, 0.28),
            (r + 0.75, r + 0.55),
            Material::FieldStone,
            stone,
            7,
        );
        let clay = tint.map(|t| t * 1.06);
        self.round(
            c,
            (0.2, wall),
            (r * 0.90, r * 0.98),
            Material::OchrePlaster,
            clay,
            7,
        );
        self.round(
            c,
            (wall - 0.12, wall + 0.14),
            (r * 1.10, r * 1.13),
            Material::CremStone,
            tint,
            9,
        );
        let high = r * 0.66;
        let turn = self.range(0.0, TAU);
        let half = Vec3::new(r * 1.10, r * 1.10, high * 0.5);
        let z = WATER + wall + 0.1 + high * 0.5;
        self.put(
            c,
            z,
            turn,
            half,
            Shape::Cupola,
            Material::CremStone,
            tint,
            7,
        );
        // Smoke goes out at the top, under a lid.
        let top = wall + high;
        self.round(
            c,
            (top - 0.3, top + 0.45),
            (0.55, 0.45),
            Material::CremStone,
            clay,
            9,
        );
        self.round(
            c,
            (top + 0.65, top + 0.8),
            (0.75, 0.7),
            Material::CremStone,
            tint,
            10,
        );
    }

    fn door(&mut self, c: Vec2, r: f32, a: f32) {
        let out = Vec2::from_angle(a);
        let at = c + out * r * 0.95;
        let frame = Vec3::new(0.32, 0.95, 1.05);
        self.put(
            at,
            WATER + 1.0,
            a,
            frame,
            Shape::Box,
            Material::Timber,
            WOOD,
            9,
        );
        let cloth = self.pick(&CLOTH);
        let hanging = Vec3::new(0.06, 0.68, 0.92);
        let p = at + out * 0.32;
        self.put(
            p,
            WATER + 0.95,
            a,
            hanging,
            Shape::Box,
            Material::Canvas,
            cloth,
            9,
        );
        for k in [-1.0f32, 1.0] {
            let hole = c + Vec2::from_angle(a + k * 0.85) * r * 0.955;
            let half = Vec3::new(0.10, 0.36, 0.30);
            let dark = [0.16, 0.15, 0.14];
            self.put(
                hole,
                WATER + 1.45,
                a + k * 0.85,
                half,
                Shape::Box,
                Material::Timber,
                dark,
                10,
            );
        }
    }

    fn house(&mut self, c: Vec2, r: f32, door: f32) {
        let tint = self.pick(&SHELLS);
        let wall = self.range(1.9, 2.3);
        self.shell(c, r, wall, tint);
        self.door(c, r, door);
        // Families that grow add smaller ones to it.
        let more = [0.55f32, 0.25].map(|share| self.unit() < share);
        for (k, _) in more.into_iter().enumerate().filter(|m| m.1) {
            let side = if k == 0 { 1.0 } else { -1.0 };
            let a = door + side * self.range(1.9, 2.4);
            let s = r * self.range(0.48, 0.64);
            let q = c + Vec2::from_angle(a) * (r + s * 0.62);
            self.shell(q, s, wall * 0.85, tint.map(|t| t * 0.95));
        }
    }

    /// The largest house, open in front, with tables under awnings where the water is only a hand deep.
    fn inn(&mut self, c: Vec2) {
        let tint = [0.94, 0.84, 0.68];
        self.shell(c, 7.0, 2.9, tint);
        self.door(c, 7.0, -FRAC_PI_2);
        for a in [0.55f32, 2.6] {
            self.shell(c + Vec2::from_angle(a) * 8.8, 3.9, 2.3, tint);
        }
        let stone = [0.80, 0.78, 0.74];
        let yard = c + Vec2::new(0.0, -13.5);
        self.round(
            yard,
            (-0.9, 0.12),
            (8.2, 8.0),
            Material::FieldStone,
            stone,
            8,
        );
        for k in 0..5 {
            let a = -FRAC_PI_2 + (k as f32 - 2.0) * 0.72;
            let p = yard + Vec2::from_angle(a) * 5.2;
            self.round(p, (0.1, 0.85), (0.16, 0.16), Material::Timber, WOOD, 10);
            self.round(p, (0.85, 0.95), (1.0, 1.0), Material::Timber, WOOD, 9);
            for s in 0..3 {
                let q = p + Vec2::from_angle(s as f32 * 2.1 + k as f32) * 1.5;
                self.round(q, (0.1, 0.52), (0.26, 0.28), Material::Timber, WOOD, 10);
            }
            self.pole(p, 2.9);
            let cloth = CLOTH[k % 4];
            self.round(p, (2.5, 3.2), (2.2, 0.1), Material::Canvas, cloth, 8);
        }
        // Lanterns on poles show the way in the evening.
        for k in 0..8 {
            let p = c + Vec2::from_angle(k as f32 / 8.0 * TAU + 0.2) * 17.0;
            self.pole(p, 2.5);
            let glass = [1.0, 0.86, 0.55];
            self.round(
                p,
                (2.5, 2.95),
                (0.17, 0.17),
                Material::StormlightGlass,
                glass,
                9,
            );
        }
    }

    /// Logs with a low cabin of reeds, held by a pole.
    fn raft(&mut self, p: Vec2, yaw: f32) {
        let x = Vec2::from_angle(yaw);
        let n = 6;
        for i in 0..n {
            let q = p + x.perp() * (i as f32 - (n - 1) as f32 * 0.5) * 0.46;
            let long = self.range(2.5, 3.1);
            let half = Vec3::new(long, 0.21, 0.16);
            let shade = self.range(0.86, 1.05);
            let tint = WOOD.map(|c| c * shade);
            self.put(
                q,
                WATER + 0.10,
                yaw,
                half,
                Shape::Box,
                Material::Timber,
                tint,
                9,
            );
        }
        let reed = [0.90, 0.80, 0.52];
        let cabin = Vec3::new(1.25, 1.05, 0.65);
        let at = p - x * 0.8;
        self.put(
            at,
            WATER + 0.9,
            yaw,
            cabin,
            Shape::GableRoof,
            Material::StormRoof,
            reed,
            8,
        );
        self.pole(p + x * 3.3, 2.0);
    }

    /// Fish hung up to dry between poles.
    fn rack(&mut self, p: Vec2, yaw: f32) {
        let x = Vec2::from_angle(yaw + FRAC_PI_2);
        for s in [-1.0f32, 0.0, 1.0] {
            self.pole(p + x * s * 2.4, 2.1);
        }
        for up in [1.35f32, 2.0] {
            let half = Vec3::new(2.5, 0.05, 0.05);
            let a = yaw + FRAC_PI_2;
            self.put(
                p,
                WATER + up,
                a,
                half,
                Shape::Box,
                Material::Timber,
                WOOD,
                9,
            );
            for i in 0..9 {
                let q = p + x * (i as f32 - 4.0) * 0.52;
                let long = self.range(0.18, 0.28);
                let fish = Vec3::new(0.10, 0.03, long);
                let silver = [0.80, 0.72, 0.66];
                let z = WATER + up - long;
                self.put(q, z, a, fish, Shape::Box, Material::Canvas, silver, 11);
            }
        }
    }

    /// Traps of wicker, stacked, and floats of gourds.
    fn floats(&mut self, p: Vec2) {
        let reed = [0.84, 0.72, 0.46];
        for k in 0..4 {
            let q = p + Vec2::from_angle(k as f32 * 2.0) * 0.75;
            self.round(q, (-0.3, 0.75), (0.48, 0.36), Material::Lattice, reed, 10);
        }
        self.round(p, (0.7, 1.55), (0.46, 0.34), Material::Lattice, reed, 10);
    }

    /// Two curved fences of stakes and wicker that lead fish into a pound.
    fn weir(&mut self, c: Vec2, a: f32) {
        let out = Vec2::from_angle(a);
        let reed = [0.72, 0.60, 0.42];
        for side in [-1.0f32, 1.0] {
            let at = |t: f32| c + out * (t * 24.0) + out.perp() * side * (1.6 + t * t * 15.0);
            const N: usize = 11;
            for i in 0..N {
                let (p, q) = (at(i as f32 / N as f32), at((i + 1) as f32 / N as f32));
                let lean = self.range(0.9, 1.5);
                self.pole(p, lean);
                let d = q - p;
                let half = Vec3::new(d.length() * 0.5, 0.04, 0.42);
                let z = WATER + 0.12;
                self.put(
                    (p + q) * 0.5,
                    z,
                    d.to_angle(),
                    half,
                    Shape::Box,
                    Material::Lattice,
                    reed,
                    9,
                );
            }
        }
        const M: usize = 12;
        for i in 1..M {
            let b = a + TAU * (i as f32 / M as f32);
            let p = c - out * 3.6 + Vec2::from_angle(b) * 3.9;
            self.pole(p, 1.2);
            let half = Vec3::new(1.02, 0.04, 0.45);
            let turn = b + FRAC_PI_2;
            self.put(
                p,
                WATER + 0.12,
                turn,
                half,
                Shape::Box,
                Material::Lattice,
                reed,
                9,
            );
        }
    }

    /// Two ridges of rock with a narrow way of water between them. Before a storm the rafts go in there.
    fn clefts(&mut self, c: Vec2) {
        let rock = [0.72, 0.68, 0.62];
        for k in 0..4 {
            let y = (k as f32 - 1.5) * 13.0;
            for i in 0..4 {
                let p = c + Vec2::new(i as f32 * 8.5 + self.range(-1.0, 1.0), y);
                let half = Vec3::new(
                    self.range(5.5, 7.5),
                    self.range(3.4, 4.4),
                    self.range(3.0, 5.2),
                );
                let turn = self.range(-0.2, 0.2);
                let z = WATER + half.z * 0.25;
                self.put(p, z, turn, half, Shape::Rock, Material::CremStone, rock, 7);
            }
            if k < 3 {
                for i in 0..2 {
                    self.raft(c + Vec2::new(4.0 + i as f32 * 10.0, y + 6.5), 0.0);
                }
            }
        }
    }
}
