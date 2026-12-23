//! Names on the map: nations, seas and regions written along their territory, cities with a dot and
//! Oathgates with a ring. They appear when the camera is high enough for the view to be a map.
//!
//! Everything is laid out anew each frame in the picture, so the names stay sharp and upright from
//! any side. The most important name takes its place first and the others have to fit in around it.

use glam::{DVec2, DVec3, Vec2};
use roshar_pack::{Layer, PlaceKind, SettlementKind, WorldPack};
use roshar_render::View;

use crate::{
    painter::{Color, Painter, Rect, Style},
    text::Face,
};

const RIM: Color = [0.02, 0.03, 0.05, 0.62];
const LAND: Color = [0.98, 0.94, 0.84, 1.0];
const OLD: Color = [1.0, 0.98, 0.94, 1.0];
const REGION: Color = [0.90, 0.86, 0.76, 1.0];
const SEA: Color = [0.70, 0.86, 0.97, 1.0];
const CITY: Color = [1.0, 0.98, 0.93, 1.0];
const GOLD: Color = [1.0, 0.62, 0.16, 1.0];
const HOVER: Color = [0.62, 0.93, 1.0, 1.0];
const GATE: Color = [0.45, 0.90, 1.0, 1.0];

/// Names appear and vanish in a third of a second.
const FADE_PER_S: f32 = 3.0;

/// How a name is set, and up to which distance it shows. Lower ranks go first; the great names along
/// lines come before the cities, which can move around their dot.
#[derive(Clone, Copy, Debug)]
struct Look {
    rank: u8,
    style: Style,
    /// Smallest and largest type size of names along a line.
    size: (f32, f32),
    /// Most extra space between letters, as a share of the size.
    spread: f32,
    /// Distance in metres from which a name at a point is hidden.
    far: f64,
}

impl Look {
    const fn line(rank: u8, face: Face, color: Color, size: (f32, f32), spread: f32) -> Self {
        Self {
            rank,
            style: Style::new(face, size.0, color),
            size,
            spread,
            far: f64::INFINITY,
        }
    }

    const fn point(rank: u8, face: Face, color: Color, size: f32, far: f64) -> Self {
        Self {
            rank,
            style: Style::new(face, size, color),
            size: (size, size),
            spread: 0.0,
            far,
        }
    }
}

struct Label {
    /// Entry of `WorldPack::lore`, if there is something to read about it.
    entry: Option<usize>,
    text: String,
    look: Look,
    dot: bool,
    oathgate: bool,
    /// One point, or a line that the name runs along.
    line: Vec<DVec3>,
    /// `0..1`, how much of it is showing.
    shown: f32,
    selected: bool,
    /// Shown only with this layer, whose names replace those of nations and regions.
    layer: Option<Layer>,
    land: bool,
    /// Events show only while they are selected or pointed at.
    event: bool,
}

/// Where a name was drawn, for the pointer.
#[derive(Clone, Debug)]
pub struct LabelHit {
    pub entry: usize,
    pub areas: Vec<Rect>,
    /// Half the space between the letters: a click there means the name as well.
    margin: f32,
}

/// What the names depend on besides the view.
#[derive(Clone, Copy, Debug, Default)]
pub struct Showing {
    /// Seconds since the last frame; without it, as in still pictures, names are there at once.
    pub dt: Option<f32>,
    /// The open entry, which stands out.
    pub selected: Option<usize>,
    /// The event the pointer is at on the timeline.
    pub hinted: Option<usize>,
    pub pointer: Option<(f32, f32)>,
    pub layer: Option<Layer>,
    /// Lines from the Oathgates to Urithiru.
    pub links: bool,
}

pub struct Labels {
    labels: Vec<Label>,
    pub hits: Vec<LabelHit>,
    /// Names with a mark that are showing, by index, and where.
    marks: Vec<(usize, Vec<Rect>)>,
}

