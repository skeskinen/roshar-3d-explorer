//! Azimir: the Bronze Palace in its garden of bronze, the dome that keeps the Oathgate dry, the Grand
//! Market around it, and lamps along the avenues. The bodies of the two great domes are the landmark in
//! `world/spots/azimir.toml`, since they are seen from very far.

use super::parts::{BRONZE, Tint};
use super::*;

const HOUSE: Vec2 = Vec2::new(0.0, 160.0);
const DOME: Vec2 = Vec2::new(310.0, -290.0);
/// Of the wall under the dome, and of the dome over it.
const DOME_M: f32 = 104.0;
const DRUM_M: f32 = 14.0;
const RISE_M: f32 = 62.0;
/// Radius of the garden wall.
const GARDEN_M: f32 = 190.0;

const IVORY: Tint = [0.98, 0.90, 0.74];
const SAND: Tint = [0.90, 0.76, 0.54];
const DARK_BRONZE: Tint = [0.52, 0.40, 0.24];
const PATH_BRONZE: Tint = [0.74, 0.60, 0.34];
const TILE: Tint = [0.36, 0.92, 0.96];

/// `n` directions around a circle, the first at `from` turns of one step.
fn around(n: usize, from: f32) -> impl Iterator<Item = f32> {
    (0..n).map(move |i| (i as f32 + from) / n as f32 * TAU)
}

