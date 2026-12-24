//! People to look at: all of them side by side, and one of them at moments of a movement.

use anyhow::{Context, Result, bail};
use glam::{DVec2, Vec2};
use roshar_figure::{
    Act, BLOW, Look, MEET, State, Wish, beast::Beast, sheetwing::Sheetwing, tarnback::Tarnback,
};
use roshar_gen::camera_ground_z as ground_z;
use roshar_pack::WorldPack;
use roshar_render::{
    Weather,
    figures::{Figure, Folk, Kind},
};

use crate::presets::{ShotSpec, look_at_view};

pub const STRIPS: &[&str] = &[
    "crowd",
    "stand",
    "walk",
    "run",
    "start",
    "stop",
    "turn",
    "back",
    "side",
    "talk",
    "browse",
    "basket",
    "sack",
    "post",
    "drill",
    "beast",
    "carts",
    "sit",
    "bench",
    "haul",
    "tarnbacks",
    "sheetwings",
    "duel",
    "fly",
    "fall",
    "land",
];

/// Moments in a strip.
const MOMENTS: usize = 9;

/// Level open ground, free of what grows and stands there: the middle of a stretch `half` metres to each side.
fn level_ground(world: &WorldPack, half: f64) -> DVec2 {
    // The plain south of Kholinar, away from the roads.
    let around = (world.settlements.iter())
        .find(|s| s.name == "Kholinar")
        .map_or(DVec2::new(1_615_000.0, 2_634_000.0), |s| {
            s.pos + DVec2::new(3_000.0, -14_000.0)
        });
    let rough = |at: DVec2| {
        let mut span = (f32::MAX, f32::MIN);
        for i in -4..=4 {
            for j in -2..=2 {
                let p = at + DVec2::new(i as f64, j as f64) * half / 4.0;
                let z = roshar_gen::sample_height(world, p);
                span = (span.0.min(z), span.1.max(z));
            }
        }
        span.1 - span.0
    };
    let places = (0..900).map(|k| {
        let (r, a) = ((k as f64).sqrt() * 60.0, k as f64 * 2.399_963);
        (around + DVec2::from_angle(a) * r).round()
    });
    let best = places.min_by(|a, b| rough(*a).total_cmp(&rough(*b)));
    best.unwrap_or(around)
}

/// Where people face in these pictures: a little aside from the sun.
const FACING: f64 = -0.95;