/// Turns world positions into interface pixels.
pub(crate) struct Camera {
    pub eye: DVec3,
    forward: DVec3,
    right: DVec3,
    up: DVec3,
    centre: Vec2,
    /// Pixels per unit of slope.
    focal: f64,
}

impl Camera {
    pub fn new(view: &View, width: f32, height: f32) -> Self {
        Self {
            eye: view.eye,
            forward: view.forward().as_dvec3(),
            right: view.right().as_dvec3(),
            up: view.up().as_dvec3(),
            centre: Vec2::new(width, height) * 0.5,
            focal: height as f64 * 0.5 / (view.fov as f64 * 0.5).tan(),
        }
    }

    pub fn project(&self, p: DVec3) -> Option<Vec2> {
        let d = p - self.eye;
        let depth = d.dot(self.forward);
        (depth > d.length() * 0.05).then(|| {
            let k = self.focal / depth;
            let offset = DVec2::new(d.dot(self.right), -d.dot(self.up)) * k;
            self.centre + offset.as_vec2()
        })
    }

    /// Direction from the eye through a point of the picture.
    pub fn ray(&self, at: Vec2) -> DVec3 {
        let d = (at - self.centre).as_dvec2() / self.focal;
        (self.forward + self.right * d.x - self.up * d.y).normalize()
    }

    /// How well a name lying on the ground at `p` can be seen: not along the ground.
    fn clarity(&self, p: DVec3) -> f32 {
        let d = self.eye - p;
        smooth(0.07, 0.16, (d.z / d.length().max(1.0)) as f32)
    }
}

fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `t` in `0..1` along a smooth curve through `points`.
fn curve(points: &[DVec2], t: f64) -> DVec2 {
    let last = points.len() - 1;
    let u = t * last as f64;
    let i = (u as usize).min(last.saturating_sub(1));
    let t = u - i as f64;
    let at = |k: isize| {
        // Beyond the ends the line goes on straight.
        if k < 0 {
            points[0] * 2.0 - points[1]
        } else if k as usize > last {
            points[last] * 2.0 - points[last - 1]
        } else {
            points[k as usize]
        }
    };
    let i = i as isize;
    let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    0.5 * (b * 2.0
        + (c - a) * t
        + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t * t
        + (b * 3.0 - a - c * 3.0 + d) * t * t * t)
}

/// Points and directions along a polyline by the distance from its start.
struct Path {
    points: Vec<Vec2>,
    ends: Vec<f32>,
}

impl Path {
    fn new(points: Vec<Vec2>) -> Self {
        let mut sum = 0.0;
        let ends = (points.windows(2))
            .map(|w| {
                sum += w[0].distance(w[1]);
                sum
            })
            .collect();
        Self { points, ends }
    }

    fn length(&self) -> f32 {
        self.ends.last().copied().unwrap_or(0.0)
    }

    fn at(&self, s: f32) -> (Vec2, Vec2) {
        let i = self
            .ends
            .partition_point(|&e| e < s)
            .min(self.ends.len() - 1);
        let (a, b) = (self.points[i], self.points[i + 1]);
        let along = (b - a).normalize_or(Vec2::X);
        (b - along * (self.ends[i] - s), along)
    }
}

