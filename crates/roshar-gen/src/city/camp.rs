//! Warcamps: rows of barracks around the house of a highprince, inside a ring of rock.

use super::*;

/// Between the middles of two blocks, along the avenue and across.
const BLOCK_M: Vec2 = Vec2::new(50.0, 47.0);
const AVENUE_HALF_M: f32 = 6.5;
/// Free of blocks, for the house of the highprince.
const COURT_M: f32 = 74.0;
/// Share of the radius where the ground begins to rise to the rim.
const FLOOR: f32 = 0.88;

const STONE: [[f32; 3]; 4] = [
    [0.84, 0.79, 0.71],
    [0.78, 0.74, 0.68],
    [0.88, 0.82, 0.72],
    [0.74, 0.71, 0.67],
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Use {
    Barracks,
    /// Of a bridge crew, with its bridges.
    Crew,
    Tents,
    Market,
    Pen,
    Stores,
    Drill,
}

struct Block {
    lot: Lot,
    to: Use,
    dice: Dice,
}

/// Blocks and lanes of a camp, relative to its centre.
fn layout(camp: &Warcamp) -> (Vec<Block>, Vec<Lot>) {
    let r = camp.radius_m * FLOOR;
    let yaw = camp.gates.first().copied().unwrap_or(0.0);
    let turn = Vec2::from_angle(yaw);
    let place = |u: f32, v: f32| turn.rotate(Vec2::new(u, v));
    let n = (Vec2::splat(r) / BLOCK_M).ceil().as_ivec2();
    let mut blocks = Vec::new();
    let mut crews = Vec::new();
    for (i, j) in (-n.x..n.x).flat_map(|i| (-n.y..n.y).map(move |j| (i, j))) {
        // The two avenues run between the blocks.
        let shift = |k: i32| AVENUE_HALF_M * if k < 0 { -1.0 } else { 1.0 };
        let u = (i as f32 + 0.5) * BLOCK_M.x + shift(i);
        let v = (j as f32 + 0.5) * BLOCK_M.y + shift(j);
        let c = place(u, v);
        if c.length() < COURT_M || c.length() > r - 27.0 {
            continue;
        }
        let mut dice = Dice(hash2(camp.seed as u64 ^ 0xCA3B, i as i64, j as i64));
        let loose = 1.0 - camp.order;
        let lot = Lot {
            c: c + Vec2::new(dice.range(-1.0, 1.0), dice.range(-1.0, 1.0)) * loose * 4.0,
            half: Vec2::new(19.0, 18.5),
            yaw: yaw + dice.range(-1.0, 1.0) * loose * 0.14,
        };
        let angle = v.atan2(u).to_degrees();
        let out = c.length() / r;
        let drill = (Vec2::new(u, v.abs()) / r).distance(Vec2::new(-0.12, 0.48)) < 0.17;
        let to = match angle {
            _ if drill => Use::Drill,
            a if a.abs() > 158.0 && out > 0.42 => Use::Market,
            a if (68.0..96.0).contains(&a) && out > 0.62 => Use::Pen,
            a if (-100.0..-70.0).contains(&a) && out > 0.62 => Use::Stores,
            _ if dice.unit() < loose * 0.28 => Use::Tents,
            _ => Use::Barracks,
        };
        if u > 0.0 && matches!(to, Use::Barracks | Use::Tents) {
            crews.push((place(r, 0.0).distance(c), blocks.len()));
        }
        blocks.push(Block { lot, to, dice });
    }
    // Bridge crews live next to the gate to the Plains.
    crews.sort_by(|a, b| a.0.total_cmp(&b.0));
    for &(_, i) in crews.iter().take(camp.crews as usize) {
        blocks[i].to = Use::Crew;
    }
    let lane = |u: f32, v: f32, half: Vec2| Lot {
        c: place(u, v),
        half,
        yaw,
    };
    let mut lanes = vec![
        lane(0.0, 0.0, Vec2::new(r * 1.12, AVENUE_HALF_M - 1.0)),
        lane(0.0, 0.0, Vec2::new(AVENUE_HALF_M - 1.0, r)),
    ];
    // From the other gates to the streets.
    for gate in camp.gates.iter().skip(1) {
        lanes.push(Lot {
            c: Vec2::from_angle(*gate) * r * 0.94,
            half: Vec2::new(r * 0.20, 4.0),
            yaw: *gate,
        });
    }
    blocks.retain(|b| {
        let spurs = &lanes[2..];
        spurs.iter().all(|l| !l.overlaps(&b.lot))
    });
    for j in (-n.y + 1..n.y).filter(|j| *j != 0) {
        let v = j as f32 * BLOCK_M.y + AVENUE_HALF_M * j.signum() as f32;
        let reach = (r * r - v * v).max(0.0).sqrt() - 8.0;
        if reach > 20.0 {
            lanes.push(lane(0.0, v, Vec2::new(reach, 2.6)));
        }
    }
    (blocks, lanes)
}

impl City {
    /// Inside, a street is trodden earth, a yard is a lane and a park the sand of a drill ground.
    pub fn camp(camp: &Warcamp) -> Self {
        // Beaten ground runs out unevenly at the foot of the rim.
        let ring = |k: usize| {
            let a = -(k as f32) / 160.0 * TAU;
            let s = camp.seed as f32;
            let wave =
                (a * 5.0 + s).sin() + (a * 11.0 + s * 2.3).sin() + (a * 23.0 + s * 4.1).sin();
            Vec2::from_angle(a) * camp.radius_m * (FLOOR + 0.03 + 0.014 * wave)
        };
        let mut city = City::new(&CityPlan {
            settlement: camp.name.clone(),
            center: camp.center,
            wall: (0..160).map(ring).collect(),
            style: CityStyle {
                wall_height_m: 0.0,
                farms: false,
                ..Default::default()
            },
            ..Default::default()
        });
        let (blocks, lanes) = layout(camp);
        for b in blocks.iter().filter(|b| b.to == Use::Drill) {
            let half = BLOCK_M * 0.5 + 1.0;
            city.fill(&Lot { half, ..b.lot }.corners(), CityGround::Park);
        }
        for lane in &lanes {
            city.fill(&lane.corners(), CityGround::Yard);
        }
        city.camp = Some(camp.clone());
        city
    }
}

/// Lanes between the posts of the drill grounds, each long enough for a squad: their middles and directions.
pub fn drill_lanes(camp: &Warcamp) -> Vec<(DVec2, f32)> {
    let (blocks, _) = layout(camp);
    (blocks.iter().filter(|b| b.to == Use::Drill))
        .flat_map(|b| {
            [-10.0, 0.0, 10.0].map(|x| {
                let (from, to) = (on(&b.lot, x, -1.0), on(&b.lot, x, 1.0));
                let mid = camp.center + from.midpoint(to).as_dvec2();
                (mid, (to - from).to_angle())
            })
        })
        .collect()
}

/// `at` metres from the middle of a lot, along and across.
fn on(lot: &Lot, x: f32, y: f32) -> Vec2 {
    lot.c + Vec2::from_angle(lot.yaw).rotate(Vec2::new(x, y))
}

impl Builder<'_> {
    pub(super) fn camp(&mut self, camp: &Warcamp) {
        let (blocks, _) = layout(camp);
        for mut b in blocks {
            // Room for the rim where it leans in.
            let (lo, hi) = self.span(&b.lot);
            if hi - lo > 7.0 {
                continue;
            }
            let dice = &mut b.dice;
            match b.to {
                Use::Barracks => {
                    self.barrack(camp, &b.lot, 13.6, dice);
                    self.barrack(camp, &b.lot, -13.6, dice);
                    self.camp_yard(&b.lot, dice);
                }
                Use::Crew => {
                    self.barrack(camp, &b.lot, 13.6, dice);
                    for k in 0..2 {
                        let y = -4.0 - k as f32 * 6.5 + dice.range(-0.6, 0.6);
                        let x = dice.range(-4.0, 4.0);
                        let ends = [on(&b.lot, x - 8.0, y), on(&b.lot, x + 8.0, y)];
                        self.laid_bridge(ends[0], ends[1]);
                    }
                    self.lumber(&b.lot, dice);
                }
                Use::Tents => self.tents(&b.lot, &[[0.78, 0.72, 0.60], camp.tint], dice),
                Use::Market => {
                    const CLOTH: [[f32; 3]; 5] = [
                        [0.66, 0.13, 0.06],
                        [0.09, 0.23, 0.42],
                        [0.74, 0.52, 0.13],
                        [0.18, 0.33, 0.13],
                        [0.77, 0.68, 0.52],
                    ];
                    self.stalls(&b.lot, &CLOTH, dice);
                }
                Use::Pen => self.pen(&b.lot, dice),
                Use::Stores => self.stores(&b.lot, dice),
                Use::Drill => self.drill(&b.lot, dice),
            }
        }
        self.quarters(camp);
        self.camp_gates(camp);
    }

    /// Soulcast out of one piece: thick walls, few openings, a low roof.
    fn barrack(&mut self, camp: &Warcamp, block: &Lot, y: f32, dice: &mut Dice) {
        let lot = Lot {
            c: on(block, dice.range(-0.8, 0.8), y),
            half: Vec2::new(dice.range(16.0, 18.5), 4.4),
            yaw: block.yaw,
        };
        let (lo, hi) = self.span(&lot);
        let (eaves, m) = (hi + 3.3, Material::CremStone);
        let stone = dice.pick(&STONE);
        self.block(lot, lo - 1.0, eaves, Shape::Box, m, stone, 7);
        let roof = Lot {
            half: lot.half + 0.45,
            ..lot
        };
        let dark = stone.map(|c| c * 0.62);
        let top = eaves + 1.7;
        self.block(roof, eaves - 0.05, top, Shape::GableRoof, m, dark, 7);
        // Doors open to the yard, below the colours of the highprince.
        let side = -y.signum();
        for k in [-1.0f32, 0.0, 1.0] {
            let at = |x: f32| on(&lot, x, side * lot.half.y);
            let piece = |c: Vec2, x: f32| Lot {
                c,
                half: Vec2::new(x, 0.07),
                yaw: lot.yaw,
            };
            let x = k * lot.half.x * 0.62;
            let door = [0.40, 0.30, 0.22];
            self.block(
                piece(at(x), 0.75),
                hi - 0.1,
                hi + 2.2,
                Shape::Box,
                Material::Timber,
                door,
                10,
            );
            for w in [-2.7f32, 2.7] {
                let hole = [0.10, 0.10, 0.11];
                let c = at(x + w);
                self.block(piece(c, 0.42), hi + 1.5, hi + 2.1, Shape::Box, m, hole, 11);
            }
            if k == 0.0 {
                let cloth = Material::Canvas;
                self.block(
                    piece(at(x + 1.4), 0.42),
                    hi + 1.0,
                    hi + 3.1,
                    Shape::Box,
                    cloth,
                    camp.tint,
                    9,
                );
            }
        }
    }

    fn camp_yard(&mut self, lot: &Lot, dice: &mut Dice) {
        let fire = on(lot, dice.range(-8.0, 8.0), dice.range(-2.0, 2.0));
        let z = self.z(fire);
        for k in 0..7 {
            let p = fire + Vec2::from_angle(k as f32 / 7.0 * TAU) * 0.9;
            let half = Vec3::new(0.26, 0.20, 0.18);
            let rock = (Shape::Rock, Material::FieldStone);
            self.put(
                p.extend(z),
                Quat::IDENTITY,
                half,
                rock.0,
                rock.1,
                [0.4; 3],
                12,
            );
        }
        for k in 0..dice.range(2.0, 6.0) as usize {
            // Barrels and crates against a wall.
            let p = on(
                lot,
                -13.0 + k as f32 * 1.3,
                8.2 * if k % 2 == 0 { 1.0 } else { -1.0 },
            );
            let z = self.z(p);
            let r = dice.range(0.35, 0.5);
            self.column(
                p,
                z - 0.2,
                z + r * 2.2,
                (r, r),
                Material::Timber,
                [0.62; 3],
                11,
            );
        }
        // Benches around the fire.
        for side in [-1.0f32, 1.0] {
            let c = fire + Vec2::from_angle(lot.yaw).perp() * side * 2.3;
            let bench = Lot {
                c,
                half: Vec2::new(1.3, 0.18),
                yaw: lot.yaw,
            };
            let z = self.z(c);
            self.block(
                bench,
                z + 0.32,
                z + 0.44,
                Shape::Box,
                Material::Timber,
                [0.7; 3],
                11,
            );
            for end in [-1.0, 1.0] {
                let leg = Lot {
                    c: c + Vec2::from_angle(lot.yaw) * end,
                    half: Vec2::new(0.05, 0.15),
                    ..bench
                };
                let wood = Material::Timber;
                self.block(leg, z - 0.1, z + 0.33, Shape::Box, wood, [0.6; 3], 12);
            }
        }
    }

    fn laid_bridge(&mut self, from: Vec2, to: Vec2) {
        let strip = Strip {
            from,
            to,
            half_m: 1.4,
        };
        let (world, center) = (self.world, self.city.plan.center);
        let solids = &mut self.out.solids;
        crate::bridges::emit(
            &strip,
            |p| sample_height(world, center + p),
            |s| solids.push(s),
        );
    }

    fn lumber(&mut self, lot: &Lot, dice: &mut Dice) {
        let c = on(lot, dice.range(-12.0, 12.0), -16.5);
        let z = self.z(c);
        for layer in 0..4 {
            for k in 0..5 - layer / 2 {
                let beam = Lot {
                    c: c + Vec2::from_angle(lot.yaw).perp() * (k as f32 - 2.0) * 0.55,
                    half: Vec2::new(dice.range(3.4, 4.0), 0.22),
                    yaw: lot.yaw,
                };
                let z = z + layer as f32 * 0.42;
                let shade = dice.range(0.7, 1.0);
                self.block(
                    beam,
                    z,
                    z + 0.38,
                    Shape::Box,
                    Material::Timber,
                    [shade; 3],
                    10,
                );
            }
        }
    }

    fn tent(&mut self, c: Vec2, yaw: f32, half: Vec3, tint: [f32; 3]) {
        let lot = Lot {
            c,
            half: half.truncate(),
            yaw,
        };
        let z = self.span(&lot).0;
        let cloth = Material::Canvas;
        self.block(
            lot,
            z - 0.2,
            z + half.z * 2.0,
            Shape::GableRoof,
            cloth,
            tint,
            8,
        );
    }

    fn tents(&mut self, lot: &Lot, tints: &[[f32; 3]], dice: &mut Dice) {
        for (i, j) in (0..4).flat_map(|i| (0..4).map(move |j| (i, j))) {
            if dice.unit() < 0.12 {
                continue;
            }
            let x = -14.0 + i as f32 * 9.4 + dice.range(-0.8, 0.8);
            let y = -13.5 + j as f32 * 9.0 + dice.range(-0.8, 0.8);
            let half = Vec3::new(
                dice.range(2.7, 3.6),
                dice.range(1.9, 2.4),
                dice.range(1.3, 1.6),
            );
            // Most are plain.
            let plain = tints.len() == 2 && dice.unit() < 0.75;
            let tint = if plain { tints[0] } else { dice.pick(tints) };
            let shade = dice.range(0.8, 1.08);
            let yaw = lot.yaw + dice.range(-0.12, 0.12);
            self.tent(on(lot, x, y), yaw, half, tint.map(|c| c * shade));
        }
    }

    /// Awnings on poles over trestles, in two rows along a lane.
    fn stalls(&mut self, lot: &Lot, tints: &[[f32; 3]], dice: &mut Dice) {
        for (i, side) in (0..5).flat_map(|i| [(i, -1.0f32), (i, 1.0)]) {
            let x = -16.0 + i as f32 * 8.0 + dice.range(-0.6, 0.6);
            if dice.unit() < 0.22 {
                let half = Vec3::new(3.0, 2.2, 1.6);
                self.tent(on(lot, x, side * 12.0), lot.yaw, half, [0.80, 0.74, 0.62]);
                continue;
            }
            let c = on(lot, x, side * dice.range(8.4, 10.0));
            let z = self.z(c);
            let half = Vec2::new(dice.range(2.2, 3.0), 1.7);
            let shade = dice.range(0.8, 1.05);
            let tint = dice.pick(tints).map(|c| c * shade);
            let yaw = lot.yaw;
            let roof = Quat::from_rotation_z(yaw) * Quat::from_rotation_x(side * 0.22);
            let (shape, cloth) = (Shape::Box, Material::Canvas);
            self.put(
                c.extend(z + 2.5),
                roof,
                half.extend(0.04),
                shape,
                cloth,
                tint,
                8,
            );
            for (px, py) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = c + Vec2::from_angle(yaw).rotate(half * Vec2::new(px, py) * 0.94);
                let top = z + 2.45 + side * py * 0.35;
                self.column(
                    p,
                    z - 0.2,
                    top,
                    (0.06, 0.06),
                    Material::Timber,
                    [0.6; 3],
                    11,
                );
            }
            let table = Lot {
                c: c + Vec2::from_angle(yaw).perp() * -side * 0.8,
                half: Vec2::new(half.x * 0.85, 0.45),
                yaw,
            };
            let wood = [0.74, 0.62, 0.48];
            self.block(
                table,
                z - 0.1,
                z + 0.9,
                Shape::Box,
                Material::Timber,
                wood,
                10,
            );
            self.wares(&table, z + 0.9, dice);
        }
    }

    fn pen(&mut self, lot: &Lot, dice: &mut Dice) {
        let corners = Lot {
            half: Vec2::new(20.0, 18.0),
            ..*lot
        }
        .corners();
        let wood = [0.60, 0.50, 0.40];
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let n = 9;
            for k in 0..n {
                let (p, q) = (
                    a.lerp(b, k as f32 / n as f32),
                    a.lerp(b, (k + 1) as f32 / n as f32),
                );
                let (zp, zq) = (self.z(p), self.z(q));
                self.column(
                    p,
                    zp - 0.4,
                    zp + 1.7,
                    (0.13, 0.13),
                    Material::Timber,
                    wood,
                    10,
                );
                for h in [0.75, 1.45] {
                    let (p, q) = (p.extend(zp + h), q.extend(zq + h));
                    self.sloped(p, q, 0.05, 0.14, Shape::Box, Material::Timber, wood, 10);
                }
            }
        }
        // Chulls: a shell like a boulder, low on the ground.
        for _ in 0..dice.range(3.0, 7.0) as usize {
            let p = on(lot, dice.range(-15.0, 15.0), dice.range(-13.0, 13.0));
            let z = self.z(p);
            let yaw = Quat::from_rotation_z(dice.range(0.0, TAU));
            let shell = [0.50, 0.42, 0.34].map(|c| c * dice.range(0.85, 1.1));
            let m = Material::FieldStone;
            let half = Vec3::new(2.0, 1.55, 1.25);
            self.put(p.extend(z + 1.25), yaw, half, Shape::Rock, m, shell, 9);
            let head = p.extend(z + 0.75) + yaw * Vec3::new(2.0, 0.0, 0.0);
            let half = Vec3::new(0.7, 0.55, 0.45);
            self.put(head, yaw, half, Shape::Rock, m, [0.56, 0.36, 0.26], 11);
        }
    }

    fn stores(&mut self, lot: &Lot, dice: &mut Dice) {
        let hall = Lot {
            c: on(lot, 0.0, 7.0),
            half: Vec2::new(16.0, 8.0),
            yaw: lot.yaw,
        };
        let (lo, hi) = self.span(&hall);
        let (stone, m) = (dice.pick(&STONE), Material::CremStone);
        self.block(hall, lo - 1.0, hi + 5.0, Shape::Box, m, stone, 6);
        let roof = Lot {
            half: hall.half + 0.5,
            ..hall
        };
        let dark = stone.map(|c| c * 0.62);
        self.block(roof, hi + 4.95, hi + 8.0, Shape::GableRoof, m, dark, 6);
        let door = Lot {
            c: on(&hall, 0.0, -8.0),
            half: Vec2::new(2.0, 0.1),
            yaw: lot.yaw,
        };
        self.block(
            door,
            hi - 0.1,
            hi + 3.4,
            Shape::Box,
            Material::Timber,
            [0.5; 3],
            9,
        );
        for _ in 0..14 {
            let half = Vec2::splat(dice.range(0.5, 0.9));
            let c = on(lot, dice.range(-16.0, 16.0), dice.range(-15.0, -6.0));
            let crate_ = Lot {
                c,
                half,
                yaw: dice.range(0.0, FRAC_PI_2),
            };
            let z = self.z(c);
            let shade = dice.range(0.6, 0.95);
            self.block(
                crate_,
                z - 0.1,
                z + half.x * 1.8,
                Shape::Box,
                Material::Timber,
                [shade; 3],
                10,
            );
        }
    }

    fn drill(&mut self, lot: &Lot, dice: &mut Dice) {
        for (i, j) in (0..4).flat_map(|i| (0..3).map(move |j| (i, j))) {
            let p = on(lot, -15.0 + i as f32 * 10.0, -12.0 + j as f32 * 12.0);
            let z = self.z(p);
            let wood = Material::Timber;
            self.column(p, z - 0.3, z + 1.8, (0.12, 0.12), wood, [0.7; 3], 11);
            if dice.unit() < 0.6 {
                let arms = Quat::from_rotation_z(dice.range(0.0, TAU));
                let half = Vec3::new(0.7, 0.07, 0.07);
                self.put(
                    p.extend(z + 1.35),
                    arms,
                    half,
                    Shape::Box,
                    wood,
                    [0.7; 3],
                    12,
                );
            }
        }
    }

    /// The house of the highprince: a hall and wings around a court, tents of his officers, banners.
    fn quarters(&mut self, camp: &Warcamp) {
        let yaw = camp.gates.first().copied().unwrap_or(0.0);
        let court = Lot {
            c: Vec2::ZERO,
            half: Vec2::splat(30.0),
            yaw,
        };
        let m = Material::CremStone;
        let stone = STONE[camp.seed as usize % STONE.len()];
        let mut wing = |x: f32, y: f32, half: Vec2, h: f32| {
            let lot = Lot {
                c: on(&court, x, y),
                half,
                yaw,
            };
            let (lo, hi) = self.span(&lot);
            self.block(lot, lo - 1.5, hi + h, Shape::Box, m, stone, 5);
            let edge = Lot {
                half: half + 0.6,
                ..lot
            };
            let dark = stone.map(|c| c * 0.60);
            // The long side leads the ridge.
            let ridge = if half.x >= half.y {
                edge
            } else {
                Lot {
                    half: Vec2::new(edge.half.y, edge.half.x),
                    yaw: yaw + FRAC_PI_2,
                    ..edge
                }
            };
            let rise = half.min_element() * 0.42;
            self.block(
                ridge,
                hi + h - 0.05,
                hi + h + rise,
                Shape::HipRoof,
                m,
                dark,
                5,
            );
            // Slits high up, with light behind them.
            for side in [-1.0f32, 1.0] {
                let n = (half.x / 3.2) as i32;
                for k in -n..=n {
                    let slit = Lot {
                        c: on(&lot, k as f32 * 2.9, side * half.y),
                        half: Vec2::new(0.24, 0.08),
                        yaw,
                    };
                    let warm = [0.95, 0.80, 0.52];
                    let glass = Material::StormlightGlass;
                    let top = hi + h - 1.0;
                    self.block(slit, top - 1.5, top, Shape::Box, glass, warm, 10);
                }
            }
        };
        wing(-16.0, 0.0, Vec2::new(12.0, 19.0), 10.5);
        wing(8.0, 21.0, Vec2::new(13.0, 6.5), 6.0);
        wing(8.0, -21.0, Vec2::new(13.0, 6.5), 6.0);
        wing(-36.0, 0.0, Vec2::new(6.0, 10.0), 6.5);
        // The front of the hall: a tall door between buttresses, and windows with light behind them.
        let front = |y: f32, w: f32| Lot {
            c: on(&court, -3.9, y),
            half: Vec2::new(0.16, w),
            yaw,
        };
        let z = self.z(on(&court, -2.0, 0.0));
        let glass = Material::StormlightGlass;
        self.block(
            front(0.0, 2.2),
            z - 0.5,
            z + 5.2,
            Shape::Box,
            Material::Timber,
            [0.46; 3],
            8,
        );
        self.block(
            front(0.0, 2.9),
            z + 5.2,
            z + 5.9,
            Shape::Box,
            m,
            [0.60; 3],
            9,
        );
        for side in [-1.0f32, 1.0] {
            for k in 0..4 {
                let y = side * (4.6 + k as f32 * 3.9);
                let mut rib = front(y, 0.55);
                rib.half.x = 0.7;
                self.block(
                    rib,
                    z - 1.0,
                    z + 9.0,
                    Shape::Box,
                    m,
                    stone.map(|c| c * 0.9),
                    8,
                );
                if k < 3 {
                    let pane = front(y + side * 1.95, 0.55);
                    let warm = [0.95, 0.80, 0.52];
                    self.block(pane, z + 5.4, z + 8.2, Shape::Box, glass, warm, 9);
                }
            }
            let drape = front(side * 3.3, 0.7);
            self.block(
                drape,
                z + 2.0,
                z + 8.6,
                Shape::Box,
                Material::Canvas,
                camp.tint,
                8,
            );
        }
        // A wall with a gate in front of the court.
        for (from, to) in [(-21.0f32, -4.0f32), (4.0, 21.0)] {
            let (a, b) = (on(&court, 24.0, from), on(&court, 24.0, to));
            let (za, zb) = (self.z(a) + 3.4, self.z(b) + 3.4);
            self.sloped(
                a.extend(za),
                b.extend(zb),
                0.6,
                5.0,
                Shape::Box,
                m,
                stone,
                7,
            );
        }
        for side in [-1.0f32, 1.0] {
            for (x, y, tall) in [(25.0, 5.4, 13.0), (-16.0, 21.5, 19.0)] {
                self.banner(on(&court, x, side * y), yaw, tall, camp.tint);
            }
        }
        for (x, y, r) in [
            (44.0, 18.0, 7.0),
            (44.0, -18.0, 7.0),
            (54.0, 36.0, 5.0),
            (54.0, -36.0, 5.0),
        ] {
            let c = on(&court, x, y);
            let z = self.z(c);
            let cloth = Material::Canvas;
            self.column(c, z - 0.3, z + 2.8, (r, r), cloth, camp.tint, 6);
            let pale = camp.tint.map(|c| c * 0.6 + 0.34);
            self.put(
                c.extend(z + 2.7 + r * 0.32),
                Quat::IDENTITY,
                Vec3::new(r * 1.08, 0.05, r * 0.34),
                Shape::Cylinder,
                cloth,
                pale,
                6,
            );
        }
    }

    fn banner(&mut self, p: Vec2, yaw: f32, tall: f32, tint: [f32; 3]) {
        let z = self.z(p);
        self.column(
            p,
            z - 0.6,
            z + tall,
            (0.16, 0.12),
            Material::Timber,
            [0.5; 3],
            8,
        );
        let cloth = Lot {
            c: p + Vec2::from_angle(yaw).perp() * 1.35,
            half: Vec2::new(0.05, 1.25),
            yaw,
        };
        let top = z + tall - 0.4;
        self.block(
            cloth,
            top - tall * 0.38,
            top,
            Shape::Box,
            Material::Canvas,
            tint,
            7,
        );
    }

    fn camp_gates(&mut self, camp: &Warcamp) {
        let m = Material::CremStone;
        for &gate in &camp.gates {
            let c = Vec2::from_angle(gate) * camp.radius_m * 0.99;
            let across = Vec2::from_angle(gate).perp();
            for side in [-1.0f32, 1.0] {
                let post = Lot {
                    c: c + across * side * 9.5,
                    half: Vec2::new(2.2, 2.0),
                    yaw: gate,
                };
                let (lo, hi) = self.span(&post);
                self.block(post, lo - 1.0, hi + 6.0, Shape::Box, m, STONE[1], 7);
                self.banner(post.c - Vec2::from_angle(gate) * 3.0, gate, 11.0, camp.tint);
                // A watchtower of timber on the end of the rim.
                let p = c + across * side * 34.0;
                let foot = self.z(p);
                let wood = Material::Timber;
                for (dx, dy) in [(-1.6, -1.6), (1.6, -1.6), (1.6, 1.6), (-1.6, 1.6)] {
                    let q = p + Vec2::new(dx, dy);
                    self.column(q, foot - 3.0, foot + 7.0, (0.18, 0.18), wood, [0.55; 3], 9);
                }
                let cabin = Lot {
                    c: p,
                    half: Vec2::splat(2.2),
                    yaw: 0.0,
                };
                self.block(
                    cabin,
                    foot + 6.0,
                    foot + 7.3,
                    Shape::Box,
                    wood,
                    [0.66; 3],
                    8,
                );
                let roof = Lot {
                    half: Vec2::splat(2.6),
                    ..cabin
                };
                self.block(
                    roof,
                    foot + 8.9,
                    foot + 10.4,
                    Shape::HipRoof,
                    wood,
                    [0.5; 3],
                    8,
                );
                for (dx, dy) in [(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)] {
                    let q = p + Vec2::new(dx, dy);
                    self.column(q, foot + 7.0, foot + 9.0, (0.10, 0.10), wood, [0.5; 3], 10);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camp_has_blocks_between_its_lanes() {
        let camp = Warcamp {
            name: "Test".into(),
            center: DVec2::ZERO,
            radius_m: 440.0,
            rim_m: 24.0,
            gates: vec![0.4, 3.0],
            tint: [0.1, 0.2, 0.6],
            order: 0.4,
            crews: 12,
            seed: 7,
        };
        let (blocks, lanes) = layout(&camp);
        let of = |u: Use| blocks.iter().filter(|b| b.to == u).count();
        assert!(of(Use::Barracks) > 60, "{} barracks", of(Use::Barracks));
        assert_eq!(of(Use::Crew), 12);
        for kind in [Use::Market, Use::Pen, Use::Stores, Use::Drill, Use::Tents] {
            assert!(of(kind) > 0, "no {kind:?}");
        }
        for b in &blocks {
            assert!(b.lot.c.length() < camp.radius_m * FLOOR);
            let kept = Lot {
                half: Vec2::new(17.0, 16.0),
                ..b.lot
            };
            assert!(lanes.iter().all(|l| !l.overlaps(&kept)), "{:?}", b.lot.c);
        }
    }
}
