//! Groups of objects for scenes, written as one entry each: camps, rubble, barricades and ladders.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use anyhow::{Result, ensure};
use glam::{Quat, Vec2, Vec3};
use roshar_pack::{Effect, EffectKind, Material, Patch, Shape, Solid};
use serde::Deserialize;

use crate::scenes::AreaDef;

/// `[[camps]]`: rows of tents with lanes, fires and stores.
#[derive(Debug, Deserialize)]
pub struct CampDef {
    #[serde(flatten)]
    area: AreaDef,
    /// Direction of the rows.
    #[serde(default)]
    rows_deg: f32,
    /// Between tents of a row.
    #[serde(default = "tent_spacing")]
    spacing_m: f32,
    /// Colours of the canvas, picked at random.
    tints: Vec<[f32; 3]>,
    /// Fires for each tent.
    #[serde(default = "fires")]
    fires: f32,
}

fn tent_spacing() -> f32 {
    13.0
}

fn fires() -> f32 {
    0.06
}

/// `[[rubble]]`: a heap of broken masonry, highest in the middle.
#[derive(Debug, Deserialize)]
pub struct RubbleDef {
    #[serde(flatten)]
    area: AreaDef,
    /// Of the heap.
    height_m: f32,
    #[serde(default = "rubble_tint")]
    tint: [f32; 3],
}

fn rubble_tint() -> [f32; 3] {
    [0.62, 0.58, 0.53]
}

/// `[[barricades]]`: furniture, crates and carts piled up along a line.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarricadeDef {
    points: Vec<[f32; 2]>,
    #[serde(default = "barricade_height")]
    height_m: f32,
}

fn barricade_height() -> f32 {
    2.2
}

/// `[[ladders]]`: scaling ladders along the foot of a wall.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LadderDef {
    /// Where the feet stand, from the first ladder to the last.
    from: [f32; 2],
    to: [f32; 2],
    count: usize,
    /// They lean to the left of the line from `from` to `to`.
    height_m: f32,
    /// From the feet to the wall.
    lean_m: f32,
}

/// `[[litter]]`: what a battle leaves on the ground: spears, shields, arrows and banners.
#[derive(Debug, Deserialize)]
pub struct LitterDef {
    #[serde(flatten)]
    area: AreaDef,
    /// Weapons and shields.
    count: usize,
    /// Still standing in the ground.
    #[serde(default)]
    banners: usize,
    /// Of shields and banners.
    tint: [f32; 3],
}

/// Numbers that only depend on the place in the file.
struct Dice(u64);