impl Labels {
    /// The names of the physical world, or those of Shadesmar.
    pub fn new(world: &WorldPack, shadesmar: bool) -> Self {
        // The beads lie at height zero.
        let height = |p| {
            if shadesmar {
                0.0
            } else {
                world.sample_macro_height(p).max(0.0)
            }
        };
        let ground = |p: DVec2| p.extend(height(p) as f64);
        let mut labels = Vec::new();
        for (i, e) in world.lore.entries.iter().enumerate() {
            let Some(place) = e.place().filter(|p| p.shadesmar == shadesmar) else {
                continue;
            };
            let town = place.settlement.map(|s| &world.settlements[s as usize]);
            let gate = place.kind == PlaceKind::Oathgate;
            let oathgate = gate || town.is_some_and(|t| t.has_oathgate);
            let big = town.is_some_and(|t| {
                matches!(t.kind, SettlementKind::Capital | SettlementKind::Urithiru)
            });
            let look = match place.kind {
                PlaceKind::Oathgate => Look::point(6, Face::Map, CITY, 14.5, 3.4e6),
                PlaceKind::Nation => Look::line(0, Face::Map, LAND, (11.0, 34.0), 0.55),
                PlaceKind::City | PlaceKind::Town | PlaceKind::Island if oathgate || big => {
                    Look::point(2, Face::Map, CITY, 17.0, f64::INFINITY)
                }
                PlaceKind::Lake => Look::line(0, Face::MapItalic, SEA, (12.0, 26.0), 0.35),
                PlaceKind::Sea | PlaceKind::Islands => {
                    Look::line(1, Face::MapItalic, SEA, (12.0, 32.0), 0.35)
                }
                PlaceKind::Region => Look::line(3, Face::Map, REGION, (11.0, 26.0), 0.4),
                PlaceKind::Mountains => Look::line(4, Face::MapItalic, REGION, (12.0, 24.0), 0.4),
                PlaceKind::City => Look::point(5, Face::Map, CITY, 15.5, 3.4e6),
                PlaceKind::Town => Look::point(6, Face::Map, CITY, 14.5, 1.9e6),
                PlaceKind::Island | PlaceKind::Site => {
                    Look::point(7, Face::MapItalic, REGION, 15.0, 1.6e6)
                }
            };
            let line = match place.label.len() {
                0 | 1 => vec![ground(place.pos)],
                n => {
                    let steps = (n - 1) * 8;
                    let at = |k| curve(&place.label, k as f64 / steps as f64);
                    (0..=steps).map(|k| ground(at(k))).collect()
                }
            };
            let capitals = line.len() > 1 && look.style.face == Face::Map;
            labels.push(Label {
                entry: Some(i),
                text: if capitals {
                    e.name.to_uppercase()
                } else {
                    e.name.clone()
                },
                look,
                dot: matches!(place.kind, PlaceKind::City | PlaceKind::Town) || oathgate,
                oathgate,
                line,
                shown: 0.0,
                selected: false,
                layer: None,
                land: matches!(place.kind, PlaceKind::Nation | PlaceKind::Region),
                event: false,
            });
        }
        let areas = world.lore.areas.iter().filter(|_| !shadesmar);
        for area in areas.filter(|a| a.label.len() > 1) {
            let steps = (area.label.len() - 1) * 8;
            let at = |k| curve(&area.label, k as f64 / steps as f64);
            labels.push(Label {
                entry: None,
                text: area.name.to_uppercase(),
                look: Look::line(0, Face::Map, OLD, (12.0, 36.0), 0.6),
                dot: false,
                oathgate: false,
                line: (0..=steps).map(|k| ground(at(k))).collect(),
                shown: 0.0,
                selected: false,
                layer: Some(area.layer),
                land: false,
                event: false,
            });
        }
        // Towns of ours that no book page tells about.
        let towns = world.settlements.iter().enumerate();
        for (i, s) in towns.filter(|_| !shadesmar) {
            let known = (world.lore.entries.iter())
                .filter_map(|e| e.place())
                .any(|p| p.settlement == Some(i as u16));
            if !known {
                let text = s.name.split(" (").next().unwrap_or(&s.name).to_string();
                labels.push(Label {
                    entry: None,
                    text,
                    look: Look::point(8, Face::Map, CITY, 14.0, 6.0e5),
                    dot: true,
                    oathgate: s.has_oathgate,
                    line: vec![ground(s.pos)],
                    shown: 0.0,
                    selected: false,
                    layer: None,
                    land: false,
                    event: false,
                });
            }
        }
        for (i, e) in world.lore.entries.iter().enumerate() {
            let event = e.event().filter(|e| e.shadesmar == shadesmar);
            if let Some(pos) = event.and_then(|e| e.pos) {
                labels.push(Label {
                    entry: Some(i),
                    text: e.name.clone(),
                    look: Look::point(9, Face::Map, HOVER, 17.0, f64::INFINITY),
                    dot: true,
                    oathgate: false,
                    line: vec![ground(pos)],
                    shown: 0.0,
                    selected: false,
                    layer: None,
                    land: false,
                    event: true,
                });
            }
        }
        // Within a rank, the longest line first.
        let extent = |l: &Label| l.line[0].distance(l.line[l.line.len() - 1]);
        labels
            .sort_by(|a, b| (a.look.rank.cmp(&b.look.rank)).then(extent(b).total_cmp(&extent(a))));
        Self {
            marks: Vec::new(),
            labels,
            hits: Vec::new(),
        }
    }

