//! Rosharan degrees. The curved grid that maps of Roshar show is an azimuthal equidistant projection
//! around 16 degrees south; a full circle has 200 degrees. Our flat world is such a map, so the grid
//! is laid over it as it is. The formulas and constants follow the interactive map of Roshar by the
//! 17th Shard (MIT licence, see world/lore/LICENSE-roshar-map).

use std::f64::consts::PI;

use glam::DVec2;

/// Radians in a Rosharan degree.
const DEGREE: f64 = PI / 100.0;
const CENTRE_LATITUDE: f64 = -16.0 * DEGREE;
/// Where the centre of the projection is in our world, in metres, by the warp of `world/lore`.
pub const CENTRE: DVec2 = DVec2::new(2_655_200.0, 1_655_200.0);
/// Radius of the planet at the scale of our map.
pub const RADIUS: f64 = 2_373_900.0;

/// Latitude and longitude in Rosharan degrees, north and east positive.
pub fn degrees(xy: DVec2) -> DVec2 {
    let p = (xy - CENTRE) / RADIUS;
    let rho = p.length().max(1e-9);
    let ((sin, cos), (sin0, cos0)) = (rho.sin_cos(), CENTRE_LATITUDE.sin_cos());
    let latitude = (cos * sin0 + p.y * sin * cos0 / rho)
        .clamp(-1.0, 1.0)
        .asin();
    let longitude = (p.x * sin).atan2(rho * cos0 * cos - p.y * sin0 * sin);
    DVec2::new(latitude, longitude) / DEGREE
}

/// The other way around.
pub fn from_degrees(at: DVec2) -> DVec2 {
    let ((sin, cos), (sin0, cos0)) = ((at.x * DEGREE).sin_cos(), CENTRE_LATITUDE.sin_cos());
    let (sin_l, cos_l) = (at.y * DEGREE).sin_cos();
    let rho = (sin0 * sin + cos0 * cos * cos_l).clamp(-1.0, 1.0).acos();
    let k = if rho > 1e-9 { rho / rho.sin() } else { 1.0 };
    CENTRE + DVec2::new(cos * sin_l, cos0 * sin - sin0 * cos * cos_l) * k * RADIUS
}

/// Radius of the planet in the books, as Brandon Sanderson gave its size at JordanCon 2018.
const REAL_RADIUS: f64 = 5_663_146.0;
/// How much larger Roshar is than this world.
pub const SCALE: f64 = REAL_RADIUS / RADIUS;

/// Metres between two places of our world on the planet of the books, along a great circle.
pub fn on_roshar(a: DVec2, b: DVec2) -> f64 {
    let ((a, a_east), (b, b_east)) = ((degrees(a) * DEGREE).into(), (degrees(b) * DEGREE).into());
    // Haversine, exact for short ways as well.
    let half = |x: f64| (x * 0.5).sin().powi(2);
    let h = half(b - a) + a.cos() * b.cos() * half(b_east - a_east);
    2.0 * h.sqrt().min(1.0).asin() * REAL_RADIUS
}

/// A position as people write it: `12.34° S  45.67° E`. A degree is 75 km here.
pub fn written(xy: DVec2, digits: usize) -> String {
    let at = degrees(xy);
    let part = |v: f64, plus, minus| {
        format!(
            "{:.digits$}° {}",
            v.abs(),
            if v < 0.0 { minus } else { plus }
        )
    };
    format!("{}  {}", part(at.x, "N", "S"), part(at.y, "E", "W"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degrees_go_both_ways() {
        assert!(degrees(CENTRE).distance(DVec2::new(-16.0, 0.0)) < 1e-6);
        for xy in [
            DVec2::new(4_108_000.0, 1_700_000.0),
            DVec2::new(300_000.0, 900_000.0),
            DVec2::new(2_655_200.0, 3_000_000.0),
        ] {
            assert!(from_degrees(degrees(xy)).distance(xy) < 1e-3);
        }
        // Distances from the centre are true on this map; elsewhere they are a little shorter than drawn.
        let east = CENTRE + DVec2::new(1_000_000.0, 0.0);
        assert!((on_roshar(CENTRE, east) - 1_000_000.0 * SCALE).abs() < 1.0);
        assert_eq!(written(CENTRE, 2), "16.00° S  0.00° E");
        // East of the centre and north of it.
        let kholinar = degrees(DVec2::new(4_108_288.0, 1_699_840.0));
        assert!(
            kholinar.y > 15.0 && kholinar.x > -17.0 && kholinar.x < 0.0,
            "{kholinar}"
        );
    }
}
