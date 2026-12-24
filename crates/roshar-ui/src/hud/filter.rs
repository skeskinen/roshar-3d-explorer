//! Which events show: by the book that tells them, or by who and what they are about. Any of these
//! can have a line of its own under the timeline.

use roshar_pack::WorldPack;

use super::{
    ACTIVE_LINE, BODY, Color, ExplorerHud, GOLD, HOVERED, HudAction, INK, LINE, MARGIN, PANEL,
    RADIUS, RAISED, SMALL, SOFT, STRONG, Sheet, TITLE,
};
use crate::painter::Rect;

/// Each of them makes the timeline higher.
const MOST_LINES: usize = 5;
pub(super) const LINE_H: f32 = 25.0;

/// For the events on lines of their own. In the order of the tags, so that Dalinar gets the colour
/// of his house and Kaladin that of the Windrunners.
const COLORS: [Color; 8] = [
    [0.36, 0.64, 1.00, 1.0],
    [1.00, 0.45, 0.42, 1.0],
    [0.98, 0.58, 0.78, 1.0],
    [0.80, 0.52, 0.96, 1.0],
    [0.45, 0.85, 0.50, 1.0],
    [1.00, 0.62, 0.30, 1.0],
    [0.40, 0.88, 0.86, 1.0],
    [0.95, 0.80, 0.36, 1.0],
];

/// Numbers are indices into `Lore::tags`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    /// An event with any of these is hidden.
    pub hidden: Vec<u16>,
    /// Tags with a line of their own, from the top.
    pub lines: Vec<u16>,
    /// The one of `lines` that next and previous keep to.
    pub locked: Option<u16>,
}

impl Filter {
    pub fn hides(&self, tags: &[u16]) -> bool {
        tags.iter().any(|t| self.hidden.contains(t))
    }

    pub(crate) fn toggle_tag(&mut self, tag: u16) {
        match self.hidden.iter().position(|&t| t == tag) {
            Some(i) => drop(self.hidden.remove(i)),
            None => {
                self.hidden.push(tag);
                self.drop_line(tag);
            }
        }
    }

    fn drop_line(&mut self, tag: u16) {
        self.lines.retain(|&t| t != tag);
        self.locked = self.locked.filter(|&t| t != tag);
    }

    /// What has a line must show. Beyond the most there can be, the oldest line goes.
    pub(crate) fn toggle_line(&mut self, tag: u16) {
        if self.lines.contains(&tag) {
            self.drop_line(tag);
            return;
        }
        self.hidden.retain(|&t| t != tag);
        if self.lines.len() == MOST_LINES {
            self.drop_line(self.lines[0]);
        }
        self.lines.push(tag);
    }

    pub(crate) fn toggle_lock(&mut self, tag: u16) {
        self.locked = (self.locked != Some(tag)).then_some(tag);
    }
}

pub(super) fn color(tag: u16) -> Color {
    COLORS[(tag as usize + 1) % COLORS.len()]
}

impl ExplorerHud {
    /// Whether the filter hides an entry. Only events can be hidden.
    pub(super) fn is_hidden(&self, world: &WorldPack, entry: usize) -> bool {
        let event = world.lore.entries[entry].event();
        event.is_some_and(|e| self.filter.hides(&e.tags))
    }

    pub(crate) fn change_filter(&mut self, change: impl FnOnce(&mut Filter)) {
        change(&mut self.filter);
        self.apply_filter();
    }

    pub(super) fn apply_filter(&mut self) {
        let filter = &self.filter;
        for mark in self.timeline.iter_mut().flat_map(|line| &mut line.marks) {
            mark.hidden = filter.hides(&mark.tags);
            mark.skipped = mark.hidden || filter.locked.is_some_and(|t| !mark.tags.contains(&t));
        }
    }

    pub(super) fn filter_sheet(&mut self, w: f32, world: &WorldPack) {
        let tags = &world.lore.tags;
        let is_person = |id: &str| world.lore.find(&format!("characters/{id}")).is_some();
        // People need two of the four columns.
        let of = |want: u8| {
            let group = |id: &str, book: bool| match (book, is_person(id)) {
                (true, _) => 0,
                (_, true) => 1,
                _ => 2,
            };
            let all = tags.iter().enumerate();
            all.filter(move |(_, t)| group(&t.id, t.book) == want)
                .map(|(i, _)| i as u16)
                .collect::<Vec<_>>()
        };
        let (books, people, stories) = (of(0), of(1), of(2));
        let half = people.len().div_ceil(2);
        let row_h = 25.0;
        // Upright phones have room for two columns, and people come under the rest.
        let upper = books.len().max(stories.len());
        let (rows, notes) = if self.slim {
            (upper + half + 1, 66.0)
        } else {
            (upper.max(half), 48.0)
        };
        let height = 82.0 + rows as f32 * row_h + notes;
        // It must not move while lines come and go under it.
        let r = self.sheet((w, MARGIN + 44.0 + height), height);
        let (left, right) = (r.x + 16.0, r.x + r.w - 16.0);
        self.paint.text(left, r.y + 30.0, &TITLE, "Events to show");
        let close = Rect::new(right - 60.0, r.y + 10.0, 60.0, 26.0);
        self.button(close, "Close", HudAction::ToggleSheet(Sheet::Filter));
        if self.filter != Filter::default() {
            let all = Rect::new(close.x - 82.0, close.y, 76.0, 26.0);
            self.button(all, "Show all", HudAction::ShowAllEvents);
        }

        // Titles are longer than names.
        let unit = (r.w - 32.0 + 12.0) / 100.0;
        let columns = [
            ("Books", 29.0, &books[..]),
            ("People", 22.0, &people[..half]),
            ("", 24.0, &people[half..]),
            ("Stories", 25.0, &stories[..]),
        ];
        let mut x = left;
        for (i, (title, share, tags)) in columns.into_iter().enumerate() {
            let mut column = share * unit;
            let mut y = r.y + 64.0;
            if self.slim {
                column = 50.0 * unit;
                let (at, under) = [(0.0, false), (0.0, true), (1.0, true), (1.0, false)][i];
                x = left + at * column;
                y += if under {
                    (upper + 1) as f32 * row_h
                } else {
                    0.0
                };
            }
            self.paint.text(x, y, &SMALL, title);
            for (k, &tag) in tags.iter().enumerate() {
                let row = Rect::new(x, y + 8.0 + k as f32 * row_h, column - 12.0, row_h - 3.0);
                self.filter_row(world, row, tag);
            }
            x += column;
        }
        let y = r.y + r.h - notes + 8.0;
        let note = "Click a name to hide or show its events, everywhere in the explorer. The dots give it \
                    a line of its own under the timeline; Only keeps Previous and Next to that line.";
        let area = Rect::new(left, y, r.w - 32.0, 0.0);
        let note = self.words(note);
        self.paint.paragraph(area, &SMALL, SOFT, &note);
    }