    fn draw_links(&self, paint: &mut Painter, camera: &Camera, shown: f32) {
        let gates = self.labels.iter().filter(|l| l.oathgate);
        let is_hub = |l: &&Label| l.text == "Urithiru";
        let Some(hub) = gates.clone().find(is_hub).map(|l| l.line[0]) else {
            return;
        };
        for gate in gates.filter(|l| !is_hub(l)) {
            let from = gate.line[0];
            let way = hub - from;
            // Bent a little, all to the same side, so that they don't hide each other.
            let aside = DVec3::new(-way.y, way.x, 0.0) * 0.07;
            let at = |k: i32| {
                let t = k as f64 / 32.0;
                camera.project(from + way * t + aside * (4.0 * t * (1.0 - t)))
            };
            let points: Vec<Option<Vec2>> = (0..=32).map(at).collect();
            for piece in points.split(|p| p.is_none()) {
                let piece: Vec<Vec2> = piece.iter().flatten().copied().collect();
                let [r, g, b, _] = GATE;
                paint.line(&piece, 4.5, [0.02, 0.05, 0.09, 0.45 * shown]);
                paint.line(&piece, 1.8, [r, g, b, 0.95 * shown]);
            }
        }
    }

    /// The entry whose name is at a point of the picture.
    pub fn at(&self, p: (f32, f32)) -> Option<usize> {
        let near = |h: &&LabelHit, m: f32| {
            let mut areas = h.areas.iter();
            areas.any(|r| Rect::new(r.x - m, r.y - m, r.w + 2.0 * m, r.h + 2.0 * m).contains(p))
        };
        // The letters of one name go before the gaps in another.
        let hit = (self.hits.iter().find(|h| near(h, 0.0)))
            .or_else(|| self.hits.iter().find(|h| near(h, h.margin)));
        hit.map(|h| h.entry)
    }

    /// Position and name of the town whose mark or name is at a point of the picture.
    pub fn town_at(&self, p: (f32, f32)) -> Option<(DVec3, &str)> {
        let on = |areas: &Vec<Rect>| areas.iter().any(|r| r.contains(p));
        let &(i, _) = self.marks.iter().find(|(_, areas)| on(areas))?;
        Some((self.labels[i].line[0], &self.labels[i].text))
    }

