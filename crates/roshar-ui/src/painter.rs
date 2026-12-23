//! Drawing primitives of the interface: boxes, text, wrapped paragraphs with links, and clipping.
//!
//! Callers work in units of interface pixels; `scale` turns them into physical pixels.

use bytemuck::{Pod, Zeroable};
use glam::Vec2;

use crate::text::{FIELD_RANGE, Face, Fonts};

pub type Color = [f32; 4];

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct HudVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    /// First the kind (see `hud.wgsl`), then what that kind needs.
    pub params: [f32; 4],
    pub color: Color,
}

const SOLID: f32 = 0.0;
const TEXT: f32 = 1.0;
const BOX: f32 = 2.0;
const FRAME: f32 = 3.0;
const MAP: f32 = 4.0;
const PICTURE: f32 = 5.0;
const OVERLAY: f32 = 6.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, (px, py): (f32, f32)) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    /// The part inside `other`, empty if they don't meet.
    pub fn intersect(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let w = (self.x + self.w).min(other.x + other.w) - x;
        let h = (self.y + self.h).min(other.y + other.h) - y;
        // Side by side is not meeting, so neither side may tell of an overlap.
        if w <= 0.0 || h <= 0.0 {
            return Self::new(x, y, 0.0, 0.0);
        }
        Self::new(x, y, w, h)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub face: Face,
    pub size: f32,
    pub color: Color,
    /// Extra space after each glyph, as a share of the size.
    pub tracking: f32,
    /// Width and colour of a rim around the glyphs, for text over the landscape.
    pub outline: Option<(f32, Color)>,
}

impl Style {
    pub const fn new(face: Face, size: f32, color: Color) -> Self {
        Self {
            face,
            size,
            color,
            tracking: 0.0,
            outline: None,
        }
    }

    pub const fn sized(self, size: f32) -> Self {
        Self { size, ..self }
    }

    pub const fn color(self, color: Color) -> Self {
        Self { color, ..self }
    }

    pub const fn outline(self, width: f32, color: Color) -> Self {
        Self {
            outline: Some((width, color)),
            ..self
        }
    }

    pub fn width(&self, text: &str) -> f32 {
        Fonts::get().layout(self.face, text, self.tracking).1 * self.size
    }

    /// `text`, or its beginning with an ellipsis if it is wider than `width`.
    pub fn fit(&self, text: &str, width: f32) -> String {
        if self.width(text) <= width {
            return text.into();
        }
        let mut end = text.len();
        loop {
            let short = format!("{}…", text[..end].trim_end());
            if end == 0 || self.width(&short) <= width {
                return short;
            }
            end = text[..end].char_indices().next_back().map_or(0, |c| c.0);
        }
    }
}

/// Part of a line in one style: its offset, text, and link target if it is a link.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub x: f32,
    pub text: String,
    pub link: Option<String>,
}

/// Break `source` into lines at most `width` wide. Links are written `[label](target)`, and `\n`
/// starts a new line.
pub fn wrap(style: &Style, source: &str, width: f32) -> Vec<Vec<Run>> {
    source
        .split('\n')
        .flat_map(|line| wrap_line(style, line, width))
        .collect()
}

fn wrap_line(style: &Style, source: &str, width: f32) -> Vec<Vec<Run>> {
    // Pieces of text with their link, then words made of such pieces: in "see [the map](x)." the
    // last word is "map" as a link and "." without one.
    let mut pieces: Vec<(&str, Option<&str>)> = Vec::new();
    let mut rest = source;
    while let Some((before, label, target, after)) = next_link(rest) {
        pieces.push((before, None));
        pieces.push((label, Some(target)));
        rest = after;
    }
    pieces.push((rest, None));
    let mut words: Vec<Vec<(&str, Option<&str>)>> = vec![Vec::new()];
    for (text, link) in pieces {
        for (i, part) in text.split(' ').enumerate() {
            if i > 0 {
                words.push(Vec::new());
            }
            if !part.is_empty() {
                words.last_mut().unwrap().push((part, link));
            }
        }
    }

    let space = style.width("n n") - style.width("nn");
    let mut lines: Vec<Vec<Run>> = vec![Vec::new()];
    let mut x = 0.0;
    for word in words.iter().filter(|w| !w.is_empty()) {
        let word_width: f32 = word.iter().map(|(t, _)| style.width(t)).sum();
        let line_is_empty = lines.last().unwrap().is_empty();
        if !line_is_empty && x + space + word_width > width {
            lines.push(Vec::new());
            x = 0.0;
        }
        for (i, &(text, link)) in word.iter().enumerate() {
            let line = lines.last_mut().unwrap();
            let gap = i == 0 && !line.is_empty();
            let link = link.map(str::to_string);
            match line.last_mut() {
                // Join what belongs together, so that links are one target and kerning works.
                Some(run) if run.link == link => {
                    if gap {
                        run.text.push(' ');
                    }
                    run.text.push_str(text);
                    x = run.x + style.width(&run.text);
                }
                _ => {
                    if gap {
                        x += space;
                    }
                    line.push(Run {
                        x,
                        text: text.into(),
                        link,
                    });
                    x += style.width(text);
                }
            }
        }
    }
    lines
}

