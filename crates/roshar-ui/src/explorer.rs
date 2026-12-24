//! The explorer without a window or GPU: camera, flight, input and interface state.
//!
//! `roshar-window` feeds it real events; `roshar-view` replays a script (`input::Step`), so that
//! every state of the interface can be seen in a screenshot.

mod touch;

pub use touch::Phase;

use std::{collections::HashSet, sync::Arc};

use glam::{DVec2, DVec3, Vec2, Vec2Swizzles};
use roshar_pack::{SceneArea, WorldPack};
use roshar_render::{
    FrameStats, Nearby, Storm, View, Weather, figure::Pose, figures::Figure, obstacles::Obstacles,
};
use roshar_sound::{Levels, Shot};

use crate::{
    destinations::{Destination, destination_view, look_at},
    flight::Flight,
    hearing::{Ears, Moment, Volume},
    hud::{ExplorerHud, Filter, HudAction, HudSnapshot, Sheet},
    input::{Key, Step},
    labels::Camera,
    measure::pick,
    places,
    realm::{Realm, is_in_shadesmar, location},
    scene::{Stage, scene_of_event, scene_view},
    walk::{Steer, Walker},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherMode {
    Clear,
    Highstorm,
    HighstormImpact,
    Everstorm,
    Night,
}

impl WeatherMode {
    pub fn next(self) -> Self {
        match self {
            Self::Clear => Self::Highstorm,
            Self::Highstorm => Self::HighstormImpact,
            Self::HighstormImpact => Self::Everstorm,
            Self::Everstorm => Self::Night,
            Self::Night => Self::Clear,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Highstorm => "HIGHSTORM (Approaching)",
            Self::HighstormImpact => "HIGHSTORM IMPACT",
            Self::Everstorm => "EVERSTORM",
            Self::Night => "NIGHT",
        }
    }

    /// The mode that `weather` comes from.
    pub fn of(weather: &Weather) -> Self {
        if weather.night > 0.5 {
            Self::Night
        } else if weather.storm != Storm::High {
            Self::Everstorm
        } else if weather.highstorm >= 1.0 {
            Self::HighstormImpact
        } else if weather.highstorm > 0.0 {
            Self::Highstorm
        } else {
            Self::Clear
        }
    }

    pub fn to_weather(self) -> Weather {
        match self {
            Self::Clear => Weather::default(),
            Self::Highstorm => Weather::highstorm(),
            Self::HighstormImpact => Weather::highstorm_impact(),
            Self::Everstorm => Weather::everstorm(),
            Self::Night => Weather::night(),
        }
    }
}

pub const EYE_HEIGHT: f64 = 1.7;
/// Seconds in which the weather changes.
const FADE_S: f64 = 3.0;

pub struct Explorer {
    pub world: Arc<WorldPack>,
    pub hud: ExplorerHud,
    pub view: View,
    pub weather_mode: WeatherMode,
    pub realm: Realm,
    /// Picture size in physical pixels.
    pub size: (u32, u32),
    /// Renderer statistics of the last frame, shown in the telemetry card.
    pub last_stats: FrameStats,

    /// Links clicked since the program last took them; it opens them in the browser.
    pub open_urls: Vec<String>,
    /// Text for the clipboard, until the program takes it.
    pub copied: Option<String>,
    pub volume: Volume,
    /// The page that this runs in. What is copied is then a link to it, not a command.
    pub page: Option<String>,

    velocity: DVec3,
    speed_dial: f64,
    last_speed_mps: f64,
    last_modifier_tag: &'static str,
    active_dest: Option<usize>,
    /// The weather that was there before the last change, and for how long it has been changing.
    fades: Option<(Weather, f64)>,
    stage: Stage,
    keys: HashSet<Key>,
    dragging: bool,
    /// Where the timeline was taken hold of, and where the pointer is since.
    held: Option<((f32, f32), f32)>,
    /// Where the button went down on the landscape, and the name there. Moving away makes it a drag.
    pressed: Option<(Option<usize>, (f32, f32))>,
    flight: Option<Flight>,
    /// Who walks here, and where someone is about to.
    walker: Option<Walker>,
    sets_foot: Option<DVec3>,
    cursor_px: Option<(f32, f32)>,
    ears: Ears,
    /// On the screen, in the order in which they came.
    fingers: Vec<touch::Finger>,
}

impl Explorer {
    /// Start at `view`, or in orbit over the whole continent without one.
    pub fn new(world: Arc<WorldPack>, view: Option<View>, size: (u32, u32)) -> Self {
        Self::start(world, view, size, Realm::default())
    }

    /// Like `new`, in the given world.
    pub fn start(
        world: Arc<WorldPack>,
        view: Option<View>,
        size: (u32, u32),
        realm: Realm,
    ) -> Self {
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let (view, active_dest) = if let Some(mut view) = view {
            view.eye = realm.above(&world, view.eye.truncate(), view.eye.z, EYE_HEIGHT);
            (view, None)
        } else {
            let hud = ExplorerHud::default();
            let first = hud.destinations[0].kind;
            (destination_view(&world, first, aspect, 0.0), Some(0))
        };
        Self {
            world,
            hud: ExplorerHud::default(),
            view,
            weather_mode: WeatherMode::Clear,
            realm,
            size,
            last_stats: FrameStats::default(),
            open_urls: Vec::new(),
            copied: None,
            volume: Volume::default(),
            page: None,
            velocity: DVec3::ZERO,
            speed_dial: 1.0,
            last_speed_mps: 0.0,
            last_modifier_tag: "",
            active_dest,
            fades: None,
            stage: Stage::default(),
            keys: HashSet::new(),
            dragging: false,
            held: None,
            pressed: None,
            flight: None,
            walker: None,
            sets_foot: None,
            cursor_px: None,
            ears: Ears::default(),
            fingers: Vec::new(),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.size = (width.max(1), height.max(1));
        self.view.aspect = self.size.0 as f32 / self.size.1 as f32;
    }

    /// Lay out the interface for the current state. `fps` is `None` in still pictures.
    pub fn layout(&mut self, fps: Option<f32>) {
        let snap = HudSnapshot {
            view: &self.view,
            alt_agl: self.altitude_above_terrain(),
            speed_mps: self.last_speed_mps,
            speed_dial: self.speed_dial,
            modifier_tag: self.last_modifier_tag,
            weather_label: self.weather_mode.label(),
            realm: self.realm,
            stats: self.last_stats,
            fps,
            cursor_px: self.cursor_px,
            active_dest: self.active_dest,
            walks: self.walker.is_some(),
            leaps: self.walker.as_ref().is_some_and(|w| w.is_in_air()),
            soars: self.walker.as_ref().is_some_and(|w| w.flies()),
            held: self.held_thumbs(),
            volume: self.volume,
        };
        self.hud
            .layout(&self.world, self.size.0, self.size.1, &snap);
    }

    pub fn pointer_moved(&mut self, at: Option<(f32, f32)>) {
        self.cursor_px = at;
        if let (Some((x, y)), Some((from, last))) = (at, &mut self.held) {
            let scale = self.hud.scale;
            // A hand that shakes a little still clicks.
            if (x - from.0).hypot(y - from.1) >= self.hud.shake() {
                from.0 = f32::INFINITY;
            }
            if from.0.is_infinite() {
                if let Some(line) = &mut self.hud.timeline {
                    line.drag((*last - x) / scale);
                }
                *last = x;
            }
        }
    }

    /// A mouse button went down where the pointer is.
    pub fn pointer_pressed(&mut self, left: bool) {
        let at = self.cursor_px;
        if left
            && let Some((px, py)) = at
            && let Some(action) = self.hud.handle_click(px, py)
        {
            self.apply_action(action.clone());
            if action == HudAction::HoldTimeline {
                self.held = Some(((px, py), px));
            }
        } else if !at.is_some_and(|(px, py)| self.hud.wants_pointer(px, py)) {
            self.dragging = true;
            self.pressed = at
                .filter(|_| left)
                .map(|(px, py)| (self.hud.label_at(px, py), (px, py)));
        }
    }

    pub fn pointer_released(&mut self) {
        self.dragging = false;
        if let Some((from, _)) = self.held.take()
            && from.0.is_finite()
            && let Some(event) = self.hud.pick_event(from.0, from.1)
        {
            self.apply_action(HudAction::Select(event));
        }
        if let Some((entry, (x, y))) = self.pressed.take()
            && let Some((px, py)) = self.cursor_px
            && (px - x).hypot(py - y) < self.hud.shake()
        {
            if self.hud.visible && self.hud.ruler.is_some() {
                let point = self.hud.ground_at(&self.world, &self.view, (px, py));
                if let Some((ruler, point)) = self.hud.ruler.as_mut().zip(point) {
                    ruler.add(&self.world, self.realm, point);
                }
            } else if let Some(entry) = entry {
                self.apply_action(HudAction::Select(entry));
            } else if let Some(walker) = &mut self.walker {
                let ray = self.hud.ray(&self.view, (px, py));
                walker.go_to(&self.world, self.view.eye, ray);
            }
        }
    }

    /// Raw mouse movement in pixels: turns the camera while a button is held on the landscape.
    pub fn pointer_dragged(&mut self, dx: f64, dy: f64) {
        if self.dragging {
            self.flight = None;
            let sens = 0.0032_f32;
            self.view.yaw -= dx as f32 * sens;
            self.view.pitch = (self.view.pitch - dy as f32 * sens)
                .clamp(-89.5_f32.to_radians(), 89.5_f32.to_radians());
        }
    }

    pub fn wheel(&mut self, lines: f64) {
        if let Some((px, py)) = self.cursor_px
            && (self.hud.scroll(px, py, lines as f32) || self.hud.wants_pointer(px, py))
        {
            return;
        }
        // Shift + Scroll adjusts persistent speed dial smoothly!
        if self.keys.contains(&Key::Shift) {
            if lines > 0.0 {
                self.adjust_speed_dial(1.25);
            } else if lines < 0.0 {
                self.adjust_speed_dial(1.0 / 1.25);
            }
            return;
        }
        if let Some(walker) = &mut self.walker {
            walker.zoom(lines);
            return;
        }
        self.flight = None;
        let alt = self.altitude_above_terrain();
        let step = (alt * 0.28 * self.speed_dial.sqrt()).clamp(4.0, 650_000.0);
        self.view.eye += self.view.forward().as_dvec3() * (lines * step);
    }

    pub fn key_released(&mut self, key: Key) {
        self.keys.remove(&key);
    }

    /// Everything that was typed so far, from a keyboard on the screen that has a memory of its own.
    pub fn retype(&mut self, text: &str) {
        self.hud.clear_typed();
        self.text_typed(text);
        if text.is_empty() {
            self.hud.edit_query(&self.world, None);
        }
    }

    /// Text typed on the keyboard. Goes with `key_pressed`; call this first.
    pub fn text_typed(&mut self, text: &str) {
        if self.hud.is_searching() {
            self.hud.edit_query(&self.world, Some(text));
        } else if self.hud.is_dating() {
            self.hud.edit_date(Some(text));
        }
    }

    /// Returns true if the key asks to close the program.
    pub fn key_pressed(&mut self, key: Key, repeat: bool) -> bool {
        if self.hud.is_searching() {
            match key {
                Key::Escape | Key::F3 => self.hud.toggle_search(),
                Key::Backspace => self.hud.edit_query(&self.world, None),
                Key::Up => self.hud.move_result(-1),
                Key::Down => self.hud.move_result(1),
                Key::Enter => {
                    if let Some(action) = self.hud.chosen_result() {
                        self.apply_action(action);
                    }
                }
                Key::F1 => self.apply_action(HudAction::ToggleHud),
                // Everything else is text.
                _ => {}
            }
            return false;
        }
        if self.hud.welcome_open() {
            match key {
                Key::Escape => self.apply_action(HudAction::CloseWelcome),
                Key::Right | Key::Enter | Key::Space => self.apply_action(HudAction::TurnPage(1)),
                Key::Left => self.apply_action(HudAction::TurnPage(-1)),
                _ => {}
            }
            return false;
        }
        if self.hud.is_dating() {
            match key {
                Key::Escape => self.apply_action(HudAction::ToggleDate),
                Key::Backspace => self.hud.edit_date(None),
                Key::Enter => self.hud.go_to_date(),
                _ => {}
            }
            return false;
        }
        self.keys.insert(key);
        if repeat {
            return false;
        }
        match key {
            Key::Escape if self.hud.help_open => self.apply_action(HudAction::ToggleHelp),
            Key::Escape if let Some(sheet) = self.hud.sheet_open() => {
                self.apply_action(HudAction::ToggleSheet(sheet));
            }
            Key::Escape if self.hud.atlas_open => self.apply_action(HudAction::ToggleAtlas),
            Key::Escape if self.hud.ruler.is_some() => self.apply_action(HudAction::ToggleRuler),
            Key::Escape if self.hud.entry().is_some() => self.apply_action(HudAction::CloseEntry),
            Key::Escape if self.hud.timeline_open() => {
                self.apply_action(HudAction::ToggleTimeline);
            }
            Key::Escape if self.walker.is_some() => self.apply_action(HudAction::ToggleWalk),
            Key::Escape => return true,
            Key::Char('m') | Key::Tab => self.apply_action(HudAction::ToggleAtlas),
            Key::F1 => self.apply_action(HudAction::ToggleHud),
            Key::Char('/') | Key::F3 if self.hud.visible => {
                self.apply_action(HudAction::ToggleSearch);
            }
            Key::F2 => self.apply_action(HudAction::ToggleHelp),
            Key::Char('l') if self.hud.visible => self.apply_action(HudAction::ToggleLayers),
            Key::Char('r') if self.hud.visible => self.apply_action(HudAction::ToggleRuler),
            Key::Char('t') if self.hud.visible => self.apply_action(HudAction::ToggleTimeline),
            Key::Char('k') if self.hud.visible => {
                self.apply_action(HudAction::ToggleSheet(Sheet::Calendar))
            }
            Key::Left if self.hud.timeline_open() => self.apply_action(HudAction::StepTimeline(-1)),
            Key::Right if self.hud.timeline_open() => self.apply_action(HudAction::StepTimeline(1)),
            Key::Home if self.hud.timeline_open() => {
                self.apply_action(HudAction::StepTimeline(isize::MIN));
            }
            Key::End if self.hud.timeline_open() => {
                self.apply_action(HudAction::StepTimeline(isize::MAX));
            }
            Key::Char('x') => self.apply_action(HudAction::ToggleRealm),
            Key::Char('h') if !self.realm.shadesmar => self.apply_action(HudAction::CycleWeather),
            Key::Space if let Some(walker) = &mut self.walker => walker.leap(),
            Key::Char('f') if let Some(walker) = &mut self.walker => {
                if walker.flies() && !walker.drop(&self.world) {
                    self.hud.notify("There is deep water below");
                }
            }
            Key::Char('n') => self.apply_action(HudAction::NextVolume),
            Key::Char('v') => self.apply_action(HudAction::ToggleWalk),
            Key::Char('g') => self.apply_action(HudAction::ToggleOrbitGround),
            Key::Char('[' | '-') => self.apply_action(HudAction::SpeedDown),
            Key::Char(']' | '=') => self.apply_action(HudAction::SpeedUp),
            Key::Backspace if self.hud.ruler.is_some() => self.apply_action(HudAction::UndoPoint),
            Key::Backspace => {
                self.speed_dial = 1.0;
                println!("Speed dial reset to 1.0x");
            }
            Key::Up if self.hud.atlas_open => self.hud.move_selection(-1),
            Key::Down if self.hud.atlas_open => self.hud.move_selection(1),
            Key::Enter if self.hud.atlas_open => {
                self.apply_action(HudAction::TeleportDestination(self.hud.selected_dest));
            }
            Key::Char('p') => {
                self.print_status();
                self.apply_action(HudAction::CopyView);
            }
            Key::Char(c @ '0'..='9') => {
                let digit = c as usize - '0' as usize;
                self.apply_action(HudAction::TeleportDestination((digit + 9) % 10));
            }
            _ => {}
        }
        false
    }

    /// Replay scripted input. The interface is laid out before each step, as the user would see it.
    pub fn run(&mut self, steps: &[Step]) {
        self.run_with(steps, &mut |_, _| {});
    }

    /// The same, and call `each` after every moment with the seconds that it took.
    pub fn run_with(&mut self, steps: &[Step], each: &mut dyn FnMut(&mut Self, f64)) {
        const DT: f64 = 1.0 / 60.0;
        for step in steps {
            self.layout(None);
            match step.clone() {
                Step::Type(text) => self.text_typed(&text),
                Step::Move(at) => self.pointer_moved(Some(at)),
                Step::Click(at) => {
                    self.pointer_moved(Some(at));
                    self.pointer_pressed(true);
                    self.pointer_released();
                }
                Step::Drag(from, to) => {
                    self.pointer_moved(Some(from));
                    self.pointer_pressed(true);
                    self.pointer_dragged((to.0 - from.0) as f64, (to.1 - from.1) as f64);
                    self.pointer_moved(Some(to));
                    self.pointer_released();
                }
                Step::Wheel(lines) => {
                    self.wheel(lines);
                    self.pass(DT, DT, each);
                }
                Step::Key(key) => {
                    self.key_pressed(key, false);
                    self.key_released(key);
                }
                Step::Hold(ref keys, seconds) => {
                    for key in keys {
                        self.key_pressed(*key, false);
                    }
                    self.pass(seconds, DT, each);
                    for key in keys {
                        self.key_released(*key);
                    }
                }
                Step::Wait(seconds) => self.pass(seconds, DT, each),
                Step::Finger(from, to, seconds) => {
                    self.touch(0, Phase::Down, from);
                    for k in 1..=4 {
                        let t = k as f32 / 4.0;
                        let at = Vec2::from(from).lerp(Vec2::from(to), t);
                        self.touch(0, Phase::Moved, at.into());
                    }
                    self.pass(seconds, DT, each);
                    self.touch(0, Phase::Up, to);
                }
            }
        }
    }

    /// Let time pass without a renderer.
    fn pass(&mut self, seconds: f64, dt: f64, each: &mut dyn FnMut(&mut Self, f64)) {
        for _ in 0..(seconds / dt).round() as usize {
            self.update_camera(dt);
            if let Some((mid, there)) = self.wants_place() {
                self.give_place(Obstacles::build(&self.world, mid, there));
            }
            each(self, dt);
        }
    }

    /// The place, and whether it is in Shadesmar, whose `Renderer::obstacles` it needs for someone on foot.
    pub fn wants_place(&self) -> Option<(DVec2, bool)> {
        let mid = match &self.walker {
            Some(walker) => walker.wants_place(),
            None => (self.sets_foot)
                .filter(|_| self.flight.is_none())
                .map(|at| at.truncate()),
        };
        Some((mid?, self.realm.is_there()))
    }

    pub fn give_place(&mut self, place: Obstacles) {
        let place = Arc::new(place);
        if let Some(walker) = &mut self.walker {
            walker.give_place(place);
        } else if let Some(at) = self.sets_foot.take() {
            let there = self.realm.is_there();
            self.walker = Walker::start(&self.world, at, there, place, &self.view);
            self.velocity = DVec3::ZERO;
            if self.walker.is_none() {
                self.hud.notify("There is no room to stand here");
            }
        }
    }

    /// The time since which `Renderer::nearby` is to look for lightning.
    pub fn heard_until(&self) -> f32 {
        self.ears.since()
    }

    /// What there is to hear, `dt` seconds after the last time.
    pub fn listen(&mut self, nearby: &Nearby, dt: f64) -> (Levels, Vec<Shot>) {
        let weather = self.weather();
        let moment = Moment {
            world: &self.world,
            view: &self.view,
            weather: &weather,
            realm: self.realm.share,
            altitude: self.altitude_above_terrain(),
            nearby,
        };
        if let Some(walker) = &mut self.walker {
            for step in walker.steps.drain(..) {
                self.ears.step(&moment, step);
            }
        }
        self.ears.listen(&moment, dt)
    }

    /// The person on foot, to be drawn with `Renderer::set_walker`.
    pub fn walker(&self) -> Option<(Figure, Pose)> {
        self.walker.as_ref()?.drawn()
    }

    /// Go for a walk where the middle of the picture is, or end it.
    fn toggle_walk(&mut self) {
        /// From further away the camera first flies there.
        const NEAR_M: f64 = 60.0;
        const FAR_M: f64 = 30_000.0;
        if self.walker.take().is_some() || self.sets_foot.take().is_some() {
            return;
        }
        if self.realm.is_changing() {
            return;
        }
        let eye = self.view.eye;
        let below = eye
            .truncate()
            .extend(self.realm.ground(&self.world, eye.truncate()));
        let middle = (self.size.0 as f32 * 0.5, self.size.1 as f32 * 0.5);
        let ahead = self.hud.ray(&self.view, middle);
        let camera = Camera::new(&self.view, 2.0, 2.0);
        let seen = pick(&self.world, self.realm, &camera, Vec2::ONE);
        let far = |p: &DVec3| p.distance(eye);
        let height = eye.z - below.z;
        // Whoever looks at the horizon means where they are.
        let at = (seen.filter(|p| far(p) < (height * 6.0).max(12.0))).unwrap_or(below);
        if far(&at) > FAR_M {
            self.hud.notify("Go closer to the ground to walk there");
            return;
        }
        if far(&at) > NEAR_M {
            let back = ahead.with_z(0.0).normalize_or(DVec3::X);
            let from = at - back * 14.0;
            let ground = self.realm.ground(&self.world, from.truncate());
            let from = from.with_z(ground.max(at.z) + 6.0);
            let View {
                fov, aspect, time, ..
            } = self.view;
            let to = View {
                pitch: -0.17,
                ..look_at(from, at, fov.to_degrees(), aspect, time)
            };
            self.fly_to(Some(to), self.realm.shadesmar);
        }
        self.sets_foot = Some(at);
    }

    /// One moment on foot.
    fn walk(&mut self, dt: f64) {
        let key = |k: Key| self.keys.contains(&k);
        let axis = |ahead: char, back: char| {
            f32::from(key(Key::Char(ahead))) - f32::from(key(Key::Char(back)))
        };
        let held = self.held_thumbs();
        let steer = Steer {
            way: (Vec2::new(axis('w', 's'), axis('d', 'a')) + held.stick.yx())
                .clamp_length_max(1.0),
            // The stick as far as it goes.
            runs: key(Key::Shift) || held.stick.length() > 0.97,
            up: f32::from(key(Key::Space)) - f32::from(key(Key::Char('c'))) + held.lift(),
            dial: self.speed_dial.clamp(0.5, 2.0),
        };
        let Some(walker) = &mut self.walker else {
            return;
        };
        walker.advance(&self.world, &steer, &mut self.view, dt);
        (self.last_speed_mps, self.last_modifier_tag) = (
            walker.speed,
            if walker.flies() { "flying" } else { "on foot" },
        );
        self.active_dest = None;
    }

    pub fn altitude_above_terrain(&self) -> f64 {
        (self.view.eye.z - self.realm.ground(&self.world, self.view.eye.truncate())).max(EYE_HEIGHT)
    }

    fn active_speed_modifier(&self) -> (f64, &'static str) {
        let alt = self.keys.contains(&Key::Alt);
        let shift = self.keys.contains(&Key::Shift);
        let hyper = self.keys.contains(&Key::Char('f'));

        if hyper && shift {
            (32.0, "32x WARP")
        } else if hyper {
            (16.0, "16x HYPER")
        } else if shift {
            (4.0, "4x BOOST")
        } else if alt {
            (0.20, "0.2x WALK")
        } else {
            (1.0, "")
        }
    }

    fn adjust_speed_dial(&mut self, factor: f64) {
        self.speed_dial = (self.speed_dial * factor).clamp(0.125, 64.0);
    }

    /// The weather, with the light of a scene near one.
    pub fn weather(&self) -> Weather {
        self.with_scene_light(self.sky())
    }

    /// The weather without the light of a scene.
    fn sky(&self) -> Weather {
        let now = self.weather_mode.to_weather();
        match &self.fades {
            Some((before, time)) => {
                let t = (time / FADE_S).min(1.0) as f32;
                before.towards(&now, t * t * (3.0 - 2.0 * t))
            }
            None => now,
        }
    }

    pub fn with_scene_light(&self, weather: Weather) -> Weather {
        self.stage.light(weather)
    }

    /// Show the world as it was in this scene.
    fn start_scene(&mut self, scene: usize) {
        self.world = Arc::new(self.world.with_scene(Some(scene)));
        if let Some(scene) = self.world.active_scene() {
            self.stage.start(scene);
        }
    }

    /// Back to the ordinary world.
    fn end_scene(&mut self) {
        if self.world.scene.is_some() {
            self.world = Arc::new(self.world.with_scene(None));
        }
    }

    /// While the timeline is open, places that changed for good are as they were then.
    fn follow_date(&mut self) {
        let date = self.hud.timeline.as_ref().map(|line| {
            let event = line.current().map(|i| &self.world.lore.entries[i]);
            event
                .and_then(|e| e.event())
                .map_or_else(|| line.date_here(), |e| e.date)
        });
        let era = date.map_or_else(Default::default, |d| self.world.era_of(d));
        if era == self.world.era {
            return;
        }
        let changes = era.changes(self.world.era);
        self.world = Arc::new(self.world.with_era(era));
        // Whoever stands there is told why it looks different.
        let eye = self.view.eye;
        let near = |a: &&SceneArea| eye.distance(a.center.extend(0.0)) < 25_000.0;
        let place = (changes.iter().find(near)).and_then(|a| {
            let settlements = &self.world.settlements;
            settlements.iter().find(|s| a.holds(s.pos))
        });
        if let Some(name) = place.map(|s| s.name.clone()) {
            self.hud.notify(&match date {
                Some(date) => format!("{name} as it was in {}", date.year),
                None => format!("{name} as it is today"),
            });
        }
    }

    /// Set out for the other world, or for this one again.
    fn enter(&mut self, shadesmar: bool) {
        if shadesmar {
            self.end_scene();
        }
        self.realm.shadesmar = shadesmar;
    }

    /// Go on with the change to the other world. The camera stays as high above the ground as it was.
    fn change_realm(&mut self, dt: f64) {
        let xy = self.view.eye.truncate();
        let before = self.realm.ground(&self.world, xy);
        self.realm.advance(dt);
        if self.flight.is_none() {
            self.view.eye.z += self.realm.ground(&self.world, xy) - before;
        }
        if let Some(ruler) = &mut self.hud.ruler {
            ruler.settle(&self.world, self.realm);
        }
    }

    pub fn update_camera(&mut self, dt: f64) -> f64 {
        if self.realm.is_changing() {
            self.change_realm(dt);
        }
        if let Some(line) = &mut self.hud.timeline {
            line.advance(dt);
        }
        self.follow_date();
        self.hud.pass_time(dt);
        if let Some((_, time)) = &mut self.fades {
            *time += dt;
            if *time >= FADE_S {
                self.fades = None;
            }
        }
        if self.walker.is_some() {
            self.walk(dt);
            if (self.stage).advance(&self.world, self.view.eye, false, dt) {
                self.end_scene();
                self.hud.notify("Back to normal");
            }
            return self.altitude_above_terrain();
        }
        let start = self.view.eye.truncate();
        let ground = self.realm.ground(&self.world, start);
        let alt = (self.view.eye.z - ground).max(EYE_HEIGHT);
        // Generous height-adaptive speed: ~20 m/s on foot -> ~115 m/s over cities -> ~2,000 km/s in orbit.
        let base_speed = (18.0 + alt * 0.95).clamp(18.0, 2_000_000.0);
        let (mod_mult, mod_tag) = self.active_speed_modifier();
        let target_speed = (base_speed * mod_mult * self.speed_dial).clamp(2.5, 8_000_000.0);
        self.last_speed_mps = target_speed;
        self.last_modifier_tag = mod_tag;

        let fwd = self.view.forward().as_dvec3();
        let right = self.view.right().as_dvec3();
        let up = DVec3::Z;

        let mut dir = DVec3::ZERO;
        if self.keys.contains(&Key::Char('w')) {
            dir += fwd;
        }
        if self.keys.contains(&Key::Char('s')) {
            dir -= fwd;
        }
        if self.keys.contains(&Key::Char('d')) {
            dir += right;
        }
        if self.keys.contains(&Key::Char('a')) {
            dir -= right;
        }
        if self.keys.contains(&Key::Space) || self.keys.contains(&Key::Char('e')) {
            dir += up;
        }
        if self.keys.contains(&Key::Ctrl)
            || self.keys.contains(&Key::Char('c'))
            || self.keys.contains(&Key::Char('q'))
        {
            dir -= up;
        }
        let held = self.held_thumbs();
        dir += fwd * held.stick.y as f64 + right * held.stick.x as f64 + up * held.lift() as f64;

        if let Some(flight) = &mut self.flight
            && dir == DVec3::ZERO
            && flight.advance(&mut self.view, dt)
        {
            self.flight = None;
        }
        let target_vel = if dir.length_squared() > 1e-6 {
            self.active_dest = None;
            self.flight = None;
            dir.clamp_length_max(1.0) * target_speed
        } else {
            DVec3::ZERO
        };

        // Responsive exponential smoothing so flight starts & stops feel fluid instead of jerky.
        let smooth = 1.0 - (-14.0 * dt).exp();
        self.velocity = self.velocity.lerp(target_vel, smooth);
        let moved = self.velocity.length_squared() > 1e-4;
        if moved {
            self.view.eye += self.velocity * dt;
        }

        // A wheel step or map jump can change the eye even at zero velocity.
        // Reuse the actual surface height, never the clamped altitude.
        let xy = self.view.eye.truncate();
        let ground = if xy == start {
            ground
        } else {
            self.realm.ground(&self.world, xy)
        };
        let min_z = ground + EYE_HEIGHT;
        if self.view.eye.z < min_z {
            self.view.eye.z = min_z;
            if self.velocity.z < 0.0 {
                self.velocity.z = 0.0;
            }
        }
        self.view.eye.z = self.view.eye.z.min(5_500_000.0);
        let flying = self.flight.is_some();
        if (self.stage).advance(&self.world, self.view.eye, flying, dt) {
            self.end_scene();
            self.hud.notify("Back to normal");
        }
        (self.view.eye.z - ground).max(EYE_HEIGHT)
    }

    /// Bring the place of the open entry into the middle of the map.
    fn show_open_entry(&mut self) {
        if let Some(index) = self.hud.entry() {
            let entry = &self.world.lore.entries[index];
            let covered = self.hud.covered();
            let to = places::map_view(&self.world, entry, &self.view, covered);
            let shadesmar = is_in_shadesmar(entry);
            self.fly_to(to, shadesmar);
        }
    }

    fn fly_to(&mut self, view: Option<View>, shadesmar: bool) {
        if let Some(to) = view {
            let ground = |r: Realm, v: &View| r.ground(&self.world, v.eye.truncate());
            let grounds = (
                ground(self.realm, &self.view),
                ground(Realm::of(shadesmar), &to),
            );
            self.enter(shadesmar);
            (self.walker, self.sets_foot) = (None, None);
            self.flight = Some(Flight::new(&self.view, &to, grounds));
            self.velocity = DVec3::ZERO;
            self.active_dest = None;
        }
    }

    pub fn apply_action(&mut self, action: HudAction) {
        self.hud.menu_open &= action == HudAction::NextVolume;
        // A jump ends a flight.
        if matches!(
            action,
            HudAction::TeleportDestination(_)
                | HudAction::TeleportWorldXY(_)
                | HudAction::ToggleOrbitGround
        ) {
            self.flight = None;
            (self.walker, self.sets_foot) = (None, None);
        }
        match action {
            HudAction::ToggleWalk => self.toggle_walk(),
            HudAction::OpenMenu => self.hud.menu_open = true,
            HudAction::CloseMenu => {}
            HudAction::ToggleMap => self.hud.map_open = !self.hud.map_open,
            HudAction::Select(index) => {
                let entry = &self.world.lore.entries[index];
                let scene = self.world.active_scene();
                if entry.event().is_some() && scene.is_some_and(|s| s.event != entry.id) {
                    self.end_scene();
                }
                self.hud.open_entry(&self.world, index);
                self.show_open_entry();
            }
            HudAction::BackEntry => {
                self.hud.back_entry(&self.world);
                self.show_open_entry();
            }
            HudAction::CloseEntry => self.hud.close_entry(),
            HudAction::ToggleRealm => {
                (self.walker, self.sets_foot) = (None, None);
                self.enter(!self.realm.shadesmar);
            }
            HudAction::ToggleRuler => self.hud.toggle_ruler(),
            HudAction::UndoPoint | HudAction::ClearPoints => {
                if let Some(ruler) = &mut self.hud.ruler {
                    if action == HudAction::UndoPoint {
                        ruler.undo();
                    } else {
                        ruler.clear();
                    }
                }
            }
            HudAction::ToggleLayers => self.hud.toggle_layers(),
            HudAction::SwitchLayer(switch) => self.hud.layers.toggle(switch),
            HudAction::ToggleTimeline => self.hud.toggle_timeline(&self.world),
            HudAction::HoldTimeline => {}
            HudAction::StepTimeline(steps) => {
                let event = self.hud.timeline.as_ref().and_then(|l| l.step(steps));
                if let Some(event) = event {
                    self.apply_action(HudAction::Select(event));
                }
            }
            HudAction::ToggleSheet(sheet) => self.hud.toggle_sheet(&self.world, sheet),
            HudAction::ToggleTag(tag) => self.hud.change_filter(|f| f.toggle_tag(tag)),
            HudAction::ToggleLine(tag) => self.hud.change_filter(|f| f.toggle_line(tag)),
            HudAction::LockLine(tag) => self.hud.change_filter(|f| f.toggle_lock(tag)),
            HudAction::ShowAllEvents => self.hud.change_filter(|f| *f = Filter::default()),
            HudAction::StepYear(by) => self.hud.step_year(&self.world, by),
            HudAction::GoToDate(date) => {
                if let Some(event) = self.hud.event_on(&self.world, date) {
                    self.apply_action(HudAction::Select(event));
                } else if let Some(line) = &mut self.hud.timeline {
                    line.go_to_date(date);
                }
            }
            HudAction::OpenWelcome => self.hud.open_welcome(),
            HudAction::CloseWelcome => self.hud.close_welcome(),
            HudAction::TurnPage(by) => self.hud.turn_page(by),
            HudAction::HideUnread(read) => self.hud.hide_unread(&self.world, read),
            HudAction::EndScene => {
                self.end_scene();
                self.hud.notify("Back to normal");
            }
            HudAction::ShowText => self.hud.show_text(),
            HudAction::CopyLink => self.copy(false),
            HudAction::CopyView => self.copy(true),
            HudAction::ToggleDate => {
                self.keys.clear();
                self.hud.toggle_date();
            }
            HudAction::ToggleSearch => {
                // No key may stay down: its release would go unseen while flying on.
                self.keys.clear();
                self.hud.toggle_search();
            }
            HudAction::FlyToTown(town) => {
                if self.hud.is_searching() {
                    self.hud.toggle_search();
                }
                self.hud.close_entry();
                let View { aspect, time, .. } = self.view;
                let to = places::town_view(&self.world, town, aspect, time);
                self.fly_to(Some(to), false);
            }
            HudAction::FlyToEntry => {
                if let Some(index) = self.hud.entry() {
                    let View { aspect, time, .. } = self.view;
                    let id = &self.world.lore.entries[index].id;
                    if let Some(scene) = scene_of_event(&self.world, id) {
                        self.start_scene(scene);
                        let to = scene_view(&self.world, &self.world.scenes[scene], aspect, time);
                        self.fly_to(Some(to), false);
                        return;
                    }
                    let entry = &self.world.lore.entries[index];
                    let to = places::close_view(&self.world, entry, aspect, time);
                    let shadesmar = is_in_shadesmar(entry);
                    self.fly_to(to, shadesmar);
                }
            }
            HudAction::TeleportDestination(idx) => {
                if let Some(&Destination { name, kind, .. }) = self.hud.destinations.get(idx) {
                    self.view =
                        destination_view(&self.world, kind, self.view.aspect, self.view.time);
                    self.velocity = DVec3::ZERO;
                    self.realm = Realm::default();
                    self.active_dest = Some(idx);
                    self.hud.selected_dest = idx;
                    println!(
                        "Teleported to {name}: ({:.0}, {:.0}, {:.0})",
                        self.view.eye.x, self.view.eye.y, self.view.eye.z
                    );
                }
            }
            HudAction::TeleportWorldXY(xy) => {
                let gz = self.realm.ground(&self.world, xy);
                let cur_alt = self.altitude_above_terrain();
                // Keep a comfortable scenic altitude when clicking the minimap (450 m..25 km).
                let new_alt = cur_alt.clamp(450.0, 25_000.0);
                let eye = DVec3::new(xy.x - new_alt * 0.65, xy.y - new_alt * 0.65, gz + new_alt);
                let target = DVec3::new(xy.x, xy.y, gz + 25.0);
                self.view = look_at(eye, target, 55.0, self.view.aspect, self.view.time);
                self.velocity = DVec3::ZERO;
                self.active_dest = None;
                let (nation, biome) = location(&self.world, xy, self.realm.is_there());
                println!(
                    "Map jump -> {nation} ({biome}) at ({:.0}, {:.0})",
                    xy.x, xy.y
                );
            }
            HudAction::ToggleAtlas => {
                if self.hud.is_searching() {
                    self.hud.toggle_search();
                }
                self.hud.atlas_open = !self.hud.atlas_open;
                self.hud.close_entry();
            }
            HudAction::ToggleHelp => self.hud.help_open = !self.hud.help_open,
            HudAction::OpenUrl(url) => self.open_urls.push(url),
            HudAction::CycleWeather => {
                self.fades = Some((self.weather(), 0.0));
                self.stage.drop_light();
                self.weather_mode = self.weather_mode.next();
                println!("Weather: {}", self.weather_mode.label());
            }
            HudAction::SpeedDown => self.adjust_speed_dial(1.0 / 1.5),
            HudAction::SpeedUp => self.adjust_speed_dial(1.5),
            HudAction::ToggleOrbitGround => {
                let xy = self.view.eye.truncate();
                let gz = self.realm.ground(&self.world, xy);
                let alt = self.altitude_above_terrain();
                if alt > 40_000.0 {
                    // Drop down to scenic 240 m exploration height right here!
                    self.view.eye.z = gz + 240.0;
                    self.view.pitch = -18.0_f32.to_radians();
                } else {
                    // Pull straight up to regional overview (~450 km) looking down at Roshar!
                    self.view.eye.z = gz + 450_000.0;
                    self.view.pitch = -62.0_f32.to_radians();
                }
                self.velocity = DVec3::ZERO;
            }
            HudAction::NextVolume => {
                self.volume = self.volume.next();
                if !self.hud.visible || self.hud.minimap_rect.w == 0.0 {
                    self.hud.notify(self.volume.label());
                }
            }
            HudAction::ToggleHud => {
                self.hud.visible = !self.hud.visible;
            }
        }
    }

    /// Open an entry by its id, as `--open` does: at once, without a flight. With `stay` the view
    /// remains what it is. Returns false if there is no such entry.
    pub fn open(&mut self, id: &str, stay: bool) -> bool {
        let Some(index) = self.world.lore.find_short(id) else {
            return false;
        };
        let world = Arc::clone(&self.world);
        let entry = &world.lore.entries[index];
        if entry.event().is_some() && !self.hud.timeline_open() {
            self.hud.toggle_timeline(&self.world);
        }
        self.layout(None);
        let covered = self.hud.covered();
        if !stay && let Some(to) = places::map_view(&self.world, entry, &self.view, covered) {
            self.view = to;
            self.realm = Realm::of(is_in_shadesmar(entry));
            self.active_dest = None;
        }
        self.hud.open_entry(&self.world, index);
        if let Some(line) = &mut self.hud.timeline {
            line.advance(f64::INFINITY);
        }
        true
    }

    /// Open an event together with its scene, as `--scene` does. With `stay` the view remains what
    /// it is. Returns false if there is no such scene.
    pub fn open_scene(&mut self, id: &str, stay: bool) -> bool {
        let event = self.world.lore.find_short(id);
        let event = event.map(|i| self.world.lore.entries[i].id.clone());
        let Some((event, scene)) =
            event.and_then(|e| scene_of_event(&self.world, &e).map(|s| (e, s)))
        else {
            return false;
        };
        self.open(&event, true);
        self.start_scene(scene);
        if !stay {
            let View { aspect, time, .. } = self.view;
            self.view = scene_view(&self.world, &self.world.scenes[scene], aspect, time);
            self.realm = Realm::default();
            self.active_dest = None;
        }
        // At once, without the time that the light takes.
        (self.stage).advance(&self.world, self.view.eye, true, f64::INFINITY);
        true
    }

    /// The command that opens the entry, or shows what is seen now, with the open entry.
    fn command(&self, view: bool) -> String {
        let mut text = String::new();
        if view {
            let v = &self.view;
            text += &format!(
                " --eye {:.1},{:.1},{:.1} --yaw {:.1} --pitch {:.1} --fov {:.1}",
                v.eye.x,
                v.eye.y,
                v.eye.z,
                v.yaw.to_degrees(),
                v.pitch.to_degrees(),
                v.fov.to_degrees()
            );
            if self.realm.is_there() {
                text += " --shadesmar";
            }
        }
        if let Some(entry) = self.hud.entry() {
            let id = &self.world.lore.entries[entry].id;
            let on = self.world.active_scene().is_some_and(|s| s.event == *id);
            text += &format!(" --{} {id}", if on { "scene" } else { "open" });
        } else if view && let Some(scene) = self.world.active_scene() {
            text += &format!(" --scene {}", scene.event);
        }
        match &self.page {
            Some(page) => {
                let parts = text.split(" --").skip(1);
                let parts: Vec<String> = parts.map(|p| p.replacen(' ', "=", 1)).collect();
                format!("{page}#{}", parts.join("&"))
            }
            None => format!("cargo run --release -p roshar-window --{text}"),
        }
    }

    fn copy(&mut self, view: bool) {
        let command = self.command(view);
        println!("{command}");
        self.copied = Some(command);
        self.hud.notify(match (self.page.is_some(), view) {
            (false, true) => "Copied a command that shows this view",
            (false, false) => "Copied a command that opens this",
            (true, true) => "Copied a link to this view",
            (true, false) => "Copied a link that opens this",
        });
    }

    pub fn print_status(&self) {
        let alt = self.altitude_above_terrain();
        let s = self.last_stats;
        let there = self.realm.is_there();
        let (nation, biome) = location(&self.world, self.view.eye.truncate(), there);
        println!(
            "Location: {nation} ({biome})\n\
             Camera:   --eye {:.1},{:.1},{:.1} --yaw {:.1} --pitch {:.1} --fov {:.1} --width {} --height {}{} | alt={:.1} m | speed_dial={:.2}x | weather={}\n\
             Stats:    lod0={} detail={} max_lod={} tris={} solids={} flora={} cached={}",
            self.view.eye.x,
            self.view.eye.y,
            self.view.eye.z,
            self.view.yaw.to_degrees(),
            self.view.pitch.to_degrees(),
            self.view.fov.to_degrees(),
            self.size.0,
            self.size.1,
            if there { " --shadesmar" } else { "" },
            alt,
            self.speed_dial,
            self.weather_mode.label(),
            s.lod0_regions_drawn,
            s.detail_nodes_drawn,
            s.max_lod_active,
            s.terrain_triangles,
            s.solid_instances,
            s.flora_instances,
            s.cached_zones,
        );
    }
}

#[cfg(test)]
mod tests {
    use glam::DVec2;
    use roshar_pack::{Era, Tower};

    use super::*;
    use crate::hud::LayerSwitch;
    use crate::input::parse_steps;
    use roshar_gen::camera_ground_z as sample_ground;

    use crate::built_world;

    #[test]
    fn measures_between_towns_and_on_slopes() {
        let Some(world) = built_world() else {
            return;
        };
        let town = |name: &str| {
            world
                .settlements
                .iter()
                .find(|s| s.name == name)
                .unwrap()
                .pos
        };
        let far = town("Kholinar").distance(town("Urithiru"));
        let mut app = Explorer::new(world.clone(), None, (1280, 720));
        app.run(&parse_steps("key:r").unwrap());
        app.layout(None);
        let at = |app: &Explorer, name: &str| {
            let camera = crate::labels::Camera::new(&app.view, 1280.0, 720.0);
            camera.project(town(name).extend(0.0)).unwrap()
        };
        for name in ["Kholinar", "Urithiru"] {
            // Not quite on the mark: it catches the pointer.
            let p = at(&app, name);
            app.run(&[Step::Click((p.x + 2.0, p.y - 2.0))]);
        }
        let ruler = app.hud.ruler.as_ref().unwrap();
        assert_eq!(ruler.points()[0].name.as_deref(), Some("Kholinar"));
        assert!((ruler.total().0 - far).abs() < 1.0);
        assert!(ruler.total().1 > 2.0 * far && ruler.total().1 < 2.6 * far);
        assert_eq!(app.hud.entry(), None, "a click on a name measures now");

        app.run(&parse_steps("key:backspace").unwrap());
        assert_eq!(app.hud.ruler.as_ref().unwrap().points().len(), 1);
        assert!(
            !app.key_pressed(Key::Escape, false),
            "Escape puts the ruler away first"
        );
        assert!(app.hud.ruler.is_none());

        // The point under a pixel is on the ground and on the ray through it.
        let mut view = app.view;
        let above = town("Urithiru") - DVec2::new(9_000.0, 0.0);
        view.eye = above.extend(sample_ground(&world, above) + 900.0);
        (view.yaw, view.pitch) = (0.1, -0.25);
        let camera = crate::labels::Camera::new(&view, 1280.0, 720.0);
        for at in [(640.0, 360.0), (200.0, 600.0), (1100.0, 420.0)] {
            let at = glam::Vec2::from(at);
            let p = crate::measure::pick(&world, Realm::default(), &camera, at).unwrap();
            assert!((p.z - sample_ground(&world, p.truncate())).abs() < 0.01);
            assert!(camera.project(p).unwrap().distance(at) < 0.5, "{at}");
        }
    }

    #[test]
    fn walks_and_flies_on() {
        let Some(world) = built_world() else {
            return;
        };
        let mut app = Explorer::new(world, None, (1280, 720));
        let steps = |s: &str| crate::parse_steps(s).unwrap();
        // Not from orbit.
        app.run(&steps("key:v wait:0.2"));
        assert!(app.sets_foot.is_none() && app.walker.is_none());
        let ground = |app: &Explorer| app.realm.ground(&app.world, app.view.eye.truncate());
        app.view.eye = DVec3::new(4_107_632.0, 1_700_768.0, 0.0);
        app.view.eye.z = ground(&app) + 400.0;
        (app.view.yaw, app.view.pitch) = (1.5, -1.2);
        app.run(&steps("key:v wait:7"));
        assert!(app.walker.is_some() && app.altitude_above_terrain() < 4.0);
        let before = app.view.eye;
        let (mut shots, mut loudest) = (Vec::new(), 0.0f32);
        app.run_with(&steps("hold:w:3 key:space wait:1.5"), &mut |app, dt| {
            let (levels, new) = app.listen(&Nearby::default(), dt);
            loudest = levels.0.iter().fold(loudest, |l, v| l.max(v.gain));
            shots.extend(new);
        });
        // About two steps a second, and something in the air.
        assert!((5..11).contains(&shots.len()), "{}", shots.len());
        assert!(loudest > 0.05);
        app.run(&steps("key:n key:n"));
        assert_eq!(app.volume, Volume::Off);
        let way = (app.view.eye - before).length();
        assert!((3.0..6.0).contains(&way), "{way}");
        // Into the eyes and out again.
        app.run(&steps("wheel:20 wait:1.5"));
        assert!(app.walker().is_none());
        app.run(&steps("wheel:-3 wait:1.5"));
        assert!(app.walker().is_some());
        app.run(&steps("key:v hold:w:1"));
        assert!(app.walker.is_none() && app.view.eye.is_finite());
        app.run(&steps("key:v wait:2 key:g"));
        assert!(app.walker.is_none() && app.altitude_above_terrain() > 100_000.0);
    }

    #[test]
    fn layers_switch_on_and_off() {
        use roshar_pack::Layer;
        let Some(world) = built_world() else {
            return;
        };
        let mut app = Explorer::new(world, None, (1280, 720));
        let areas = |app: &Explorer| app.hud.layers.areas;
        app.apply_action(HudAction::SwitchLayer(LayerSwitch::Areas(Layer::Kingdoms)));
        app.apply_action(HudAction::SwitchLayer(LayerSwitch::Grid));
        assert_eq!(areas(&app), Some(Layer::Kingdoms));
        // They would hide each other; the grid stays.
        app.apply_action(HudAction::SwitchLayer(LayerSwitch::Areas(Layer::Control)));
        assert_eq!(areas(&app), Some(Layer::Control));
        app.apply_action(HudAction::SwitchLayer(LayerSwitch::Areas(Layer::Control)));
        assert_eq!(areas(&app), None);
        assert!(app.hud.layers.grid && !app.hud.layers.oathgates);
    }

    #[test]
    fn can_descend_into_valleys_and_recover_from_a_wheel_overshoot() {
        let Some(world) = built_world() else {
            return;
        };
        let mut app = Explorer::new(world, None, (2556, 692));
        // First a reported view southeast of Urithiru, then another
        // valley where the regional grid also puts the floor in midair.
        for xy in [
            DVec2::new(2_534_102.4, 1_036_738.3),
            DVec2::new(2_624_182.8, 1_118_038.6),
        ] {
            let z = roshar_gen::sample_height(&app.world, xy) as f64;
            let coarse = app.world.sample_macro_height(xy) as f64;
            assert!(coarse > z + 50.0, "test requires a deep valley");
            app.view.eye = xy.extend(coarse + 5.0);
            app.keys.insert(Key::Char('c'));
            for _ in 0..600 {
                app.update_camera(1.0 / 60.0);
            }
            assert!((app.view.eye.z - z - EYE_HEIGHT).abs() < 1e-6);
            assert_eq!(app.velocity.z, 0.0);

            app.keys.clear();
            app.view.eye.z = z - 10.0;
            let alt = app.update_camera(1.0 / 60.0);
            assert!((alt - EYE_HEIGHT).abs() < 1e-6);
            assert!((app.view.eye.z - z - EYE_HEIGHT).abs() < 1e-6);
        }
        app.view.eye = DVec3::new(-100.0, 0.0, -50.0);
        app.update_camera(1.0 / 60.0);
        assert_eq!(app.view.eye.z, EYE_HEIGHT);
    }

    #[test]
    fn scripted_input_drives_the_interface() {
        let Some(world) = built_world() else {
            return;
        };
        let mut app = Explorer::new(world, None, (1280, 720));
        let mut run = |script: &str| {
            app.run(&parse_steps(script).unwrap());
            (app.view.eye, app.view.yaw, app.hud.atlas_open)
        };
        let orbit = run("key:m");
        assert!(orbit.2);
        // The second row of the atlas is Urithiru.
        let tower = run("click:100,265 key:escape");
        assert!(!tower.2 && tower.0.z < 20_000.0);
        // Dragging over the minimap must not turn the camera; dragging the landscape must.
        assert_eq!(run("drag:1200,650:1100,650").1, run("wait:0").1);
        let before = run("wait:0").1;
        assert!(run("drag:640,360:740,360").1 < before);
        // Flying moves the eye.
        let from = run("wait:0").0;
        assert!(run("hold:w:1").0.distance(from) > 10.0);
        // A panel hides what lies under it: the help page covers the landscape, not the buttons.
        app.run(&parse_steps("key:f2 drag:640,360:740,360 click:640,600").unwrap());
        assert!(app.hud.help_open && app.hud.wants_pointer(640.0, 360.0));
        app.run(&parse_steps("key:escape").unwrap());
        assert!(!app.hud.help_open);
        assert_eq!(app.weather_mode, WeatherMode::Clear);
        app.run(&parse_steps("key:h").unwrap());
        assert_eq!(app.weather_mode, WeatherMode::Highstorm);
        // It comes gradually, also when it changes again on the way.
        let mut last = app.weather().highstorm;
        assert_eq!(last, 0.0);
        for steps in ["wait:1", "key:h", "wait:1", "wait:3"] {
            app.run(&parse_steps(steps).unwrap());
            let now = app.weather().highstorm;
            assert!((last..last + 0.6).contains(&now), "{last} {now}");
            last = now;
        }
        assert_eq!(last, 1.0);
    }

    #[test]
    fn goes_to_shadesmar_and_back() {
        let Some(world) = built_world() else {
            return;
        };
        let find = |id: &str| world.lore.find(id).unwrap();
        let town = world.settlements.iter().find(|s| s.name == "Kholinar");
        let xy = town.unwrap().pos;
        let mut view = destination_view(&world, crate::destinations::DestKind::Orbital, 1.6, 0.0);
        view.eye = xy.extend(sample_ground(&world, xy) + 80.0);
        let mut app = Explorer::new(world.clone(), Some(view), (1280, 720));
        let run = |app: &mut Explorer, steps: &str| app.run(&parse_steps(steps).unwrap());

        // The land sinks away, and the camera with it. Storms stay behind.
        run(&mut app, "key:x wait:0.3");
        assert!((app.altitude_above_terrain() - 80.0).abs() < 1.0);
        run(&mut app, "wait:4 key:h");
        assert_eq!(app.realm, Realm::of(true));
        assert!((app.view.eye.z - 80.0).abs() < 1.0);
        assert_eq!(app.weather_mode, WeatherMode::Clear);
        run(&mut app, "key:x wait:4");
        assert_eq!(app.realm, Realm::of(false));
        assert!((app.view.eye.z - view.eye.z).abs() < 1.0);

        // What is chosen decides the world; people are in neither.
        for (id, shadesmar) in [
            ("places/celebrant", true),
            ("characters/dalinar", true),
            ("places/kholinar", false),
            ("events/stop-in-celebrant", true),
        ] {
            app.apply_action(HudAction::Select(find(id)));
            run(&mut app, "wait:9");
            assert_eq!(app.realm, Realm::of(shadesmar), "{id}");
        }
        app.apply_action(HudAction::FlyToEntry);
        run(&mut app, "wait:9");
        assert!(app.altitude_above_terrain() < 1_000.0);
        // The atlas knows only the physical world.
        app.apply_action(HudAction::TeleportDestination(1));
        assert_eq!(app.realm, Realm::of(false));
    }

    #[test]
    fn a_click_on_a_name_opens_it_and_flies_there() {
        let Some(world) = built_world() else {
            return;
        };
        let find = |id: &str| world.lore.find(id).unwrap();
        let mut app = Explorer::new(world.clone(), None, (1280, 720));
        app.layout(None);
        // Where the name of Kholinar is on the map.
        let on_map = |app: &Explorer, id: &str| {
            let at = |i: i32| ((i % 320 * 4) as f32, (i / 320 * 4) as f32);
            let on = |p: &(f32, f32)| app.hud.label_at(p.0, p.1) == Some(find(id));
            (0..320 * 180).map(at).find(on).unwrap()
        };
        let (x, y) = on_map(&app, "places/kholinar");
        // Dragging the map by a name only turns the camera.
        app.run(&[Step::Drag((x, y), (x + 40.0, y))]);
        assert_eq!(app.hud.entry(), None);

        let mut app = Explorer::new(world.clone(), None, (1280, 720));
        app.run(&[Step::Click((x, y)), Step::Wait(8.0)]);
        assert_eq!(app.hud.entry(), Some(find("places/kholinar")));
        assert!((200_000.0..1_100_000.0).contains(&app.view.eye.z));
        app.apply_action(HudAction::FlyToEntry);
        app.run(&[Step::Wait(8.0)]);
        assert!(app.altitude_above_terrain() < 1_000.0);
        // Holding a key takes over from a flight.
        app.apply_action(HudAction::Select(find("places/alethkar")));
        app.run(&[Step::Wait(0.5), Step::Hold(vec![Key::Char('w')], 0.1)]);
        let height = app.view.eye.z;
        app.run(&[Step::Wait(3.0)]);
        assert!(app.view.eye.z <= height);

        // People have no place, so nothing moves; back leads to Alethkar, escape closes.
        app.apply_action(HudAction::Select(find("characters/dalinar")));
        assert!(app.flight.is_none());
        app.apply_action(HudAction::BackEntry);
        assert_eq!(app.hud.entry(), Some(find("places/alethkar")));
        assert!(!app.key_pressed(Key::Escape, false));
        assert_eq!(app.hud.entry(), None);
    }

    #[test]
    fn the_timeline_leads_from_event_to_event() {
        let Some(world) = built_world() else {
            return;
        };
        let find = |id: &str| world.lore.find(id).unwrap();
        let events: Vec<usize> = (0..world.lore.entries.len())
            .filter(|&i| world.lore.entries[i].event().is_some())
            .collect();
        let mut app = Explorer::new(world.clone(), None, (1280, 720));
        let run = |app: &mut Explorer, steps: &str| app.run(&parse_steps(steps).unwrap());
        // It needs to be open for the keys to work.
        run(&mut app, "key:right");
        assert_eq!(app.hud.entry(), None);
        run(&mut app, "key:t key:right wait:3");
        let gavilar = find("events/gavilars-assassination");
        assert_eq!(app.hud.entry(), Some(gavilar + 1));
        assert!(app.view.eye.z < 1_100_000.0);
        run(&mut app, "key:left");
        assert_eq!(app.hud.entry(), Some(gavilar));
        run(&mut app, "key:home");
        assert_eq!(app.hud.entry(), events.first().copied());
        run(&mut app, "key:end key:right wait:3");
        assert_eq!(app.hud.entry(), events.last().copied());

        // The buttons work under an open panel too.
        run(&mut app, "click:43,629 wait:2");
        assert_eq!(app.hud.entry(), events.first().copied());
        run(&mut app, "click:749,629 wait:3");
        assert_eq!(app.hud.entry(), events.last().copied());

        // A click on the mark under the needle opens it; it is in the middle of the bar.
        run(&mut app, "key:escape click:476,668");
        assert_eq!(app.hud.entry(), events.last().copied());
        let at = |app: &Explorer| app.hud.timeline.as_ref().unwrap().at;
        // Dragging moves only the timeline, also when the pointer leaves it, and opens nothing.
        run(&mut app, "key:escape");
        let (before, yaw) = (at(&app), app.view.yaw);
        run(&mut app, "drag:400,668:700,300");
        assert!((before - at(&app) - 300.0).abs() < 0.5);
        run(&mut app, "wheel:1 move:476,668 wheel:1 wait:2");
        assert!((before - at(&app) - 390.0).abs() < 0.5);
        assert_eq!((app.view.yaw, app.hud.entry()), (yaw, None));

        // A date can be typed in. Its digits are no shortcuts.
        let eye = app.view.eye;
        run(&mut app, "click:826,629 type:1173.8 key:8 key:enter wait:3");
        assert!(!app.hud.is_dating() && app.view.eye == eye);
        let date = |year, month| roshar_pack::RosharDate {
            year,
            month,
            ..Default::default()
        };
        let line = app.hud.timeline.as_ref().unwrap();
        assert_eq!(line.date(line.at), date(1173, 8));

        // The calendar shows that month. A day without events moves the timeline there, one with
        // several opens them in turn.
        let day = |week, day| roshar_pack::RosharDate {
            week,
            day,
            ..date(1173, 10)
        };
        run(&mut app, "key:k");
        assert_eq!(app.hud.sheet_open(), Some(Sheet::Calendar));
        app.apply_action(HudAction::GoToDate(day(9, 2)));
        assert_eq!(app.hud.entry(), None);
        assert_eq!(app.hud.timeline.as_ref().unwrap().date_here(), day(9, 2));
        let of_day = |d| {
            let on = |i: &usize| world.lore.entries[*i].event().unwrap().date == d;
            events.iter().copied().filter(on).collect::<Vec<_>>()
        };
        let busy = (1..=50)
            .map(|i| day((i - 1) / 5 + 1, (i - 1) % 5 + 1))
            .find(|&d| of_day(d).len() > 1)
            .unwrap();
        let events = of_day(busy);
        for &event in events.iter().chain(&events[..1]) {
            app.apply_action(HudAction::GoToDate(busy));
            assert_eq!(app.hud.entry(), Some(event));
        }
        // Years without events are passed over.
        for (by, year) in [(-1, 1172), (-1, 1170), (1, 1172), (1, 1173)] {
            app.apply_action(HudAction::StepYear(by));
            assert_eq!(
                app.hud.timeline.as_ref().unwrap().date_here(),
                date(year, 0)
            );
        }
        run(&mut app, "key:escape");
        assert!(app.hud.sheet_open().is_none() && app.hud.timeline_open());

        // What is opened elsewhere shows on it.
        app.apply_action(HudAction::Select(gavilar));
        run(&mut app, "wait:3");
        let line = app.hud.timeline.as_ref().unwrap();
        assert_eq!(line.current(), Some(gavilar));
        // Escape closes the entry, then the timeline, then the program.
        for left in [true, true, false] {
            assert_eq!(app.key_pressed(Key::Escape, false), !left);
        }
    }

    #[test]
    fn filters_hide_events_and_lead_along_their_line() {
        let Some(world) = built_world() else {
            return;
        };
        let tag = |id: &str| {
            let i = world.lore.tags.iter().position(|t| t.id == id);
            i.unwrap() as u16
        };
        let tags = |i: usize| &world.lore.entries[i].event().unwrap().tags;
        let mut app = Explorer::new(world.clone(), None, (1280, 720));
        let run = |app: &mut Explorer, steps: &str| app.run(&parse_steps(steps).unwrap());
        run(&mut app, "key:t key:right");
        app.apply_action(HudAction::ToggleLine(tag("lift")));
        // The Only of the line, under an open panel.
        run(&mut app, "click:70,690");
        assert_eq!(app.hud.filter.locked, Some(tag("lift")));
        let mut seen = 0;
        run(&mut app, "key:home");
        loop {
            let at = app.hud.entry().unwrap();
            assert!(tags(at).contains(&tag("lift")));
            seen += 1;
            run(&mut app, "key:right");
            if app.hud.entry() == Some(at) {
                break;
            }
        }
        let all = world.lore.entries.iter().filter_map(|e| e.event());
        let of_lift = all.filter(|e| e.tags.contains(&tag("lift"))).count();
        assert!(seen == of_lift && seen > 5);

        // Without Rhythm of War the last event is an earlier one.
        app.apply_action(HudAction::LockLine(tag("lift")));
        run(&mut app, "key:end");
        assert!(tags(app.hud.entry().unwrap()).contains(&tag("row")));
        app.apply_action(HudAction::ToggleTag(tag("row")));
        run(&mut app, "key:end");
        let last = app.hud.entry().unwrap();
        assert!(!tags(last).contains(&tag("row")));
        // The line goes from the timeline when its tag is hidden.
        app.apply_action(HudAction::ToggleTag(tag("lift")));
        assert!(app.hud.filter.lines.is_empty());
        app.apply_action(HudAction::ShowAllEvents);
        run(&mut app, "key:end");
        assert_ne!(app.hud.entry(), Some(last));

        // What is hidden can't be searched for.
        let rare = (0..world.lore.entries.len())
            .filter(|&i| world.lore.entries[i].event().is_some())
            .find(|&i| tags(i).contains(&tag("row")))
            .unwrap();
        let search = format!(
            "key:/ type:{}",
            world.lore.entries[rare].name.replace(' ', "_")
        );
        run(&mut app, &search);
        assert_eq!(app.hud.chosen_result(), Some(HudAction::Select(rare)));
        run(&mut app, "key:escape");
        app.apply_action(HudAction::ToggleTag(tag("row")));
        run(&mut app, &search);
        assert_ne!(app.hud.chosen_result(), Some(HudAction::Select(rare)));
    }

    #[test]
    fn the_welcome_hides_unread_books() {
        let Some(world) = built_world() else {
            return;
        };
        let mut app = Explorer::new(world.clone(), None, (1280, 720));
        app.hud.open_welcome();
        app.apply_action(HudAction::HideUnread(1));
        let eye = app.view.eye;
        // Keys turn pages, they don't fly; after the last page all is as before.
        app.run(&parse_steps("hold:w:0.5 key:right key:left key:right key:enter").unwrap());
        assert!(app.hud.welcome_open() && app.view.eye == eye);
        app.run(&parse_steps("key:right key:right key:right key:t key:end").unwrap());
        assert!(!app.hud.welcome_open());
        let last = &world.lore.entries[app.hud.entry().unwrap()];
        assert!(
            last.event()
                .unwrap()
                .chapter
                .starts_with("The Way of Kings")
        );
        app.apply_action(HudAction::HideUnread(6));
        assert_eq!(app.hud.filter, Filter::default());
    }

    #[test]
    fn a_copied_command_opens_the_same_again() {
        let Some(world) = built_world() else {
            return;
        };
        let new = || Explorer::new(world.clone(), None, (1280, 720));
        let mut app = new();
        assert!(app.open("boots", false) && !app.open("nowhere", false));
        let boots = world.lore.find("events/boots");
        assert_eq!(app.hud.entry(), boots);
        assert!(app.hud.timeline_open() && app.view.eye.z < 1_100_000.0);
        // As far as a flight there.
        let mut flown = new();
        flown.apply_action(HudAction::Select(boots.unwrap()));
        flown.run(&parse_steps("wait:9").unwrap());
        assert!(flown.view.eye.distance(app.view.eye) < 1_000.0);
        app.apply_action(HudAction::CopyLink);
        let link = app.copied.take().unwrap();
        assert!(
            link.ends_with("roshar-window -- --open events/boots"),
            "{link}"
        );

        assert!(app.open("celebrant", false) && app.realm == Realm::of(true));
        app.run(&parse_steps("key:p").unwrap());
        let link = app.copied.take().unwrap();
        assert!(link.contains("--eye ") && link.ends_with("--shadesmar --open places/celebrant"));
        // The view given on the command line stays.
        let (mut app, eye) = (new(), app.view.eye);
        app.view.eye = eye;
        assert!(app.open("places/kholinar", true) && app.view.eye == eye);
    }

    #[test]
    fn typing_searches_instead_of_flying() {
        let Some(world) = built_world() else {
            return;
        };
        let mut app = Explorer::new(world.clone(), None, (1280, 720));
        let run = |app: &mut Explorer, script: &str| app.run(&parse_steps(script).unwrap());
        run(&mut app, "key:/ type:colinar key:h hold:w:0.5");
        assert!(app.hud.is_searching());
        assert_eq!(app.weather_mode, WeatherMode::Clear);
        assert_eq!(app.velocity, DVec3::ZERO);
        run(&mut app, "key:enter wait:8");
        assert_eq!(app.hud.entry(), world.lore.find("places/kholinar"));
        assert!(!app.hud.is_searching() && app.view.eye.z < 1_100_000.0);
        // Escape leaves the search but keeps what was open, and the keys fly again.
        run(&mut app, "key:f3 type:dal key:backspace key:escape");
        assert!(!app.hud.is_searching() && app.hud.entry().is_some());
        let from = app.view.eye;
        run(&mut app, "hold:w:0.5");
        assert!(app.view.eye.distance(from) > 10.0);
        // A town without an entry.
        run(&mut app, "key:/ type:relu_na key:enter wait:8");
        assert!(app.hud.entry().is_none() && app.altitude_above_terrain() < 1_000.0);
    }

    #[test]
    fn places_follow_the_timeline() {
        let Some(world) = built_world() else {
            return;
        };
        let mut app = Explorer::new(world.clone(), None, (1280, 720));
        let today = Era::default();
        assert_eq!(app.world.era, today);
        app.apply_action(HudAction::ToggleTimeline);
        let at = |app: &mut Explorer, year: i32, month: u8| {
            app.apply_action(HudAction::GoToDate(roshar_pack::RosharDate {
                year,
                month,
                ..Default::default()
            }));
            app.run(&parse_steps("wait:2").unwrap());
            (app.world.era.tower, app.world.era.unburnt)
        };
        assert_eq!(at(&mut app, -2000, 0), (Tower::Awake, 3));
        assert_eq!(at(&mut app, 1100, 0), (Tower::Dormant, 3));
        assert_eq!(at(&mut app, 1167, 0), (Tower::Dormant, 2));
        assert_eq!(at(&mut app, 1174, 5), (Tower::Settled, 0));
        assert_eq!(at(&mut app, 1175, 5), (Tower::Awake, 0));
        // An event counts from its own day.
        for (id, tower) in [
            ("urithiru-rediscovered", Tower::Settled),
            ("urithiru-captured", Tower::Held),
            ("urithiru-liberated", Tower::Awake),
        ] {
            let event = world.lore.find(&format!("events/{id}")).unwrap();
            app.apply_action(HudAction::Select(event));
            app.run(&parse_steps("wait:2").unwrap());
            assert_eq!(app.world.era.tower, tower, "{id}");
        }
        assert_eq!(at(&mut app, 1100, 0).1, 3);
        app.apply_action(HudAction::ToggleTimeline);
        app.run(&parse_steps("wait:1").unwrap());
        assert_eq!(app.world.era, today);
    }

    #[test]
    fn scenes_begin_and_end() {
        let Some(world) = built_world() else {
            return;
        };
        let id = "events/battle-of-kholinar";
        let event = world.lore.find(id).unwrap();
        let start = || {
            let mut app = Explorer::new(world.clone(), None, (1280, 720));
            app.apply_action(HudAction::Select(event));
            app.run(&parse_steps("wait:9").unwrap());
            assert!(app.world.active_scene().is_none(), "only on arrival");
            app.apply_action(HudAction::FlyToEntry);
            app.run(&parse_steps("wait:9").unwrap());
            assert_eq!(app.world.active_scene().map(|s| s.event.as_str()), Some(id));
            app
        };
        let ordinary =
            |app: &Explorer| app.world.active_scene().is_none() && app.world.spots == world.spots;
        let clear = Weather::default().sun_light;

        // As `--scene` shows it, and with its light.
        let app = start();
        let mut opened = Explorer::new(world.clone(), None, (1280, 720));
        assert!(!opened.open_scene("boots", false));
        assert!(opened.open_scene("battle-of-kholinar", false));
        assert!(app.view.eye.distance(opened.view.eye) < 0.1);
        assert_eq!(app.weather().sun_light, opened.weather().sun_light);
        assert_ne!(app.weather().sun_light, clear);
        opened.apply_action(HudAction::CopyLink);
        assert!(
            opened
                .copied
                .take()
                .unwrap()
                .ends_with(&format!("-- --scene {id}"))
        );

        // The button, another event, the other world and leaving all end it.
        let other = world.lore.find("events/boots").unwrap();
        for action in [
            HudAction::EndScene,
            HudAction::Select(other),
            HudAction::ToggleRealm,
            HudAction::ToggleOrbitGround,
            HudAction::TeleportDestination(0),
        ] {
            let mut app = start();
            app.apply_action(action.clone());
            app.run(&parse_steps("wait:9").unwrap());
            assert!(ordinary(&app), "{action:?}");
            assert_eq!(app.weather().sun_light, clear, "{action:?}");
        }
        // Reading about someone who was there does not.
        let mut app = start();
        app.run(&parse_steps("hold:w:2").unwrap());
        assert!(app.world.active_scene().is_some());
        let before = app.weather().sun_light;
        app.apply_action(HudAction::CycleWeather);
        assert_eq!(app.weather().sun_light, before);
        app.run(&parse_steps("wait:4").unwrap());
        assert_eq!(app.weather().sun_light, Weather::highstorm().sun_light);
    }
}