    /// Draw the names that suit `view` around the `taken` areas.
    pub fn draw(
        &mut self,
        paint: &mut Painter,
        view: &View,
        altitude: f64,
        (width, height): (f32, f32),
        taken: &[Rect],
        showing: Showing,
    ) {
        let Showing { dt, selected, .. } = showing;
        let hovered = showing.pointer.and_then(|p| self.at(p));
        self.hits.clear();
        self.marks.clear();
        let camera = Camera::new(view, width, height);
        let screen = Rect::new(0.0, 0.0, width, height);
        let mut taken = taken.to_vec();
        if showing.links {
            let shown = smooth(25_000.0, 90_000.0, altitude as f32);
            self.draw_links(paint, &camera, shown);
        }
        // What is selected must be seen, so it goes first, with the event pointed at.
        let find = |entry: Option<usize>| {
            let is = |l: &Label| entry.is_some() && l.entry == entry;
            self.labels.iter().position(is)
        };
        let first = find(selected);
        let hinted = find(showing.hinted).filter(|&i| Some(i) != first);
        // Then the cities at the ends of the links.
        let gate = |i: &usize| showing.links && self.labels[*i].oathgate;
        let all = 0..self.labels.len();
        let (gates, others): (Vec<_>, Vec<_>) = (all
            .filter(|&i| Some(i) != first && Some(i) != hinted && !self.labels[i].event))
        .partition(gate);
        for i in first.into_iter().chain(hinted).chain(gates).chain(others) {
            let label = &mut self.labels[i];
            label.selected = Some(i) == first;
            let kingdoms = showing.layer == Some(Layer::Kingdoms);
            if (label.land && kingdoms) || (label.layer.is_some() && label.layer != showing.layer) {
                label.shown = 0.0;
                continue;
            }
            let placed = if label.line.len() > 1 {
                along_line(label, &camera, altitude, screen, &taken)
            } else {
                at_point(label, &camera, screen, &taken)
            };
            let goal = placed.as_ref().map_or(0.0, |p| p.alpha);
            label.shown = match dt {
                None => goal,
                Some(dt) => {
                    let step = FADE_PER_S * dt;
                    label.shown + (goal - label.shown).clamp(-step, step)
                }
            };
            // A name that lost its place is gone at once: there is nowhere to fade it out.
            let Some(placed) = placed else {
                label.shown = 0.0;
                continue;
            };
            if label.shown > 0.01 {
                let color = if label.selected {
                    GOLD
                } else if label.entry.is_some() && label.entry == hovered {
                    HOVER
                } else {
                    label.look.style.color
                };
                placed.draw(paint, label, color);
            }
            taken.extend_from_slice(&placed.areas);
            if label.dot && label.shown > 0.3 {
                self.marks.push((i, placed.areas.clone()));
            }
            if let Some(entry) = label.entry.filter(|_| label.shown > 0.3) {
                self.hits.push(LabelHit {
                    entry,
                    areas: placed.areas,
                    margin: placed.tracking * placed.size * 0.5,
                });
            }
        }
    }
}

/// A name with its place in the picture.
struct Placed {
    alpha: f32,
    size: f32,
    tracking: f32,
    /// Middle of the baseline of each letter and its direction, or the start of the text.
    letters: Vec<(Vec2, Vec2)>,
    dot: Option<Vec2>,
    areas: Vec<Rect>,
}

impl Placed {
    fn draw(&self, paint: &mut Painter, label: &Label, color: Color) {
        let fade = |c: Color| [c[0], c[1], c[2], c[3] * label.shown];
        let mut style = label.look.style.sized(self.size).color(fade(color));
        style.tracking = self.tracking;
        let style = style.outline((self.size * 0.09).max(1.6), fade(RIM));
        if let Some(p) = self.dot {
            let (inner, ring) = if label.oathgate {
                (GATE, 6.5)
            } else if label.event {
                (GOLD, 5.5)
            } else {
                (CITY, 4.2)
            };
            paint.dot(p.x, p.y, ring + 1.0, fade(RIM));
            if label.oathgate {
                paint.dot(p.x, p.y, ring, fade(GATE));
                paint.dot(p.x, p.y, ring - 1.6, fade([0.02, 0.05, 0.09, 0.95]));
            }
            paint.dot(p.x, p.y, 3.2, fade(inner));
        }
        if label.line.len() > 1 {
            paint.text_along(&self.letters, &style, &label.text);
        } else {
            let start = self.letters[0].0;
            paint.text(start.x, start.y, &style, &label.text);
        }
    }
}

fn hits_any(r: Rect, taken: &[Rect]) -> bool {
    taken.iter().any(|t| {
        let both = r.intersect(*t);
        both.w > 0.0 && both.h > 0.0
    })
}

