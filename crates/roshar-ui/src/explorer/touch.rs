//! Fingers on a touch screen.
//!
//! On the landscape one finger does what the left button of a mouse does, and two turn, and move forward when spread. On
//! panels a finger scrolls, and what it touches happens when it is lifted. Thumbs have controls of their own.

use super::Explorer;
use crate::hud::{Held, HudAction, Thumb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Moved,
    /// Lifted, or taken by the system for something else.
    Up,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    Thumb(Thumb),
    /// Whether it has moved so far that it scrolls.
    Panel(bool),
    /// The timeline follows a finger as it does a mouse.
    Timeline,
    Land,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Finger {
    id: u64,
    from: (f32, f32),
    at: (f32, f32),
    on: On,
}

fn apart(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Explorer {
    /// A finger at a place in physical pixels does something. `id` tells fingers apart.
    pub fn touch(&mut self, id: u64, phase: Phase, at: (f32, f32)) {
        self.hud.touch = true;
        let known = self.fingers.iter().position(|f| f.id == id);
        match (phase, known) {
            (Phase::Down, _) => self.finger_down(id, at),
            (Phase::Moved, Some(i)) => self.finger_moved(i, at),
            (Phase::Up | Phase::Cancelled, Some(i)) => self.finger_up(i, phase == Phase::Up),
            (_, None) => {}
        }
    }

    /// What thumbs ask for at the moment.
    pub(super) fn held_thumbs(&self) -> Held {
        let mut held = Held::default();
        for f in &self.fingers {
            match f.on {
                On::Thumb(Thumb::Stick) => held.stick = self.hud.stick(f.at.0, f.at.1),
                On::Thumb(Thumb::Up) => held.up = true,
                On::Thumb(Thumb::Down) => held.down = true,
                _ => {}
            }
        }
        held
    }

    fn on_land(&self) -> Vec<Finger> {
        let land = self.fingers.iter().filter(|f| f.on == On::Land);
        land.copied().collect()
    }

    fn finger_down(&mut self, id: u64, at: (f32, f32)) {
        let on = if let Some(thumb) = self.hud.thumb_at(at.0, at.1) {
            On::Thumb(thumb)
        } else if self.hud.handle_click(at.0, at.1) == Some(HudAction::HoldTimeline) {
            On::Timeline
        } else if self.hud.wants_pointer(at.0, at.1) {
            On::Panel(false)
        } else {
            On::Land
        };
        let first = !self.fingers.iter().any(|f| f.on == on);
        self.fingers.push(Finger {
            id,
            from: at,
            at,
            on,
        });
        match on {
            On::Thumb(Thumb::Up) => {
                if let Some(walker) = &mut self.walker {
                    walker.leap();
                }
            }
            On::Thumb(_) => {}
            On::Panel(_) => self.pointer_moved(Some(at)),
            On::Timeline | On::Land if first => {
                self.pointer_moved(Some(at));
                self.pointer_pressed(true);
            }
            _ => {}
        }
    }

    fn finger_moved(&mut self, i: usize, at: (f32, f32)) {
        let before = self.on_land();
        let finger = &mut self.fingers[i];
        let was = std::mem::replace(&mut finger.at, at);
        match &mut finger.on {
            On::Thumb(_) => {}
            On::Timeline => self.pointer_moved(Some(at)),
            On::Panel(scrolls) => {
                *scrolls |= apart(finger.from, at) > 8.0 * self.hud.scale;
                if *scrolls {
                    let from = finger.from;
                    self.pointer_moved(None);
                    self.hud
                        .scroll(from.0, from.1, (at.1 - was.1) / (40.0 * self.hud.scale));
                }
            }
            On::Land => {
                let now = self.on_land();
                let share = 1.0 / now.len() as f64;
                if now[0].id == self.fingers[i].id {
                    self.pointer_moved(Some(at));
                }
                let turn = |a: f32, b: f32| (a - b) as f64 * share;
                self.pointer_dragged(turn(was.0, at.0), turn(was.1, at.1));
                if let ([a, b, ..], [c, d, ..]) = (&before[..], &now[..]) {
                    let far = |a: &Finger, b: &Finger| apart(a.at, b.at).max(1.0);
                    self.wheel((far(c, d) / far(a, b)).ln() as f64 * 6.0);
                }
            }
        }
    }

    fn finger_up(&mut self, i: usize, lifted: bool) {
        let finger = self.fingers.remove(i);
        match finger.on {
            On::Thumb(_) => return,
            On::Panel(scrolled) => {
                let action = self.hud.handle_click(finger.at.0, finger.at.1);
                if let Some(action) = action.filter(|_| lifted && !scrolled) {
                    self.apply_action(action);
                }
            }
            On::Timeline => self.pointer_released(),
            On::Land => {
                if !self.on_land().is_empty() {
                    return;
                }
                self.pointer_released();
            }
        }
        // A finger that is gone points at nothing.
        self.pointer_moved(None);
    }
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::*;
    use crate::{Step, built_world, parse_steps};

    fn phone() -> Option<Explorer> {
        let mut app = Explorer::new(built_world()?, None, (780, 1688));
        app.hud.scale = 2.0;
        app.hud.touch = true;
        app.layout(None);
        Some(app)
    }

    fn run(app: &mut Explorer, steps: &str) {
        app.run(&parse_steps(steps).unwrap());
        app.layout(None);
    }

    /// The middle of what does this.
    fn tap(app: &mut Explorer, action: HudAction) {
        let at = app.hud.place_of(&action).expect("no such button");
        app.run(&[Step::Finger(at, at, 0.0)]);
        app.layout(None);
    }

    #[test]
    fn fingers_reach_everything_on_a_phone() {
        let Some(mut app) = phone() else {
            return;
        };
        // What the row has no room for is in the menu, which closes again.
        assert!(app.hud.place_of(&HudAction::ToggleRealm).is_none());
        tap(&mut app, HudAction::OpenMenu);
        assert!(app.hud.menu_open);
        run(&mut app, "tap:100,1400");
        assert!(!app.hud.menu_open);
        tap(&mut app, HudAction::OpenMenu);
        tap(&mut app, HudAction::ToggleMap);
        assert!(app.hud.map_open && !app.hud.menu_open);
        tap(&mut app, HudAction::OpenMenu);
        tap(&mut app, HudAction::ToggleHud);
        assert!(!app.hud.visible);
        tap(&mut app, HudAction::ToggleHud);
        assert!(app.hud.visible);

        // A list scrolls under a finger and does nothing else.
        tap(&mut app, HudAction::ToggleAtlas);
        let before = app.view.eye;
        let first = app.hud.place_of(&HudAction::TeleportDestination(0));
        run(&mut app, "swipe:400,900:400,600 wait:0.5");
        assert!(app.hud.place_of(&HudAction::TeleportDestination(0)) != first);
        assert!(app.hud.atlas_open && app.view.eye == before);
        tap(&mut app, HudAction::ToggleAtlas);

        // What a keyboard on the screen has is what is looked for.
        assert_eq!(app.hud.typing(), None);
        tap(&mut app, HudAction::ToggleSearch);
        assert_eq!(app.hud.typing(), Some(""));
        app.retype("Urithi");
        app.retype("Urithiru");
        assert_eq!(app.hud.typing(), Some("Urithiru"));
        app.key_pressed(crate::Key::Enter, false);
        assert!(app.hud.entry().is_some() && app.hud.typing().is_none());
    }

    #[test]
    fn thumbs_walk_and_fly() {
        let Some(mut app) = phone() else {
            return;
        };
        app.view.eye = DVec3::new(4_107_632.0, 1_700_768.0, 0.0);
        app.view.eye.z = app.realm.ground(&app.world, app.view.eye.truncate()) + 40.0;
        (app.view.yaw, app.view.pitch) = (1.5, -1.2);
        app.layout(None);
        let spot = |app: &Explorer, thumb| {
            let at = app.hud.thumbs().iter().find(|t| t.0 == thumb).unwrap().1;
            at * app.hud.scale
        };
        // The stick goes ahead, that is down here, while another finger turns the view.
        let (stick, high) = (spot(&app, Thumb::Stick), app.view.eye.z);
        app.touch(1, Phase::Down, stick.into());
        app.touch(1, Phase::Moved, (stick.x, stick.y - 60.0));
        app.touch(2, Phase::Down, (400.0, 800.0));
        app.touch(2, Phase::Moved, (300.0, 800.0));
        // The land follows the finger to the left, so that one looks to the right.
        assert!(app.view.yaw < 1.4);
        app.run(&[Step::Wait(0.3)]);
        assert!(app.view.eye.z < high - 3.0);
        app.touch(1, Phase::Up, stick.into());
        app.touch(2, Phase::Up, (300.0, 800.0));
        app.run(&[Step::Wait(0.5)]);
        let still = app.view.eye;
        app.run(&[Step::Wait(0.5)]);
        assert!(app.view.eye.distance(still) < 0.1);
        // Two fingers that go apart go ahead.
        app.touch(1, Phase::Down, (300.0, 800.0));
        app.touch(2, Phase::Down, (400.0, 800.0));
        app.touch(2, Phase::Moved, (600.0, 800.0));
        assert!(app.view.eye.distance(still) > 3.0);
        app.touch(1, Phase::Up, (300.0, 800.0));
        app.touch(2, Phase::Cancelled, (600.0, 800.0));

        tap(&mut app, HudAction::ToggleWalk);
        run(&mut app, "wait:6");
        assert!(app.walker.is_some());
        // Up is there to jump, and again to fly; only then there is a way down.
        assert!(app.hud.thumbs().len() == 2);
        let up = spot(&app, Thumb::Up);
        app.run(&[Step::Finger(up.into(), up.into(), 0.1)]);
        app.run(&[Step::Finger(up.into(), up.into(), 1.5)]);
        app.layout(None);
        assert!(app.walker.as_ref().unwrap().flies());
        let down = spot(&app, Thumb::Down);
        app.run(&[Step::Finger(down.into(), down.into(), 6.0)]);
        assert!(!app.walker.as_ref().unwrap().is_in_air());
        assert!(app.fingers.is_empty());
    }
}
