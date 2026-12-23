//! Prints the Shattered Plains biome extent in the compiled pack and distances to key places.
use glam::DVec2;
use roshar_pack::{Biome, REGION_COLS, REGION_ROWS, REGION_SIZE_M};
fn main() {
    let w = roshar_pack::codec::decode_world(&std::fs::read("world/build/roshar.world").unwrap())
        .unwrap();
    let side = 32usize;
    let c = REGION_SIZE_M / side as f64;
    let (mut n, mut lo, mut hi, mut sum) = (0, DVec2::MAX, DVec2::MIN, DVec2::ZERO);
    for ry in 0..REGION_ROWS {
        for rx in 0..REGION_COLS {
            for (i, b) in w.region(rx, ry).biomes.iter().enumerate() {
                if *b == Biome::ShatteredPlains {
                    let p = DVec2::new(
                        rx as f64 * REGION_SIZE_M + (i % side) as f64 * c,
                        ry as f64 * REGION_SIZE_M + (i / side) as f64 * c,
                    );
                    n += 1;
                    lo = lo.min(p);
                    hi = hi.max(p + c);
                    sum += p + c / 2.0;
                }
            }
        }
    }
    let mid = sum / n as f64;
    println!(
        "cells {n} area {:.0} km2 bbox {:.0} x {:.0} km  x {:.0}..{:.0} y {:.0}..{:.0} centroid {:.0},{:.0}",
        n as f64 * c * c / 1e6,
        (hi.x - lo.x) / 1e3,
        (hi.y - lo.y) / 1e3,
        lo.x / 1e3,
        hi.x / 1e3,
        lo.y / 1e3,
        hi.y / 1e3,
        mid.x / 1e3,
        mid.y / 1e3
    );
    let mut pts: Vec<(String, DVec2)> = w
        .settlements
        .iter()
        .map(|s| (s.name.clone(), s.pos))
        .collect();
    pts.push(("[Narak preset eye]".into(), DVec2::new(4500724.0, 937224.0)));
    pts.push((
        "[warcamp preset eye]".into(),
        DVec2::new(4362320.0, 970457.0),
    ));
    for (name, p) in pts {
        if p.distance(mid) < 400e3 {
            println!(
                "{name}: {:.0},{:.0} km, {:.0} km from centroid",
                p.x / 1e3,
                p.y / 1e3,
                p.distance(mid) / 1e3
            );
        }
    }
}
