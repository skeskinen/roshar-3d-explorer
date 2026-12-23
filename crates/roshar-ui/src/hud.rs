//! The explorer's interface: location card, compass, buttons, World Atlas drawer, minimap and help.
//!
//! This is layout and hit testing only; `gpu::HudRenderer` draws the result.

use glam::{DVec2, DVec3};
use roshar_pack::{Biome, Ground, WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack};
use roshar_render::{FrameStats, View};

use crate::{
    destinations::{Destination, curated_destinations},
    labels::Labels,
    painter::{Color, Painter, Rect, Style},
    text::Face,
};

const PANEL: Color = [0.012, 0.021, 0.037, 0.85];
const RAISED: Color = [0.045, 0.075, 0.115, 0.72];
const HOVERED: Color = [0.085, 0.150, 0.215, 0.90];
const LINE: Color = [0.45, 0.60, 0.72, 0.22];
const ACTIVE_LINE: Color = [0.85, 0.65, 0.30, 0.85];
const INK: Color = [0.90, 0.92, 0.94, 1.0];
const SOFT: Color = [0.50, 0.58, 0.66, 1.0];
const GOLD: Color = [0.91, 0.70, 0.33, 1.0];
const STORMLIGHT: Color = [0.24, 0.78, 0.95, 1.0];

const BODY: Style = Style::new(Face::Ui, 14.0, INK);
const STRONG: Style = Style::new(Face::UiBold, 14.0, INK);
const SMALL: Style = Style::new(Face::Ui, 13.0, SOFT);
const TITLE: Style = Style::new(Face::Map, 23.0, INK);

const MARGIN: f32 = 14.0;
const RADIUS: f32 = 6.0;
const ROW: f32 = 48.0;

const HELP: &str = "\
Fly with W A S D, up with Space and down with C. Hold Shift to go 4 times as fast, F for 16 times, \
Alt to slow down. The [ and ] keys change the speed for good, Backspace resets it.

Drag to look around. The wheel moves you forward and back; the higher you are, the further it goes.

M opens the World Atlas, with the best places to start. Keys 1 to 0 go straight to the first ten. \
Click anywhere on the small map to travel there.

From high up the view is a map with names; cities with a ring have an Oathgate. \
G switches between the ground and a view from above, H brings a highstorm, F1 hides the interface \
and P prints the camera position.

This is an unofficial fan project, free and non-commercial. The world, its names and its maps \
belong to Brandon Sanderson and Dragonsteel.