impl Dice {
    fn at(p: Vec2, salt: u64) -> Self {
        Self(((p.x.to_bits() as u64) << 32 | p.y.to_bits() as u64) ^ salt.wrapping_mul(0x9E37_79B9))
    }
    /// Splitmix64.
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

fn solid(
    pos: Vec3,
    rot: Quat,
    half: Vec3,
    (shape, material): (Shape, Material),
    tint: [f32; 3],
    min_lod: u8,
) -> Solid {
    Solid {
        pos,
        rot,
        half,
        shape,
        material,
        tint,
        min_lod,
    }
}

/// `count` burning houses in an area.
pub fn fires_in(area: &Patch, count: usize, out: &mut Vec<Effect>) {
    let reach = area.shape.reach_m();
    let mut dice = Dice::at(area.center, 0xF17E);
    let mut found: Vec<Vec2> = Vec::new();
    // An outline without room for them gets fewer.
    for _ in 0..count * 60 {
        let p = area.center + Vec2::new(dice.range(-reach, reach), dice.range(-reach, reach));
        if found.len() == count {
            break;
        }
        if area.distance(p) > -6.0 || found.iter().any(|q| q.distance(p) < 24.0) {
            continue;
        }
        found.push(p);
        let radius_m = dice.range(3.5, 7.0);
        let height_m = radius_m * dice.range(1.5, 2.1);
        let smoke = height_m * dice.range(12.0, 22.0);
        for (kind, height_m, strength) in [
            (EffectKind::Smoke, smoke, 1.15),
            (EffectKind::Fire, height_m, 1.0),
            (EffectKind::Embers, height_m * 3.0, 1.0),
        ] {
            out.push(Effect {
                kind,
                // Out of the ground floor.
                pos: p.extend(3.0),
                radius_m,
                height_m,
                strength,
                tint: [0.075, 0.070, 0.068],
            });
        }
    }
}

const CRATE: (Shape, Material) = (Shape::Box, Material::Timber);
const TENT: (Shape, Material) = (Shape::GableRoof, Material::Canvas);

impl CampDef {
    pub fn build(self, solids: &mut Vec<Solid>, effects: &mut Vec<Effect>) -> Result<()> {
        ensure!(!self.tints.is_empty(), "a camp needs tints");
        ensure!(self.spacing_m >= 6.0, "tents need 6 m or more each");
        let area = self.area.into_patch()?;
        let along = Vec2::from_angle(self.rows_deg.to_radians());
        let reach = area.shape.reach_m();
        let step = Vec2::new(self.spacing_m, self.spacing_m * 0.85);
        let n = (Vec2::splat(reach) / step).ceil().as_ivec2();
        for (row, col) in (-n.y..=n.y).flat_map(|r| (-n.x..=n.x).map(move |c| (r, c))) {
            // A lane after every fourth row and seventh tent.
            let lanes = Vec2::new(
                col.div_euclid(7) as f32 * 9.0,
                row.div_euclid(4) as f32 * 8.0,
            );
            let grid = Vec2::new(col as f32, row as f32) * step + lanes;
            let mut dice = Dice::at(grid, 0xCA3B);
            let jitter = Vec2::new(dice.range(-1.2, 1.2), dice.range(-1.0, 1.0));
            let p = area.center + along.rotate(grid + jitter);
            // Uneven edges, and gaps.
            if area.distance(p) > -4.0 - 14.0 * dice.unit() || dice.unit() < 0.10 {
                continue;
            }
            let tint = self.tints[(dice.unit() * self.tints.len() as f32) as usize];
            let shade = dice.range(0.82, 1.08);
            let tint = tint.map(|c| c * shade);
            let yaw = self.rows_deg.to_radians() + dice.range(-0.10, 0.10);
            let turn = Quat::from_rotation_z(yaw + FRAC_PI_2);
            let kind = dice.unit();
            if kind < 0.05 {
                // A round tent for someone of rank.
                let r = dice.range(3.2, 4.4);
                let cloth = (Shape::Cylinder, Material::Canvas);
                let body = Vec3::new(r, r * 0.96, 1.4);
                solids.push(solid(p.extend(1.2), turn, body, cloth, tint, 8));
                let roof = Vec3::new(r * 1.12, 0.06, 1.2);
                let dark = tint.map(|c| c * 0.86);
                solids.push(solid(p.extend(3.8), turn, roof, cloth, dark, 8));
            } else {
                let long = dice.range(2.6, 4.2);
                let half = Vec3::new(long, dice.range(1.8, 2.5), dice.range(1.25, 1.7));
                let at = p.extend(half.z - 0.2);
                solids.push(solid(at, turn, half, TENT, tint, 8));
            }
            let beside = |by: f32| p + along * (self.spacing_m * by);
            if dice.unit() < self.fires {
                let at = beside(0.5).extend(0.0);
                for (kind, radius_m, height_m) in [
                    (EffectKind::Smoke, 0.5, 20.0),
                    (EffectKind::Fire, 0.55, 1.3),
                    (EffectKind::Embers, 0.4, 4.0),
                ] {
                    effects.push(Effect {
                        kind,
                        pos: at,
                        radius_m,
                        height_m,
                        strength: 1.0,
                        tint: [0.16, 0.15, 0.145],
                    });
                }
                let stone = (Shape::Rock, Material::FieldStone);
                for i in 0..6 {
                    let on = Vec2::from_angle(i as f32 / 6.0 * TAU) * 0.85;
                    let half = Vec3::splat(dice.range(0.16, 0.26));
                    let at = at + on.extend(0.05);
                    solids.push(solid(at, Quat::IDENTITY, half, stone, [0.4; 3], 12));
                }
            } else if kind > 0.80 {
                for i in 0..(1 + (dice.unit() * 3.0) as i32) {
                    let half = Vec3::splat(dice.range(0.35, 0.6));
                    let at = beside(0.42) + along.perp() * (i as f32 * 1.4 - 1.0);
                    let turn = Quat::from_rotation_z(dice.range(0.0, PI));
                    solids.push(solid(at.extend(half.z), turn, half, CRATE, [0.7; 3], 11));
                }
            } else if kind > 0.77 {
                // Spears in a rack.
                for i in 0..5 {
                    let at = beside(0.45) + along.perp() * (i as f32 * 0.45 - 1.0);
                    let lean = Quat::from_rotation_z(yaw) * Quat::from_rotation_y(0.22);
                    let half = Vec3::new(0.03, 0.03, 1.2);
                    solids.push(solid(at.extend(1.1), lean, half, CRATE, [0.5; 3], 12));
                }
            }
        }
        Ok(())
    }
}

impl RubbleDef {
    pub fn build(self, solids: &mut Vec<Solid>) -> Result<()> {
        let area = self.area.into_patch()?;
        let reach = area.shape.reach_m();
        // How deep inside the middle is.
        let deepest = -area.distance(area.center);
        ensure!(deepest > 0.0, "rubble without room");
        let step = (self.height_m * 0.55).clamp(0.9, 2.6);
        let n = (reach / step).ceil() as i32;
        for (row, col) in (-n..=n).flat_map(|r| (-n..=n).map(move |c| (r, c))) {
            let grid = Vec2::new(col as f32, row as f32) * step;
            let mut dice = Dice::at(grid, 0x0BB1);
            let p = area.center + grid + Vec2::new(dice.unit(), dice.unit()) * step;
            let inside = -area.distance(p) / deepest;
            if inside < 0.0 {
                // Stray blocks around it.
                if inside < -0.5 || dice.unit() > 0.12 {
                    continue;
                }
            }
            let height = self.height_m * inside.max(0.0).powf(0.7);
            let size = step * dice.range(0.45, 0.95) * (0.45 + 0.55 * inside.clamp(0.0, 1.0));
            let shade = dice.range(0.7, 1.1);
            let tint = self.tint.map(|c| c * shade);
            let turn = Quat::from_rotation_z(dice.range(0.0, TAU))
                * Quat::from_rotation_y(dice.range(-0.7, 0.7))
                * Quat::from_rotation_x(dice.range(-0.5, 0.5));
            // Reaches down to the ground, so that nothing floats.
            let up = height * 0.5;
            let (kind, half) = if dice.unit() < 0.45 {
                let half = Vec3::new(size, size * dice.range(0.5, 0.8), up + size * 0.6);
                ((Shape::Box, Material::CremStone), half)
            } else {
                let half = Vec3::new(size * 1.2, size, up * 1.15 + size * 0.7);
                ((Shape::Rock, Material::FieldStone), half)
            };
            let min_lod = if size > 1.2 { 8 } else { 10 };
            solids.push(solid(p.extend(up), turn, half, kind, tint, min_lod));
        }
        Ok(())
    }
}

impl LitterDef {
    pub fn build(self, solids: &mut Vec<Solid>) -> Result<()> {
        let area = self.area.into_patch()?;
        let reach = area.shape.reach_m();
        let mut dice = Dice::at(area.center, 0x117E);
        let mut place = |dice: &mut Dice| {
            // Thickest in the middle.
            (0..60).find_map(|_| {
                let to = Vec2::from_angle(dice.range(0.0, TAU)) * reach * dice.unit().powf(0.7);
                let p = area.center + to;
                (area.distance(p) < -1.0).then_some(p)
            })
        };
        for _ in 0..self.count {
            let Some(p) = place(&mut dice) else {
                break;
            };
            let yaw = Quat::from_rotation_z(dice.range(0.0, TAU));
            let shade = dice.range(0.7, 1.1);
            match dice.unit() {
                // A spear on the ground, or stuck in it.
                r if r < 0.42 => {
                    let half = Vec3::new(dice.range(1.0, 1.25), 0.022, 0.022);
                    let up = if r < 0.30 { 0.0 } else { dice.range(0.5, 1.2) };
                    let rot = yaw * Quat::from_rotation_y(-up);
                    let at = p.extend(0.05 + half.x * up.sin() * 0.85);
                    solids.push(solid(at, rot, half, CRATE, [0.62 * shade; 3], 12));
                    let tip = at + rot * (Vec3::X * (half.x + 0.12));
                    let (steel, metal) = (Vec3::new(0.14, 0.045, 0.02), Material::DarkAshlar);
                    solids.push(solid(tip, rot, steel, (Shape::Box, metal), [1.2; 3], 12));
                }
                r if r < 0.72 => {
                    let tilt = Quat::from_rotation_y(dice.range(-0.35, 0.35));
                    let half = Vec3::new(dice.range(0.40, 0.52), 0.42, 0.035);
                    let tint = self.tint.map(|c| c * shade);
                    let round = (Shape::Cylinder, Material::Timber);
                    solids.push(solid(p.extend(0.10), yaw * tilt, half, round, tint, 12));
                }
                _ => {
                    // Arrows fall in groups.
                    for _ in 0..3 {
                        let at = p + Vec2::new(dice.range(-1.5, 1.5), dice.range(-1.5, 1.5));
                        let rot = yaw * Quat::from_rotation_y(-dice.range(0.7, 1.1));
                        let half = Vec3::new(0.38, 0.012, 0.012);
                        solids.push(solid(at.extend(0.26), rot, half, CRATE, [0.45; 3], 12));
                    }
                }
            }
        }
        for _ in 0..self.banners {
            let Some(p) = place(&mut dice) else {
                break;
            };
            let lean = Quat::from_rotation_y(dice.range(-0.14, 0.14));
            let rot = Quat::from_rotation_z(dice.range(-0.4, 0.4)) * lean;
            let pole = Vec3::new(0.05, 0.05, 2.6);
            let foot = p.extend(-0.2);
            let on = |at: Vec3| foot + rot * at;
            let at = on(Vec3::Z * pole.z);
            solids.push(solid(at, rot, pole, CRATE, [0.5; 3], 10));
            let (cloth, tint) = ((Shape::Box, Material::Canvas), self.tint);
            let half = Vec3::new(0.85, 0.02, dice.range(1.0, 1.4));
            let at = on(Vec3::new(0.9, 0.0, 5.0 - half.z));
            solids.push(solid(at, rot, half, cloth, tint, 9));
        }
        Ok(())
    }
}

impl BarricadeDef {
    pub fn build(self, solids: &mut Vec<Solid>) -> Result<()> {
        ensure!(self.points.len() >= 2, "a barricade needs two points");
        for ends in self.points.windows(2) {
            let (a, b) = (Vec2::from_array(ends[0]), Vec2::from_array(ends[1]));
            let along = (b - a).normalize_or(Vec2::X);
            let yaw = along.y.atan2(along.x);
            let n = (a.distance(b) / 1.3).ceil() as usize;
            for i in 0..n {
                let p = a.lerp(b, (i as f32 + 0.5) / n as f32);
                let mut dice = Dice::at(p, 0xBA44);
                let mut z = 0.0;
                while z < self.height_m * dice.range(0.55, 1.0) {
                    let half = Vec3::new(
                        dice.range(0.5, 1.1),
                        dice.range(0.35, 0.8),
                        dice.range(0.25, 0.6),
                    );
                    let turn = Quat::from_rotation_z(yaw + dice.range(-0.5, 0.5))
                        * Quat::from_rotation_y(dice.range(-0.25, 0.25))
                        * Quat::from_rotation_x(dice.range(-0.2, 0.2));
                    let off = along.perp() * dice.range(-0.4, 0.4);
                    let tint = [0.80, 0.70, 0.60].map(|c| c * dice.0 as u8 as f32 / 512.0 + 0.2);
                    let at = (p + off).extend(z + half.z);
                    solids.push(solid(at, turn, half, CRATE, tint, 10));
                    z += half.z * 1.7;
                }
                // Stakes towards the enemy, to both sides since one never knows.
                let side = if i % 2 == 0 { 0.0 } else { PI };
                let turn = Quat::from_rotation_z(yaw + FRAC_PI_2 + side + dice.range(-0.3, 0.3))
                    * Quat::from_rotation_y(-dice.range(0.45, 0.8));
                let half = Vec3::new(dice.range(1.3, 2.0), 0.07, 0.07);
                solids.push(solid(p.extend(1.0), turn, half, CRATE, [0.42; 3], 11));
            }
        }
        Ok(())
    }
}

impl LadderDef {
    pub fn build(self, solids: &mut Vec<Solid>) -> Result<()> {
        ensure!(self.count > 0, "no ladders");
        let (a, b) = (Vec2::from_array(self.from), Vec2::from_array(self.to));
        let along = (b - a).normalize_or(Vec2::X);
        for i in 0..self.count {
            let p = a.lerp(b, (i as f32 + 0.5) / self.count as f32);
            let mut dice = Dice::at(p, 0x1ADD);
            let foot = p + along * dice.range(-1.5, 1.5);
            let way = along
                .perp()
                .rotate(Vec2::from_angle(dice.range(-0.06, 0.06)));
            let len = self.height_m.hypot(self.lean_m);
            // Local x runs up the ladder.
            let turn = Quat::from_rotation_z(way.y.atan2(way.x))
                * Quat::from_rotation_y(-self.height_m.atan2(self.lean_m));
            let foot = foot.extend(-0.2);
            let tint = [0.72, 0.60, 0.46];
            for side in [-0.38, 0.38] {
                let at = foot + turn * Vec3::new(len * 0.5, side, 0.0);
                let half = Vec3::new(len * 0.5, 0.055, 0.055);
                solids.push(solid(at, turn, half, CRATE, tint, 9));
            }
            for k in 1..(len / 0.55) as i32 {
                let at = foot + turn * Vec3::new(k as f32 * 0.55, 0.0, 0.0);
                let half = Vec3::new(0.035, 0.38, 0.035);
                solids.push(solid(at, turn, half, CRATE, tint, 12));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_stay_in_their_area_and_never_change() {
        let camp =
            "shape = 'circle'\ncenter = [100.0, -50.0]\nradius_m = 90.0\ntints = [[0.5, 0.4, 0.3]]";
        let build = || {
            let (mut solids, mut effects) = (Vec::new(), Vec::new());
            let def: CampDef = toml::from_str(camp).unwrap();
            def.build(&mut solids, &mut effects).unwrap();
            (solids, effects)
        };
        let (solids, effects) = build();
        let tents = solids.iter().filter(|s| s.shape == Shape::GableRoof);
        assert!((60..200).contains(&tents.count()), "{}", solids.len());
        assert!(!effects.is_empty() && build() == (solids.clone(), effects));
        for s in &solids {
            assert!(s.pos.truncate().distance(Vec2::new(100.0, -50.0)) < 95.0);
        }
    }

    #[test]
    fn litter_lies_on_the_ground() {
        let litter =
            "shape = 'box'\nhalf = [40.0, 20.0]\ncount = 200\nbanners = 3\ntint = [0.1, 0.2, 0.6]";
        let mut solids = Vec::new();
        let def: LitterDef = toml::from_str(litter).unwrap();
        def.build(&mut solids).unwrap();
        assert!((250..700).contains(&solids.len()), "{}", solids.len());
        for s in &solids {
            assert!(s.pos.x.abs() < 42.0 && s.pos.y.abs() < 22.0);
            assert!((0.0..5.2).contains(&s.pos.z), "{s:?}");
        }
    }

    #[test]
    fn ladders_lean_to_the_left() {
        let ladder =
            "from = [0.0, 0.0]\nto = [10.0, 0.0]\ncount = 2\nheight_m = 20.0\nlean_m = 8.0";
        let mut solids = Vec::new();
        let def: LadderDef = toml::from_str(ladder).unwrap();
        def.build(&mut solids).unwrap();
        let top = |s: &Solid| s.pos + s.rot * (Vec3::X * s.half.x);
        let highest = solids.iter().map(top).max_by(|a, b| a.z.total_cmp(&b.z));
        let highest = highest.unwrap();
        assert!((highest.z - 19.8).abs() < 0.1 && (highest.y - 8.0).abs() < 0.6);
    }
}
