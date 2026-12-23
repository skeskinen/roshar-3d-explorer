//! Fonts: a signed distance field atlas made from the outlines at load, plus metrics and kerning.
//!
//! Each texel holds the distance to the glyph's edge, so one atlas serves every size, and an outline
//! is the same glyph drawn a little larger.

use std::{collections::HashMap, sync::OnceLock};

use glam::{Vec2, vec2};
use rayon::prelude::*;
use ttf_parser::{
    GlyphId, OutlineBuilder, Tag,
    gpos::{PairAdjustment, PositioningSubtable},
};

/// Texels per em in the atlas.
const EM: f32 = 48.0;
/// Distance in texels at which the field saturates, inside and outside.
const SPREAD: f32 = 8.0;
pub const ATLAS_SIDE: u32 = 2048;
/// Range of distances the field covers, as a share of the font size.
pub const FIELD_RANGE: f32 = 2.0 * SPREAD / EM;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Source Sans 3, for the interface.
    Ui,
    UiBold,
    /// EB Garamond, for names on the map and titles.
    Map,
    /// Its italic, for water.
    MapItalic,
}

const FILES: [&[u8]; 4] = [
    include_bytes!("../fonts/SourceSans3_400Regular.ttf"),
    include_bytes!("../fonts/SourceSans3_600SemiBold.ttf"),
    include_bytes!("../fonts/EBGaramond_600SemiBold.ttf"),
    include_bytes!("../fonts/EBGaramond_500Medium_Italic.ttf"),
];

/// A glyph in units of the font size, `y` down from the baseline.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glyph {
    id: GlyphId,
    pub advance: f32,
    /// Quad around the glyph with room for the field; empty for spaces.
    pub min: Vec2,
    pub max: Vec2,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
}

struct FaceData {
    font: ttf_parser::Face<'static>,
    /// Indices of the lookups that kern.
    kerning: Vec<u16>,
    glyphs: HashMap<char, Glyph>,
}

pub struct Fonts {
    faces: Vec<FaceData>,
    /// `ATLAS_SIDE` squared, one byte per texel; 128 is the edge.
    pub atlas: Vec<u8>,
}

/// Latin with all European accents, and the punctuation the interface uses.
fn charset() -> impl Iterator<Item = char> {
    (' '..='~')
        .chain('\u{a0}'..='\u{17f}')
        .chain("‘’“”–—…•·←→↑↓×°′″−ȘșȚț".chars())
}