To read about the places, visit the [Coppermind](https://coppermind.net) and the 17th Shard's \
[interactive map and timeline](https://roshar.17thshard.com). The source code is \
[on GitHub](https://github.com/skeskinen/roshar-3d-explorer).

Set in Source Sans by Adobe and EB Garamond by Georg Duffner and Octavio Pardo.";

/// Interactive actions returned by HUD clicks.
#[derive(Clone, Debug, PartialEq)]
pub enum HudAction {
    TeleportDestination(usize),
    TeleportWorldXY(DVec2),
    ToggleAtlas,
    ToggleHelp,
    CycleWeather,
    SpeedDown,
    SpeedUp,
    ToggleOrbitGround,
    ToggleHud,
    OpenUrl(String),
}

/// Live telemetry passed into HUD rendering each frame.
pub struct HudSnapshot<'a> {
    pub view: &'a View,
    pub alt_agl: f64,
    pub speed_mps: f64,
    pub speed_dial: f64,
    pub modifier_tag: &'static str,
    pub weather_label: &'static str,
    pub stats: FrameStats,
    /// `None` in still pictures, where a frame rate would mean nothing.
    pub fps: Option<f32>,
    pub cursor_px: Option<(f32, f32)>,
    pub active_dest: Option<usize>,
}

/// A scrolling area: where it is, how far it is scrolled and how much there is to see.
#[derive(Clone, Copy, Debug, Default)]
struct Scroll {
    view: Rect,
    offset: f32,
    content: f32,
}

impl Scroll {
    fn by(&mut self, delta: f32) {
        let most = (self.content - self.view.h).max(0.0);
        self.offset = (self.offset + delta).clamp(0.0, most);
    }

    fn show(&mut self, top: f32, bottom: f32) {
        if top < self.offset {
            self.offset = top;
        } else if bottom > self.offset + self.view.h {
            self.offset = bottom - self.view.h;
        }
    }
}

pub struct ExplorerHud {
    pub visible: bool,
    pub atlas_open: bool,
    pub help_open: bool,
    pub selected_dest: usize,
    pub destinations: Vec<Destination>,
    /// Physical pixels per interface pixel.
    pub scale: f32,

    pub(crate) paint: Painter,
    /// Size of the picture in physical pixels.
    pub(crate) screen: (f32, f32),
    atlas_scroll: Scroll,
    help_scroll: Scroll,
    /// What can be clicked, in drawing order.
    hits: Vec<(Rect, HudAction)>,
    /// Everything the pointer can't reach the landscape through.
    panels: Vec<Rect>,
    minimap_rect: Rect,
    pointer: (f32, f32),
    /// Made from the world when first drawn.
    labels: Option<Labels>,
}

impl Default for ExplorerHud {
    fn default() -> Self {
        Self {
            visible: true,
            atlas_open: false,
            help_open: false,
            selected_dest: 0,
            destinations: curated_destinations(),
            scale: 1.0,
            paint: Painter::default(),
            screen: (1280.0, 720.0),
            atlas_scroll: Scroll::default(),
            help_scroll: Scroll::default(),
            hits: Vec::new(),
            panels: Vec::new(),
            minimap_rect: Rect::default(),
            pointer: (-1e4, -1e4),
            labels: None,
        }
    }
}

impl ExplorerHud {
    fn local(&self, px: f32, py: f32) -> (f32, f32) {
        (px / self.scale, py / self.scale)
    }

    /// True if the pointer, in physical pixels, is over a panel, so that it shouldn't turn or zoom
    /// the camera.
    pub fn wants_pointer(&self, px: f32, py: f32) -> bool {
        let p = self.local(px, py);
        self.panels.iter().any(|r| r.contains(p))
    }

    /// Scroll the panel under the pointer. Returns false if there is nothing to scroll there.
    pub fn scroll(&mut self, px: f32, py: f32, lines: f32) -> bool {
        let p = self.local(px, py);
        for (open, scroll) in [
            (self.help_open, &mut self.help_scroll),
            (self.atlas_open, &mut self.atlas_scroll),
        ] {
            if self.visible && open && scroll.view.contains(p) {
                scroll.by(-lines * 40.0);
                return true;
            }
        }
        false
    }

    pub fn move_selection(&mut self, delta: i32) {
        let len = self.destinations.len() as i32;
        self.selected_dest = (self.selected_dest as i32 + delta).rem_euclid(len) as usize;
        let top = self.selected_dest as f32 * ROW;
        self.atlas_scroll.show(top, top + ROW);
    }

    /// What a left click at `(px, py)`, in physical pixels, does.
    pub fn handle_click(&self, px: f32, py: f32) -> Option<HudAction> {
        let p = self.local(px, py);
        // The topmost panel that contains the pointer hides what lies under it.
        let hit = self.hits.iter().rev().find(|(r, _)| r.contains(p));
        if let Some((_, action)) = hit {
            return Some(action.clone());
        }
        self.map_position(p).map(HudAction::TeleportWorldXY)
    }

    fn map_position(&self, p: (f32, f32)) -> Option<DVec2> {
        let m = self.minimap_rect;
        m.contains(p).then(|| {
            let u = ((p.0 - m.x) / m.w.max(1.0)) as f64;
            let v = ((p.1 - m.y) / m.h.max(1.0)) as f64;
            DVec2::new(u * WORLD_WIDTH_M, (1.0 - v) * WORLD_HEIGHT_M)
        })
    }

    /// Lay out this frame's interface: what `HudRenderer` draws and what clicks can hit.
    pub fn layout(&mut self, world: &WorldPack, width: u32, height: u32, snap: &HudSnapshot<'_>) {
        self.screen = (width.max(1) as f32, height.max(1) as f32);
        self.paint.start(self.scale);
        self.hits.clear();
        self.panels.clear();
        self.minimap_rect = Rect::default();
        self.pointer = snap
            .cursor_px
            .map_or((-1e4, -1e4), |(x, y)| self.local(x, y));
        let (w, h) = self.local(self.screen.0, self.screen.1);

        if !self.visible {
            let r = Rect::new(w - 128.0 - MARGIN, MARGIN, 128.0, 26.0);
            self.paint
                .rounded(r, RADIUS, [PANEL[0], PANEL[1], PANEL[2], 0.45]);
            self.paint
                .text_centred(r.x + r.w * 0.5, r.y + 17.5, &SMALL, "F1 shows controls");
            return;
        }

        self.location_card(world, snap);
        let card_end = MARGIN + 340.0;
        let gap = self.buttons(w, snap) - card_end;
        let compass_w = (gap - 24.0).min(290.0);
        if compass_w >= 180.0 {
            // In the middle of the picture if there is room, else between its neighbours.
            let most = card_end + gap - 12.0 - compass_w;
            let x = ((w - compass_w) * 0.5).min(most).max(card_end + 12.0);
            self.compass(Rect::new(x, MARGIN, compass_w, 34.0), world, snap.view);
        }
        let map = self.minimap(w, h, world, snap.view);
        let hint = "WASD to fly, drag to look, wheel to zoom, M for places, F2 for help";
        let hint_w = SMALL.width(hint) + 24.0;
        if hint_w + MARGIN * 2.0 < map.x {
            let r = Rect::new(MARGIN, h - MARGIN - 26.0, hint_w, 26.0);
            self.panel(r);
            self.paint.text(r.x + 12.0, r.y + 17.5, &SMALL, hint);
        }
        if self.atlas_open {
            self.atlas(h, snap.active_dest);
        }
        if self.help_open {
            self.help(w, h);
        }

        // The names go around the panels, so they come last, but are drawn first.
        let labels = self.labels.get_or_insert_with(|| Labels::new(world));
        let panels = self.paint.verts.len();
        labels.draw(
            &mut self.paint,
            snap.view,
            snap.alt_agl,
            (w, h),
            &self.panels,
            snap.fps.map(|fps| 1.0 / fps.max(1.0)),
        );
        self.paint.verts.rotate_left(panels);
    }

    fn panel(&mut self, r: Rect) {
        self.paint.rounded(r, RADIUS, PANEL);
        self.paint.frame(r, RADIUS, LINE);
        self.panels.push(r);
    }

    fn location_card(&mut self, world: &WorldPack, snap: &HudSnapshot<'_>) {
        let view = snap.view;
        let (nation, biome) = current_nation_biome(world, view.eye.truncate());
        let r = Rect::new(MARGIN, MARGIN, 340.0, 134.0);
        self.panel(r);
        let (x, inner) = (r.x + 14.0, r.w - 28.0);
        let nation = TITLE.fit(&nation, inner);
        self.paint.text(x, r.y + 27.0, &TITLE, &nation);
        let mut place = biome.to_string();
        if let Some((name, distance, bearing)) = nearest_settlement_info(world, view.eye.truncate())
        {
            place += &if distance < 1_800.0 {
                format!(", at {name}")
            } else {
                format!(", {} {bearing} is {name}", format_dist(distance))
            };
        }
        let place = SMALL.fit(&place, inner);
        self.paint.text(x, r.y + 46.0, &SMALL.color(GOLD), &place);

        let altitude = if snap.alt_agl < 100.0 {
            format!("{:.1} m", snap.alt_agl)
        } else {
            format_dist(snap.alt_agl)
        };
        let heading = heading_deg(view.yaw);
        let speed = format!(
            "{}/s  ×{:.2} {}",
            format_dist(snap.speed_mps),
            snap.speed_dial,
            snap.modifier_tag
        );
        let mut detail = format!(
            "level {}, {} of {} tiles",
            snap.stats.max_lod_active, snap.stats.cached_zones, snap.stats.terrain_slots
        );
        if snap.stats.streaming_queued > 0 {
            detail += &format!(", {} loading", snap.stats.streaming_queued);
        }
        if let Some(fps) = snap.fps {
            detail += &format!(", {fps:.0} fps");
        }
        // The absolute position first: with it a cropped screenshot can be taken again.
        let look = format!(
            "{heading:05.1}° {}   pitch {:+.1}°   fov {:.0}°",
            compass_cardinal(heading),
            view.pitch.to_degrees(),
            view.fov.to_degrees()
        );
        let rows = [
            ("Position", coordinate_line(view.eye)),
            ("Height", format!("{altitude}   {speed}")),
            ("Heading", look),
            ("Detail", detail),
        ];
        for (i, (label, value)) in rows.iter().enumerate() {
            let y = r.y + 67.0 + i as f32 * 18.0;
            self.paint.text(x, y, &SMALL, label);
            let ink = if i == 3 { SOFT } else { INK };
            self.paint.text(x + 60.0, y, &SMALL.color(ink), value);
        }
    }

    /// Returns the left edge of the row.
    fn buttons(&mut self, w: f32, snap: &HudSnapshot<'_>) -> f32 {
        let storm = snap.weather_label != "Clear";
        let above = snap.alt_agl > 40_000.0;
        let buttons = [
            ("Help", "F2", HudAction::ToggleHelp, self.help_open),
            ("Hide", "F1", HudAction::ToggleHud, false),
            (
                if above { "Go down" } else { "Go up" },
                "G",
                HudAction::ToggleOrbitGround,
                false,
            ),
            ("Faster", "]", HudAction::SpeedUp, false),
            ("Slower", "[", HudAction::SpeedDown, false),
            (
                short_weather(snap.weather_label),
                "H",
                HudAction::CycleWeather,
                storm,
            ),
            ("Places", "M", HudAction::ToggleAtlas, self.atlas_open),
        ];
        let mut right = w - MARGIN;
        for (label, key, action, active) in buttons {
            let key_w = SMALL.width(key);
            let bw = STRONG.width(label) + key_w + 27.0;
            let r = Rect::new(right - bw, MARGIN, bw, 28.0);
            let hover = r.contains(self.pointer);
            self.paint
                .rounded(r, RADIUS, if hover { HOVERED } else { PANEL });
            let line = if active { ACTIVE_LINE } else { LINE };
            self.paint.frame(r, RADIUS, line);
            self.paint.text(r.x + 10.0, r.y + 19.0, &STRONG, label);
            self.paint
                .text(r.x + r.w - 10.0 - key_w, r.y + 19.0, &SMALL, key);
            self.panels.push(r);
            self.hits.push((r, action));
            right -= bw + 6.0;
        }
        right + 6.0
    }

    fn atlas(&mut self, h: f32, active: Option<usize>) {
        let top = 158.0;
        let r = Rect::new(
            MARGIN,
            top,
            340.0,
            (h - top - 52.0).clamp(ROW * 2.0 + 44.0, 640.0),
        );
        self.panel(r);
        // Whatever the drawer covers is out of reach.
        self.hits.retain(|(hit, _)| hit.intersect(r).w <= 0.0);
        self.paint
            .text(r.x + 14.0, r.y + 25.0, &TITLE.sized(18.0), "Places to go");
        self.atlas_scroll.view = Rect::new(r.x + 6.0, r.y + 36.0, r.w - 12.0, r.h - 42.0);
        self.atlas_scroll.content = self.destinations.len() as f32 * ROW;
        self.atlas_scroll.by(0.0);
        let Scroll { view, offset, .. } = self.atlas_scroll;
        self.paint.clip(Some(view));
        for (i, d) in self.destinations.iter().enumerate() {
            let row = Rect::new(
                view.x,
                view.y + i as f32 * ROW - offset,
                view.w - 10.0,
                ROW - 4.0,
            );
            let hit = row.intersect(view);
            if hit.h <= 0.0 {
                continue;
            }
            let hover = hit.contains(self.pointer);
            self.paint
                .rounded(row, RADIUS, if hover { HOVERED } else { RAISED });
            if i == self.selected_dest || active == Some(i) {
                self.paint.frame(row, RADIUS, ACTIVE_LINE);
            }
            let (x, mut right) = (row.x + 10.0, row.x + row.w - 10.0);
            if let Some(key) = d.hotkey {
                self.paint
                    .text_right(right, row.y + 18.0, &SMALL.color(GOLD), key);
                right -= 14.0;
            }
            let name_end = self.paint.text(x, row.y + 18.0, &STRONG, d.name);
            let region = SMALL.fit(d.region, right - name_end - 10.0);
            self.paint.text_right(right, row.y + 18.0, &SMALL, &region);
            let blurb = SMALL.fit(d.blurb, row.w - 20.0);
            self.paint.text(x, row.y + 36.0, &SMALL, &blurb);
            self.hits.push((hit, HudAction::TeleportDestination(i)));
        }
        self.paint.clip(None);
        self.scroll_bar(self.atlas_scroll);
    }

    fn help(&mut self, w: f32, h: f32) {
        let (pw, ph) = (560.0f32.min(w - 40.0), 520.0f32.min(h - 40.0));
        let r = Rect::new((w - pw) * 0.5, (h - ph) * 0.5, pw, ph);
        self.paint
            .rounded(r, RADIUS, [PANEL[0], PANEL[1], PANEL[2], 0.96]);
        self.paint.frame(r, RADIUS, LINE);
        self.panels.push(r);
        self.hits
            .retain(|(hit, _)| hit.intersect(r).w * hit.intersect(r).h <= 0.0);
        self.minimap_rect =
            if self.minimap_rect.intersect(r).w > 0.0 && self.minimap_rect.intersect(r).h > 0.0 {
                Rect::default()
            } else {
                self.minimap_rect
            };
        self.paint
            .text(r.x + 22.0, r.y + 36.0, &TITLE, "Exploring Roshar");
        let close = Rect::new(r.x + r.w - 82.0, r.y + 15.0, 66.0, 26.0);
        let hover = close.contains(self.pointer);
        self.paint
            .rounded(close, RADIUS, if hover { HOVERED } else { RAISED });
        self.paint
            .text_centred(close.x + close.w * 0.5, close.y + 18.0, &STRONG, "Close");
        self.hits.push((close, HudAction::ToggleHelp));

        let view = Rect::new(r.x + 22.0, r.y + 54.0, r.w - 30.0, r.h - 70.0);
        self.help_scroll.view = view;
        self.help_scroll.by(0.0);
        self.paint.clip(Some(view));
        let area = Rect::new(view.x, view.y - self.help_scroll.offset, view.w - 22.0, 0.0);
        let (height, links) = self
            .paint
            .paragraph(area, &BODY.sized(15.0), STORMLIGHT, HELP);
        self.paint.clip(None);
        self.help_scroll.content = height;
        let links = links.into_iter();
        self.hits
            .extend(links.map(|(hit, url)| (hit, HudAction::OpenUrl(url))));
        self.scroll_bar(self.help_scroll);
    }

    fn scroll_bar(&mut self, s: Scroll) {
        if s.content <= s.view.h + 1.0 {
            return;
        }
        let track = Rect::new(s.view.x + s.view.w - 5.0, s.view.y, 4.0, s.view.h);
        let thumb_h = (track.h * s.view.h / s.content).max(24.0);
        let at = s.offset / (s.content - s.view.h) * (track.h - thumb_h);
        self.paint.rounded(track, 2.0, RAISED);
        let thumb = Rect::new(track.x, track.y + at, track.w, thumb_h);
        self.paint.rounded(thumb, 2.0, SOFT);
    }

    fn minimap(&mut self, w: f32, h: f32, world: &WorldPack, view: &View) -> Rect {
        let mw = (w * 0.24).clamp(240.0, 340.0);
        let mh = mw * (WORLD_HEIGHT_M / WORLD_WIDTH_M) as f32;
        let r = Rect::new(
            w - mw - 12.0 - MARGIN,
            h - mh - 34.0 - MARGIN,
            mw + 12.0,
            mh + 34.0,
        );
        self.panel(r);
        let m = Rect::new(r.x + 6.0, r.y + 6.0, mw, mh);
        self.minimap_rect = m;
        self.paint.minimap(m, [1.0, 1.0, 1.0, 0.96]);
        let place = |p: DVec2| {
            let u = (p.x / WORLD_WIDTH_M).clamp(0.0, 1.0) as f32;
            let v = 1.0 - (p.y / WORLD_HEIGHT_M).clamp(0.0, 1.0) as f32;
            (m.x + u * m.w, m.y + v * m.h)
        };
        for s in &world.settlements {
            let (x, y) = place(s.pos);
            if s.has_oathgate {
                self.paint.dot(x, y, 3.0, PANEL);
                self.paint.dot(x, y, 2.2, GOLD);
            } else {
                self.paint.dot(x, y, 1.4, [0.95, 0.92, 0.85, 0.75]);
            }
        }

        // Where the camera is and which way it looks.
        let (x, y) = place(view.eye.truncate());
        let edge = |turn: f32| {
            let a = view.yaw + turn;
            [x + a.cos() * 20.0, y - a.sin() * 20.0]
        };
        let [r_, g, b, _] = STORMLIGHT;
        self.paint
            .triangle([[x, y], edge(0.42), edge(-0.42)], [r_, g, b, 0.42]);
        self.paint.dot(x, y, 4.0, PANEL);
        self.paint.dot(x, y, 2.8, STORMLIGHT);

        let footer = if let Some(at) = self.map_position(self.pointer) {
            let (nation, _) = current_nation_biome(world, at);
            match nearest_settlement_info(world, at) {
                Some((name, distance, _)) if distance < 160_000.0 => {
                    format!("Go to {name}, {nation}")
                }
                _ => format!("Go to {nation}"),
            }
        } else {
            "Click the map to travel there".into()
        };
        let footer = SMALL.fit(&footer, mw - 8.0);
        self.paint
            .text(r.x + 10.0, m.y + m.h + 18.0, &SMALL.color(INK), &footer);
        r
    }

    fn compass(&mut self, r: Rect, world: &WorldPack, view: &View) {
        self.panel(r);
        let heading = heading_deg(view.yaw);
        let centre = r.x + r.w * 0.5;
        let per_degree = 290.0 / 130.0;
        let reach = r.w * 0.5 / per_degree - 7.0;
        let notch = Rect::new(centre - 1.0, r.y + 2.0, 2.0, 6.0);
        self.paint.rect(notch, STORMLIGHT);
        for i in 0..8 {
            let at = i as f32 * 45.0;
            let off = wrap_deg180(at - heading);
            if off.abs() <= reach {
                let (style, ink) = match i {
                    // Where the highstorms come from.
                    2 => (STRONG, GOLD),
                    0 | 4 | 6 => (STRONG, INK),
                    _ => (SMALL, SOFT),
                };
                let x = centre + off * per_degree;
                self.paint
                    .text_centred(x, r.y + 22.0, &style.color(ink), compass_cardinal(at));
            }
        }
        // Oathgates, fainter with distance.
        for s in world.settlements.iter().filter(|s| s.has_oathgate) {
            let d = s.pos - view.eye.truncate();
            let distance = d.length();
            let off = wrap_deg180(heading_deg(d.y.atan2(d.x) as f32) - heading);
            if (500.0..=900_000.0).contains(&distance) && off.abs() <= reach {
                let alpha = 1.0 - (distance / 900_000.0) as f32 * 0.6;
                let x = centre + off * per_degree;
                let [r_, g, b, _] = GOLD;
                self.paint.dot(x, r.y + r.h - 5.0, 2.2, [r_, g, b, alpha]);
            }
        }
    }
}

pub fn current_nation_biome(world: &WorldPack, xy: DVec2) -> (String, &'static str) {
    if xy.x < 0.0 || xy.x > WORLD_WIDTH_M || xy.y < 0.0 || xy.y > WORLD_HEIGHT_M {
        return ("Endless Ocean".into(), "Open Sea");
    }
    let (g, b, _, _, _) = world.sample_macro_cell(xy);
    if g == Ground::Ocean || b == Biome::Ocean {
        return ("Roshar Ocean".into(), "Open Sea");
    }
    if b == Biome::NightwatcherValley {
        return ("The Valley".into(), "Nightwatcher's Forest");
    }
    if b == Biome::Purelake || g == Ground::PurelakeWater {
        return ("The Purelake".into(), "Shallow Inland Sea");
    }
    let nation = world
        .nations
        .iter()
        .filter(|n| !matches!(n.primary_biome, Biome::Ocean | Biome::Purelake))
        .min_by(|a, b_n| {
            let da = a.center.distance_squared(xy);
            let db = b_n.center.distance_squared(xy);
            da.total_cmp(&db)
        })
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "Roshar".into());

    let bl = match b {
        Biome::Ocean => "Ocean",
        Biome::AlethiHeartland => "Alethi Heartland",
        Biome::ShatteredPlains => "Shattered Plains",
        Biome::StormBarrens => "Storm Barrens",
        Biome::Frostlands => "Frostlands Tundra",
        Biome::VedenHighlands => "Veden Highlands",
        Biome::HorneaterPeaks => "Horneater Calderas",
        Biome::TowerMountains => "Tower Mountains",
        Biome::Purelake => "Purelake",
        Biome::MakabakSteppe => "Makabak Steppe",
        Biome::Shinovar => "Shinovar",
        Biome::MistedMountains => "Misted Mountains",
        Biome::StormCoast => "Storm Coast",
        Biome::ReshiArchipelago => "Reshi Isles",
        Biome::AimianRuins => "Scouring Ruins",
        Biome::NightwatcherValley => "Nightwatcher's Forest",
    };
    (nation, bl)
}

pub fn nearest_settlement_info(
    world: &WorldPack,
    xy: DVec2,
) -> Option<(String, f64, &'static str)> {
    let best = world.settlements.iter().min_by(|a, b| {
        a.pos
            .distance_squared(xy)
            .total_cmp(&b.pos.distance_squared(xy))
    })?;
    let d = best.pos - xy;
    let dist = d.length();
    let bearing_hdg = heading_deg(d.y.atan2(d.x) as f32);
    Some((best.name.clone(), dist, compass_cardinal(bearing_hdg)))
}

/// Convert math yaw (0=East, +CCW) to compass heading degrees (0=North, 90=East, 180=South, 270=West).
pub fn heading_deg(yaw_rad: f32) -> f32 {
    (90.0 - yaw_rad.to_degrees()).rem_euclid(360.0)
}

fn wrap_deg180(mut d: f32) -> f32 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d < -180.0 {
        d += 360.0;
    }
    d
}

