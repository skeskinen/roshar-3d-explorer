//! The explorer's interface: location card, compass, buttons, World Atlas drawer, minimap and help.
//!
//! This is layout and hit testing only; `gpu::HudRenderer` draws the result.

mod calendar;
mod filter;
mod thumbs;
mod welcome;

use std::path::PathBuf;

use bytemuck::{Pod, Zeroable};
use glam::{DVec2, DVec3, Vec2, Vec3};
use roshar_pack::{
    Biome, Event, Ground, Layer, LoreEntry, LoreKind, PlaceKind, RosharDate, SIDES, SettlementKind,
    WORLD_HEIGHT_M, WORLD_WIDTH_M, WorldPack,
};
use roshar_render::{FrameStats, View};

pub use self::filter::Filter;
use self::filter::LINE_H;
pub use self::thumbs::{Held, Thumb};
use crate::{
    areas,
    destinations::{Destination, curated_destinations},
    geo,
    hearing::Volume,
    labels::{Camera, Labels, Showing},
    measure::{self, Point, Ruler},
    painter::{Color, Painter, Rect, Style, wrap},
    places::{self, PICTURE_SIZE},
    realm::{self, Realm},
    scene::scene_of_event,
    search::{Found, Index},
    text::Face,
    timeline::{self, Timeline},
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
/// The drawer under the location card, for the atlas or the open entry.
const DRAWER_TOP: f32 = 158.0;
const DRAWER_W: f32 = 340.0;
/// Narrower than this it is a phone held upright.
const SLIM: f32 = 560.0;
/// Without the lines that filters have under it.
const TIMELINE_H: f32 = 96.0;
/// Where those lines begin in what can be dragged.
const LINES_FROM: f32 = TIMELINE_H - 42.0;

const HELP: &str = "\
Fly with W A S D, up with Space and down with C. Hold Shift to go 4 times as fast, F for 16 times, \
Alt to slow down. The [ and ] keys change the speed for good, Backspace resets it.

Drag to look around. The wheel moves you forward and back; the higher you are, the further it goes.

V puts you on your feet where you look, and back into the air. Walk with W A S D or by clicking on the ground, \
run with Shift, jump with Space. Space once more in the air lets you fly: up with Space, down with C, \
and F lets you fall. The wheel moves the camera closer, as far as into your own eyes.

Press F3 to search for a place, person or event; the spelling need not be right. \
M opens the World Atlas, with the best places to start. Keys 1 to 0 go straight to the first ten. \
Click anywhere on the small map to travel there.

From high up the view is a map with names. Click a name to read about the place and to fly there; \
cities with a ring have an Oathgate. L lays the borders of nations, the Silver Kingdoms, the war, the Oathgates or a grid \
of Rosharan degrees over the map.

Press R to measure: every click sets a point on the ground, Backspace takes the last one away and \
Escape ends it.

T opens the timeline. Drag it or turn the wheel over it; click a mark to read about the event and to \
go there. The left and right arrow keys go from event to event, Home and End to the first and last. K, or a \
click on the date, shows the calendar of that year and how to read Rosharan dates. Filter hides the \
events of a book or person, or shows them on a line of their own.

X takes you to Shadesmar and back: what is land here is a sea of glass beads there, and water is \
solid ground. The flames are the souls of the people in this world's towns.

N makes the sound low, switches it off and on again.

G switches between the ground and a view from above, H brings a highstorm and \
then the Everstorm, and F1 hides the interface.

Copy link in a panel copies a link or command that opens the same place or event again. P does the same for \
where you are and what you look at.

This is an unofficial fan project, free and non-commercial. The world and its names belong to Brandon \
Sanderson and Dragonsteel; Isaac Stewart drew its maps.

The dates, chapters and relations of the events, many positions and the shape of the coast come from \
the 17th Shard's [interactive map and timeline](https://roshar.17thshard.com), under the MIT licence. \
The texts are our own. To read more, visit the [Coppermind](https://coppermind.net), to which every \
panel links.

The type is Source Sans by Adobe and EB Garamond by Georg Duffner and Octavio Pardo, under the SIL \
Open Font License. The source code is [on GitHub](https://github.com/skeskinen/roshar-3d-explorer), \
under the MIT licence.";

const HELP_TOUCH: &str = "\
The stick under your left thumb goes where you look, faster the higher you are; Up and Down are at the right. \
Drag the landscape to look around, and spread two fingers to go forward.

Walk puts you on your feet where you look. Tap the ground to go there, or use the stick: as far out as it goes, you run. \
Jump leaps, and once more in the air flies.

Tap Search to find a place, person or event; the spelling need not be right. Places has the best ones to start with. \
The letters in the text below are keys, for those who have them; the buttons and the menu do the same.

";

/// Narrower than this, the compass is left out.
const LEAST_COMPASS: f32 = 180.0;

/// What is laid over the map.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layers {
    /// Only one: they would hide each other.
    pub areas: Option<Layer>,
    pub oathgates: bool,
    pub grid: bool,
}

/// One switch of the layer panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerSwitch {
    Areas(Layer),
    Oathgates,
    Grid,
}

impl Layers {
    fn has(&self, switch: LayerSwitch) -> bool {
        match switch {
            LayerSwitch::Areas(layer) => self.areas == Some(layer),
            LayerSwitch::Oathgates => self.oathgates,
            LayerSwitch::Grid => self.grid,
        }
    }

    pub(crate) fn toggle(&mut self, switch: LayerSwitch) {
        let on = !self.has(switch);
        match switch {
            LayerSwitch::Areas(layer) => self.areas = on.then_some(layer),
            LayerSwitch::Oathgates => self.oathgates = on,
            LayerSwitch::Grid => self.grid = on,
        }
    }
}

/// What lies over the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Calendar,
    Filter,
}

/// What the shader needs to find the ground under a pixel; see `hud.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct Overlay {
    areas: f32,
    grid: f32,
    eye: [f32; 4],
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
}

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
    /// Explore on foot, or end that.
    ToggleWalk,
    /// Sound on, low or off.
    NextVolume,
    ToggleHud,
    /// What the row of buttons has no room for.
    OpenMenu,
    CloseMenu,
    /// The small map, where it does not always show.
    ToggleMap,
    OpenUrl(String),
    /// Open an entry of the lore and show where it is.
    Select(usize),
    /// Go to where the open entry is.
    FlyToEntry,
    /// Back to the entry that was open before.
    BackEntry,
    CloseEntry,
    ToggleSearch,
    ToggleLayers,
    SwitchLayer(LayerSwitch),
    ToggleRuler,
    ToggleRealm,
    UndoPoint,
    ClearPoints,
    ToggleTimeline,
    /// The hand is on the timeline; what it does shows when it moves or lets go.
    HoldTimeline,
    /// To the event so many steps after or before the needle.
    StepTimeline(isize),
    ToggleSheet(Sheet),
    /// Hide or show the events of a tag, by its index.
    ToggleTag(u16),
    /// Give the events of a tag their own line under the timeline, or take it away.
    ToggleLine(u16),
    /// Next and previous keep to that line, or no longer.
    LockLine(u16),
    ShowAllEvents,
    /// Back to the ordinary world.
    EndScene,
    OpenWelcome,
    CloseWelcome,
    TurnPage(isize),
    /// Hide what comes after so many books.
    HideUnread(usize),
    /// The text of an entry, although it may tell too much.
    ShowText,
    /// A command that opens the entry again.
    CopyLink,
    /// A command for the view, and the entry if one is open.
    CopyView,
    /// To the first event of the next year that has any, or of the one before.
    StepYear(i32),
    /// Open the next event of this date, or go to it on the timeline.
    GoToDate(RosharDate),
    /// Open or close the field for a date.
    ToggleDate,
    /// Go to a town that has no entry.
    FlyToTown(usize),
}

