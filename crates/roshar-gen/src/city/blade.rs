//! Windblades: each fin of rock is one solid, whose mesh has the bend that fits it best.

use roshar_pack::Windblade;

use super::*;

/// How far the four shapes of blades bow out in the middle, in units of their half thickness.
const BENDS: [f32; 4] = [0.3, 0.8, 1.75, 2.65];
pub const WINDBLADES: [Shape; 4] = [Shape::Blade0, Shape::Blade1, Shape::Blade2, Shape::Blade3];
/// Share of the height that is in the ground.
const ROOT: f32 = 0.28;
/// From the middle to the far side of the foot, and the lean of the crest beyond it.
const SPREAD: f32 = 1.55;

/// A point of the flank of blade `shape`, in `[-1..1]`: `along` it from -1 to 1, `up` from the root at 0 to
/// the crest at 1, on the `side` at -1 or 1.
pub fn windblade(shape: usize, along: f32, up: f32, side: f32) -> Vec3 {
    let bend = BENDS[shape];
    let grown = (along * TAU * 0.25).cos().max(0.0).powf(0.65);
    // Storms have worn the crest unevenly.
    let worn = 0.035 * ((along * 7.0 + bend * 9.0).sin() + (along * 17.0 + bend * 5.0).sin() - 2.0);
    let high = ROOT + (1.0 - ROOT) * (grown + worn * grown);
    let half = 0.06 + 0.94 * (1.0 - up).powf(0.8);
    let across = (0.3 + 0.7 * grown) * (0.55 * up * up + side * half);
    Vec3::new(
        along,
        (bend * (1.0 - along * along) + across) / (bend + SPREAD),
        2.0 * up * high - 1.0,
    )
}

impl Builder<'_> {
    pub(super) fn windblades(&mut self) {
        for blade in &self.city.plan.windblades {
            self.blade(blade);
        }
    }

    fn blade(&mut self, blade: &Windblade) {
        let line = curve(&blade.crest, 6.0);
        let (mut a, mut b) = (line[0], line[line.len() - 1]);
        // It bows out to the left of the way from `a` to `b`.
        let left = (b - a).normalize().perp();
        let bow = (line.iter().map(|&p| (p - a).dot(left)))
            .max_by(|x, y| x.abs().total_cmp(&y.abs()))
            .unwrap_or(0.0);
        if bow < 0.0 {
            (a, b) = (b, a);
        }
        let bow = bow.abs() / blade.half_m;
        let shape = (0..BENDS.len())
            .min_by(|&i, &k| (BENDS[i] - bow).abs().total_cmp(&(BENDS[k] - bow).abs()))
            .unwrap_or(0);

        // Its foot leans with the hill.
        let mid = (a + b) * 0.5;
        let d = (b - a).normalize();
        let ground: Vec<Vec2> = (line.iter())
            .map(|&p| Vec2::new((p - mid).dot(d), self.z(p)))
            .collect();
        let mean = ground.iter().sum::<Vec2>() / ground.len() as f32;
        let (over, under) = ground.iter().fold((0.0, 1e-3), |(o, u), g| {
            let x = g.x - mean.x;
            (o + x * (g.y - mean.y), u + x * x)
        });
        let slope = over / under;
        let level = |x: f32| mean.y + slope * (x - mean.x);
        let height = blade.height_m / (1.0 - ROOT);
        let gap = (ground.iter().map(|g| level(g.x) - g.y)).fold(0.0, f32::max) + 2.0;
        let sunk = (gap - ROOT * height).max(0.0);

        let rot = Quat::from_rotation_z(d.y.atan2(d.x)) * Quat::from_rotation_y(-slope.atan());
        self.put(
            mid.extend(level(0.0) - sunk) + rot * Vec3::Z * height * (0.5 - ROOT),
            rot,
            Vec3::new(
                a.distance(b) * 0.5 * slope.hypot(1.0),
                blade.half_m * (BENDS[shape] + SPREAD),
                height * 0.5,
            ),
            WINDBLADES[shape],
            Material::Strata,
            [1.0; 3],
            3,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blades_fill_their_box_and_end_in_the_ground() {
        for shape in 0..4 {
            for k in -20i32..=20 {
                for up in [0.0, 0.3, 0.7, 1.0] {
                    let along = k as f32 / 20.0;
                    let [s, n] = [-1.0, 1.0].map(|side| windblade(shape, along, up, side));
                    assert!(s.abs().max_element() <= 1.0 && n.abs().max_element() <= 1.0);
                    assert!(s.y < n.y && s.z == n.z);
                    if k.abs() == 20 {
                        assert!(s.z <= 2.0 * ROOT - 1.0 + 1e-5);
                    }
                }
            }
        }
    }
}