fn compass_cardinal(hdg: f32) -> &'static str {
    const NAMES: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let idx = (((hdg + 22.5) / 45.0).floor() as usize) % 8;
    NAMES[idx]
}

fn short_weather(lbl: &str) -> &'static str {
    if lbl.contains("IMPACT") {
        "Highstorm"
    } else if lbl.contains("HIGHSTORM") {
        "Storm near"
    } else {
        "Clear"
    }
}

/// World metres in the order accepted by `roshar-view --eye`. Distinguish
/// absolute elevation from clearance above the terrain on the next line.
fn coordinate_line(p: DVec3) -> String {
    format!("X {:.1}  Y {:.1}  Z {:.1} m", p.x, p.y, p.z)
}

pub fn format_dist(m: f64) -> String {
    if m >= 100_000.0 {
        format!("{:.0} km", m / 1000.0)
    } else if m >= 10_000.0 {
        format!("{:.1} km", m / 1000.0)
    } else if m >= 1_000.0 {
        format!("{:.2} km", m / 1000.0)
    } else {
        format!("{:.0} m", m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_positions_fit_the_hud_in_world_metres() {
        let p = DVec3::new(2_642_870.8, 1_148_973.6, 205.5);
        assert_eq!(coordinate_line(p), "X 2642870.8  Y 1148973.6  Z 205.5 m");
        let extreme = DVec3::new(WORLD_WIDTH_M, WORLD_HEIGHT_M, 5_500_000.0);
        for eye in [p, extreme, -extreme] {
            assert!(SMALL.width(&coordinate_line(eye)) <= 252.0);
        }
    }
}