/// Text before the first link, its label and target, and the text after it.
fn next_link(s: &str) -> Option<(&str, &str, &str, &str)> {
    let middle = s.find("](")?;
    let open = s[..middle].rfind('[')?;
    let close = middle + s[middle..].find(')')?;
    Some((
        &s[..open],
        &s[open + 1..middle],
        &s[middle + 2..close],
        &s[close + 1..],
    ))
}

#[derive(Default)]
pub struct Painter {
    pub(crate) verts: Vec<HudVertex>,
    scale: f32,
    clip: Option<Rect>,
}

impl Painter {
    pub fn start(&mut self, scale: f32) {
        self.verts.clear();
        self.scale = scale;
        self.clip = None;
    }

    /// Cut off everything drawn from now on outside `clip`.
    pub fn clip(&mut self, clip: Option<Rect>) {
        self.clip = clip;
    }

    fn vertex(&mut self, pos: [f32; 2], uv: [f32; 2], params: [f32; 4], color: Color) {
        self.verts.push(HudVertex {
            pos: pos.map(|v| v * self.scale),
            uv,
            params,
            color,
        });
    }

    fn quad(&mut self, r: Rect, uv: Rect, params: [f32; 4], color: Color) {
        let c = self.clip.map_or(r, |clip| r.intersect(clip));
        if c.w <= 0.0 || c.h <= 0.0 {
            return;
        }
        let u = |x: f32| uv.x + uv.w * (x - r.x) / r.w;
        let v = |y: f32| uv.y + uv.h * (y - r.y) / r.h;
        let corner = |x: f32, y: f32| ([x, y], [u(x), v(y)]);
        let (a, b) = (corner(c.x, c.y), corner(c.x + c.w, c.y));
        let (d, e) = (corner(c.x, c.y + c.h), corner(c.x + c.w, c.y + c.h));
        for (pos, uv) in [a, b, e, a, e, d] {
            self.vertex(pos, uv, params, color);
        }
    }

    pub fn rect(&mut self, r: Rect, color: Color) {
        self.quad(r, Rect::default(), [SOLID, 0.0, 0.0, 0.0], color);
    }

    pub fn triangle(&mut self, corners: [[f32; 2]; 3], color: Color) {
        for pos in corners {
            self.vertex(pos, [0.0; 2], [SOLID, 0.0, 0.0, 0.0], color);
        }
    }

    fn rounded_kind(&mut self, kind: f32, r: Rect, radius: f32, color: Color) {
        let s = self.scale;
        let (hw, hh) = (r.w * 0.5 * s, r.h * 0.5 * s);
        // One pixel more, so that the smooth edge has room.
        let p = 1.0 / s;
        let quad = Rect::new(r.x - p, r.y - p, r.w + 2.0 * p, r.h + 2.0 * p);
        let uv = Rect::new(-hw - 1.0, -hh - 1.0, 2.0 * hw + 2.0, 2.0 * hh + 2.0);
        self.quad(
            quad,
            uv,
            [kind, hw, hh, (radius * s).min(hw).min(hh)],
            color,
        );
    }

    pub fn rounded(&mut self, r: Rect, radius: f32, color: Color) {
        self.rounded_kind(BOX, r, radius, color);
    }

    pub fn frame(&mut self, r: Rect, radius: f32, color: Color) {
        self.rounded_kind(FRAME, r, radius, color);
    }