    fn filter_row(&mut self, world: &WorldPack, row: Rect, tag: u16) {
        let on = !self.filter.hidden.contains(&tag);
        let name = Rect::new(row.x - 4.0, row.y, row.w - 24.0, row.h);
        let bars = Rect::new(row.x + row.w - 24.0, row.y, 24.0, row.h);
        if name.contains(self.pointer) {
            self.paint.rounded(name, 4.0, HOVERED);
        }
        let mark = Rect::new(row.x, row.y + 4.0, 14.0, 14.0);
        self.paint.rounded(mark, 3.0, RAISED);
        self.paint
            .frame(mark, 3.0, if on { ACTIVE_LINE } else { SOFT });
        if on {
            let filled = Rect::new(mark.x + 3.5, mark.y + 3.5, 7.0, 7.0);
            self.paint.rounded(filled, 2.0, GOLD);
        }
        let style = BODY.color(if on { INK } else { SOFT });
        let text = world.lore.tags[tag as usize]
            .name
            .trim_start_matches("The ");
        let text = style.fit(text, name.w - 26.0);
        self.paint.text(row.x + 21.0, row.y + 16.0, &style, &text);
        self.hits.push((name, HudAction::ToggleTag(tag)));

        let lined = self.filter.lines.contains(&tag);
        if bars.contains(self.pointer) {
            self.paint.rounded(bars, 4.0, HOVERED);
        }
        let ink = if lined { color(tag) } else { SOFT };
        let y = bars.y + bars.h * 0.5;
        self.paint
            .rect(Rect::new(bars.x + 3.0, y - 0.75, 18.0, 1.5), ink);
        for x in [8.0, 16.0] {
            self.paint.dot(bars.x + x, y, 2.6, ink);
        }
        self.hits.push((bars, HudAction::ToggleLine(tag)));
    }

    /// The name of a line under the timeline, with what can be done with it.
    pub(super) fn line_head(&mut self, world: &WorldPack, x: f32, y: f32, tag: u16) {
        let name = world.lore.tags[tag as usize].name.as_str();
        let locked = self.filter.locked == Some(tag);
        let style = SMALL.color(color(tag));
        let name = style.fit(name, 116.0);
        let width = style.width(&name) + 16.0;
        let back = Rect::new(x, y + 1.0, width + 68.0, LINE_H - 3.0);
        let [red, green, blue, _] = PANEL;
        self.paint.rounded(back, 4.0, [red, green, blue, 0.97]);
        self.paint.text(x + 8.0, y + 16.5, &style, &name);
        let only = Rect::new(x + width, y + 2.0, 40.0, LINE_H - 5.0);
        let hover = only.contains(self.pointer);
        let fill = if hover { HOVERED } else { RAISED };
        self.paint.rounded(only, 4.0, fill);
        self.paint
            .frame(only, 4.0, if locked { ACTIVE_LINE } else { LINE });
        let ink = if locked { GOLD } else { INK };
        let middle = only.x + only.w * 0.5;
        self.paint
            .text_centred(middle, y + 16.5, &STRONG.sized(12.5).color(ink), "Only");
        self.hits.push((only, HudAction::LockLine(tag)));
        let away = Rect::new(only.x + 44.0, only.y, 20.0, only.h);
        if away.contains(self.pointer) {
            self.paint.rounded(away, RADIUS, HOVERED);
        }
        self.paint
            .text_centred(away.x + 10.0, y + 17.0, &BODY.color(SOFT), "×");
        self.hits.push((away, HudAction::ToggleLine(tag)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_hidden_tags_exclude_each_other() {
        let mut f = Filter::default();
        f.toggle_line(3);
        f.toggle_lock(3);
        assert_eq!((f.lines.as_slice(), f.locked), (&[3][..], Some(3)));
        f.toggle_tag(3);
        assert!(f.hides(&[1, 3]) && !f.hides(&[1]) && f.lines.is_empty() && f.locked.is_none());
        f.toggle_line(3);
        assert!(!f.hides(&[3]));
        for tag in 4..4 + MOST_LINES as u16 {
            f.toggle_line(tag);
        }
        assert_eq!((f.lines.len(), f.lines[0]), (MOST_LINES, 4));
        f.toggle_lock(4);
        f.toggle_lock(4);
        assert_eq!(f.locked, None);
    }
}
