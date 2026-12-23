//! The ruler: points on the ground, the way between them and what it measures.

use glam::{DVec2, DVec3, Vec2};
use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack};

use crate::{
    geo,
    labels::Camera,
    painter::{Color, Painter, Rect, Style},
    realm::Realm,
};

const LINE: Color = [1.0, 0.80, 0.30, 1.0];
const RIM: Color = [0.02, 0.05, 0.09, 0.75];
/// Pieces of a line, so that it follows the ground.
const PIECES: usize = 48;

#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub pos: DVec3,
    /// The town it is in, if the pointer was on its mark.
    pub name: Option<String>,
}

/// The way from one point to the next.
#[derive(Clone, Debug)]
struct Leg {
    line: Vec<DVec3>,
    length: f64,
}

#[derive(Default)]
pub struct Ruler {
    points: Vec<Point>,
    legs: Vec<Leg>,
}

/// Where the ray through a pixel meets the ground or the sea.
pub(crate) fn pick(world: &WorldPack, realm: Realm, camera: &Camera, at: Vec2) -> Option<DVec3> {
    let dir = camera.ray(at);
    let above = |t: f64| {
        let p = camera.eye + dir * t;
        p.z - realm.ground(world, p.truncate())
    };
    // Never further than the ground is away, so that peaks aren't stepped over.
    let (mut before, mut t) = (0.0, 0.0);
    for _ in 0..400 {
        let height = above(t);
        if height <= 0.0 {
            for _ in 0..40 {
                let middle = (before + t) * 0.5;
                if above(middle) <= 0.0 {
                    t = middle;
                } else {
                    before = middle;
                }
            }
            let xy = (camera.eye + dir * t).truncate();
            let inside =
                xy.cmpge(DVec2::ZERO).all() && xy.x <= WORLD_WIDTH_M && xy.y <= WORLD_HEIGHT_M;
            return inside.then(|| xy.extend(realm.ground(world, xy)));
        }
        before = t;
        t += (height * 0.6).max(0.2 + t * 0.0005);
        if t > 1.0e7 {
            return None;
        }
    }
    None
}

fn leg((world, realm): (&WorldPack, Realm), from: DVec3, to: DVec3) -> Leg {
    let at = |k: usize| {
        let xy = (from.truncate()).lerp(to.truncate(), k as f64 / PIECES as f64);
        xy.extend(realm.ground(world, xy))
    };
    Leg {
        line: (0..=PIECES).map(at).collect(),
        length: from.truncate().distance(to.truncate()),
    }
}

impl Ruler {
    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// Metres along the ground from the point before `index`.
    pub fn leg_length(&self, index: usize) -> Option<f64> {
        Some(self.legs.get(index.checked_sub(1)?)?.length)
    }

    /// Lay the points and lines on the ground of `realm`.
    pub fn settle(&mut self, world: &WorldPack, realm: Realm) {
        for p in &mut self.points {
            p.pos.z = realm.ground(world, p.pos.truncate());
        }
        let ways = self.points.windows(2);
        self.legs = (ways.map(|w| leg((world, realm), w[0].pos, w[1].pos))).collect();
    }

    pub fn add(&mut self, world: &WorldPack, realm: Realm, point: Point) {
        if let Some(last) = self.points.last() {
            // A double click is one point.
            if last.pos.distance(point.pos) < 0.5 {
                return;
            }
            self.legs.push(leg((world, realm), last.pos, point.pos));
        }
        self.points.push(point);
    }

    pub fn undo(&mut self) {
        self.points.pop();
        self.legs.pop();
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.legs.clear();
    }

    /// Metres from the first point to the last one, here and on the planet of the books.
    pub fn total(&self) -> (f64, f64) {
        let real = |w: &[Point]| geo::on_roshar(w[0].pos.truncate(), w[1].pos.truncate());
        (
            self.legs.iter().map(|l| l.length).sum(),
            self.points.windows(2).map(real).sum(),
        )
    }

    /// Lines, points and lengths, and the way to where the pointer is. Returns what the lengths cover.
    pub(crate) fn draw(
        &self,
        paint: &mut Painter,
        camera: &Camera,
        (world, realm): (&WorldPack, Realm),
        pointer: Option<&Point>,
        style: &Style,
    ) -> Vec<Rect> {
        let next = (self.points.last().zip(pointer))
            .filter(|(last, p)| last.pos.distance(p.pos) > 0.5)
            .map(|(last, p)| leg((world, realm), last.pos, p.pos));
        let legs = (self.legs.iter().map(|l| (l, 1.0))).chain(next.iter().map(|l| (l, 0.6)));
        let faded = |[r, g, b, a]: Color, by: f32| [r, g, b, a * by];
        let mut texts = Vec::new();
        for (leg, strength) in legs {
            let line: Vec<_> = leg.line.iter().map(|&p| camera.project(p)).collect();
            for piece in line.split(|p| p.is_none()) {
                let piece: Vec<Vec2> = piece.iter().flatten().copied().collect();
                paint.line(&piece, 5.0, faded(RIM, strength));
                paint.line(&piece, 2.2, faded(LINE, strength));
            }
            if let Some(middle) = line[PIECES / 2] {
                texts.push((middle, crate::hud::format_dist(leg.length)));
            }
        }
        for p in (self.points.iter()).chain(pointer) {
            if let Some(at) = camera.project(p.pos) {
                paint.dot(at.x, at.y, 6.0, RIM);
                paint.dot(at.x, at.y, 4.5, LINE);
            }
        }
        let mut covered: Vec<Rect> = Vec::new();
        // The newest first; an older one gives way if they would overlap.
        for (middle, text) in texts.into_iter().rev() {
            let r = Rect::new(
                middle.x - style.width(&text) * 0.5 - 7.0,
                middle.y - 10.0,
                style.width(&text) + 14.0,
                20.0,
            );
            let free = |c: &Rect| {
                let both = r.intersect(*c);
                both.w <= 0.0 || both.h <= 0.0
            };
            if !covered.iter().all(free) {
                continue;
            }
            paint.rounded(r, 5.0, [0.02, 0.05, 0.09, 0.82]);
            paint.text_centred(middle.x, r.y + 14.5, style, &text);
            covered.push(r);
        }
        covered
    }
}

/// `m` metres in miles.
pub fn miles(m: f64) -> String {
    let miles = m / 1609.344;
    match miles {
        100.0.. => format!("{miles:.0} mi"),
        10.0.. => format!("{miles:.1} mi"),
        _ => format!("{miles:.2} mi"),
    }
}