fn along_line(
    label: &Label,
    camera: &Camera,
    altitude: f64,
    screen: Rect,
    taken: &[Rect],
) -> Option<Placed> {
    let middle = label.line[label.line.len() / 2];
    let mut alpha = smooth(25_000.0, 90_000.0, altitude as f32) * camera.clarity(middle);
    if alpha < 0.01 {
        return None;
    }
    let mut points: Vec<Vec2> =
        (label.line.iter().map(|&p| camera.project(p))).collect::<Option<_>>()?;
    // Never upside down.
    if points[points.len() - 1].x < points[0].x {
        points.reverse();
    }
    let path = Path::new(points);
    let length = path.length();
    let Look {
        size,
        spread,
        style,
        ..
    } = label.look;
    let em = style.sized(1.0).width(&label.text);
    let gaps = label.text.chars().count() as f32 - 1.0;
    let least = 0.06;
    let fitting = length * 0.94 / (em + gaps * least);
    if fitting < size.0 * 0.93 {
        return None;
    }
    // From nearby it would be only a few letters across the whole picture.
    alpha *= 1.0 - smooth(1.3, 2.2, length / screen.w.max(1.0));
    if alpha < 0.01 {
        return None;
    }
    // Short names of small countries must not outgrow long names of large ones, so the size follows
    // the line as well. Leave some of it empty, then spread the letters over the rest.
    let type_size = (fitting * 0.78).min(length * 0.2).clamp(size.0, size.1);
    let tracking = ((length * 0.94 / type_size - em) / gaps).clamp(least.min(0.02), spread);
    let width = (em + gaps * tracking) * type_size;
    let mut s = (length - width) * 0.5;
    let mut letters = Vec::new();
    let mut areas = Vec::new();
    let mut inside = false;
    let glyphs = crate::text::Fonts::get()
        .layout(style.face, &label.text, tracking)
        .0;
    let start = s;
    for (pen, glyph) in &glyphs {
        s = start + (pen + glyph.advance * 0.5) * type_size;
        let (p, along) = path.at(s);
        // The line runs through the middle of the letters.
        let down = Vec2::new(-along.y, along.x);
        letters.push((p + down * type_size * 0.3, along));
        let half = type_size * 0.42;
        let area = Rect::new(p.x - half, p.y - half, half * 2.0, half * 2.0);
        inside |= screen.contains((p.x, p.y));
        areas.push(area);
    }
    if !inside || areas.iter().any(|&a| hits_any(a, taken)) {
        return None;
    }
    Some(Placed {
        alpha,
        size: type_size,
        tracking,
        letters,
        dot: None,
        areas,
    })
}

