//! Controls for thumbs on a touch screen: a stick to go with at the left, and up and down at the right.

use glam::Vec2;

use super::{ACTIVE_LINE, ExplorerHud, HOVERED, HudSnapshot, MARGIN, PANEL, SMALL, STRONG};
use crate::painter::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thumb {
    Stick,
    Up,
    Down,
}

/// What thumbs ask for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    /// To the right and ahead, not longer than 1.
    pub stick: Vec2,
    pub up: bool,
    pub down: bool,
}

impl Held {
    /// Up is 1, down -1.
    pub fn lift(&self) -> f32 {
        f32::from(self.up) - f32::from(self.down)
    }
}

const RIM: super::Color = [0.62, 0.74, 0.84, 0.5];
const STICK: f32 = 56.0;
const BUTTON: f32 = 31.0;

impl ExplorerHud {
    /// The control at a place in physical pixels. A little beside it is good enough.
    pub(crate) fn thumb_at(&self, px: f32, py: f32) -> Option<Thumb> {
        let p = Vec2::from(self.local(px, py));
        let near = |(_, at, radius): &&(Thumb, Vec2, f32)| at.distance(p) < radius + 8.0;
        self.thumbs.iter().find(near).map(|t| t.0)
    }

    /// How far a thumb at this place has moved the stick.
    pub(crate) fn stick(&self, px: f32, py: f32) -> Vec2 {
        let p = Vec2::from(self.local(px, py));
        let stick = self.thumbs.iter().find(|t| t.0 == Thumb::Stick);
        let off = stick.map_or(Vec2::ZERO, |(_, at, radius)| (p - at) / (radius * 0.8));
        // Resting in the middle does nothing.
        let far = ((off.length() - 0.12) / 0.88).clamp(0.0, 1.0);
        off.normalize_or_zero() * Vec2::new(1.0, -1.0) * far
    }

    /// Draws them over `bottom`, those at the right to the left of `right`.
    pub(super) fn thumb_controls(&mut self, right: f32, bottom: f32, snap: &HudSnapshot<'_>) {
        let held = snap.held;
        let stick = Vec2::new(MARGIN + STICK, bottom - STICK);
        let down = Vec2::new(right - BUTTON, bottom - BUTTON);
        let up = down - Vec2::Y * (2.0 * BUTTON + 12.0);
        self.disc(stick, STICK, false);
        let knob = stick + held.stick * Vec2::new(1.0, -1.0) * STICK * 0.55;
        self.disc(knob, 23.0, held.stick != Vec2::ZERO);
        let on_foot = snap.walks && !snap.soars;
        let falls = on_foot && snap.leaps;
        for (thumb, at, on, label) in [
            (
                Thumb::Up,
                up,
                held.up,
                match (on_foot, falls) {
                    (true, false) => "Jump",
                    (true, true) => "Fly",
                    _ => "Up",
                },
            ),
            (Thumb::Down, down, held.down, "Down"),
        ] {
            // Nobody on the ground goes down.
            if thumb == Thumb::Down && on_foot {
                continue;
            }
            self.disc(at, BUTTON, on);
            self.paint.text_centred(at.x, at.y + 5.0, &STRONG, label);
            self.thumbs.push((thumb, at, BUTTON));
        }
        self.thumbs.push((Thumb::Stick, stick, STICK));
        if snap.walks && held.stick == Vec2::ZERO {
            self.paint
                .text_centred(stick.x, stick.y - STICK + 15.0, &SMALL.sized(11.0), "run");
        }
    }

    fn disc(&mut self, at: Vec2, radius: f32, on: bool) {
        let r = Rect::new(at.x - radius, at.y - radius, 2.0 * radius, 2.0 * radius);
        let [red, green, blue, _] = if on { HOVERED } else { PANEL };
        self.paint.rounded(r, radius, [red, green, blue, 0.62]);
        self.paint
            .frame(r, radius, if on { ACTIVE_LINE } else { RIM });
        self.panels.push(r);
    }
}