impl Builder<'_> {
    /// Directions of the avenues from the palace, by the gates they lead to.
    fn avenues(&self) -> Vec<f32> {
        (self.city.plan.gates.iter())
            .map(|g| (*g - HOUSE).to_angle())
            .collect()
    }

    pub(super) fn azimir(&mut self) {
        self.bronze_palace();
        self.garden();
        self.oathgate_dome();
        self.grand_market();
        self.pools();
        for a in self.avenues() {
            let d = Vec2::from_angle(a);
            let mut s = GARDEN_M + 40.0;
            while polygon_distance(&self.city.plan.wall, HOUSE + d * s) < -20.0 {
                for side in [-1.0f32, 1.0] {
                    let p = HOUSE + d * s + d.perp() * side * 9.5;
                    if p.distance(DOME) > DOME_M + 24.0 {
                        self.lamp(p, 4.2);
                    }
                }
                s += 36.0;
            }
        }
    }

    fn disc(&mut self, p: Vec2, r: f32, z: (f32, f32), m: Material, tint: Tint, lod: u8) {
        self.column(p, z.0, z.1, (r, r), m, tint, lod);
    }

    fn bronze_palace(&mut self) {
        let (o, g) = (HOUSE, self.z(HOUSE));
        let (stone, bronze) = (Material::PaleLimestone, Material::Bronze);
        // The whole court is bronze, soulcast in one piece, with rays and rings in it.
        self.disc(
            o,
            GARDEN_M - 2.0,
            (g - 3.0, g + 0.3),
            bronze,
            DARK_BRONZE,
            5,
        );
        for (r, tint, up) in [
            (152.0, BRONZE, 0.38),
            (149.0, DARK_BRONZE, 0.46),
            (124.0, PATH_BRONZE, 0.54),
        ] {
            self.disc(o, r, (g, g + up), bronze, tint, 7);
        }
        for a in self.avenues() {
            let d = Vec2::from_angle(a);
            let path = Lot {
                c: o + d * 153.0,
                half: Vec2::new(37.0, 6.0),
                yaw: a,
            };
            self.block(path, g, g + 0.62, Shape::Box, stone, IVORY, 7);
        }
        // Steps up to the gallery that runs around the house.
        for (i, r) in [120.0f32, 118.8, 117.6, 116.4, 115.2, 114.0]
            .into_iter()
            .enumerate()
        {
            let up = g + 0.7 + i as f32 * 0.5;
            self.disc(o, r, (g - 1.0, up), stone, IVORY, 8);
        }
        let floor = g + 3.2;
        let eaves = floor + 16.0;
        self.arcade(o, 105.0, (floor, eaves), 56, 1.5, IVORY, 6, |_| false);
        self.disc(o, 92.0, (floor, eaves), Material::OchrePlaster, SAND, 5);
        for a in around(56, 0.5) {
            let door = Lot {
                c: o + Vec2::from_angle(a) * 91.8,
                half: Vec2::new(2.3, 0.5),
                yaw: a + FRAC_PI_2,
            };
            let dark = [0.30, 0.22, 0.16];
            let timber = Material::Timber;
            self.block(door, floor, floor + 7.0, Shape::Box, timber, dark, 9);
        }
        self.disc(o, 108.0, (eaves, eaves + 1.4), stone, IVORY, 5);
        self.railing(o, 106.6, eaves + 1.4, 84, IVORY);
        // The drum of the great dome: arches with windows, a band of tiles, a ring of small domes.
        let low = eaves + 1.4;
        let high = g + 50.0;
        self.arcade(o, 80.0, (low, high - 7.0), 40, 2.2, IVORY, 6, |_| false);
        for a in around(40, 0.5) {
            let window = Lot {
                c: o + Vec2::from_angle(a) * 77.4,
                half: Vec2::new(4.6, 1.0),
                yaw: a + FRAC_PI_2,
            };
            let glass = Material::Glass;
            let (z0, z1) = (low + 2.0, high - 8.0);
            self.block(window, z0, z1, Shape::Box, glass, [1.0, 0.94, 0.84], 7);
        }
        self.disc(o, 83.0, (high - 7.0, high - 5.4), stone, IVORY, 6);
        self.disc(
            o,
            81.6,
            (high - 5.4, high - 1.6),
            Material::StormRoof,
            TILE,
            6,
        );
        self.disc(o, 85.0, (high - 1.6, high), bronze, BRONZE, 6);
        for a in around(20, 0.0) {
            let p = o + Vec2::from_angle(a) * 96.0;
            self.disc(p, 4.6, (low, low + 6.0), stone, IVORY, 7);
            self.bulb(p, low + 6.0, 5.0, 9.5, bronze, BRONZE, 7);
        }
        // Eight lesser domes stand in the gallery, four of them larger.
        for (i, a) in around(8, 0.5).enumerate() {
            let (r, up, rise) = [(22.0, 34.0, 38.0), (16.0, 27.0, 27.0)][i % 2];
            let p = o + Vec2::from_angle(a) * 112.0;
            let plaster = Material::OchrePlaster;
            self.disc(p, r, (g - 2.0, g + up), plaster, SAND, 4);
            self.arcade(p, r + 0.6, (g + 0.6, g + 13.0), 12, 1.0, IVORY, 7, |_| {
                false
            });
            self.disc(p, r + 1.6, (g + 13.0, g + 14.2), stone, IVORY, 7);
            for b in around(12, 0.5) {
                let window = Lot {
                    c: p + Vec2::from_angle(b) * (r - 0.1),
                    half: Vec2::new(r * 0.09, 0.5),
                    yaw: b + FRAC_PI_2,
                };
                let (z0, z1) = (g + 17.0, g + up - 4.5);
                let light = [1.0, 0.94, 0.84];
                self.block(window, z0, z1, Shape::Box, Material::Glass, light, 8);
            }
            let tiles = (g + up - 3.4, g + up - 1.0);
            self.disc(p, r + 0.4, tiles, Material::StormRoof, TILE, 7);
            self.disc(p, r + 1.4, (g + up - 1.0, g + up), stone, IVORY, 6);
            self.bulb(p, g + up, r * 1.06, rise, bronze, BRONZE, 4);
        }
        // Four slender towers.
        for a in around(4, 0.375) {
            let p = o + Vec2::from_angle(a) * 146.0;
            self.disc(p, 6.4, (g - 1.0, g + 5.0), stone, IVORY, 6);
            self.column(p, g + 5.0, g + 88.0, (4.6, 3.1), stone, IVORY, 4);
            for (z, r) in [(38.0, 5.8), (64.0, 5.2), (88.0, 4.8)] {
                self.column(p, g + z - 2.2, g + z, (3.6, r), stone, SAND, 7);
                self.disc(p, r + 0.2, (g + z, g + z + 0.4), bronze, BRONZE, 8);
                self.railing(p, r - 0.2, g + z + 0.4, 10, IVORY);
            }
            self.disc(p, 2.5, (g + 88.0, g + 95.0), stone, IVORY, 6);
            self.bulb(p, g + 95.0, 3.6, 10.0, bronze, BRONZE, 5);
        }
    }

    /// Railing around a circle.
    fn railing(&mut self, c: Vec2, r: f32, z: f32, pieces: usize, tint: Tint) {
        for a in around(pieces, 0.5) {
            let piece = Lot {
                c: c + Vec2::from_angle(a) * r,
                half: Vec2::new(r * TAU * 0.5 / pieces as f32, 0.22),
                yaw: a + FRAC_PI_2,
            };
            let m = Material::PaleLimestone;
            self.block(piece, z, z + 1.2, Shape::Balustrade, m, tint, 9);
        }
    }

    fn garden(&mut self) {
        let (o, g) = (HOUSE, self.z(HOUSE));
        let avenues = self.avenues();
        let gap = |a: f32| {
            let off = |b: &f32| ((a - b + TAU * 1.5).rem_euclid(TAU) - TAU * 0.5).abs();
            avenues.iter().any(|b| off(b) < 0.075)
        };
        self.arcade(o, GARDEN_M, (g - 0.5, g + 10.0), 120, 0.9, IVORY, 7, gap);
        for a in &avenues {
            let d = Vec2::from_angle(*a);
            for side in [-1.0f32, 1.0] {
                let p = o + d * GARDEN_M + d.perp() * side * 13.6;
                let plaster = Material::OchrePlaster;
                self.column(p, g - 1.0, g + 19.0, (4.6, 4.2), plaster, SAND, 6);
                let stone = Material::PaleLimestone;
                self.disc(p, 4.9, (g + 19.0, g + 20.2), stone, IVORY, 7);
                self.bulb(p, g + 20.2, 4.7, 9.0, Material::Bronze, BRONZE, 6);
            }
            let gate = Lot {
                c: o + d * GARDEN_M,
                half: Vec2::new(9.8, 1.6),
                yaw: a + FRAC_PI_2,
            };
            let stone = Material::PaleLimestone;
            self.block(gate, g + 5.2, g + 15.0, Shape::Arch, stone, IVORY, 7);
            self.block(gate, g + 15.0, g + 16.4, Shape::Box, stone, SAND, 7);
        }
        // Trees of bronze, and still water between them.
        for i in 0..150 {
            let mut dice = Dice::at(self.world, Vec2::new(i as f32, 7.0), 0x4B22);
            let a = (i as f32 + dice.range(0.1, 0.9)) / 150.0 * TAU;
            let r = dice.range(132.0, 183.0);
            let p = o + Vec2::from_angle(a) * r;
            let tower =
                around(4, 0.375).any(|t| p.distance(o + Vec2::from_angle(t) * 146.0) < 12.0);
            let lesser = around(8, 0.5).any(|t| p.distance(o + Vec2::from_angle(t) * 112.0) < 30.0);
            let path = avenues.iter().any(|b| {
                let d = Vec2::from_angle(*b);
                (p - o).dot(d) > 0.0 && (p - o).perp_dot(d).abs() < 10.0
            });
            if tower || lesser || path || (r - 150.5).abs() < 4.0 {
                continue;
            }
            let up = dice.range(4.0, 7.5);
            let m = Material::Bronze;
            self.column(p, g, g + up, (0.42, 0.20), m, DARK_BRONZE, 9);
            let crowns = [(0.0, 0.0, 1.0f32), (1.5, 0.4, 0.66), (-1.2, 1.0, 0.7)];
            for (x, y, s) in crowns {
                let size = dice.range(1.9, 2.8) * s;
                self.put(
                    (p + Vec2::new(x, y)).extend(g + up + size * 0.4 * s),
                    Quat::from_rotation_z(dice.range(0.0, TAU)),
                    Vec3::new(size, size, size * 0.8),
                    Shape::Rock,
                    m,
                    dice.pick(&[BRONZE, [0.80, 0.68, 0.36], [0.70, 0.74, 0.46]]),
                    8,
                );
            }
        }
    }

    /// "Low" for its width: a wall of stone, twelve buttresses, ribs of bronze and a lantern on top.
    fn oathgate_dome(&mut self) {
        let (o, g) = (DOME, self.z(DOME));
        let (stone, bronze) = (Material::PaleLimestone, Material::Bronze);
        let foot = g + DRUM_M;
        self.disc(o, DOME_M + 17.0, (g - 3.0, g + 0.5), stone, SAND, 6);
        self.disc(o, DOME_M + 15.5, (g - 1.0, g + 1.0), stone, IVORY, 7);
        let doors = |a: f32| (a / FRAC_PI_2 - (a / FRAC_PI_2).round()).abs() < 0.12;
        self.arcade(
            o,
            DOME_M + 1.0,
            (g + 1.0, foot - 1.0),
            72,
            1.4,
            IVORY,
            7,
            doors,
        );
        const COPING: usize = 72;
        for a in around(COPING, 0.5) {
            let piece = Lot {
                c: o + Vec2::from_angle(a) * (DOME_M + 1.2),
                half: Vec2::new((DOME_M + 3.2) * TAU * 0.5 / COPING as f32, 2.0),
                yaw: a + FRAC_PI_2,
            };
            self.block(piece, foot - 1.0, foot + 0.6, Shape::Box, stone, IVORY, 6);
        }
        self.railing(o, DOME_M + 2.6, foot + 0.6, 88, IVORY);
        for a in around(12, 0.5) {
            let d = Vec2::from_angle(a);
            let rest = |out: f32, hx: f32, hy: f32| Lot {
                c: o + d * (DOME_M + out),
                half: Vec2::new(hx, hy),
                yaw: a,
            };
            self.block(
                rest(3.0, 3.6, 3.4),
                g - 1.0,
                foot + 5.0,
                Shape::Box,
                stone,
                IVORY,
                5,
            );
            self.block(
                rest(10.5, 5.0, 2.8),
                g - 1.0,
                foot,
                Shape::StormWedge,
                stone,
                SAND,
                6,
            );
            self.bulb(
                o + d * (DOME_M + 3.0),
                foot + 5.0,
                3.3,
                6.4,
                bronze,
                BRONZE,
                7,
            );
        }
        // Raised ribs with rings between them.
        let on = |t: f32, over: f32| {
            let (s, c) = t.sin_cos();
            ((DOME_M + over) * c, foot + (RISE_M + over) * s)
        };
        // Steps of the dome's own facets.
        const STEPS: usize = 11;
        let last = 82.5f32.to_radians();
        for a in around(12, 0.5) {
            let d = Vec2::from_angle(a);
            for i in 0..STEPS {
                let at = |i: usize| {
                    let (r, z) = on(i as f32 / STEPS as f32 * last, 1.9);
                    (o + d * r).extend(z)
                };
                let dark = [0.70, 0.55, 0.30];
                self.sloped(at(i), at(i + 1), 1.1, 2.6, Shape::Box, bronze, dark, 6);
            }
        }
        for t in [30.0f32, 52.5, 67.5] {
            let (r, z) = on(t.to_radians(), 0.6);
            const PIECES: usize = 48;
            for a in around(PIECES, 0.5) {
                let piece = Lot {
                    c: o + Vec2::from_angle(a) * (r + 0.2),
                    half: Vec2::new(r * TAU * 0.5 / PIECES as f32 + 0.1, 0.6),
                    yaw: a + FRAC_PI_2,
                };
                self.block(piece, z - 0.5, z + 0.6, Shape::Box, bronze, BRONZE, 7);
            }
        }
        // Daylight falls in through the lantern.
        let top = foot + RISE_M - 1.0;
        self.disc(o, 13.0, (top, top + 1.8), stone, IVORY, 6);
        let light = [1.0, 0.90, 0.72];
        let glass = Material::StormlightGlass;
        self.disc(o, 12.6, (top - 0.4, top + 0.2), glass, light, 8);
        self.disc(o, 9.0, (top, top + 8.0), glass, light, 5);
        self.arcade(o, 10.6, (top + 1.8, top + 9.0), 12, 0.8, IVORY, 7, |_| {
            false
        });
        self.disc(o, 12.0, (top + 9.0, top + 10.0), stone, IVORY, 6);
        self.bulb(o, top + 10.0, 10.6, 15.0, bronze, BRONZE, 5);
        // Four porches, each with a wall behind its arch so that no wind blows straight in.
        for a in around(4, 0.0) {
            let d = Vec2::from_angle(a);
            let part = |out: f32, along: f32, hx: f32, hy: f32| Lot {
                c: o + d * (DOME_M + out) + d.perp() * along,
                half: Vec2::new(hx, hy),
                yaw: a + FRAC_PI_2,
            };
            let up = g + 19.0;
            for side in [-1.0f32, 1.0] {
                let wing = part(6.0, side * 13.0, 3.2, 12.0);
                self.block(wing, g - 1.0, up, Shape::Box, stone, IVORY, 6);
                let c = o + d * (DOME_M + 16.0) + d.perp() * side * 13.0;
                self.bulb(c, up, 3.4, 7.0, bronze, BRONZE, 7);
            }
            let arch = part(16.5, 0.0, 10.4, 1.6);
            self.block(arch, up - 11.0, up - 0.6, Shape::Arch, stone, IVORY, 6);
            let screen = part(7.0, 0.0, 9.9, 1.0);
            self.block(screen, g - 1.0, up - 2.0, Shape::Box, stone, SAND, 7);
            let tiles = part(8.1, 0.0, 6.5, 0.2);
            let roof = Material::StormRoof;
            self.block(tiles, g + 5.0, up - 6.0, Shape::Box, roof, TILE, 8);
            let lid = part(6.0, 0.0, 16.6, 12.4);
            self.block(lid, up - 0.6, up + 0.6, Shape::Box, stone, IVORY, 6);
            let c = o + d * (DOME_M + 6.0);
            self.disc(c, 8.0, (up + 0.6, up + 4.0), stone, IVORY, 6);
            self.bulb(c, up + 4.0, 8.4, 13.0, bronze, BRONZE, 6);
        }
        self.under_the_dome(o, g);
    }

    /// The inner face of the dome, and the platform below it. Only seen by those who are inside.
    fn under_the_dome(&mut self, o: Vec2, g: f32) {
        const SIDES: usize = 48;
        const ROWS: usize = 9;
        let (r, foot) = (DOME_M - 1.6, g + DRUM_M);
        let stone = Material::PaleLimestone;
        self.disc(o, DOME_M - 0.5, (g - 1.0, g + 1.2), stone, SAND, 8);
        for a in around(SIDES, 0.5) {
            let d = Vec2::from_angle(a);
            // The back of a pane, its +y, looks away from the middle.
            let half = r * (TAU * 0.5 / SIDES as f32).tan() + 0.05;
            let wall = Lot {
                c: o + d * (r + 0.2),
                half: Vec2::new(half, 0.2),
                yaw: a - FRAC_PI_2,
            };
            self.block(wall, g, foot, Shape::Pane, stone, IVORY, 9);
            for i in 0..ROWS {
                let at = |i: usize| {
                    let (s, c) = (i as f32 / ROWS as f32 * 80.0f32.to_radians()).sin_cos();
                    Vec2::new(r * c, foot + (RISE_M - 1.6) * s)
                };
                let (p, q) = (at(i), at(i + 1));
                let slope = q - p;
                let middle = (p + q) * 0.5;
                // Wide enough at the lower edge; the rows above cover what sticks out.
                let wide = p.x * (TAU * 0.5 / SIDES as f32).tan() + 0.05;
                let lean = (-slope.x).atan2(slope.y);
                let rot = Quat::from_rotation_z(a - FRAC_PI_2) * Quat::from_rotation_x(lean);
                let bands = [[0.86, 0.66, 0.38], [1.15, 0.92, 0.54]];
                self.put(
                    (o + d * middle.x).extend(middle.y) + rot * Vec3::Y * 0.1,
                    rot,
                    Vec3::new(wide, 0.1, slope.length() * 0.5 + 0.05),
                    Shape::Pane,
                    Material::Bronze,
                    bands[i % 2],
                    9,
                );
            }
        }
        for a in around(24, 0.5) {
            let d = Vec2::from_angle(a);
            self.column(
                o + d * (r - 3.0),
                g,
                foot + 0.4,
                (1.0, 0.85),
                stone,
                IVORY,
                9,
            );
            let p = o + d * (r - 9.0);
            self.lamp(p, 5.0);
        }
        let slate = [0.62, 0.72, 0.80];
        let dark = Material::DarkAshlar;
        self.disc(o, 46.0, (g, g + 2.4), stone, SAND, 8);
        self.disc(o, 45.0, (g, g + 3.4), stone, IVORY, 8);
        self.disc(o, 42.0, (g, g + 3.5), dark, slate, 9);
        self.disc(o, 39.0, (g, g + 3.6), stone, IVORY, 9);
        self.disc(o, 17.0, (g, g + 3.7), dark, slate, 9);
        self.disc(o, 4.6, (g, g + 12.0), stone, IVORY, 8);
        self.bulb(o, g + 12.0, 5.0, 7.0, Material::Bronze, BRONZE, 8);
        for a in around(10, 0.0) {
            self.lamp(o + Vec2::from_angle(a) * 36.0, 7.0);
        }
    }

    /// Water in the middle of each park, with a kiosk on an island.
    fn pools(&mut self) {
        for park in &self.city.plan.parks {
            let p = park.iter().sum::<Vec2>() / park.len() as f32;
            let g = self.z(p);
            let stone = Material::PaleLimestone;
            self.disc(p, 24.0, (g - 2.0, g + 0.5), stone, IVORY, 7);
            let water = [0.10, 0.52, 1.9];
            self.disc(p, 22.6, (g, g + 0.56), Material::Bronze, water, 7);
            self.disc(p, 7.4, (g, g + 1.2), stone, IVORY, 7);
            self.arcade(p, 5.4, (g + 1.2, g + 7.0), 8, 0.35, IVORY, 7, |_| false);
            self.disc(p, 6.0, (g + 7.0, g + 7.7), stone, IVORY, 7);
            self.bulb(p, g + 7.7, 5.2, 8.0, Material::Bronze, BRONZE, 6);
            for a in around(4, 0.5) {
                let d = Vec2::from_angle(a);
                let walk = Lot {
                    c: p + d * 15.0,
                    half: Vec2::new(8.4, 1.6),
                    yaw: a,
                };
                self.block(walk, g, g + 0.9, Shape::Box, stone, IVORY, 8);
                self.lamp(p + d * 28.0, 4.2);
            }
            for i in 0..36 {
                let mut dice = Dice::at(self.world, p + Vec2::new(i as f32, 0.0), 0x4B24);
                let at = p + Vec2::from_angle(dice.range(0.0, TAU)) * dice.range(29.0, 42.0);
                let up = dice.range(4.5, 9.0);
                let bark = [0.66, 0.50, 0.36];
                let lean = Quat::from_rotation_y(dice.range(-0.12, 0.05));
                let half = Vec3::new(0.24, 0.16, up * 0.5);
                let trunk = Material::Timber;
                let at = at.extend(g + up * 0.5 - 0.2);
                self.put(at, lean, half, Shape::Cylinder, trunk, bark, 9);
                let top = at + lean * Vec3::Z * up * 0.5;
                for k in 0..3 {
                    let size = dice.range(1.3, 2.4);
                    let off = Vec2::from_angle(k as f32 * 2.1 + up) * 1.1;
                    let leaves = dice.pick(&[[0.42, 0.62, 0.26], [0.34, 0.54, 0.24]]);
                    self.put(
                        top + off.extend(dice.range(-0.3, 0.7)),
                        Quat::from_rotation_z(up * k as f32),
                        Vec3::new(size, size, size * 0.62),
                        Shape::Rock,
                        Material::FieldStone,
                        leaves,
                        8,
                    );
                }
            }
        }
    }

    /// Rings of stalls around the dome, with lanes to its four doors.
    fn grand_market(&mut self) {
        let avenues: Vec<(Vec2, Vec2)> = (self.avenues().into_iter())
            .map(|a| (HOUSE, Vec2::from_angle(a)))
            .collect();
        for (ring, r) in [131.0f32, 139.5, 154.0, 162.5, 177.0, 185.5, 200.0]
            .into_iter()
            .enumerate()
        {
            let n = (r * TAU / 7.4) as usize;
            for (i, a) in around(n, 0.0).enumerate() {
                let d = Vec2::from_angle(a);
                let p = DOME + d * r;
                let door = d.x.abs().min(d.y.abs()) * r < 11.0;
                let road = (avenues.iter())
                    .any(|(o, e)| (p - *o).dot(*e) > 0.0 && (p - *o).perp_dot(*e).abs() < 17.0);
                let mut dice = Dice::at(self.world, p, 0x4B23);
                if door || road || i % 9 == 0 || dice.unit() < 0.12 {
                    continue;
                }
                // Two rows stand back to back and face the lanes.
                let turn = [-FRAC_PI_2, FRAC_PI_2][(ring + 1) % 2];
                self.stall(p, a + turn + dice.range(-0.05, 0.05));
            }
        }
    }
}
