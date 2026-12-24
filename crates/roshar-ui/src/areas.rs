//! Turns the areas of a map layer into a picture of the world that the interface lays over the land.

use glam::DVec2;
use rayon::prelude::*;
use roshar_pack::{Area, Ground, Layer, WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack};

/// Pixels of the picture, about 4 km each.
pub const SIZE: (u32, u32) = (1280, 768);
/// Distance from a border that full alpha stands for. Also in `hud.wgsl`.
pub const BORDER_REACH: f64 = 60_000.0;
/// How far borders wander from the straight lines between the corners.
const ROUGHNESS: f64 = 16_000.0;

fn hash(x: i64, y: i64, seed: i64) -> f64 {
    let mut h = (x.wrapping_mul(0x1f12_3bb5) ^ y.wrapping_mul(0x5f35_6495) ^ seed) as u64;
    h = (h ^ (h >> 31)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    ((h >> 40) as f64) / (1u64 << 23) as f64 - 1.0
}

/// Smooth noise in `-1..1` with one bump per unit.
fn noise(p: DVec2, seed: i64) -> f64 {
    let cell = p.floor();
    let t = p - cell;
    let t = t * t * (3.0 - 2.0 * t);
    let at = |dx, dy| hash(cell.x as i64 + dx, cell.y as i64 + dy, seed);
    let south = at(0, 0) + (at(1, 0) - at(0, 0)) * t.x;
    let north = at(0, 1) + (at(1, 1) - at(0, 1)) * t.x;
    south + (north - south) * t.y
}

fn wander(p: DVec2) -> DVec2 {
    let at = |scale: f64, seed| {
        let q = p / scale;
        DVec2::new(noise(q, seed), noise(q, seed + 1))
    };
    p + (at(130_000.0, 1) + at(45_000.0, 3) * 0.45) * ROUGHNESS
}

pub(crate) fn inside(p: DVec2, corners: &[DVec2]) -> bool {
    let mut odd = false;
    let mut a = corners[corners.len() - 1];
    for &b in corners {
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            odd = !odd;
        }
        a = b;
    }
    odd
}

fn distance(p: DVec2, corners: &[DVec2]) -> f64 {
    let mut least = f64::INFINITY;
    let mut a = corners[corners.len() - 1];
    for &b in corners {
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared().max(1.0)).clamp(0.0, 1.0);
        least = least.min((a + ab * t).distance_squared(p));
        a = b;
    }
    least.sqrt()
}

/// RGBA, north up. The colour is that of the area, black where there is none or at sea; alpha is the
/// distance to the next border.
pub fn picture(world: &WorldPack, layer: Layer) -> Vec<u8> {
    // With the box around it.
    let areas: Vec<(&Area, DVec2, DVec2)> = (world.lore.areas.iter())
        .filter(|a| a.layer == layer)
        .map(|a| {
            let all = |f: fn(DVec2, DVec2) -> DVec2| a.outline.iter().copied().reduce(f).unwrap();
            (a, all(DVec2::min), all(DVec2::max))
        })
        .collect();
    let near = |p: DVec2, (_, low, high): &(&Area, DVec2, DVec2), far: f64| {
        p.cmpge(*low - far).all() && p.cmple(*high + far).all()
    };
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    let mut out = vec![0u8; w * h * 4];
    out.par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(row, line)| {
            let y = (1.0 - (row as f64 + 0.5) / h as f64) * WORLD_HEIGHT_M;
            for (column, pixel) in line.chunks_mut(4).enumerate() {
                let p = DVec2::new((column as f64 + 0.5) / w as f64 * WORLD_WIDTH_M, y);
                pixel[3] = 255;
                let lake = || world.sample_macro_cell(p).0 == Ground::PurelakeWater;
                if world.sample_macro_height(p) <= 0.0 && !lake() {
                    continue;
                }
                // Those of the nations were traced, the others are drawn by hand with few corners.
                let q = if layer == Layer::Nations {
                    p
                } else {
                    wander(p)
                };
                let holds = |a: &&(&Area, _, _)| near(q, a, 0.0) && inside(q, &a.0.outline);
                let Some((area, ..)) = areas.iter().find(holds) else {
                    continue;
                };
                for (channel, color) in pixel.iter_mut().zip(area.color) {
                    *channel = (color * 255.0).round() as u8;
                }
                let about = areas.iter().filter(|a| near(q, a, BORDER_REACH));
                let border = about.fold(BORDER_REACH, |d, a| d.min(distance(q, &a.0.outline)));
                pixel[3] = (border / BORDER_REACH * 255.0).min(255.0) as u8;
            }
        });
    out
}