    pub fn dot(&mut self, x: f32, y: f32, radius: f32, color: Color) {
        let r = Rect::new(x - radius, y - radius, radius * 2.0, radius * 2.0);
        self.rounded(r, radius, color);
    }

    /// The minimap picture.
    pub fn minimap(&mut self, r: Rect, shadesmar: bool, color: Color) {
        // One lies above the other. Half a texel of the 768 stays clear of the seam.
        let top = if shadesmar { 0.5 } else { 0.0 };
        self.quad(
            r,
            Rect::new(0.0, top + 0.5 / 768.0, 1.0, 0.5 - 1.0 / 768.0),
            [MAP, 0.0, 0.0, 0.0],
            color,
        );
    }

    /// The picture of `ExplorerHud::picture`.
    pub fn picture(&mut self, r: Rect) {
        let uv = Rect::new(0.0, 0.0, 1.0, 1.0);
        self.quad(r, uv, [PICTURE, 0.0, 0.0, 0.0], [1.0; 4]);
    }

    /// The map layers of `ExplorerHud::overlay`, over all of the picture.
    pub fn overlay(&mut self, screen: Rect) {
        self.quad(screen, Rect::default(), [OVERLAY, 0.0, 0.0, 0.0], [1.0; 4]);
    }

    /// A smooth line through `points`. Not clipped.
    pub fn line(&mut self, points: &[Vec2], width: f32, color: Color) {
        let s = self.scale;
        for pair in points.windows(2) {
            let along = (pair[1] - pair[0]).normalize_or(Vec2::X);
            let across = Vec2::new(-along.y, along.x);
            let (length, half) = (pair[0].distance(pair[1]), width * 0.5);
            // No soft edge at the ends, where the next piece goes on.
            let reach = half + 1.0 / s;
            let corner = |p: Vec2, end: f32, side: f32| {
                let at = p + across * reach * side;
                (at.to_array(), [end * length * 0.5 * s, side * reach * s])
            };
            let (a, b) = (corner(pair[0], -1.0, -1.0), corner(pair[1], 1.0, -1.0));
            let (c, d) = (corner(pair[0], -1.0, 1.0), corner(pair[1], 1.0, 1.0));
            for (pos, uv) in [a, b, d, a, d, c] {
                let params = [BOX, length * s + 9.0, half * s, 0.0];
                self.vertex(pos, uv, params, color);
            }
        }
    }

    /// Draw one line with its baseline at `y`; returns where it ends.
    pub fn text(&mut self, x: f32, y: f32, style: &Style, text: &str) -> f32 {
        let (glyphs, width) = Fonts::get().layout(style.face, text, style.tracking);
        // Whole physical pixels keep the baseline crisp.
        let y = (y * self.scale).round() / self.scale;
        let range = FIELD_RANGE * style.size * self.scale;
        let rim = style.outline.map(|(w, color)| (w * self.scale, color));
        for (grow, color) in rim.into_iter().chain([(0.0, style.color)]) {
            for (pen, g) in &glyphs {
                let quad = Rect::new(
                    x + (pen + g.min.x) * style.size,
                    y + g.min.y * style.size,
                    (g.max.x - g.min.x) * style.size,
                    (g.max.y - g.min.y) * style.size,
                );
                let size = g.uv_max - g.uv_min;
                let uv = Rect::new(g.uv_min.x, g.uv_min.y, size.x, size.y);
                self.quad(quad, uv, [TEXT, range, grow, 0.0], color);
            }
        }
        x + width * style.size
    }

    /// Draw each letter of `text` turned: `letters` are the middles of their baselines and the
    /// directions they are read in. Not clipped.
    pub fn text_along(&mut self, letters: &[(Vec2, Vec2)], style: &Style, text: &str) {
        let (glyphs, _) = Fonts::get().layout(style.face, text, style.tracking);
        let range = FIELD_RANGE * style.size * self.scale;
        let rim = style.outline.map(|(w, color)| (w * self.scale, color));
        for (grow, color) in rim.into_iter().chain([(0.0, style.color)]) {
            for ((_, g), &(middle, along)) in glyphs.iter().zip(letters) {
                let down = Vec2::new(-along.y, along.x);
                let corner = |x: f32, y: f32, u: f32, v: f32| {
                    let p = middle + (along * (x - g.advance * 0.5) + down * y) * style.size;
                    (p.to_array(), [u, v])
                };
                let (a, b) = (g.min, g.max);
                let (s, t) = (g.uv_min, g.uv_max);
                let nw = corner(a.x, a.y, s.x, s.y);
                let ne = corner(b.x, a.y, t.x, s.y);
                let sw = corner(a.x, b.y, s.x, t.y);
                let se = corner(b.x, b.y, t.x, t.y);
                for (pos, uv) in [nw, ne, se, nw, se, sw] {
                    self.vertex(pos, uv, [TEXT, range, grow, 0.0], color);
                }
            }
        }
    }