/// Live telemetry passed into HUD rendering each frame.
pub struct HudSnapshot<'a> {
    pub view: &'a View,
    pub alt_agl: f64,
    pub speed_mps: f64,
    pub speed_dial: f64,
    pub modifier_tag: &'static str,
    pub weather_label: &'static str,
    pub realm: Realm,
    pub stats: FrameStats,
    /// `None` in still pictures, where a frame rate would mean nothing.
    pub fps: Option<f32>,
    pub cursor_px: Option<(f32, f32)>,
    pub active_dest: Option<usize>,
    /// On foot.
    pub walks: bool,
    /// Off the ground, and flying there.
    pub leaps: bool,
    pub soars: bool,
    pub held: Held,
    pub volume: Volume,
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
    /// Fingers are used, not mouse and keyboard.
    pub touch: bool,
    pub(crate) menu_open: bool,
    pub(crate) map_open: bool,
    /// A phone held upright, for which much is arranged in another way.
    slim: bool,
    /// Where the drawers begin, and their width.
    drawer: (f32, f32),
    /// What is there for thumbs: the middle and the radius.
    thumbs: Vec<(Thumb, Vec2, f32)>,

    pub(crate) paint: Painter,
    /// Size of the picture in physical pixels.
    pub(crate) screen: (f32, f32),
    /// Folder with the pictures of places, if they are to be shown.
    pub pictures: Option<PathBuf>,
    /// What the panel shows, after those that led there. Indices into `WorldPack::lore`.
    trail: Vec<usize>,
    /// Picture of the open entry, for `HudRenderer`.
    pub(crate) picture: Option<PathBuf>,
    pub layers: Layers,
    layers_open: bool,
    /// Points being measured, while the ruler is out.
    pub ruler: Option<Ruler>,
    /// Picture of the last layer with areas, for `HudRenderer`.
    pub(crate) areas: Option<(Layer, Vec<u8>)>,
    pub(crate) overlay: Overlay,
    /// Made from the world when first opened.
    pub(crate) timeline: Option<Timeline>,
    timeline_open: bool,
    sheet: Option<Sheet>,
    pub filter: Filter,
    /// Page of the welcome, while it is open.
    welcome: Option<usize>,
    /// Whether the text of the open entry was asked for in spite of spoilers.
    text_shown: bool,
    /// A word on what was just done, and for how many seconds it still shows.
    notice: Option<(String, f64)>,
    /// Seconds since the interface was hidden.
    hidden_for: f64,
    /// Where the marks of the timeline are, and what is typed as a date to go to.
    track: Rect,
    date: Option<String>,
    /// What is typed into the search, while it is open.
    query: Option<String>,
    results: Vec<Found>,
    selected_result: usize,
    /// Made from the world when first used.
    index: Option<Index>,
    entry_scroll: Scroll,
    atlas_scroll: Scroll,
    help_scroll: Scroll,
    /// What can be clicked, in drawing order.
    hits: Vec<(Rect, HudAction)>,
    /// Everything the pointer can't reach the landscape through.
    panels: Vec<Rect>,
    pub(crate) minimap_rect: Rect,
    pointer: (f32, f32),
    /// Made from the world when first drawn: of the physical world, and of Shadesmar.
    labels: [Option<Labels>; 2],
    realm: Realm,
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
            touch: false,
            menu_open: false,
            map_open: false,
            slim: false,
            drawer: (DRAWER_TOP, DRAWER_W),
            thumbs: Vec::new(),
            paint: Painter::default(),
            screen: (1280.0, 720.0),
            pictures: Some("world/pictures".into()),
            trail: Vec::new(),
            picture: None,
            layers: Layers::default(),
            layers_open: false,
            ruler: None,
            areas: None,
            overlay: Overlay::default(),
            timeline: None,
            timeline_open: false,
            sheet: None,
            filter: Filter::default(),
            welcome: None,
            text_shown: false,
            notice: None,
            hidden_for: 0.0,
            track: Rect::default(),
            date: None,
            query: None,
            results: Vec::new(),
            selected_result: 0,
            index: None,
            entry_scroll: Scroll::default(),
            atlas_scroll: Scroll::default(),
            help_scroll: Scroll::default(),
            hits: Vec::new(),
            panels: Vec::new(),
            minimap_rect: Rect::default(),
            pointer: (-1e4, -1e4),
            labels: [None, None],
            realm: Realm::default(),
        }
    }
}

impl ExplorerHud {
    fn local(&self, px: f32, py: f32) -> (f32, f32) {
        (px / self.scale, py / self.scale)
    }

    /// Fingers tap, a mouse clicks.
    fn words(&self, text: &str) -> String {
        if self.touch {
            text.replace("Click", "Tap").replace("click", "tap")
        } else {
            text.to_string()
        }
    }

    /// How far a hand may move, in physical pixels, and still click.
    pub(crate) fn shake(&self) -> f32 {
        self.scale * if self.touch { 10.0 } else { 4.0 }
    }

    /// What is typed at the moment, if anything is to be typed.
    pub fn typing(&self) -> Option<&str> {
        let date = self.date.as_deref().filter(|_| self.is_dating());
        self.query.as_deref().filter(|_| self.visible).or(date)
    }

    /// True if the pointer, in physical pixels, is over a panel, so that it shouldn't turn or zoom
    /// the camera.
    pub fn wants_pointer(&self, px: f32, py: f32) -> bool {
        let p = self.local(px, py);
        self.on_panel(p)
    }

    fn on_panel(&self, p: (f32, f32)) -> bool {
        self.panels.iter().any(|r| r.contains(p))
    }

    /// Scroll the panel under the pointer. Returns false if there is nothing to scroll there.
    pub fn scroll(&mut self, px: f32, py: f32, lines: f32) -> bool {
        let p = self.local(px, py);
        if self.visible
            && !self.help_open
            && self.track.contains(p)
            && let Some(line) = &mut self.timeline
        {
            line.scroll(-lines * 90.0);
            return true;
        }
        for (open, scroll) in [
            (self.help_open, &mut self.help_scroll),
            (self.atlas_open, &mut self.atlas_scroll),
            (!self.trail.is_empty(), &mut self.entry_scroll),
        ] {
            if self.visible && open && scroll.view.contains(p) {
                scroll.by(-lines * 40.0);
                return true;
            }
        }
        false
    }

    /// The open entry of the lore.
    pub fn entry(&self) -> Option<usize> {
        self.trail.last().copied()
    }

    /// The entry whose name on the map is at `(px, py)`, in physical pixels.
    pub fn label_at(&self, px: f32, py: f32) -> Option<usize> {
        let labels = self.names().filter(|_| self.visible)?;
        labels.at(self.local(px, py))
    }

    fn names(&self) -> Option<&Labels> {
        self.labels[self.realm.is_there() as usize].as_ref()
    }

    /// The shares of the picture that panels cover at the left and below while an entry is open.
    pub fn covered(&self) -> (f32, f32) {
        let w = self.screen.0 / self.scale;
        // Drawers of a slim screen leave its upper half free, but for the buttons.
        if w < SLIM {
            (0.0, 0.38)
        } else {
            ((MARGIN + DRAWER_W) / w, 0.0)
        }
    }

    pub(crate) fn open_entry(&mut self, world: &WorldPack, entry: usize) {
        self.atlas_open = false;
        self.query = None;
        if let Some(line) = &mut self.timeline {
            line.go_to_event(entry);
        }
        if self.entry() != Some(entry) {
            self.trail.push(entry);
        }
        self.show_entry(world);
    }

    pub(crate) fn toggle_ruler(&mut self) {
        self.ruler = match self.ruler {
            Some(_) => None,
            None => Some(Ruler::default()),
        };
        self.layers_open = false;
    }

    /// The direction of the view through a pixel.
    pub(crate) fn ray(&self, view: &View, at: (f32, f32)) -> glam::DVec3 {
        let (p, (w, h)) = (
            self.local(at.0, at.1),
            self.local(self.screen.0, self.screen.1),
        );
        Camera::new(view, w, h).ray(Vec2::new(p.0, p.1))
    }

    /// Where on the ground a point of the picture is, in physical pixels. Towns catch it.
    pub(crate) fn ground_at(
        &self,
        world: &WorldPack,
        view: &View,
        at: (f32, f32),
    ) -> Option<Point> {
        let p = self.local(at.0, at.1);
        if let Some((pos, name)) = self.names().and_then(|l| l.town_at(p)) {
            let name = Some(name.to_string());
            return Some(Point { pos, name });
        }
        let (w, h) = self.local(self.screen.0, self.screen.1);
        let pos = measure::pick(
            world,
            self.realm,
            &Camera::new(view, w, h),
            Vec2::new(p.0, p.1),
        )?;
        Some(Point { pos, name: None })
    }

    pub fn timeline_open(&self) -> bool {
        self.timeline_open
    }

    pub(crate) fn toggle_timeline(&mut self, world: &WorldPack) {
        self.timeline_open = !self.timeline_open;
        self.sheet = None;
        self.date = None;
        if self.timeline.is_none() {
            // Where the story of the books begins; the rest is a long way to the left.
            let mut line = Timeline::new(world);
            if let Some(start) = world.lore.find("events/gavilars-assassination") {
                line.go_to_event(start);
            }
            line.advance(f64::INFINITY);
            self.timeline = Some(line);
            self.apply_filter();
        }
        if let Some((line, entry)) = self.timeline.as_mut().zip(self.trail.last()) {
            line.go_to_event(*entry);
        }
    }

    /// The sheet over the timeline.
    pub fn sheet_open(&self) -> Option<Sheet> {
        self.sheet.filter(|_| self.timeline_open)
    }

    /// Sheets go with the timeline, which shows where their dates and events are.
    pub(crate) fn toggle_sheet(&mut self, world: &WorldPack, sheet: Sheet) {
        let open = self.sheet_open() != Some(sheet);
        if !self.timeline_open {
            self.toggle_timeline(world);
        }
        self.sheet = open.then_some(sheet);
    }

    /// Left edge and width of a sheet: between an open entry and the small map if there is room.
    fn sheet_place(&self, w: f32) -> (f32, f32) {
        let from = match self.entry() {
            Some(_) if !self.slim => MARGIN + DRAWER_W + 8.0,
            _ => MARGIN,
        };
        let to = match self.minimap_rect.x {
            x if x > 0.0 => x - 14.0,
            _ => w - MARGIN,
        };
        let width = (to - from).clamp(560.0, 640.0).min(w - 2.0 * MARGIN);
        let x = ((w - width) * 0.5).min(to - width).max(from);
        (x.min(w - MARGIN - width), width)
    }

    /// An empty sheet that ends at `floor`.
    fn sheet(&mut self, (w, floor): (f32, f32), height: f32) -> Rect {
        let (x, width) = self.sheet_place(w);
        let r = Rect::new(x, (floor - height).max(MARGIN), width, height);
        self.cover(r);
        r
    }

    /// A panel over others: what lies under it is out of reach.
    fn cover(&mut self, r: Rect) {
        self.paint
            .rounded(r, RADIUS, [PANEL[0], PANEL[1], PANEL[2], 0.99]);
        self.paint.frame(r, RADIUS, LINE);
        self.panels.push(r);
        let meets = |other: Rect| {
            let both = other.intersect(r);
            both.w * both.h > 0.0
        };
        self.hits.retain(|(hit, _)| !meets(*hit));
        if meets(self.minimap_rect) {
            self.minimap_rect = Rect::default();
        }
    }

