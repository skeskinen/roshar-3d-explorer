//! Fingerprint of `generate_zone` output, for proving that an optimisation is bit-identical.
//! Usage: zone_hash WORLD POINTS_TXT [REPEATS]   (POINTS_TXT = lines containing `eye=(x, y, z)`)
//! Prints one hash per tile on stdout and thread-CPU ms per tile and LOD on stderr.

use glam::DVec2;
use roshar_pack::{MAX_LOD, NodeId, WORLD_HEIGHT_M, WORLD_WIDTH_M};

unsafe extern "C" {
    fn clock_gettime(clk: i32, ts: *mut [i64; 2]) -> i32;
}
fn cpu_ms() -> f64 {
    let mut t = [0i64; 2];
    unsafe { clock_gettime(3, &mut t) };
    t[0] as f64 * 1e3 + t[1] as f64 * 1e-6
}

fn mix(h: &mut u64, v: u64) {
    *h = (*h ^ v).wrapping_mul(0x0000_0100_0000_01B3).rotate_left(23);
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let world = roshar_pack::codec::decode_world(&std::fs::read(&a[0]).unwrap()).unwrap();
    let reps: usize = a.get(2).map_or(1, |s| s.parse().unwrap());
    let mut pts: Vec<DVec2> = std::fs::read_to_string(&a[1])
        .unwrap()
        .lines()
        .filter_map(|l| {
            let s = l.split("eye=(").nth(1)?;
            let v: Vec<f64> = s[..s.find(')')?]
                .split(',')
                .filter_map(|x| x.trim().parse().ok())
                .collect();
            Some(DVec2::new(v[0], v[1]))
        })
        .collect();
    // Every settlement and spot, river waypoints (channels, confluences, mouths), and a continent grid
    // that crosses coasts, mountains and open sea.
    pts.extend(world.settlements.iter().map(|s| s.pos));
    pts.extend(world.spots.iter().map(|s| s.center));
    for r in &world.rivers {
        pts.push(r.points[r.points.len() / 2]);
        pts.push(*r.points.last().unwrap());
    }
    for i in 0..160 {
        pts.push(DVec2::new(
            ((i % 16) as f64 + 0.37) / 16.0 * WORLD_WIDTH_M,
            ((i / 16) as f64 + 0.61) / 10.0 * WORLD_HEIGHT_M,
        ));
    }
    let mut total = 0.0;
    for lod in 1..=MAX_LOD {
        let s = NodeId::new(lod, 0, 0).size_m();
        let mut best = 0.0;
        for p in &pts {
            let id = NodeId::new(
                lod,
                (p.x.clamp(0.0, WORLD_WIDTH_M - 1.0) / s) as u32,
                (p.y.clamp(0.0, WORLD_HEIGHT_M - 1.0) / s) as u32,
            );
            let mut t_min = f64::MAX;
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for r in 0..reps {
                let t = cpu_ms();
                let z = std::hint::black_box(roshar_gen::generate_zone(&world, id));
                t_min = t_min.min(cpu_ms() - t);
                if r == 0 {
                    z.heights
                        .iter()
                        .for_each(|v| mix(&mut h, v.to_bits() as u64));
                    z.cover.iter().for_each(|v| mix(&mut h, *v as u64));
                    z.biomes.iter().for_each(|v| mix(&mut h, *v as u64));
                    for b in [&z.canopy, &z.wetness, &z.shore_sdf, &z.water_flow] {
                        b.iter().for_each(|v| mix(&mut h, *v as u64));
                    }
                    mix(&mut h, z.min_z.to_bits() as u64);
                    mix(&mut h, z.max_z.to_bits() as u64);
                }
            }
            best += t_min;
            println!("{lod} {} {} {h:016x}", id.x, id.y);
        }
        let ms = best / pts.len() as f64;
        total += ms;
        eprint!("L{lod}:{ms:.3} ");
    }
    eprintln!(
        "\nmean ms/tile {:.4} over {} sites x {MAX_LOD} LODs, min of {reps}",
        total / MAX_LOD as f64,
        pts.len()
    );
}