fn shot(
    world: &WorldPack,
    (name, filename, description): (&'static str, &'static str, &'static str),
    centre: DVec2,
    half: f64,
    from: DVec2,
    (aspect, time): (f32, f32),
    figures: Vec<Figure>,
) -> ShotSpec {
    const FOV: f32 = 24.0;
    let across = (FOV as f64 * 0.5).to_radians().tan() * aspect as f64;
    let away = (half / across).max(1.25 / (FOV as f64 * 0.5).to_radians().tan());
    let z = ground_z(world, centre);
    let xy = centre + from * away;
    let eye = xy.extend((z + 1.45).max(ground_z(world, xy) + 0.6));
    ShotSpec {
        name,
        filename,
        description,
        view: look_at_view(eye, centre.extend(z + 0.92), FOV, aspect, time),
        weather: Weather::default(),
        figures,
    }
}

/// Everyone side by side.
pub fn lineup(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    use Kind::*;
    const EVERYONE: [(Kind, Folk, bool); 9] = [
        (Townsman, Folk::East, false),
        (Townswoman, Folk::East, false),
        (Guard, Folk::East, false),
        (Townswoman, Folk::West, false),
        (Townsman, Folk::West, false),
        (Townsman, Folk::North, true),
        (Townswoman, Folk::North, false),
        (Townswoman, Folk::Shin, true),
        (Townsman, Folk::Shin, false),
    ];
    const COUNT: usize = EVERYONE.len();
    const APART: f64 = 0.95;
    let centre = level_ground(world, 6.0);
    let front = DVec2::from_angle(FACING);
    let figures = (0..COUNT)
        .map(|i| {
            let aside = (i as f64 - (COUNT - 1) as f64 * 0.5) * APART;
            // Not all quite straight ahead.
            let yaw = FACING + ((i * 5 % 7) as f64 - 3.0) * 0.07;
            let mut state =
                State::standing(centre + front.perp() * aside, yaw as f32, 3 + i as u32);
            state.clock = i as f64 * 1.7;
            let (kind, folk, child) = EVERYONE[i];
            match child {
                true => Figure::child(kind, folk, state),
                false => Figure::new(kind, folk, state),
            }
        })
        .collect();
    shot(
        world,
        ("lineup", "39_lineup.png", "Everyone there is, side by side"),
        centre,
        COUNT as f64 * APART * 0.5 + 0.35,
        front,
        (aspect, time),
        figures,
    )
}

/// Hundreds that walk and stand about, near and far.
fn crowd(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    const COUNT: u32 = 600;
    let centre = level_ground(world, 8.0);
    let front = DVec2::from_angle(FACING);
    let figures = (0..COUNT)
        .map(|k| {
            // Evenly over the plain behind the middle of the picture.
            let (deep, wide) = (
                (k as f64 * 0.754_877_7).fract(),
                (k as f64 * 0.569_840_3).fract(),
            );
            let deep = 150.0 * deep * deep - 4.0;
            let wide = (wide - 0.5) * (16.0 + deep * 1.1);
            let pos = centre - front * deep + front.perp() * wide;
            let yaw = k as f32 * 2.4;
            Figure::anyone(
                Folk::East,
                if k % 3 == 0 {
                    State::standing(pos, yaw, k)
                } else {
                    State::going(pos, yaw, 1.0 + 0.1 * (k % 7) as f32, k as f64 * 0.37, k)
                },
            )
        })
        .collect();
    let mut shot = shot(
        world,
        ("strip", "strip.png", "Hundreds of figures, near and far"),
        centre,
        6.0,
        front,
        (aspect, time),
        figures,
    );
    // From above, to see past the first ones.
    let above = shot.view.eye + glam::DVec3::Z * 7.0;
    let on = (centre - front * 22.0).extend(ground_z(world, centre));
    shot.view = look_at_view(above, on, 34.0, aspect, time);
    shot
}

/// Two rows of pairs: three blows as they are parried, and one of them from its start.
fn duel(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    let centre = level_ground(world, 8.0);
    let front = DVec2::from_angle(FACING);
    let along = front.perp();
    let moments = [
        (0.0, MEET as f64),
        (2.0, MEET as f64),
        (10.0, MEET as f64),
        (2.0, 0.05),
        (2.0, 0.24),
        (2.0, 0.62),
    ];
    let mut figures = Vec::new();
    for (k, (blow, share)) in moments.into_iter().enumerate() {
        let (column, row) = ((k % 3) as f64 - 1.0, (k / 3) as f64);
        let at = centre + along * (3.7 * column) - front * (3.0 * row);
        for first in [true, false] {
            let side = if first { -1.1 } else { 1.1 };
            let yaw = along.to_angle() as f32 + if first { 0.0 } else { std::f32::consts::PI };
            let mut state = State::standing(at + along * side, yaw, k as u32 * 2 + first as u32);
            state.clock = (blow + share) * BLOW;
            let folk = if first { Folk::East } else { Folk::West };
            figures.push(Figure::new(Kind::Guard, folk, state).doing(Act::Duel(first)));
        }
    }
    let mut shot = shot(
        world,
        ("strip", "strip.png", "Pairs who fight"),
        centre,
        6.0,
        front,
        (aspect, time),
        figures,
    );
    let above = shot.view.eye + glam::DVec3::Z * 1.8;
    let on = (centre - front * 1.5).extend(ground_z(world, centre) + 0.9);
    shot.view = look_at_view(above, on, 40.0, aspect, time);
    shot
}

/// Six that glide and beat their wings, from the side, below and above.
fn sheetwings(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    let centre = level_ground(world, 8.0);
    let front = DVec2::from_angle(FACING);
    let along = front.perp();
    let up = ground_z(world, centre) + 9.0;
    let figures = (0..6u32)
        .map(|k| {
            let (column, row) = ((k % 3) as f64, (k / 3) as f64);
            let at = centre + along * (4.2 * column - 4.2);
            Figure::sheetwing(Sheetwing {
                pos: at.extend(up + 1.6 - 3.2 * row),
                yaw: along.to_angle() as f32 + [0.0, -1.0, 2.2][k as usize % 3],
                climb: 0.1,
                bank: [[0.0, 0.7, -0.6], [0.8, 0.2, 0.9]][k as usize / 3][k as usize % 3],
                beat: k as f32 * 1.05,
                effort: if k % 2 == 0 { 0.9 } else { 0.2 },
                size: 1.0,
                seed: 11 + 7 * k,
            })
        })
        .collect();
    let mut shot = shot(
        world,
        ("strip", "strip.png", "Sheetwings"),
        centre,
        7.0,
        front,
        (aspect, time),
        figures,
    );
    let on = centre.extend(up);
    let eye = on + (front * 13.0).extend(0.0);
    shot.view = look_at_view(eye, on, 40.0, aspect, time);
    shot
}

/// Two that walk, one that has let itself down, and people beside them.
fn tarnbacks(world: &WorldPack, aspect: f32, time: f32) -> ShotSpec {
    let centre = level_ground(world, 16.0);
    let front = DVec2::from_angle(FACING);
    let along = front.perp();
    let places = [
        (6.0, 0.0, 0.3, 0.0),
        (-13.0, 6.0, -1.2, 0.0),
        (22.0, 20.0, 2.4, 1.0),
    ];
    let mut figures: Vec<Figure> = (places.iter().enumerate())
        .map(|(k, &(x, back, turn, down))| {
            let at = centre + along * x - front * back;
            let yaw = (along.to_angle() + turn) as f32;
            let mut b = Tarnback::standing(at, yaw, 1.0, 5 + k as u32);
            for _ in 0..600 {
                b.advance(1.1, yaw, down > 0.0, 1.0 / 60.0);
            }
            b.pos = at;
            Figure::tarnback(b)
        })
        .collect();
    for (k, (x, off)) in [(-3.0, 4.0), (-4.0, 4.4), (14.0, 3.0)]
        .into_iter()
        .enumerate()
    {
        let at = centre + along * x + front * off;
        let yaw = along.to_angle() as f32 + k as f32;
        figures.push(Figure::anyone(
            Folk::East,
            State::standing(at, yaw, 7 + k as u32),
        ));
    }
    let mut shot = shot(
        world,
        ("strip", "strip.png", "Tarnbacks"),
        centre,
        15.0,
        front,
        (aspect, time),
        figures,
    );
    let on = centre.extend(ground_z(world, centre) + 3.4);
    let eye = on + (front * 33.0).extend(0.4);
    shot.view = look_at_view(eye, on, 44.0, aspect, time);
    shot
}

/// Beasts seen from the side and the front, or with their carts.
fn beasts(world: &WorldPack, carts: bool, aspect: f32, time: f32) -> ShotSpec {
    let half = if carts { 6.4 } else { 3.6 };
    let centre = level_ground(world, half);
    let front = DVec2::from_angle(FACING);
    let along = front.perp();
    let places: &[(f64, f64, f64)] = if carts {
        &[(2.9, 0.0, 0.0), (4.2, 5.5, 0.35), (-3.6, 4.5, -2.6)]
    } else {
        &[(1.2, 0.0, 0.0), (-2.0, 1.2, -1.1)]
    };
    let figures = (places.iter().enumerate())
        .map(|(k, &(x, back, turn))| {
            let at = centre + along * x - front * back;
            let yaw = (along.to_angle() + turn) as f32;
            let mut b = Beast::standing(at, yaw, 1.0, 5 + k as u32);
            for _ in 0..240 {
                b.advance(if k == 1 { 0.0 } else { 0.9 }, yaw, 1.0 / 60.0);
            }
            let moved = at - b.pos;
            (b.pos, b.cart) = (b.pos + moved, b.cart + moved);
            Figure::drawing(b, carts)
        })
        .collect();
    shot(
        world,
        ("strip", "strip.png", "Beasts"),
        centre,
        half,
        front,
        (aspect, time),
        figures,
    )
}

/// One figure at moments of a movement, from its left to its right in the picture, seen from its side.
pub fn strip(world: &WorldPack, name: &str, aspect: f32, time: f32) -> Result<ShotSpec> {
    if name == "crowd" {
        return Ok(crowd(world, aspect, time));
    }
    if name == "duel" {
        return Ok(duel(world, aspect, time));
    }
    if name == "sheetwings" {
        return Ok(sheetwings(world, aspect, time));
    }
    if name == "tarnbacks" {
        return Ok(tarnbacks(world, aspect, time));
    }
    if name == "beast" || name == "carts" {
        return Ok(beasts(world, name == "carts", aspect, time));
    }
    if ["fly", "fall", "land"].contains(&name) {
        return Ok(aloft(world, name, aspect, time));
    }
    const APART: f64 = 1.35;
    const DT: f32 = 1.0 / 60.0;
    let i = (STRIPS.iter().position(|s| *s == name))
        .with_context(|| format!("no strip '{name}'; there are {}", STRIPS.join(", ")))?;
    let name = STRIPS[i];
    let centre = level_ground(world, 8.0);
    let ground = |p: DVec2| roshar_gen::sample_height(world, p);
    let front = DVec2::from_angle(FACING);
    // To the right in the picture.
    let right = front.perp();
    let (ahead, facing) = (right.as_vec2(), right.to_angle() as f32);
    let toward = front.to_angle() as f32;

    // How it goes before, what it wishes for, and the time between moments.
    let (before, wish, yaw, step) = match name {
        "stand" => (Vec2::ZERO, Vec2::ZERO, toward, 0.7),
        "walk" => (ahead * 1.35, ahead * 1.35, facing, 0.13),
        "run" => (ahead * 5.0, ahead * 5.0, facing, 0.085),
        "start" => (Vec2::ZERO, ahead * 4.5, facing, 0.15),
        "stop" => (ahead * 4.5, Vec2::ZERO, facing, 0.17),
        "turn" => (Vec2::ZERO, Vec2::ZERO, facing + 3.0, 0.17),
        "back" => (ahead * -1.0, ahead * -1.0, facing, 0.15),
        "side" => (ahead * 1.0, ahead * 1.0, toward, 0.13),
        "talk" | "browse" => (Vec2::ZERO, Vec2::ZERO, toward - 0.5, 0.45),
        "post" => (Vec2::ZERO, ahead * 1.3, facing - 0.6, 0.20),
        "basket" | "sack" => (ahead * 1.2, ahead * 1.2, facing - 0.6, 0.14),
        "drill" => (Vec2::ZERO, Vec2::ZERO, facing, 0.38),
        "sit" | "bench" => (Vec2::ZERO, Vec2::ZERO, facing - 0.4, 0.24),
        "haul" => (ahead * 2.3, ahead * 2.3, facing - 0.3, 0.11),
        _ => bail!("strip '{name}' has no movement"),
    };
    let act = match name {
        "talk" => Act::Talk,
        "browse" => Act::Browse,
        "basket" => Act::Basket,
        "sack" => Act::Sack,
        "post" => Act::Post,
        "drill" => Act::Drill,
        "sit" | "bench" => Act::Sit,
        "haul" => Act::Haul,
        _ => Act::Nothing,
    };
    let kind = match act {
        Act::Sack | Act::Haul => Kind::Townsman,
        Act::Post | Act::Drill | Act::Duel(_) => Kind::Guard,
        Act::Sit if name == "bench" => Kind::Guard,
        _ => Kind::Townswoman,
    };
    let mut someone = Figure::new(
        kind,
        Folk::East,
        State::standing(centre, if name == "turn" { facing } else { yaw }, 5),
    )
    .doing(act);
    someone.state.seat = if name == "bench" { 0.44 } else { 0.0 };
    let look = Look::Ahead;
    {
        let wish = Wish {
            velocity: before,
            yaw,
            look,
            // Down only then.
            act: if act == Act::Sit { Act::Nothing } else { act },
        };
        for _ in 0..240 {
            someone.state.advance(&someone.body, &wish, &ground, DT);
        }
    }
    let wish = Wish {
        velocity: wish,
        yaw,
        look,
        act,
    };
    let figures = (0..MOMENTS)
        .map(|k| {
            if k > 0 {
                for _ in 0..(step / DT).round() as u32 {
                    someone.state.advance(&someone.body, &wish, &ground, DT);
                }
            }
            let mut copy = someone;
            copy.state.pos = centre + right * (k as f64 - (MOMENTS - 1) as f64 * 0.5) * APART;
            copy
        })
        .collect();
    Ok(shot(
        world,
        ("strip", "strip.png", "One figure at moments of a movement"),
        centre,
        MOMENTS as f64 * APART * 0.5 + 0.2,
        front,
        (aspect, time),
        figures,
    ))
}

/// Someone in the air, at moments of flying off, of a long fall, or of the end of one.
fn aloft(world: &WorldPack, name: &str, aspect: f32, time: f32) -> ShotSpec {
    const APART: f64 = 1.75;
    const DT: f32 = 1.0 / 60.0;
    let centre = level_ground(world, 9.0);
    let front = DVec2::from_angle(FACING);
    let right = front.perp();
    let yaw = right.to_angle() as f32;
    let ground = roshar_gen::sample_height(world, centre);
    let mut one = Figure::new(Kind::Townsman, Folk::East, State::standing(centre, yaw, 5));
    let flies = name == "fly";
    // How high it is, the moments, and how high it is drawn.
    let (mut high, step, shown) = match name {
        "fly" => (30.0f32, 0.22, Some(0.7)),
        "fall" => (60.0, 0.36, Some(0.9)),
        _ => (60.0, 0.12, None),
    };
    let wish = |fast: f32| Wish {
        velocity: Vec2::from_angle(yaw) * fast,
        yaw,
        act: if flies { Act::Fly } else { Act::Leap },
        ..Wish::default()
    };
    let mut go = |one: &mut Figure, fast: f32| {
        let s = &mut one.state;
        if !flies && high > 0.0 {
            s.rise -= 9.81 * DT;
            high = (high + s.rise * DT).max(0.0);
            if high == 0.0 {
                s.sunk = 1.0;
            }
        }
        (s.below, s.pos) = (high, centre);
        let wish = if high > 0.0 {
            wish(fast)
        } else {
            Wish {
                yaw,
                ..Wish::default()
            }
        };
        s.advance(&one.body, &wish, &|_| 0.0, DT);
        high
    };
    if flies {
        (0..90).for_each(|_| _ = go(&mut one, 0.0));
    }
    let mut at = f32::MAX;
    while name == "land" && at > 7.0 {
        at = go(&mut one, 0.0);
    }
    let figures = (0..MOMENTS)
        .map(|k| {
            for _ in 0..(if k > 0 { step / DT } else { 0.0 }).round() as u32 {
                at = go(&mut one, if flies { 24.0 } else { 0.0 });
            }
            let mut copy = one;
            copy.state.pos = centre + right * (k as f64 - (MOMENTS - 1) as f64 * 0.5) * APART;
            copy.floor = Some(ground + shown.unwrap_or(at.min(1.4)));
            copy
        })
        .collect();
    shot(
        world,
        ("strip", "strip.png", "Someone in the air"),
        centre,
        MOMENTS as f64 * APART * 0.5 + 0.2,
        front,
        (aspect, time),
        figures,
    )
}