    fn timeline_height(&self) -> f32 {
        TIMELINE_H + self.filter.lines.len() as f32 * LINE_H + if self.slim { 28.0 } else { 0.0 }
    }

    /// Of the event under the needle, or of what is there.
    fn date_of(&self, world: &WorldPack, line: &Timeline) -> RosharDate {
        let event = (line.current()).and_then(|i| world.lore.entries[i].event());
        event.map_or_else(|| line.date_here(), |e| e.date)
    }

    pub(crate) fn step_year(&mut self, world: &WorldPack, by: i32) {
        let Some(line) = &self.timeline else {
            return;
        };
        let now = self.date_of(world, line).year;
        let years = line
            .marks
            .iter()
            .filter_map(|m| world.lore.entries[m.entry].event());
        let years = years.map(|e| e.date.year);
        let year = if by > 0 {
            years.filter(|&y| y > now).min()
        } else {
            years.filter(|&y| y < now).max()
        };
        if let Some((year, line)) = year.zip(self.timeline.as_mut()) {
            line.go_to_date(RosharDate {
                year,
                ..RosharDate::default()
            });
        }
    }

    pub(crate) fn toggle_date(&mut self) {
        self.date = match self.date {
            None => Some(String::new()),
            Some(_) => None,
        };
        self.query = None;
    }

    /// Change the date to go to; `None` deletes its last digit.
    pub(crate) fn edit_date(&mut self, typed: Option<&str>) {
        let Some(date) = &mut self.date else {
            return;
        };
        match typed {
            Some(text) => {
                let known = |c: &char| c.is_ascii_digit() || "-.".contains(*c);
                date.extend(text.chars().filter(known));
                date.truncate(12);
            }
            None => drop(date.pop()),
        }
    }

    /// Go to the date typed in, if it is one.
    pub(crate) fn go_to_date(&mut self) {
        let date = self.date.as_deref().and_then(timeline::parse_date);
        if let Some((date, line)) = date.zip(self.timeline.as_mut()) {
            line.go_to_date(date);
            self.date = None;
        }
    }

    /// Let go of the timeline where the pointer took it: opens the event there, or goes there.
    pub(crate) fn pick_event(&mut self, px: f32, py: f32) -> Option<usize> {
        let p = self.local(px, py);
        let event = self.mark_at(p);
        if event.is_none()
            && let Some(line) = &mut self.timeline
        {
            line.go_to(line.at + p.0 - (self.track.x + self.track.w * 0.5));
        }
        event
    }

    /// The event whose mark on the timeline is at `p`.
    fn mark_at(&self, p: (f32, f32)) -> Option<usize> {
        let line = (self.timeline.as_ref()).filter(|_| self.track.contains(p))?;
        let at = line.at + p.0 - (self.track.x + self.track.w * 0.5);
        // On the line of a filter, only what is on it.
        let row = (p.1 - self.track.y - LINES_FROM) / LINE_H;
        let tag = (row >= 0.0)
            .then(|| self.filter.lines.get(row as usize))
            .flatten();
        let shown = |m: &timeline::Mark| tag.is_none_or(|t| m.tags.contains(t));
        let away = |m: &&timeline::Mark| (m.at - at).abs();
        let marks = line.marks.iter().filter(|m| !m.hidden && shown(m));
        let near = marks.min_by(|a, b| away(a).total_cmp(&away(b)))?;
        (away(&near) < 9.0).then_some(near.entry)
    }

    pub(crate) fn toggle_layers(&mut self) {
        self.layers_open = !self.layers_open;
    }

    /// True while what is typed goes into the search.
    pub fn is_searching(&self) -> bool {
        self.visible && self.query.is_some()
    }

    /// True while what is typed is a date to go to.
    pub fn is_dating(&self) -> bool {
        self.visible && self.timeline_open && self.date.is_some()
    }

    pub(crate) fn toggle_search(&mut self) {
        self.query = match self.query {
            None => Some(String::new()),
            Some(_) => None,
        };
        self.date = None;
        self.atlas_open = false;
        self.results.clear();
        self.selected_result = 0;
    }

    /// What is typed next stands alone.
    pub(crate) fn clear_typed(&mut self) {
        for text in [&mut self.query, &mut self.date].into_iter().flatten() {
            text.clear();
        }
    }

    /// Change what is searched for; `None` deletes the last letter.
    pub(crate) fn edit_query(&mut self, world: &WorldPack, typed: Option<&str>) {
        let Some(query) = &mut self.query else {
            return;
        };
        match typed {
            Some(text) => query.extend(text.chars().filter(|c| !c.is_control()).take(40)),
            None => drop(query.pop()),
        }
        if query.chars().count() > 40 {
            *query = query.chars().take(40).collect();
        }
        let index = self.index.get_or_insert_with(|| Index::new(world));
        let filter = &self.filter;
        let shown = |found: &Found| match *found {
            Found::Entry(i) => {
                let event = world.lore.entries[i].event();
                event.is_none_or(|e| !filter.hides(&e.tags))
            }
            Found::Town(_) => true,
        };
        self.results = index.find(query, 9, shown);
        self.selected_result = 0;
    }

    pub(crate) fn move_result(&mut self, delta: isize) {
        let last = self.results.len().saturating_sub(1);
        self.selected_result = self.selected_result.saturating_add_signed(delta).min(last);
    }

    pub(crate) fn chosen_result(&self) -> Option<HudAction> {
        self.results.get(self.selected_result).map(open_found)
    }

    pub(crate) fn show_text(&mut self) {
        self.text_shown = true;
    }

    pub(crate) fn notify(&mut self, text: &str) {
        self.notice = Some((text.into(), 2.5));
    }

    /// Let the last notice go in time.
    pub(crate) fn pass_time(&mut self, dt: f64) {
        self.notice = (self.notice.take())
            .map(|(text, left)| (text, left - dt))
            .filter(|n| n.1 > 0.0);
        self.hidden_for = if self.visible {
            0.0
        } else {
            self.hidden_for + dt
        };
    }

    pub(crate) fn back_entry(&mut self, world: &WorldPack) {
        self.trail.pop();
        self.show_entry(world);
    }

    pub(crate) fn close_entry(&mut self) {
        self.trail.clear();
    }

