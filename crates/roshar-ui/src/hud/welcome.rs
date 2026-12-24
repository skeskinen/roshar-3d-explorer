//! The first thing to see: a word about spoilers, then a short tour of the interface.

use roshar_pack::WorldPack;

use super::{
    ACTIVE_LINE, BODY, ExplorerHud, GOLD, HOVERED, HudAction, INK, MARGIN, RADIUS, RAISED, SMALL,
    SOFT, STORMLIGHT, Sheet, TITLE,
};
use crate::painter::Rect;

struct Step {
    title: &'static str,
    text: &'static str,
    /// The same for a touch screen, if it differs.
    touch: Option<&'static str>,
    /// Buttons that get a frame while the text is about them.
    shows: &'static [HudAction],
}

const STEPS: [Step; 5] = [
    Step {
        title: "Welcome to Roshar",
        text: "The world of the Stormlight Archive by Brandon Sanderson, from high above the \
               continent down to the streets of its cities. This is an unofficial fan project.\n\n\
               The timeline and the texts tell what happens in the books, up to the end of Rhythm of \
               War. How far have you read? What comes after stays hidden. You can change it any time \
               with Filter on the timeline.",
        touch: None,
        shows: &[],
    },
    Step {
        title: "Getting around",
        text: "Hold the mouse button on the landscape and move to look around. The wheel takes you \
               closer and further away.\n\n\
               W A S D fly, Space goes up and C down. The higher you are, the faster you go; Shift is \
               faster still. A click on the small map takes you there.\n\n\
               Walk sets you on your feet where you look; then a click on the ground takes you there too.",
        touch: Some(
            "Drag the landscape to look around, and spread two fingers to go forward. The stick at the left \
             goes any way, and Up and Down are at the right. The higher you are, the faster you go.\n\n\
             Walk sets you on your feet where you look; then a tap on the ground takes you there too. Jump, \
             and once more in the air you fly.",
        ),
        shows: &[HudAction::ToggleOrbitGround, HudAction::ToggleWalk],
    },
    Step {
        title: "Places and people",
        text: "From high up you see a map with names. Click one to read about the place, then Fly \
               there to see it from close by.\n\n\
               Search finds every place, person and event, however you spell it. Places is a list of \
               good spots to start with.",
        touch: None,
        shows: &[HudAction::ToggleSearch, HudAction::ToggleAtlas],
    },
    Step {
        title: "What happened when",
        text: "The timeline has the events of the books in order, and the history before them. Drag \
               it, click a mark, or go from one event to the next with the arrow keys: each time you \
               fly to where it happened.\n\n\
               A click on the date shows the calendar and how to read it.",
        touch: None,
        shows: &[HudAction::ToggleTimeline],
    },
    Step {
        title: "And there is more",
        text: "Layers lays the borders of nations, the Silver Kingdoms, the war or the Oathgates over \
               the map and measures distances. Shadesmar takes you to the other world, where the land is a sea of beads. H \
               brings a highstorm, and N switches the sound off.\n\n\
               Help lists all keys, says who made what, and has this tour again.",
        touch: Some(
            "The menu has the rest. Layers lays the borders of nations, the Silver Kingdoms, the war or the \
             Oathgates over the map and measures distances. Shadesmar takes you to the other world, where the \
             land is a sea of beads. You can bring a highstorm, and switch the sound off.\n\n\
             Help says who made what, and has this tour again.",
        ),
        shows: &[
            HudAction::ToggleLayers,
            HudAction::ToggleRealm,
            HudAction::ToggleHelp,
        ],
    },
];

const WIDTH: f32 = 520.0;

impl ExplorerHud {
    /// Books in the order they came out, as indices of tags.
    fn books(world: &WorldPack) -> Vec<u16> {
        let tags = world.lore.tags.iter().enumerate();
        tags.filter(|(_, t)| t.book)
            .map(|(i, _)| i as u16)
            .collect()
    }

    /// Hide what comes after the first `read` books, and the old history unless all are read: much
    /// of it comes to light late.
    pub(crate) fn hide_unread(&mut self, world: &WorldPack, read: usize) {
        let books = Self::books(world);
        let history = world.lore.tags.iter().position(|t| t.id == "history");
        self.change_filter(|f| {
            f.hidden.clear();
            f.hidden.extend(books.iter().skip(read));
            f.hidden
                .extend(history.filter(|_| read < books.len()).map(|t| t as u16));
            let hidden = f.hidden.clone();
            f.lines.retain(|t| !hidden.contains(t));
            f.locked = f.locked.filter(|t| !hidden.contains(t));
        });
    }

    /// Whether a book is hidden, so that texts not bound to an event may tell too much.
    pub(super) fn hides_books(&self, world: &WorldPack) -> bool {
        let hidden = self.filter.hidden.iter();
        hidden
            .into_iter()
            .any(|&t| world.lore.tags.get(t as usize).is_some_and(|t| t.book))
    }