    pub fn text_right(&mut self, x: f32, y: f32, style: &Style, text: &str) {
        self.text(x - style.width(text), y, style, text);
    }

    pub fn text_centred(&mut self, x: f32, y: f32, style: &Style, text: &str) {
        self.text(x - style.width(text) * 0.5, y, style, text);
    }

    /// Draw wrapped text from its top left corner. Returns the height, and the visible area and
    /// target of every link.
    pub fn paragraph(
        &mut self,
        area: Rect,
        style: &Style,
        link_color: Color,
        source: &str,
    ) -> (f32, Vec<(Rect, String)>) {
        let line_height = style.size * 1.4;
        let lines = wrap(style, source, area.w);
        let mut links = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let top = area.y + i as f32 * line_height;
            let baseline = top + style.size * 1.03;
            for run in line {
                let x = area.x + run.x;
                let Some(target) = &run.link else {
                    self.text(x, baseline, style, &run.text);
                    continue;
                };
                let end = self.text(x, baseline, &style.color(link_color), &run.text);
                let under = Rect::new(x, baseline + 2.0, end - x, 1.0);
                self.rect(under, link_color);
                let hit = Rect::new(x, top, end - x, line_height);
                let hit = self.clip.map_or(hit, |clip| hit.intersect(clip));
                if hit.w > 0.0 && hit.h > 0.0 {
                    links.push((hit, target.clone()));
                }
            }
        }
        (lines.len() as f32 * line_height, links)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLE: Style = Style::new(Face::Ui, 15.0, [1.0; 4]);

    fn plain(lines: &[Vec<Run>]) -> Vec<String> {
        let join = |l: &Vec<Run>| {
            l.iter()
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>()
                .join("|")
        };
        lines.iter().map(join).collect()
    }

    #[test]
    fn text_wraps_within_the_width_and_keeps_links_together() {
        let source = "Read [the interactive map](https://a.example/x), then come back.\n\nEnd";
        let wide = wrap(&STYLE, source, 1e4);
        assert_eq!(
            plain(&wide),
            ["Read|the interactive map|, then come back.", "", "End"]
        );
        let narrow = wrap(&STYLE, source, 75.0);
        assert!(narrow.len() >= 6);
        for run in narrow.iter().flatten() {
            assert!(run.x + STYLE.width(&run.text) <= 75.5, "{run:?}");
            let is_link = "the interactive map".contains(&run.text);
            assert_eq!(run.link.is_some(), is_link, "{run:?}");
        }
    }

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        assert_eq!(STYLE.fit("Kholinar", 200.0), "Kholinar");
        let cut = STYLE.fit("Kholinar, capital of Alethkar", 80.0);
        assert!(cut.ends_with('…') && STYLE.width(&cut) <= 80.0, "{cut}");
        assert_eq!(STYLE.fit("ÉÉ", 0.0), "…");
    }

    #[test]
    fn clipping_keeps_everything_inside() {
        let mut p = Painter::default();
        p.start(2.0);
        let clip = Rect::new(10.0, 10.0, 40.0, 8.0);
        p.clip(Some(clip));
        p.text(0.0, 18.0, &STYLE, "Half hidden");
        let area = Rect::new(0.0, 30.0, 100.0, 50.0);
        let (_, links) = p.paragraph(area, &STYLE, [1.0; 4], "[out of sight](x)");
        assert!(links.is_empty() && !p.verts.is_empty());
        for v in &p.verts {
            assert!((20.0..=100.0).contains(&v.pos[0]) && (20.0..=36.0).contains(&v.pos[1]));
        }
    }
}