    fn show_entry(&mut self, world: &WorldPack) {
        self.entry_scroll.offset = 0.0;
        self.text_shown = false;
        self.picture = self.entry().and_then(|i| {
            let name = places::picture(world, &world.lore.entries[i])?;
            let path = self.pictures.as_ref()?.join(name + ".jpg");
            path.exists().then_some(path)
        });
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

    /// Where a click does this, in physical pixels.
    #[cfg(test)]
    pub(crate) fn place_of(&self, action: &HudAction) -> Option<(f32, f32)> {
        let r = self.hits.iter().rev().find(|(_, a)| a == action)?.0;
        let middle = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        Some((middle.0 * self.scale, middle.1 * self.scale))
    }

    #[cfg(test)]
    pub(crate) fn thumbs(&self) -> &[(Thumb, Vec2, f32)] {
        &self.thumbs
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
        self.track = Rect::default();
        self.thumbs.clear();
        self.realm = snap.realm;
        self.pointer = snap
            .cursor_px
            .map_or((-1e4, -1e4), |(x, y)| self.local(x, y));
        let (w, h) = self.local(self.screen.0, self.screen.1);

        self.slim = w < SLIM;
        self.drawer = if self.slim {
            (MARGIN + 36.0 + 60.0, w - 2.0 * MARGIN)
        } else {
            (DRAWER_TOP, DRAWER_W)
        };

        if !self.visible {
            // How to get it back, and then nothing but the world.
            if self.hidden_for < 4.0 && !self.touch {
                let r = Rect::new(w - 128.0 - MARGIN, MARGIN, 128.0, 26.0);
                self.paint
                    .rounded(r, RADIUS, [PANEL[0], PANEL[1], PANEL[2], 0.45]);
                self.paint
                    .text_centred(r.x + r.w * 0.5, r.y + 17.5, &SMALL, "F1 shows controls");
            }
            // Fingers have no F1.
            if self.touch {
                let r = Rect::new(w - 60.0 - MARGIN, MARGIN, 60.0, 28.0);
                self.panels.push(r);
                self.paint
                    .rounded(r, RADIUS, [PANEL[0], PANEL[1], PANEL[2], 0.35]);
                self.paint
                    .text_centred(r.x + r.w * 0.5, r.y + 19.0, &SMALL, "Show");
                self.hits.push((r, HudAction::ToggleHud));
            }
            return;
        }

        self.location_card(w, world, snap);
        let banner = self.scene_banner(w, world);
        if banner && self.slim {
            self.drawer.0 += 42.0;
        }
        let card_end = MARGIN + 340.0;
        let gap = self.buttons(w, snap) - card_end;
        let compass_w = (gap - 24.0).min(290.0);
        if compass_w >= LEAST_COMPASS {
            // In the middle of the picture if there is room, else between its neighbours.
            let most = card_end + gap - 12.0 - compass_w;
            let x = ((w - compass_w) * 0.5).min(most).max(card_end + 12.0);
            self.compass(Rect::new(x, MARGIN, compass_w, 34.0), world, snap.view);
        }
        // Beside the small map if there is room, else under it.
        let beside = w - minimap_width(w) - 12.0 - 2.0 * MARGIN - 8.0;
        let under = beside < 600.0;
        let line = Rect::new(
            MARGIN,
            h - MARGIN - self.timeline_height(),
            if under { w - 2.0 * MARGIN } else { beside },
            self.timeline_height(),
        );
        let raised = self.timeline_open && under;
        let under_map = if raised { line.y + 6.0 } else { h };
        let map = if self.slim && !self.map_open {
            Rect::new(w - MARGIN, under_map - MARGIN, 0.0, 0.0)
        } else {
            self.minimap(w, under_map, world, snap)
        };
        // Down to where the drawers may reach.
        let floor = if self.timeline_open {
            line.y - 8.0
        } else {
            h - 52.0
        };
        let hint = if snap.soars {
            "WASD or a click to fly, Shift for fast, Space up, C down, F to drop, V to leave"
        } else if snap.walks {
            "WASD or a click to walk, Shift to run, Space to jump and again to fly, V to leave"
        } else {
            "WASD to fly, V to walk, drag to look, wheel to zoom, M for places, F2 for help"
        };
        let hint_w = SMALL.width(hint) + 24.0;
        if self.timeline_open {
            self.timeline_bar(line, world);
        } else if hint_w + MARGIN * 2.0 < map.x && !self.touch {
            let r = Rect::new(MARGIN, h - MARGIN - 26.0, hint_w, 26.0);
            self.panel(r);
            self.paint.text(r.x + 12.0, r.y + 17.5, &SMALL, hint);
        }
        let drawn = self.query.is_some() || self.atlas_open || self.entry().is_some();
        let covered =
            drawn || self.help_open || self.welcome.is_some() || self.sheet_open().is_some();
        if self.touch && !covered {
            let (right, bottom) = match (self.slim, self.map_open) {
                (true, true) => (w - MARGIN, map.y - 10.0),
                (true, _) => (w - MARGIN, under_map - MARGIN),
                _ => (
                    map.x - 12.0,
                    if self.timeline_open {
                        line.y - 10.0
                    } else {
                        h - MARGIN
                    },
                ),
            };
            self.thumb_controls(right, bottom, snap);
        }
        if self.query.is_some() {
            self.search_panel(world);
        } else if self.atlas_open {
            self.atlas(floor, snap.active_dest);
        } else if let Some(entry) = self.entry() {
            self.entry_panel(floor, world, entry);
        }
        // Clicks on panels set no points.
        let hinted = self.mark_at(self.pointer);
        let pointed = (snap.cursor_px)
            .filter(|&(x, y)| self.ruler.is_some() && !self.on_panel(self.local(x, y)))
            .and_then(|at| self.ground_at(world, snap.view, at));
        if self.layers_open {
            self.layer_panel(w, world);
        } else if let Some(ruler) = self.ruler.take() {
            // Hundredths of a degree are streets apart, so more of them near the ground.
            let digits = if snap.alt_agl > 20_000.0 { 2 } else { 4 };
            self.ruler_panel(w, map.y, &ruler, pointed.as_ref(), digits);
            self.ruler = Some(ruler);
        }
        match self.sheet_open() {
            Some(Sheet::Calendar) => self.calendar((w, floor), world),
            Some(Sheet::Filter) => self.filter_sheet(w, world),
            None => {}
        }
        if self.help_open {
            self.help(w, h);
        }
        if self.menu_open {
            self.menu(w, snap);
        }

        self.welcome_page(w, h, world);
        if let Some((text, _)) = &self.notice {
            let text = STRONG.fit(text, w - 60.0);
            let width = STRONG.width(&text) + 28.0;
            let y = match (self.slim, banner) {
                (true, _) => self.drawer.0,
                (_, true) => MARGIN + 88.0,
                _ => MARGIN + 44.0,
            };
            let r = Rect::new((w - width) * 0.5, y, width, 32.0);
            self.cover(r);
            self.paint
                .text_centred(r.x + width * 0.5, r.y + 21.0, &STRONG.color(GOLD), &text);
        }

        // The names go around the panels, so they come last, but are drawn first.
        let (there, spoils) = (self.realm.is_there(), self.hides_books(world));
        let labels = self.labels[there as usize].get_or_insert_with(|| Labels::new(world, there));
        // The kingdoms and the war are of the physical world.
        let areas = self.layers.areas.filter(|_| !there);
        // The war is told in the last book.
        let areas = areas.filter(|&layer| layer != Layer::Control || !spoils);
        let panels = self.paint.verts.len();
        let shown = map_strength(snap.alt_agl);
        if shown > 0.0 && (areas.is_some() || self.layers.grid) {
            if let Some(layer) = areas
                && self.areas.as_ref().is_none_or(|a| a.0 != layer)
            {
                self.areas = Some((layer, areas::picture(world, layer)));
            }
            self.overlay = overlay(
                snap.view,
                &Layers {
                    areas,
                    ..self.layers
                },
                shown,
            );
            self.paint.overlay(Rect::new(0.0, 0.0, w, h));
        }
        let mut taken = self.panels.clone();
        if let Some(ruler) = &self.ruler {
            let camera = Camera::new(snap.view, w, h);
            let covered = ruler.draw(
                &mut self.paint,
                &camera,
                (world, self.realm),
                pointed.as_ref(),
                &STRONG,
            );
            taken.extend(covered);
        }
        labels.draw(
            &mut self.paint,
            snap.view,
            snap.alt_agl,
            (w, h),
            &taken,
            Showing {
                dt: snap.fps.map(|fps| 1.0 / fps.max(1.0)),
                selected: self.trail.last().copied(),
                hinted,
                pointer: self.ruler.is_none().then_some(self.pointer),
                layer: areas,
                links: self.layers.oathgates,
            },
        );
        self.paint.verts.rotate_left(panels);
    }

    fn panel(&mut self, r: Rect) {
        self.paint.rounded(r, RADIUS, PANEL);
        self.paint.frame(r, RADIUS, LINE);
        self.panels.push(r);
    }

    /// Tells which scene is on. Returns whether one is.
    fn scene_banner(&mut self, w: f32, world: &WorldPack) -> bool {
        let entry = (world.active_scene()).and_then(|s| world.lore.find(&s.event));
        let Some(entry) = entry.map(|i| &world.lore.entries[i]) else {
            return false;
        };
        let date = entry.event().map(date_text).unwrap_or_default();
        let left = if self.slim { MARGIN } else { MARGIN + 352.0 };
        let right = w - MARGIN;
        let name = STRONG.fit(&entry.name, (right - left - 260.0).max(80.0));
        let widths = [STRONG.width(&name), SMALL.width(&date), 112.0];
        let width = widths.iter().sum::<f32>() + 14.0 + 12.0 + 14.0 + 5.0;
        // In the middle if the card at the left leaves room for it.
        let x = ((w - width) * 0.5).max(left).min(right - width);
        let y = if self.slim {
            self.drawer.0
        } else {
            MARGIN + 44.0
        };
        let r = Rect::new(x, y, width, 36.0);
        self.panel(r);
        self.paint.frame(r, RADIUS, GOLD);
        let y = r.y + 23.0;
        self.paint.text(r.x + 14.0, y, &STRONG.color(GOLD), &name);
        self.paint.text(r.x + 26.0 + widths[0], y, &SMALL, &date);
        let back = Rect::new(r.x + r.w - 117.0, r.y + 5.0, 112.0, 26.0);
        self.button(back, "Back to normal", HudAction::EndScene);
        true
    }

    fn location_card(&mut self, w: f32, world: &WorldPack, snap: &HudSnapshot<'_>) {
        let view = snap.view;
        let there = self.realm.is_there();
        let (nation, mut place) = realm::location(world, view.eye.truncate(), there);
        let r = if self.slim {
            Rect::new(MARGIN, MARGIN + 36.0, w - 2.0 * MARGIN, 54.0)
        } else {
            Rect::new(MARGIN, MARGIN, DRAWER_W, 134.0)
        };
        self.panel(r);
        let (x, inner) = (r.x + 14.0, r.w - 28.0);
        let nation = TITLE.fit(&nation, inner);
        self.paint.text(x, r.y + 27.0, &TITLE, &nation);
        let near = realm::nearest_place(world, view.eye.truncate(), there);
        if let Some((name, distance, bearing)) = near {
            place += &if distance < 1_800.0 {
                format!(", at {name}")
            } else {
                format!(", {} {bearing} is {name}", format_dist(distance))
            };
        }
        let place = SMALL.fit(&place, inner);
        self.paint.text(x, r.y + 46.0, &SMALL.color(GOLD), &place);
        if self.slim {
            return;
        }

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
            ("Walk", "V", HudAction::ToggleWalk, snap.walks),
            ("Faster", "]", HudAction::SpeedUp, false),
            ("Slower", "[", HudAction::SpeedDown, false),
            (
                short_weather(snap.weather_label),
                "H",
                HudAction::CycleWeather,
                storm,
            ),
            (
                "Shadesmar",
                "X",
                HudAction::ToggleRealm,
                self.realm.shadesmar,
            ),
            ("Places", "M", HudAction::ToggleAtlas, self.atlas_open),
            (
                "Timeline",
                "T",
                HudAction::ToggleTimeline,
                self.timeline_open,
            ),
            ("Layers", "L", HudAction::ToggleLayers, self.layers_open),
            (
                "Search",
                "F3",
                HudAction::ToggleSearch,
                self.query.is_some(),
            ),
        ];
        let key_width = |key: &str| SMALL.width(key) + 7.0;
        let width = |label: &str| STRONG.width(label) + 20.0;
        let room = w - 2.0 * MARGIN - DRAWER_W;
        // No storm reaches Shadesmar.
        let calm = self.realm.shadesmar;
        let buttons = (buttons.into_iter())
            .filter(|b| !(calm && b.2 == HudAction::CycleWeather))
            .collect::<Vec<_>>();
        // Where there is no room, some are left to the keys, the rest go without theirs, and then most
        // are in a menu.
        let is_speed = |a: &HudAction| matches!(a, HudAction::SpeedUp | HudAction::SpeedDown);
        let all = |left_out: &dyn Fn(&HudAction) -> bool, keys: bool| -> f32 {
            (buttons.iter().filter(|b| !left_out(&b.2)))
                .map(|b| width(b.0) + if keys { key_width(b.1) } else { 0.0 } + 6.0)
                .sum()
        };
        let narrow = all(&|_| false, true) > room - LEAST_COMPASS - 24.0;
        let keys = (!narrow || all(&is_speed, true) <= room) && !self.touch;
        let tiny = !keys && all(&is_speed, false) > room || self.slim;
        if tiny {
            return self.few_buttons(w, snap);
        }
        let mut right = w - MARGIN;
        for (label, key, action, active) in buttons {
            if narrow && is_speed(&action) {
                continue;
            }
            let bw = width(label) + if keys { key_width(key) } else { 0.0 };
            let r = Rect::new(right - bw, MARGIN, bw, 28.0);
            let hover = r.contains(self.pointer);
            self.paint
                .rounded(r, RADIUS, if hover { HOVERED } else { PANEL });
            let line = if active { ACTIVE_LINE } else { LINE };
            self.paint.frame(r, RADIUS, line);
            self.paint.text(r.x + 10.0, r.y + 19.0, &STRONG, label);
            if keys {
                let x = r.x + r.w - 10.0 - SMALL.width(key);
                self.paint.text(x, r.y + 19.0, &SMALL, key);
            }
            self.panels.push(r);
            self.hits.push((r, action));
            right -= bw + 6.0;
        }
        right + 6.0
    }