fn at_point(label: &Label, camera: &Camera, screen: Rect, taken: &[Rect]) -> Option<Placed> {
    let pos = label.line[0];
    let distance = camera.eye.distance(pos);
    // On the way down the name gives way to the place itself.
    let alpha = camera.clarity(pos) * smooth(7_000.0, 16_000.0, distance as f32);
    if distance > label.look.far && !label.selected {
        return None;
    }
    if alpha < 0.01 {
        return None;
    }
    let p = camera.project(pos)?;
    if !screen.contains((p.x, p.y)) {
        return None;
    }
    let size = label.look.size.0;
    let width = label.look.style.width(&label.text);
    let r = match (label.oathgate, label.dot) {
        (true, _) => 7.5,
        (_, true) => 5.0,
        _ => 0.0,
    };
    let dot = Rect::new(p.x - r, p.y - r, r * 2.0, r * 2.0);
    if label.dot && hits_any(dot, taken) {
        return None;
    }
    let (gap, half) = (r + 4.0, width * 0.5);
    // Baselines to the right, to the left, below and above the dot; centred if there is none.
    let spots = if label.dot {
        vec![
            (p.x + gap, p.y + size * 0.3),
            (p.x - gap - width, p.y + size * 0.3),
            (p.x - half, p.y + gap + size * 0.7),
            (p.x - half, p.y - gap),
        ]
    } else {
        vec![(p.x - half, p.y + size * 0.3)]
    };
    let (start, area) = spots.into_iter().find_map(|(x, y)| {
        let area = Rect::new(x - 2.0, y - size * 0.78, width + 4.0, size * 1.05);
        (screen.contains((area.x, area.y))
            && screen.contains((area.x + area.w, area.y + area.h))
            && !hits_any(area, taken))
        .then_some((Vec2::new(x, y), area))
    })?;
    Some(Placed {
        alpha,
        size,
        tracking: 0.0,
        letters: vec![(start, Vec2::X)],
        dot: label.dot.then_some(p),
        areas: vec![area, dot],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names shown from `eye`, with the areas they cover.
    fn shown(world: &WorldPack, eye: DVec3, yaw: f32, pitch: f32) -> Vec<(String, Vec<Rect>)> {
        let view = View {
            eye,
            yaw: yaw.to_radians(),
            pitch: pitch.to_radians(),
            fov: 54_f32.to_radians(),
            aspect: 16.0 / 9.0,
            time: 0.0,
        };
        let mut paint = Painter::default();
        paint.start(1.0);
        let mut labels = Labels::new(world, false);
        labels.draw(
            &mut paint,
            &view,
            eye.z,
            (1600.0, 900.0),
            &[],
            Showing::default(),
        );
        (labels.hits.iter())
            .map(|h| (world.lore.entries[h.entry].id.clone(), h.areas.clone()))
            .collect()
    }

    #[test]
    fn names_suit_the_height_and_do_not_overlap() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../world/build/roshar.world"
        );
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let world = roshar_pack::codec::decode_world(&bytes).unwrap();
        let orbit = DVec3::new(2_621_440.0, 1_092_864.0, 3_250_000.0);
        let above = |height: f64| DVec3::new(4_108_000.0, 1_699_000.0, height);
        for (eye, yaw, pitch) in [
            (orbit, 90.0, -81.6),
            (orbit, 270.0, -81.6),
            (above(900_000.0), 40.0, -60.0),
            (above(200_000.0), 180.0, -45.0),
        ] {
            let names = shown(&world, eye, yaw, pitch);
            assert!(names.len() > 1, "nothing to read from {eye}");
            for (i, (a, areas)) in names.iter().enumerate() {
                for (b, others) in &names[i + 1..] {
                    let clash = areas.iter().any(|&r| hits_any(r, others));
                    assert!(!clash, "{a} covers {b} from {eye}");
                }
            }
        }
        let has = |names: &[(String, Vec<Rect>)], id: &str| names.iter().any(|n| n.0 == id);
        let far = shown(&world, orbit, 90.0, -81.6);
        for id in [
            "alethkar",
            "azir",
            "purelake",
            "reshi-isles",
            "urithiru",
            "kholinar",
        ] {
            assert!(has(&far, &format!("places/{id}")), "{id} from orbit");
        }
        assert!(!has(&far, "places/hearthstone"), "a small town from orbit");
        // On the way down the nation goes first, then the city.
        let near = shown(&world, above(20_000.0), 90.0, -80.0);
        assert!(!has(&near, "places/alethkar") && has(&near, "places/kholinar"));
        assert!(shown(&world, above(3_000.0), 90.0, -80.0).is_empty());
    }

    #[test]
    fn letters_follow_a_line_from_left_to_right() {
        let points = vec![Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)];
        let path = Path::new(points);
        assert_eq!(path.length(), 20.0);
        assert_eq!(path.at(5.0), (Vec2::new(5.0, 0.0), Vec2::X));
        assert_eq!(path.at(15.0), (Vec2::new(10.0, 5.0), Vec2::Y));
        let line = [DVec2::ZERO, DVec2::new(1.0, 1.0), DVec2::new(2.0, 0.0)];
        for (t, p) in [(0.0, line[0]), (0.5, line[1]), (1.0, line[2])] {
            assert!(curve(&line, t).distance(p) < 1e-9);
        }
    }
}