#[cfg(test)]
mod tests {
    use roshar_pack::SIDES;

    use super::*;

    #[test]
    fn towns_are_in_the_right_areas() {
        let Some(world) = crate::built_world() else {
            return;
        };
        let town = |name: &str| {
            world
                .settlements
                .iter()
                .find(|s| s.name == name)
                .unwrap()
                .pos
        };
        let kingdoms = picture(&world, Layer::Kingdoms);
        let control = picture(&world, Layer::Control);
        let nations = picture(&world, Layer::Nations);
        // On the coast the middle of a town can be in the water, so look around it too.
        let color = |pixels: &[u8], p: DVec2| {
            let x = (p.x / WORLD_WIDTH_M * SIZE.0 as f64) as i64;
            let y = ((1.0 - p.y / WORLD_HEIGHT_M) * SIZE.1 as f64) as i64;
            let near = (0..=3i64).flat_map(|r| {
                (-r..=r).flat_map(move |dy| (-r..=r).map(move |dx| (x + dx, y + dy)))
            });
            near.map(|(x, y)| (y * SIZE.0 as i64 + x) as usize * 4)
                .map(|i| [pixels[i], pixels[i + 1], pixels[i + 2]])
                .find(|c| *c != [0; 3])
        };
        let bytes = |c: [f32; 3]| Some(c.map(|v| (v * 255.0).round() as u8));
        for (name, nation) in [
            ("Kholinar", "Alethkar"),
            ("Azimir", "Azir"),
            ("Vedenar", "Jah Keved"),
            ("Rall Elorim", "Iri"),
            ("Kasitor", "Iri"),
            ("Thaylen City", "Thaylenah"),
            ("Kharbranth", "Kharbranth"),
            ("Panatham", "Babatharnam"),
            ("Yeddaw", "Tashikk"),
        ] {
            let same = |a: &&Area| a.name == nation && a.layer == Layer::Nations;
            let area = world.lore.areas.iter().find(same).unwrap();
            assert_eq!(
                color(&nations, town(name)),
                bytes(area.color),
                "{name} in {nation}"
            );
        }
        for (name, kingdom, side) in [
            ("Kholinar", "Alethela", "Odium"),
            ("Azimir", "Makabakam", "Coalition"),
            ("Vedenar", "Valhav", "Coalition"),
            ("Rall Elorim", "Iri", "Odium"),
            ("Thaylen City", "Thalath", "Coalition"),
            ("Urithiru", "Makabakam", "Coalition"),
        ] {
            let area = world.lore.areas.iter().find(|a| a.name == kingdom).unwrap();
            let side = SIDES.iter().find(|s| s.0 == side).unwrap();
            let at = town(name);
            assert_eq!(
                color(&kingdoms, at),
                bytes(area.color),
                "{name} in {kingdom}"
            );
            assert_eq!(color(&control, at), bytes(side.1), "{name} with {}", side.0);
        }
    }

    #[test]
    fn distances_and_insides() {
        let square = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)].map(DVec2::from);
        assert!(inside(DVec2::new(1.0, 2.0), &square));
        assert!(!inside(DVec2::new(5.0, 2.0), &square));
        assert_eq!(distance(DVec2::new(1.0, 2.0), &square), 1.0);
        assert_eq!(distance(DVec2::new(7.0, 8.0), &square), 5.0);
    }
}