    /// The buttons that are needed most, and one for the others. Returns the left edge of the row.
    fn few_buttons(&mut self, w: f32, snap: &HudSnapshot<'_>) -> f32 {
        let mut right = w - MARGIN;
        for (label, action, active) in [
            ("Menu", HudAction::OpenMenu, self.menu_open),
            ("Walk", HudAction::ToggleWalk, snap.walks),
            ("Timeline", HudAction::ToggleTimeline, self.timeline_open),
            ("Places", HudAction::ToggleAtlas, self.atlas_open),
            ("Search", HudAction::ToggleSearch, self.query.is_some()),
        ] {
            let bw = STRONG.width(label) + 20.0;
            let r = Rect::new(right - bw, MARGIN, bw, 28.0);
            let hover = r.contains(self.pointer);
            (self.paint).rounded(r, RADIUS, if hover { HOVERED } else { PANEL });
            (self.paint).frame(r, RADIUS, if active { ACTIVE_LINE } else { LINE });
            self.paint.text(r.x + 10.0, r.y + 19.0, &STRONG, label);
            self.panels.push(r);
            self.hits.push((r, action));
            right -= bw + 6.0;
        }
        right + 6.0
    }

    /// What `few_buttons` leaves out, one under the other.
    fn menu(&mut self, w: f32, snap: &HudSnapshot<'_>) {
        const HIGH: f32 = 38.0;
        let above = snap.alt_agl > 40_000.0;
        let mut rows = vec![
            (
                "Layers and ruler",
                HudAction::ToggleLayers,
                self.layers_open,
            ),
            ("Shadesmar", HudAction::ToggleRealm, self.realm.shadesmar),
            (
                match short_weather(snap.weather_label) {
                    "Clear" => "Bring a storm",
                    other => other,
                },
                HudAction::CycleWeather,
                snap.weather_label != "Clear",
            ),
            (
                if above { "Go down" } else { "Go up" },
                HudAction::ToggleOrbitGround,
                false,
            ),
            (snap.volume.label(), HudAction::NextVolume, false),
            ("Hide all this", HudAction::ToggleHud, false),
            ("Help", HudAction::ToggleHelp, self.help_open),
        ];
        if self.slim {
            rows.insert(1, ("Small map", HudAction::ToggleMap, self.map_open));
        }
        // No storm reaches Shadesmar.
        let calm = self.realm.shadesmar;
        rows.retain(|r| !(calm && r.1 == HudAction::CycleWeather));
        let r = Rect::new(
            w - MARGIN - 190.0,
            MARGIN + 34.0,
            190.0,
            rows.len() as f32 * HIGH + 12.0,
        );
        self.cover(r);
        // A tap beside it closes it.
        self.hits
            .insert(0, (Rect::new(0.0, 0.0, 1e4, 1e4), HudAction::CloseMenu));
        self.panels.push(Rect::new(0.0, 0.0, 1e4, 1e4));
        for (i, (label, action, active)) in rows.into_iter().enumerate() {
            let row = Rect::new(
                r.x + 6.0,
                r.y + 6.0 + i as f32 * HIGH,
                r.w - 12.0,
                HIGH - 2.0,
            );
            if row.contains(self.pointer) {
                self.paint.rounded(row, RADIUS, HOVERED);
            }
            let ink = if active { GOLD } else { INK };
            self.paint
                .text(row.x + 12.0, row.y + 23.0, &STRONG.color(ink), label);
            self.hits.push((row, action));
        }
    }

