//! Single-threaded per-LOD cost of `generate_zone` and per-tier cost of `generate_object_cell`. Usage: zone_bench WORLD X,Y [X,Y ...]
use glam::DVec2;
use roshar_pack::{MAX_LOD, NodeId};
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let world =
        roshar_pack::codec::decode_world(&std::fs::read(args.next().unwrap()).unwrap()).unwrap();
    // Keep cold-start costs out of the first batch of tile timings.
    let start = Instant::now();
    roshar_gen::prepare_world(&world).unwrap();
    println!(
        "prepare_world {:.1} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    let sites: Vec<DVec2> = args
        .map(|a| {
            let (x, y) = a.split_once(',').unwrap();
            DVec2::new(x.parse().unwrap(), y.parse().unwrap())
        })
        .collect();
    println!("lod  tile_m   cell_m   n   median_ms   p95_ms   max_ms");
    for lod in 1..=MAX_LOD {
        let s = NodeId::new(lod, 0, 0).size_m();
        let mut ms = Vec::new();
        let t_lod = Instant::now();
        'l: for ring in [
            (0i64, 0i64),
            (1, 0),
            (0, 1),
            (-1, -1),
            (2, 1),
            (-2, 1),
            (1, -2),
            (3, 3),
        ] {
            for p in &sites {
                if t_lod.elapsed() > Duration::from_millis(3500) {
                    break 'l;
                }
                let x = ((p.x / s) as i64 + ring.0).max(0) as u32;
                let y = ((p.y / s) as i64 + ring.1).max(0) as u32;
                let t = Instant::now();
                std::hint::black_box(roshar_gen::generate_zone(&world, NodeId::new(lod, x, y)));
                ms.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        ms.sort_by(f64::total_cmp);
        let n = ms.len();
        println!(
            "{lod:>3} {s:>8.0} {:>8.2} {n:>4} {:>9.2} {:>9.2} {:>9.2}",
            s / 32.0,
            ms[n / 2],
            ms[(n * 95 / 100).min(n - 1)],
            ms[n - 1]
        );
    }
    println!("tier  cell_m   n   median_ms   p95_ms   max_ms   solids   plants (means)");
    for tier in 0..roshar_gen::OBJECT_TIERS.len() as u8 {
        let mut ms = Vec::new();
        let (mut solids, mut plants) = (0, 0);
        for p in &sites {
            let c = roshar_gen::CellId::at(tier, *p);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1), (2, 1), (1, 3)] {
                let id = roshar_gen::CellId {
                    tier,
                    x: c.x + dx,
                    y: c.y + dy,
                };
                let t = Instant::now();
                let cell = std::hint::black_box(roshar_gen::generate_object_cell(&world, id));
                ms.push(t.elapsed().as_secs_f64() * 1e3);
                solids += cell.solids.len();
                plants += cell.plants.len();
            }
        }
        ms.sort_by(f64::total_cmp);
        let n = ms.len();
        println!(
            "{tier:>4} {:>7.0} {n:>3} {:>11.2} {:>8.2} {:>8.2} {:>8} {:>8}",
            roshar_gen::OBJECT_TIERS[tier as usize].cell_m,
            ms[n / 2],
            ms[n * 95 / 100],
            ms[n - 1],
            solids / n,
            plants / n
        );
    }
}