impl Fonts {
    /// The fonts, made on first use.
    pub fn get() -> &'static Self {
        static FONTS: OnceLock<Fonts> = OnceLock::new();
        FONTS.get_or_init(Self::build)
    }

    fn build() -> Self {
        let mut faces: Vec<FaceData> = FILES
            .iter()
            .map(|data| {
                let font = ttf_parser::Face::parse(data, 0).expect("embedded font");
                let kern = Tag::from_bytes(b"kern");
                let kerning = font.tables().gpos.map_or_else(Vec::new, |gpos| {
                    let mut all: Vec<u16> = (gpos.features.into_iter())
                        .filter(|f| f.tag == kern)
                        .flat_map(|f| f.lookup_indices)
                        .collect();
                    all.sort_unstable();
                    all.dedup();
                    all
                });
                FaceData {
                    font,
                    kerning,
                    glyphs: HashMap::new(),
                }
            })
            .collect();

        let wanted: Vec<(usize, char)> = (0..faces.len())
            .flat_map(|f| charset().map(move |c| (f, c)))
            .collect();
        let mut fields: Vec<_> = wanted
            .par_iter()
            .filter_map(|&(f, c)| {
                let font = &faces[f].font;
                let id = font.glyph_index(c)?;
                Some((f, c, id, Field::of(font, id)))
            })
            .collect();
        // Shelves of falling height waste little space.
        fields.sort_by_key(|(f, c, _, field)| (std::cmp::Reverse(field.height), *f, *c));

        let side = ATLAS_SIDE as usize;
        let mut atlas = vec![0u8; side * side];
        let (mut x, mut y, mut shelf) = (0, 0, 0);
        for (f, c, id, field) in fields {
            if x + field.width > side {
                (x, y, shelf) = (0, y + shelf, 0);
            }
            assert!(y + field.height <= side, "font atlas is full");
            shelf = shelf.max(field.height);
            for (row, texels) in field.texels.chunks_exact(field.width.max(1)).enumerate() {
                let at = (y + row) * side + x;
                atlas[at..at + field.width].copy_from_slice(texels);
            }
            let font = &faces[f].font;
            let em = font.units_per_em() as f32;
            let size = vec2(field.width as f32, field.height as f32);
            let at = vec2(x as f32, y as f32);
            let glyph = Glyph {
                id,
                advance: font.glyph_hor_advance(id).unwrap_or(0) as f32 / em,
                min: field.origin / EM,
                max: (field.origin + size) / EM,
                uv_min: at / side as f32,
                uv_max: (at + size) / side as f32,
            };
            faces[f].glyphs.insert(c, glyph);
            x += field.width;
        }
        Self { faces, atlas }
    }

    /// The glyph for `c`; characters outside the atlas show as `?`.
    pub fn glyph(&self, face: Face, c: char) -> &Glyph {
        let glyphs = &self.faces[face as usize].glyphs;
        glyphs.get(&c).unwrap_or_else(|| &glyphs[&'?'])
    }

    /// Extra space between two glyphs, in units of the font size.
    fn kerning(&self, face: Face, a: GlyphId, b: GlyphId) -> f32 {
        let data = &self.faces[face as usize];
        let Some(gpos) = data.font.tables().gpos else {
            return 0.0;
        };
        for lookup in data.kerning.iter().filter_map(|&i| gpos.lookups.get(i)) {
            for sub in lookup.subtables.into_iter::<PositioningSubtable>() {
                let PositioningSubtable::Pair(pair) = sub else {
                    continue;
                };
                let Some(row) = pair.coverage().get(a) else {
                    continue;
                };
                let found = match pair {
                    PairAdjustment::Format1 { sets, .. } => sets.get(row).and_then(|s| s.get(b)),
                    PairAdjustment::Format2 {
                        classes, matrix, ..
                    } => matrix.get((classes.0.get(a), classes.1.get(b))),
                };
                if let Some((first, _)) = found {
                    return first.x_advance as f32 / data.font.units_per_em() as f32;
                }
            }
        }
        0.0
    }

    /// Every glyph of `text` with its pen position, and the width of the whole, in units of the
    /// font size. `tracking` is added after every glyph.
    pub fn layout(&self, face: Face, text: &str, tracking: f32) -> (Vec<(f32, &Glyph)>, f32) {
        let mut pen = 0.0;
        let mut previous = None;
        let mut out = Vec::with_capacity(text.len());
        for c in text.chars() {
            let glyph = self.glyph(face, c);
            if let Some(p) = previous {
                pen += self.kerning(face, p, glyph.id);
            }
            previous = Some(glyph.id);
            out.push((pen, glyph));
            pen += glyph.advance + tracking;
        }
        (out, (pen - tracking).max(0.0))
    }
}

/// Distance field of one glyph.
struct Field {
    /// Top left corner in texels from the pen position, `y` down.
    origin: Vec2,
    width: usize,
    height: usize,
    texels: Vec<u8>,
}

/// Collects an outline as straight segments in texels, `y` down.
struct Segments {
    scale: f32,
    start: Vec2,
    at: Vec2,
    lines: Vec<(Vec2, Vec2)>,
}

impl Segments {
    fn point(&self, x: f32, y: f32) -> Vec2 {
        vec2(x, -y) * self.scale
    }

    fn line(&mut self, to: Vec2) {
        if to != self.at {
            self.lines.push((self.at, to));
        }
        self.at = to;
    }
}

impl OutlineBuilder for Segments {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.point(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(self.point(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.at, self.point(x1, y1), self.point(x, y));
        let steps = ((a - b * 2.0 + c).length().sqrt() * 1.5).ceil().max(1.0) as u32;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            self.line(a.lerp(b, t).lerp(b.lerp(c, t), t));
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b) = (self.at, self.point(x1, y1));
        let (c, d) = (self.point(x2, y2), self.point(x, y));
        for i in 1..=12 {
            let t = i as f32 / 12.0;
            let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
            self.line(ab.lerp(bc, t).lerp(bc.lerp(cd, t), t));
        }
    }