    fn atlas(&mut self, floor: f32, active: Option<usize>) {
        let r = Rect::new(
            MARGIN,
            self.drawer.0,
            self.drawer.1,
            (floor - self.drawer.0).clamp(ROW * 2.0 + 44.0, 640.0),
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

    fn search_panel(&mut self, world: &WorldPack) {
        let row_h = 26.0;
        let query = self.query.clone().unwrap_or_default();
        let results = self.results.clone();
        let below = match (query.trim().is_empty(), results.len()) {
            (true, _) | (_, 0) => 28.0,
            (_, n) => n as f32 * row_h + 6.0,
        };
        let r = Rect::new(MARGIN, self.drawer.0, self.drawer.1, 46.0 + below);
        self.panel(r);
        self.hits.retain(|(hit, _)| hit.intersect(r).w <= 0.0);
        let field = Rect::new(r.x + 6.0, r.y + 6.0, r.w - 12.0, 32.0);
        self.paint.rounded(field, RADIUS, RAISED);
        self.paint.frame(field, RADIUS, ACTIVE_LINE);
        let (x, y) = (field.x + 10.0, field.y + 21.5);
        let style = BODY.sized(16.0);
        self.paint.clip(Some(field));
        let end = self.paint.text(x, y, &style, &query);
        self.paint
            .rect(Rect::new(end + 1.0, y - 14.0, 1.5, 18.0), STORMLIGHT);
        self.paint.clip(None);

        let top = r.y + 44.0;
        if query.trim().is_empty() || results.is_empty() {
            let hint = if query.trim().is_empty() {
                "A place, person or event"
            } else {
                "Nothing found"
            };
            self.paint.text(x, top + 15.0, &SMALL, hint);
            return;
        }
        for (i, found) in results.iter().enumerate() {
            let row = Rect::new(field.x, top + i as f32 * row_h, field.w, row_h - 2.0);
            if i == self.selected_result || row.contains(self.pointer) {
                self.paint.rounded(row, RADIUS, HOVERED);
            }
            let (name, kind) = match *found {
                Found::Entry(e) => {
                    let entry = &world.lore.entries[e];
                    let what = match entry.event() {
                        Some(event) => date_text(event),
                        None => describe(world, entry),
                    };
                    (entry.name.as_str(), what)
                }
                Found::Town(t) => (world.settlements[t].name.as_str(), "Town".into()),
            };
            let name = BODY.fit(name, row.w - 20.0);
            let end = self.paint.text(x, row.y + 17.0, &BODY, &name);
            let right = row.x + row.w - 10.0;
            if right - end > 40.0 {
                let kind = SMALL.fit(&kind, right - end - 14.0);
                self.paint.text_right(right, row.y + 17.0, &SMALL, &kind);
            }
            self.hits.push((row, open_found(found)));
        }
    }

    /// All events in a row, with the date in the middle.
    fn timeline_bar(&mut self, r: Rect, world: &WorldPack) {
        self.panel(r);
        self.hits.retain(|(hit, _)| hit.intersect(r).w <= 0.0);
        let event = |i: usize| world.lore.entries[i].event();
        let mut left = r.x + 6.0;
        let mut right = r.x + r.w - 6.0;
        let top = r.y + 6.0;
        let ends = [
            ("First", isize::MIN),
            ("Previous", -1),
            ("Next", 1),
            ("Last", isize::MAX),
        ];
        let width = |label: &str| STRONG.width(label) + 20.0;
        // On a slim screen the date and the name have a line of their own.
        let slim = self.slim;
        let few = |steps: isize| slim && steps.abs() != 1;
        for (label, steps) in ends[..2].iter().filter(|e| !few(e.1)) {
            let b = Rect::new(left, top, width(label), 26.0);
            self.button(b, label, HudAction::StepTimeline(*steps));
            left += b.w + 6.0;
        }
        let close = Rect::new(right - width("Filter"), top, width("Filter"), 26.0);
        self.button(close, "Filter", HudAction::ToggleSheet(Sheet::Filter));
        if self.sheet == Some(Sheet::Filter) || !self.filter.hidden.is_empty() {
            self.paint.frame(close, RADIUS, ACTIVE_LINE);
        }
        right = close.x - 6.0;
        let field = Rect::new(right - 96.0, top, 96.0, 26.0);
        if let Some(date) = self.date.clone() {
            self.paint.rounded(field, RADIUS, RAISED);
            self.paint.frame(field, RADIUS, ACTIVE_LINE);
            let y = field.y + 18.0;
            let hint = if date.is_empty() { "1173.8.2" } else { "" };
            self.paint.text(field.x + 12.0, y, &SMALL, hint);
            let ink = if timeline::parse_date(&date).is_some() {
                INK
            } else {
                SOFT
            };
            let end = self.paint.text(field.x + 9.0, y, &BODY.color(ink), &date);
            self.paint
                .rect(Rect::new(end + 1.0, y - 12.5, 1.5, 16.0), STORMLIGHT);
            self.hits.push((field, HudAction::ToggleDate));
        } else {
            self.button(field, "Go to date", HudAction::ToggleDate);
        }
        right = field.x - 6.0;
        for (label, steps) in ends[2..].iter().rev().filter(|e| !few(e.1)) {
            let b = Rect::new(right - width(label), top, width(label), 26.0);
            self.button(b, label, HudAction::StepTimeline(*steps));
            right = b.x - 6.0;
        }
        let (mut top, mut below) = (top, 0.0);
        if slim {
            (left, right) = (r.x + 6.0, r.x + r.w - 6.0);
            (top, below) = (top + 30.0, 28.0);
        }

        self.track = Rect::new(
            r.x + 6.0,
            r.y + 38.0 + below,
            r.w - 12.0,
            r.h - 42.0 - below,
        );
        let track = self.track;
        self.hits.push((track, HudAction::HoldTimeline));
        let hovered = self.mark_at(self.pointer);
        let Some(line) = self.timeline.take() else {
            return;
        };
        let centre = track.x + track.w * 0.5;
        let place = |at: f32| centre + at - line.at;
        let seen = |x: f32, room: f32| x > track.x - room && x < track.x + track.w + room;

        // What the pointer is at, else what stands under the needle.
        let named = hovered.or(line.current());
        let (date, name) = match named {
            Some(i) => (
                event(i).map(date_text).unwrap_or_default(),
                world.lore.entries[i].name.as_str(),
            ),
            None => (written_date(line.date_here()), ""),
        };
        let room = right - left - 12.0;
        let date_w = STRONG.width(&date);
        let name = BODY.fit(name, (room - date_w - 14.0).max(0.0));
        let all = date_w
            + if name.is_empty() {
                0.0
            } else {
                14.0 + BODY.width(&name)
            };
        // Over the needle if it can be.
        let x = (centre - all * 0.5).min(right - 6.0 - all).max(left + 6.0);
        let ink = if hovered.is_some() { STORMLIGHT } else { GOLD };
        let day = Rect::new(x - 8.0, top, date_w + 16.0, 26.0);
        if day.contains(self.pointer) {
            self.paint.rounded(day, RADIUS, HOVERED);
        }
        let line_color = if self.sheet == Some(Sheet::Calendar) {
            ACTIVE_LINE
        } else {
            LINE
        };
        self.paint.frame(day, RADIUS, line_color);
        self.hits
            .push((day, HudAction::ToggleSheet(Sheet::Calendar)));
        let end = self.paint.text(x, top + 18.0, &STRONG.color(ink), &date);
        self.paint.text(end + 14.0, top + 18.0, &BODY, &name);

        self.paint.clip(Some(track));
        let base = track.y + 20.0;
        let (from, to) = (
            place(0.0).max(track.x),
            place(line.end()).min(track.x + track.w),
        );
        self.paint.rect(
            Rect::new(from, base - 0.75, (to - from).max(0.0), 1.5),
            LINE,
        );
        let year = SMALL.color(INK);
        // Years that must be named keep the others at a distance.
        let mut taken: Vec<(f32, f32)> = Vec::new();
        let anchors = line.ticks.iter().filter(|t| t.anchor);
        let others = line.ticks.iter().filter(|t| !t.anchor);
        for t in anchors.chain(others) {
            let x = place(t.at);
            if !seen(x, 60.0) {
                continue;
            }
            let (style, text) = match t.month {
                1 => (&year, t.year.to_string()),
                month => (&SMALL, format!("{}.{month}", t.year)),
            };
            let half = style.width(&text) * 0.5;
            let clear = taken
                .iter()
                .all(|&(a, b)| x + half + 6.0 < a || x - half - 6.0 > b);
            let high = if t.month == 1 { 9.0 } else { 5.0 };
            if clear {
                self.paint
                    .text_centred(x, track.y + LINES_FROM - 6.0, style, &text);
                taken.push((x - half, x + half));
            }
            if clear || t.month == 1 {
                self.paint
                    .rect(Rect::new(x - 0.5, base + 6.0, 1.0, high), SOFT);
            }
        }
        self.paint
            .rect(Rect::new(centre - 0.75, track.y, 1.5, 32.0), STORMLIGHT);
        let open = self.entry();
        for m in line.marks.iter().filter(|m| !m.hidden) {
            let x = place(m.at);
            if !seen(x, 10.0) {
                continue;
            }
            let color = match m.entry {
                e if Some(e) == open => GOLD,
                e if Some(e) == hovered => STORMLIGHT,
                // Passed over by next and previous.
                _ if m.skipped => [0.36, 0.43, 0.50, 1.0],
                _ => INK,
            };
            let radius = if color == GOLD || color == STORMLIGHT {
                6.0
            } else {
                4.2
            };
            self.paint.dot(x, base, radius + 1.5, PANEL);
            self.paint.dot(x, base, radius, color);
        }
        let lines = self.filter.lines.clone();
        let top = |k: usize| track.y + LINES_FROM + k as f32 * LINE_H;
        for (k, &tag) in lines.iter().enumerate() {
            let base = top(k) + 12.0;
            let [red, green, blue, _] = filter::color(tag);
            let way = Rect::new(from, base - 0.75, (to - from).max(0.0), 1.5);
            self.paint.rect(way, [red, green, blue, 0.35]);
            let on = |m: &&timeline::Mark| !m.hidden && m.tags.contains(&tag);
            for m in line.marks.iter().filter(on) {
                let x = place(m.at);
                if !seen(x, 10.0) {
                    continue;
                }
                let (radius, color) = match m.entry {
                    e if Some(e) == open => (6.0, GOLD),
                    e if Some(e) == hovered => (6.0, STORMLIGHT),
                    _ => (4.2, [red, green, blue, 1.0]),
                };
                self.paint.dot(x, base, radius + 1.5, PANEL);
                self.paint.dot(x, base, radius, color);
            }
        }
        self.paint.clip(None);
        for (k, &tag) in lines.iter().enumerate() {
            self.line_head(world, track.x, top(k), tag);
        }
        self.timeline = Some(line);
    }

    /// Switches of the map layers, with a legend for what is on.
    fn layer_panel(&mut self, w: f32, world: &WorldPack) {
        use LayerSwitch::{Areas, Grid, Oathgates};
        let rows = [
            (Areas(Layer::Nations), "Nations", "Borders of today"),
            (
                Areas(Layer::Kingdoms),
                "Silver Kingdoms",
                "In the time of the Heralds",
            ),
            (
                Areas(Layer::Control),
                "The war of 1175",
                "As Rhythm of War begins",
            ),
            (
                Oathgates,
                "Oathgates",
                "Ways between the cities and Urithiru",
            ),
            (Grid, "Rosharan degrees", "200 in a circle"),
        ];
        // The others are of the physical world, and the war is told in the last book.
        let (there, spoils) = (self.realm.is_there(), self.hides_books(world));
        let shown = |switch: LayerSwitch| match switch {
            Grid => true,
            Areas(Layer::Control) => !there && !spoils,
            _ => !there,
        };
        let rows: Vec<_> = rows.into_iter().filter(|r| shown(r.0)).collect();
        let legend = !there && !spoils && self.layers.areas == Some(Layer::Control);
        let height = 12.0 + 50.0 + rows.len() as f32 * 42.0 + if legend { 26.0 } else { 0.0 };
        let r = Rect::new(w - MARGIN - 290.0, self.right_top(), 290.0, height);
        self.panel(r);
        self.hits.retain(|(hit, _)| hit.intersect(r).w <= 0.0);
        let mut y = r.y + 6.0;
        for (switch, name, note) in rows {
            let row = Rect::new(r.x + 6.0, y, r.w - 12.0, 40.0);
            if row.contains(self.pointer) {
                self.paint.rounded(row, RADIUS, HOVERED);
            }
            let on = self.layers.has(switch);
            let mark = Rect::new(row.x + 9.0, y + 12.0, 16.0, 16.0);
            self.paint.rounded(mark, 4.0, RAISED);
            self.paint
                .frame(mark, 4.0, if on { ACTIVE_LINE } else { SOFT });
            if on {
                let filled = Rect::new(mark.x + 4.0, mark.y + 4.0, 8.0, 8.0);
                self.paint.rounded(filled, 2.0, GOLD);
            }
            self.paint.text(row.x + 36.0, y + 17.0, &STRONG, name);
            self.paint.text(row.x + 36.0, y + 33.0, &SMALL, note);
            self.hits.push((row, HudAction::SwitchLayer(switch)));
            y += 42.0;
            if legend && switch == Areas(Layer::Control) {
                let mut x = row.x + 42.0;
                for (side, [red, green, blue]) in SIDES {
                    self.paint.dot(x, y + 9.0, 5.0, [red, green, blue, 1.0]);
                    x = self.paint.text(x + 10.0, y + 13.5, &SMALL.color(INK), side) + 16.0;
                }
                y += 26.0;
            }
        }
        self.paint
            .rect(Rect::new(r.x + 14.0, y + 3.0, r.w - 28.0, 1.0), SOFT);
        let row = Rect::new(r.x + 6.0, y + 7.0, r.w - 12.0, 40.0);
        if row.contains(self.pointer) {
            self.paint.rounded(row, RADIUS, HOVERED);
        }
        self.paint
            .text(row.x + 36.0, row.y + 17.0, &STRONG, "Measure");
        if !self.touch {
            self.paint
                .text_right(row.x + row.w - 10.0, row.y + 17.0, &SMALL, "R");
        }
        let note = "Distances and positions";
        self.paint.text(row.x + 36.0, row.y + 33.0, &SMALL, note);
        self.hits.push((row, HudAction::ToggleRuler));
    }

    /// The points of the ruler, their positions and the length of the way, above `bottom`.
    fn ruler_panel(
        &mut self,
        w: f32,
        bottom: f32,
        ruler: &Ruler,
        pointed: Option<&Point>,
        digits: usize,
    ) {
        let points = ruler.points();
        let room = bottom - 8.0 - self.right_top() - (40.0 + 34.0 + 20.0 + 34.0 + 40.0);
        let hidden = points.len().saturating_sub(((room / 40.0) as usize).max(1));
        let (here, real) = ruler.total();
        // The size of the planet says nothing about streets and houses.
        let far = here > 20_000.0;
        let way = points.len() > 1;
        let rows = (points.len() - hidden) as f32;
        let mut height = 40.0 + rows * 40.0 + 34.0;
        height += if hidden > 0 { 20.0 } else { 0.0 };
        height += if way { 34.0 } else { 0.0 } + if way && far { 40.0 } else { 0.0 };
        let r = Rect::new(w - MARGIN - 290.0, self.right_top(), 290.0, height);
        self.panel(r);
        self.hits.retain(|(hit, _)| hit.intersect(r).w <= 0.0);
        let (left, right) = (r.x + 14.0, r.x + r.w - 14.0);
        self.paint.text(left, r.y + 24.0, &STRONG, "Measure");
        let close = Rect::new(right - 54.0, r.y + 6.0, 60.0, 26.0);
        self.button(close, "Close", HudAction::ToggleRuler);
        if !points.is_empty() {
            let clear = Rect::new(close.x - 64.0, close.y, 60.0, 26.0);
            self.button(clear, "Clear", HudAction::ClearPoints);
            let undo = Rect::new(clear.x - 64.0, close.y, 60.0, 26.0);
            self.button(undo, "Undo", HudAction::UndoPoint);
        }
        let mut y = r.y + 40.0;
        if hidden > 0 {
            let before = format!("{hidden} more before");
            self.paint.text(left, y + 13.0, &SMALL, &before);
            y += 20.0;
        }
        for (i, point) in points.iter().enumerate().skip(hidden) {
            let name = point.name.clone().unwrap_or(format!("Point {}", i + 1));
            self.paint.text(left, y + 15.0, &STRONG, &name);
            let position = geo::written(point.pos.truncate(), digits);
            self.paint.text(left, y + 31.0, &SMALL, &position);
            if let Some(length) = ruler.leg_length(i) {
                let length = format_dist(length);
                self.paint
                    .text_right(right, y + 15.0, &SMALL.color(INK), &length);
            }
            y += 40.0;
        }
        if way {
            let both = |m: f64| format!("{}   {}", format_dist(m), measure::miles(m));
            self.paint.rect(Rect::new(left, y, r.w - 28.0, 1.0), SOFT);
            self.paint.text(left, y + 22.0, &STRONG, "In this world");
            self.paint
                .text_right(right, y + 22.0, &STRONG.color(GOLD), &both(here));
            y += 34.0;
            if far {
                self.paint.text(left, y + 10.0, &STRONG, "In the books");
                self.paint.text_right(right, y + 10.0, &STRONG, &both(real));
                let note = format!("Roshar is {:.1} times larger than this world", geo::SCALE);
                self.paint.text(left, y + 27.0, &SMALL, &note);
                y += 40.0;
            }
        }
        let hint = match pointed {
            Some(p) => format!("Pointer at {}", geo::written(p.pos.truncate(), digits)),
            None => self.words("Click points on the ground"),
        };
        self.paint.text(left, y + 18.0, &SMALL, &hint);
    }

    /// What there is to read about one place, event, person or group.
    fn entry_panel(&mut self, floor: f32, world: &WorldPack, index: usize) {
        let entry = &world.lore.entries[index];
        let header = 38.0;
        // The place shows over it where there is no room beside it.
        let lowest = if self.slim { floor * 0.5 } else { 0.0 };
        let (top, wide) = (self.drawer.0.max(lowest), self.drawer.1);
        let most = (floor - top).max(120.0);
        // Once to see how high it gets, and again in its place.
        let mark = (self.paint.verts.len(), self.hits.len());
        let everywhere = Rect::new(0.0, 0.0, 1e4, 1e6);
        let inner = wide - 12.0;
        let height = self.entry_body(Rect::new(0.0, 0.0, inner, 0.0), everywhere, world, entry);
        self.paint.verts.truncate(mark.0);
        self.hits.truncate(mark.1);

        let r = Rect::new(MARGIN, top, wide, (height + header + 6.0).min(most));
        self.panel(r);
        self.hits.retain(|(hit, _)| hit.intersect(r).w <= 0.0);
        let close = Rect::new(r.x + r.w - 66.0, r.y + 6.0, 60.0, 26.0);
        self.button(close, "Close", HudAction::CloseEntry);
        if self.trail.len() > 1 {
            let back = Rect::new(r.x + 6.0, r.y + 6.0, 60.0, 26.0);
            self.button(back, "Back", HudAction::BackEntry);
        }
        let view = Rect::new(r.x + 6.0, r.y + header, inner, r.h - header - 6.0);
        self.entry_scroll.view = view;
        self.entry_scroll.content = height;
        self.entry_scroll.by(0.0);
        let area = Rect::new(view.x, view.y - self.entry_scroll.offset, view.w, 0.0);
        self.paint.clip(Some(view));
        self.entry_body(area, view, world, entry);
        self.paint.clip(None);
        self.scroll_bar(self.entry_scroll);
    }

    /// Where panels at the right begin.
    fn right_top(&self) -> f32 {
        if self.slim {
            self.drawer.0
        } else {
            MARGIN + 36.0
        }
    }

    fn button(&mut self, r: Rect, label: &str, action: HudAction) {
        let hover = r.contains(self.pointer);
        let color = if hover { HOVERED } else { RAISED };
        self.paint.rounded(r, RADIUS, color);
        self.paint
            .text_centred(r.x + r.w * 0.5, r.y + 18.0, &STRONG, label);
        self.hits.push((r, action));
    }

    /// Everything in the panel that scrolls, from the top left corner of `area`. Only what is in
    /// `view` can be clicked. Returns the height.
    fn entry_body(&mut self, area: Rect, view: Rect, world: &WorldPack, entry: &LoreEntry) -> f32 {
        let mark = self.hits.len();
        let (x, width) = (area.x + 8.0, area.w - 24.0);
        let mut y = area.y;
        if self.picture.is_some() {
            let wide = area.w - 10.0;
            let height = wide * PICTURE_SIZE.1 as f32 / PICTURE_SIZE.0 as f32;
            self.paint.picture(Rect::new(area.x, y, wide, height));
            y += height + 4.0;
        }
        for line in wrap(&TITLE, &entry.name, width) {
            for run in line {
                self.paint.text(x + run.x, y + 24.0, &TITLE, &run.text);
            }
            y += 27.0;
        }
        let kind = SMALL.color(GOLD);
        let about = Rect::new(x, y + 5.0, width, 0.0);
        y = about.y
            + (self.paint)
                .paragraph(about, &kind, GOLD, &describe(world, entry))
                .0;
        // Events are hidden themselves; other texts tell of all the books.
        let guarded = entry.event().is_none() && self.hides_books(world) && !self.text_shown;
        let text = Rect::new(x, y + 8.0, width, 0.0);
        if guarded {
            let warning = "This text may tell what happens in the books you have hidden.";
            y = text.y + self.paint.paragraph(text, &SMALL, SOFT, warning).0 + 8.0;
            let r = Rect::new(x, y, 116.0, 28.0);
            self.button(r, "Show the text", HudAction::ShowText);
            y += 38.0;
        } else {
            let body = BODY.sized(14.5);
            let text = self.paint.paragraph(text, &body, STORMLIGHT, &entry.text);
            y += 18.0 + text.0;
        }

        let mut left = x;
        let mut buttons = Vec::new();
        if places::position(entry).is_some() {
            let scene = scene_of_event(world, &entry.id).is_some();
            let label = if scene { "See it" } else { "Fly there" };
            buttons.push((label, 88.0, HudAction::FlyToEntry));
        }
        if let Some(url) = entry.coppermind_url() {
            buttons.push(("Coppermind", 102.0, HudAction::OpenUrl(url)));
        }
        buttons.push(("Copy link", 88.0, HudAction::CopyLink));
        for (label, width, action) in buttons {
            let r = Rect::new(left, y, width, 28.0);
            let main = action == HudAction::FlyToEntry;
            self.button(r, label, action);
            if main {
                self.paint.frame(r, RADIUS, ACTIVE_LINE);
            }
            left += width + 8.0;
        }
        y += 38.0;

        for (title, wanted) in [
            ("Places", 0_u8),
            ("People and Shards", 2),
            ("Groups", 3),
            ("Events", 1),
        ] {
            let of_kind = |i: &&u16| kind_order(&world.lore.entries[**i as usize]) == wanted;
            let mut first = true;
            // Events are numbered in the order they happened.
            let shown = |i: &&u16| !self.is_hidden(world, **i as usize);
            let related = entry.related.iter().filter(of_kind).filter(shown);
            let mut related: Vec<u16> = related.copied().collect();
            related.sort_unstable();
            for i in related {
                if first {
                    self.paint.text(x, y + 15.0, &SMALL, title);
                    y += 21.0;
                    first = false;
                }
                let other = &world.lore.entries[i as usize];
                let row = Rect::new(area.x, y, area.w - 10.0, 24.0);
                if row.intersect(view).contains(self.pointer) {
                    self.paint.rounded(row, RADIUS, HOVERED);
                }
                let date = other.event().map(date_text).unwrap_or_default();
                let right = row.x + row.w - 8.0;
                self.paint.text_right(right, y + 17.0, &SMALL, &date);
                let room = right - x - SMALL.width(&date) - 10.0;
                let name = BODY.fit(&other.name, room);
                self.paint.text(x, y + 17.0, &BODY, &name);
                self.hits.push((row, HudAction::Select(i as usize)));
                y += 24.0;
            }
            if !first {
                y += 6.0;
            }
        }
        let shown = self.hits.split_off(mark).into_iter();
        let shown = shown.map(|(hit, action)| (hit.intersect(view), action));
        self.hits
            .extend(shown.filter(|(hit, _)| hit.w > 0.0 && hit.h > 0.0));
        y - area.y
    }

    fn help(&mut self, w: f32, h: f32) {
        let (pw, ph) = (560.0f32.min(w - 40.0), 520.0f32.min(h - 40.0));
        let r = Rect::new((w - pw) * 0.5, (h - ph) * 0.5, pw, ph);
        self.cover(r);
        self.paint
            .text(r.x + 22.0, r.y + 36.0, &TITLE, "Exploring Roshar");
        let close = Rect::new(r.x + r.w - 82.0, r.y + 15.0, 66.0, 26.0);
        self.button(close, "Close", HudAction::ToggleHelp);
        let tour = Rect::new(close.x - 72.0, close.y, 66.0, 26.0);
        self.button(tour, "Tour", HudAction::OpenWelcome);

        let view = Rect::new(r.x + 22.0, r.y + 54.0, r.w - 30.0, r.h - 70.0);
        self.help_scroll.view = view;
        self.help_scroll.by(0.0);
        self.paint.clip(Some(view));
        let area = Rect::new(view.x, view.y - self.help_scroll.offset, view.w - 22.0, 0.0);
        let text = if self.touch {
            // Without what the keys and the mouse do.
            let rest = HELP.find("From high up").unwrap_or(0);
            [HELP_TOUCH, &self.words(&HELP[rest..])].concat()
        } else {
            HELP.to_string()
        };
        let (height, links) = self
            .paint
            .paragraph(area, &BODY.sized(15.0), STORMLIGHT, &text);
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

    fn minimap(&mut self, w: f32, h: f32, world: &WorldPack, snap: &HudSnapshot<'_>) -> Rect {
        let view = snap.view;
        let mw = minimap_width(w);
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
        let there = self.realm.is_there();
        self.paint.minimap(m, there, [1.0, 1.0, 1.0, 0.96]);
        let place = |p: DVec2| {
            let u = (p.x / WORLD_WIDTH_M).clamp(0.0, 1.0) as f32;
            let v = 1.0 - (p.y / WORLD_HEIGHT_M).clamp(0.0, 1.0) as f32;
            (m.x + u * m.w, m.y + v * m.h)
        };
        let mut dots: Vec<(DVec2, bool)> = Vec::new();
        if there {
            let gate = |e: &LoreEntry| e.place().is_some_and(|p| p.kind == PlaceKind::Oathgate);
            dots.extend(realm::marks(world).map(|(e, pos)| (pos, gate(e))));
        } else {
            dots.extend(world.settlements.iter().map(|s| (s.pos, s.has_oathgate)));
        }
        for (pos, oathgate) in dots {
            let (x, y) = place(pos);
            if oathgate {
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
            let (nation, _) = realm::location(world, at, there);
            match realm::nearest_place(world, at, there) {
                Some((name, distance, _)) if distance < 160_000.0 => {
                    format!("Go to {name}, {nation}")
                }
                _ => format!("Go to {nation}"),
            }
        } else {
            self.words("Click the map to go there")
        };
        let sound = snap.volume.label();
        let wide = SMALL.width(sound) + 12.0;
        let switch = Rect::new(r.x + r.w - wide - 4.0, m.y + m.h + 4.0, wide, 20.0);
        if switch.contains(self.pointer) {
            self.paint.rounded(switch, RADIUS, HOVERED);
        }
        let ink = if snap.volume == Volume::Off {
            SOFT
        } else {
            STORMLIGHT
        };
        self.paint
            .text(switch.x + 6.0, m.y + m.h + 18.0, &SMALL.color(ink), sound);
        self.hits.push((switch, HudAction::NextVolume));
        let footer = SMALL.fit(&footer, mw - wide - 10.0);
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

fn minimap_width(w: f32) -> f32 {
    (w * 0.24).clamp(240.0, 340.0)
}

/// Map layers show from the heights that show the names of nations.
fn map_strength(height: f64) -> f32 {
    let t = ((height - 25_000.0) / 65_000.0).clamp(0.0, 1.0) as f32;
    t * t * (3.0 - 2.0 * t)
}

fn overlay(view: &View, layers: &Layers, shown: f32) -> Overlay {
    /// Most land is about this high above the sea.
    const LAND: f64 = 300.0;
    let up = (view.fov * 0.5).tan();
    let wide = |v: Vec3| [v.x, v.y, v.z, 0.0];
    let eye = view.eye - DVec3::Z * LAND;
    Overlay {
        areas: if layers.areas.is_some() { shown } else { 0.0 },
        grid: if layers.grid { shown } else { 0.0 },
        eye: wide(eye.as_vec3()),
        forward: wide(view.forward()),
        right: wide(view.right() * up * view.aspect),
        up: wide(view.up() * up),
    }
}

fn open_found(found: &Found) -> HudAction {
    match *found {
        Found::Entry(i) => HudAction::Select(i),
        Found::Town(i) => HudAction::FlyToTown(i),
    }
}

fn kind_order(entry: &LoreEntry) -> u8 {
    match entry.kind {
        LoreKind::Place(_) => 0,
        LoreKind::Event(_) => 1,
        LoreKind::Character => 2,
        LoreKind::Group => 3,
    }
}

/// `1173.8.2.1` for the first day of the second week of the eighth month, as far as it is known.
fn date_text(event: &Event) -> String {
    let about = if event.circa { "about " } else { "" };
    about.to_string() + &written_date(event.date)
}

fn written_date(d: RosharDate) -> String {
    let mut text = d.year.to_string();
    for part in [d.month, d.week, d.day] {
        if part > 0 {
            text += &format!(".{part}");
        }
    }
    text
}

/// One line on what an entry is.
fn describe(world: &WorldPack, entry: &LoreEntry) -> String {
    let place = match &entry.kind {
        LoreKind::Place(p) => p,
        LoreKind::Event(e) => {
            let mut text = format!("Event, {}", date_text(e));
            if !e.chapter.is_empty() {
                text += &format!("\n{}", e.chapter);
            }
            return text;
        }
        LoreKind::Character => return "Character".into(),
        LoreKind::Group => return "Group".into(),
    };
    let town = place.settlement.map(|i| &world.settlements[i as usize]);
    let mut text = match place.kind {
        PlaceKind::City if town.is_some_and(|t| t.kind == SettlementKind::Capital) => {
            "Capital city"
        }
        PlaceKind::Nation => "Nation",
        PlaceKind::Region => "Region",
        PlaceKind::Mountains => "Mountains",
        PlaceKind::Sea => "Sea",
        PlaceKind::Lake => "Lake",
        PlaceKind::Islands => "Islands",
        PlaceKind::Island => "Island",
        PlaceKind::City => "City",
        PlaceKind::Town => "Town",
        PlaceKind::Site => "Site",
        PlaceKind::Oathgate => "Oathgate",
    }
    .to_string();
    if place.shadesmar {
        return text + " in Shadesmar";
    }
    let others = entry
        .related
        .iter()
        .map(|&i| &world.lore.entries[i as usize]);
    let nation = |e: &&LoreEntry| e.place().is_some_and(|p| p.kind == PlaceKind::Nation);
    if town.is_some()
        && let Some(nation) = others.into_iter().find(nation)
    {
        text += &format!(" in {}", nation.name);
    }
    if town.is_some_and(|t| t.has_oathgate) {
        text += ", with an Oathgate";
    }
    text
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
    let (heading, distance) = heading_and_distance(best.pos - xy);
    Some((best.name.clone(), distance, heading))
}

/// Which way to go for a step of `way`, and how far.
pub(crate) fn heading_and_distance(way: DVec2) -> (&'static str, f64) {
    let heading = heading_deg(way.y.atan2(way.x) as f32);
    (compass_cardinal(heading), way.length())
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
    } else if lbl.contains("EVERSTORM") {
        "Everstorm"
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
