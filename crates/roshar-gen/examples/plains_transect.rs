//! West-east transect through warcamps -> Narak: share of samples > 15 m below the local 90th percentile.
use glam::DVec2;
fn main() {
    let w = roshar_pack::codec::decode_world(&std::fs::read("world/build/roshar.world").unwrap())
        .unwrap();
    for i in -11..=15 {
        let x = 4362e3 + i as f64 * 20e3;
        let y = 971e3 - (x - 4362e3) * 33.0 / 139.0;
        let mut h: Vec<f32> = (0..900)
            .map(|k| {
                roshar_gen::sample_height(
                    &w,
                    DVec2::new(x + (k % 30) as f64 * 53.0, y + (k / 30) as f64 * 53.0),
                )
            })
            .collect();
        h.sort_by(f32::total_cmp);
        let top = h[810];
        let deep = h.iter().filter(|v| **v < top - 15.0).count();
        println!(
            "{:>5.0} km from warcamps: p90 {:>6.0} m  p5 {:>6.0} m  chasm-like {:>3}%",
            i as f64 * 20.0,
            top,
            h[45],
            deep / 9
        );
    }
}