    pub fn welcome_open(&self) -> bool {
        self.visible && self.welcome.is_some()
    }

    pub fn open_welcome(&mut self) {
        self.welcome = Some(0);
        self.help_open = false;
        self.query = None;
        self.sheet = self.sheet.filter(|&s| s != Sheet::Calendar);
    }

    /// To the next page, or the one before. After the last it is over.
    pub(crate) fn turn_page(&mut self, by: isize) {
        self.welcome = (self.welcome)
            .map(|at| at.saturating_add_signed(by))
            .filter(|&at| at < STEPS.len());
    }

    pub(crate) fn close_welcome(&mut self) {
        self.welcome = None;
    }

    pub(super) fn welcome_page(&mut self, w: f32, h: f32, world: &WorldPack) {
        let Some(at) = self.welcome else {
            return;
        };
        let step = &STEPS[at];
        let words = &self.words(step.touch.filter(|_| self.touch).unwrap_or(step.text));
        for (r, action) in self.hits.clone() {
            if step.shows.contains(&action) {
                let around = Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0);
                self.paint.frame(around, RADIUS + 3.0, GOLD);
                self.paint.frame(r, RADIUS, GOLD);
            }
        }
        let width = WIDTH.min(w - 2.0 * MARGIN);
        let inner = width - 48.0;
        let body = BODY.sized(15.0);
        // Once to see how high it gets.
        let mark = self.paint.verts.len();
        let area = Rect::new(0.0, 0.0, inner, 0.0);
        let text = self.paint.paragraph(area, &body, STORMLIGHT, words).0;
        self.paint.verts.truncate(mark);

        let books = Self::books(world);
        let choices = if at == 0 { books.len() + 1 } else { 0 };
        let rows = choices.div_ceil(2) as f32;
        let height = 58.0 + text + if rows > 0.0 { rows * 30.0 + 14.0 } else { 0.0 } + 64.0;
        let r = Rect::new(
            (w - width) * 0.5,
            ((h - height) * 0.5).max(MARGIN),
            width,
            height,
        );
        self.cover(r);
        let left = r.x + 24.0;
        self.paint.text(left, r.y + 38.0, &TITLE, step.title);
        let mut y = r.y + 54.0;
        let area = Rect::new(left, y, inner, 0.0);
        self.paint.paragraph(area, &body, STORMLIGHT, words);
        y += text + 14.0;

        // The books are hidden from some point on, or else someone chose otherwise in the filter.
        let hidden = |t: &u16| self.filter.hidden.contains(t);
        let read = books.iter().position(hidden).unwrap_or(books.len());
        let chosen = books[read..].iter().all(hidden).then_some(read);
        for i in 0..choices {
            let (column, row) = (i / rows as usize, i % rows as usize);
            let half = inner * 0.5;
            let row = Rect::new(
                left + column as f32 * half - 6.0,
                y + row as f32 * 30.0,
                half,
                27.0,
            );
            if row.contains(self.pointer) {
                self.paint.rounded(row, RADIUS, HOVERED);
            }
            let (cx, cy) = (row.x + 15.0, row.y + 13.5);
            let on = chosen == Some(i);
            self.paint
                .dot(cx, cy, 7.5, if on { ACTIVE_LINE } else { SOFT });
            self.paint.dot(cx, cy, 6.3, [0.03, 0.05, 0.08, 1.0]);
            if on {
                self.paint.dot(cx, cy, 3.6, GOLD);
            }
            let name = match i {
                0 => "Nothing yet",
                i => &world.lore.tags[books[i - 1] as usize].name,
            };
            self.paint
                .text(row.x + 30.0, row.y + 18.5, &BODY.color(INK), name);
            self.hits.push((row, HudAction::HideUnread(i)));
        }

        let foot = r.y + r.h - 44.0;
        let last = at + 1 == STEPS.len();
        let next = Rect::new(r.x + r.w - 24.0 - 120.0, foot, 120.0, 30.0);
        let label = match (at, last) {
            (_, true) => "Explore",
            (0, _) => "Show me around",
            _ => "Next",
        };
        self.button(next, label, HudAction::TurnPage(1));
        self.paint.frame(next, RADIUS, ACTIVE_LINE);
        if at > 0 {
            let back = Rect::new(next.x - 78.0, foot, 70.0, 30.0);
            self.button(back, "Back", HudAction::TurnPage(-1));
        }
        if !last {
            let skip = Rect::new(left - 6.0, foot, 86.0, 30.0);
            self.button(skip, "Skip tour", HudAction::CloseWelcome);
        } else {
            self.paint
                .text(left, foot + 19.0, &SMALL, "Enjoy the view.");
        }
        let middle = r.x + r.w * 0.5 - 8.0;
        for i in 0..STEPS.len() {
            let x = middle + (i as f32 - 2.0) * 13.0 - 20.0;
            let color = if i == at { GOLD } else { RAISED };
            self.paint.dot(x, foot + 15.0, 3.5, color);
        }
    }
}
