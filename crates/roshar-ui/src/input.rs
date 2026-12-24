//! Input independent of any window system, and the script format that `roshar-view --input` replays.

/// Physical keys; letters, digits and punctuation as on a US keyboard, in lower case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Space,
    Shift,
    Ctrl,
    Alt,
    Enter,
    Escape,
    Backspace,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    F1,
    F2,
    F3,
}

/// One step of scripted input. Positions are pixels of the picture from its top left corner.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Move((f32, f32)),
    Click((f32, f32)),
    Drag((f32, f32), (f32, f32)),
    Wheel(f64),
    Key(Key),
    /// Typed text, for the search.
    Type(String),
    /// Hold keys for some seconds, such as `w` to fly.
    Hold(Vec<Key>, f64),
    Wait(f64),
    /// A finger goes down at the first place, to the second, stays there for some seconds and is lifted.
    Finger((f32, f32), (f32, f32), f64),
}

/// Parse steps separated by spaces: `key:m move:200,300 wheel:-3 click:200,300 hold:w:1.5
/// drag:600,300:700,320 hold:shift+w:1 wait:1 type:thaylen_city`, where `_` is a space. Fingers: `tap:200,300`,
/// `swipe:200,300:200,100`, and `thumb:100,600:100,560:2`, which is held where it went for so many seconds.
pub fn parse_steps(script: &str) -> Result<Vec<Step>, String> {
    script
        .split_whitespace()
        .map(|s| parse_step(s).ok_or_else(|| format!("invalid input step '{s}'")))
        .collect()
}

fn parse_step(s: &str) -> Option<Step> {
    let (verb, arg) = s.split_once(':')?;
    Some(match verb {
        "move" => Step::Move(point(arg)?),
        "click" => Step::Click(point(arg)?),
        "drag" => {
            let (from, to) = arg.split_once(':')?;
            Step::Drag(point(from)?, point(to)?)
        }
        "wheel" => Step::Wheel(number(arg)?),
        "key" => Step::Key(key(arg)?),
        "type" => Step::Type(arg.replace('_', " ")),
        "hold" => {
            let (k, seconds) = arg.rsplit_once(':')?;
            Step::Hold(
                k.split('+').map(key).collect::<Option<_>>()?,
                duration(seconds)?,
            )
        }
        "wait" => Step::Wait(duration(arg)?),
        "tap" => Step::Finger(point(arg)?, point(arg)?, 0.0),
        "swipe" => {
            let (from, to) = arg.split_once(':')?;
            Step::Finger(point(from)?, point(to)?, 0.0)
        }
        "thumb" => {
            let (from, rest) = arg.split_once(':')?;
            let (to, seconds) = rest.split_once(':')?;
            Step::Finger(point(from)?, point(to)?, duration(seconds)?)
        }
        _ => return None,
    })
}

fn number(s: &str) -> Option<f64> {
    s.parse().ok().filter(|v: &f64| v.is_finite())
}

fn duration(s: &str) -> Option<f64> {
    number(s).filter(|v| (0.0..=600.0).contains(v))
}

fn point(s: &str) -> Option<(f32, f32)> {
    let (x, y) = s.split_once(',')?;
    Some((number(x)? as f32, number(y)? as f32))
}

fn key(s: &str) -> Option<Key> {
    let lower = s.to_ascii_lowercase();
    let mut chars = lower.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(Key::Char(c));
    }
    Some(match lower.as_str() {
        "space" => Key::Space,
        "shift" => Key::Shift,
        "ctrl" => Key::Ctrl,
        "alt" => Key::Alt,
        "enter" => Key::Enter,
        "escape" | "esc" => Key::Escape,
        "backspace" => Key::Backspace,
        "tab" => Key::Tab,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_parse_and_reject_nonsense() {
        assert_eq!(
            parse_steps(
                "key:M  wheel:-3 click:200,300.5 hold:shift:1.5 key:: drag:1,2:3,4 type:a_b \
                 hold:shift+w:1 thumb:1,2:3,4:5"
            )
            .unwrap(),
            [
                Step::Key(Key::Char('m')),
                Step::Wheel(-3.0),
                Step::Click((200.0, 300.5)),
                Step::Hold(vec![Key::Shift], 1.5),
                Step::Key(Key::Char(':')),
                Step::Drag((1.0, 2.0), (3.0, 4.0)),
                Step::Type("a b".into()),
                Step::Hold(vec![Key::Shift, Key::Char('w')], 1.0),
                Step::Finger((1.0, 2.0), (3.0, 4.0), 5.0),
            ]
        );
        for bad in [
            "m",
            "key:nope",
            "click:3",
            "wheel:NaN",
            "hold:w",
            "wait:-1",
            "wait:1e9",
        ] {
            assert!(parse_steps(bad).is_err(), "{bad}");
        }
    }
}