    fn close(&mut self) {
        self.line(self.start);
    }
}

/// How often the outline winds around `p`.
fn winding(lines: &[(Vec2, Vec2)], p: Vec2) -> i32 {
    let mut n = 0;
    for &(a, b) in lines {
        if (a.y <= p.y) != (b.y <= p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if x > p.x {
                n += if b.y > a.y { 1 } else { -1 };
            }
        }
    }
    n
}

/// Letters are drawn as overlapping strokes; keep only the edges of their union.
fn union(lines: &[(Vec2, Vec2)]) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::with_capacity(lines.len());
    for &(a, b) in lines {
        let d = b - a;
        let mut cuts = vec![0.0, 1.0];
        for &(p, q) in lines {
            let e = q - p;
            let cross = d.perp_dot(e);
            if cross.abs() > 1e-6 {
                let t = (p - a).perp_dot(e) / cross;
                let u = (p - a).perp_dot(d) / cross;
                if (0.0..=1.0).contains(&u) && t > 1e-3 && t < 1.0 - 1e-3 {
                    cuts.push(t);
                }
            }
        }
        cuts.sort_by(f32::total_cmp);
        let side = d.perp().normalize_or_zero() * 0.01;
        for w in cuts.windows(2) {
            let mid = a + d * ((w[0] + w[1]) * 0.5);
            if (winding(lines, mid + side) != 0) != (winding(lines, mid - side) != 0) {
                out.push((a + d * w[0], a + d * w[1]));
            }
        }
    }
    out
}

impl Field {
    fn of(font: &ttf_parser::Face, id: GlyphId) -> Self {
        let mut outline = Segments {
            scale: EM / font.units_per_em() as f32,
            start: Vec2::ZERO,
            at: Vec2::ZERO,
            lines: Vec::new(),
        };
        font.outline_glyph(id, &mut outline);
        let lines = union(&outline.lines);
        if lines.is_empty() {
            return Self {
                origin: Vec2::ZERO,
                width: 0,
                height: 0,
                texels: Vec::new(),
            };
        }
        let (mut lo, mut hi) = (Vec2::MAX, Vec2::MIN);
        for &(a, b) in &lines {
            lo = lo.min(a).min(b);
            hi = hi.max(a).max(b);
        }
        let origin = (lo - SPREAD).floor();
        let size = (hi + SPREAD).ceil() - origin;
        let (width, height) = (size.x as usize, size.y as usize);
        let mut texels = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let p = origin + vec2(x as f32 + 0.5, y as f32 + 0.5);
                let mut nearest = SPREAD * SPREAD;
                for &(a, b) in &lines {
                    let d = b - a;
                    let t = ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                    nearest = nearest.min(p.distance_squared(a + d * t));
                }
                let inside = winding(&lines, p) != 0;
                let distance = nearest.sqrt() * if inside { 1.0 } else { -1.0 };
                texels.push(
                    (128.0 + distance / SPREAD * 127.0)
                        .round()
                        .clamp(0.0, 255.0) as u8,
                );
            }
        }
        Self {
            origin,
            width,
            height,
            texels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_have_accents_kerning_and_solid_strokes() {
        let fonts = Fonts::get();
        let question = fonts.glyph(Face::Ui, '?').id;
        for face in [Face::Ui, Face::UiBold, Face::Map, Face::MapItalic] {
            for c in "Éàçłøžßğ–’…°".chars() {
                assert_ne!(fonts.glyph(face, c).id, question, "{face:?} {c}");
            }
            let pair = fonts.layout(face, "AV", 0.0).1;
            let apart = fonts.layout(face, "A", 0.0).1 + fonts.layout(face, "V", 0.0).1;
            assert!(pair < apart, "{face:?} has no kerning");
        }
        // The middle of a full stop is deep inside, its quad's corner is far outside.
        let g = fonts.glyph(Face::UiBold, '.');
        let texel = |uv: Vec2| {
            let p = uv * ATLAS_SIDE as f32;
            fonts.atlas[p.y as usize * ATLAS_SIDE as usize + p.x as usize]
        };
        assert!(texel((g.uv_min + g.uv_max) * 0.5) > 150);
        assert!(texel(g.uv_min) < 10);
    }
}
