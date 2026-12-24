//! Movement is measured: still pictures hide what is wrong with it.

use glam::{DVec2, DVec3, Vec2, Vec3, dvec2};

use crate::skeleton::{ANKLE, BALL, HEEL};
use crate::*;

const DT: f32 = 1.0 / 60.0;

type Ground = fn(DVec2) -> f32;

const GROUNDS: [(&str, Ground); 6] = [
    ("flat", |_| 0.0),
    ("up", |p| 0.30 * p.x as f32),
    ("down", |p| -0.30 * p.x as f32),
    ("across", |p| 0.22 * p.y as f32),
    ("stairs", |p| 0.17 * (p.x / 0.32).floor() as f32),
    ("rough", |p| {
        (0.10 * (p.x * 1.3).sin() * (p.y * 1.1 + 0.4).cos() + 0.03 * (p.x * 3.1 + p.y * 2.3).sin())
            as f32
    }),
];

/// The worst of everything over some seconds of movement.
#[derive(Debug, Default)]
struct Worst {
    /// Way a foot slides during one stand, and its distance from the ground, above and below.
    slide: f32,
    hover: f32,
    sink: f32,
    /// How far a foot dips into the ground on its way through the air.
    trip: f32,
    /// Least and greatest bend of knees and elbows, radians.
    knee: (f32, f32),
    elbow: (f32, f32),
    /// Elbows bend the forearm forward and up.
    elbows_back: bool,
    /// Jolts: change of a joint's way from frame to frame, against the hips, and of its turning.
    jolt: f32,
    spin: f32,
    /// Jolt of the head in the world.
    head: f32,
    /// Closest that a wrist comes to the middle of the trunk, and one foot to the other.
    wrist: f32,
    feet: f32,
    at: [f32; 6],
}

fn bend(p: &Pose, a: Joint, b: Joint, fold: f32) -> f32 {
    let (a, b) = (p.joint(a).rot, p.joint(b).rot);
    let d = (a.inverse() * b) * Vec3::NEG_Z;
    (fold * -d.x).atan2(-d.z)
}

fn apart(a: [DVec3; 2], b: [DVec3; 2]) -> f32 {
    let mut least = f64::MAX;
    for i in 0..=8 {
        for j in 0..=8 {
            let (p, q) = (
                a[0].lerp(a[1], i as f64 / 8.0),
                b[0].lerp(b[1], j as f64 / 8.0),
            );
            least = least.min(p.distance(q));
        }
    }
    least as f32
}

/// Follow a figure for some seconds while `wish` says what it is to do.
fn measure(
    body: &Body,
    ground: Ground,
    mut s: State,
    time: f32,
    dt: f32,
    wish: impl Fn(f32) -> Wish,
) -> Worst {
    let mut w = Worst {
        knee: (9.0, -9.0),
        elbow: (9.0, -9.0),
        wrist: 9.0,
        feet: 9.0,
        elbows_back: true,
        ..Worst::default()
    };
    let scale = body.scale();
    let mut f = Follower::default();
    let mut last: Vec<Pose> = Vec::new();
    let mut slid = [0.0f32; 2];
    let mut stood = [false; 2];
    for k in 0..(time / dt) as usize {
        let t = k as f32 * dt;
        s.advance(body, &wish(t), &ground, dt);
        let p = f.follow(&s, body, &ground, dt);
        assert!(
            p.joints
                .iter()
                .all(|j| j.pos.is_finite() && j.rot.is_normalized())
        );
        let soles = [(Joint::FootL, 0), (Joint::FootR, 1)].map(|(j, side)| {
            let foot = p.joint(j);
            let spot = |x: f32| p.at(j) + (foot.rot * Vec3::new(x, 0.0, -ANKLE) * scale).as_dvec3();
            let (heel, ball) = (spot(HEEL), spot(BALL));
            let over = [heel, ball].map(|q| (q.z - ground(q.truncate()) as f64) as f32);
            let low = over[0].min(over[1]);
            let stands = f.stands(side);
            if stands {
                if low > w.hover {
                    (w.hover, w.at[0]) = (low, t);
                }
                w.sink = w.sink.max(-low);
            } else {
                w.trip = w.trip.max(-low);
            }
            (heel, ball, stands)
        });
        if let Some(q) = last.last() {
            for (k, j) in [Joint::FootL, Joint::FootR].into_iter().enumerate() {
                let foot = q.joint(j);
                let old =
                    |x: f32| q.at(j) + (foot.rot * Vec3::new(x, 0.0, -ANKLE) * scale).as_dvec3();
                if soles[k].2 && stood[k] {
                    let way = old(HEEL)
                        .distance(soles[k].0)
                        .min(old(BALL).distance(soles[k].1));
                    slid[k] += way as f32;
                } else {
                    slid[k] = 0.0;
                }
                if slid[k] > w.slide {
                    (w.slide, w.at[1]) = (slid[k], t);
                }
                stood[k] = soles[k].2;
            }
        }
        w.feet = w
            .feet
            .min(apart([soles[0].0, soles[0].1], [soles[1].0, soles[1].1]));
        for (a, b, fold) in [
            (Joint::ThighL, Joint::ShinL, 1.0),
            (Joint::ThighR, Joint::ShinR, 1.0),
        ] {
            let x = bend(&p, a, b, fold);
            w.knee = (w.knee.0.min(x), w.knee.1.max(x));
        }
        for (a, b, c) in [
            (Joint::UpperArmL, Joint::ForearmL, Joint::HandL),
            (Joint::UpperArmR, Joint::ForearmR, Joint::HandR),
        ] {
            let (upper, fore) = (p.at(b) - p.at(a), p.at(c) - p.at(b));
            let hinge = upper.cross(fore).as_vec3();
            w.elbows_back &= hinge.dot(p.joint(Joint::Chest).rot * Vec3::Y) < 0.0;
            let x = bend(&p, a, b, -1.0);
            w.elbow = (w.elbow.0.min(x), w.elbow.1.max(x));
        }
        let trunk = [p.at(Joint::Pelvis), p.at(Joint::Neck)];
        for j in [Joint::HandL, Joint::HandR] {
            w.wrist = w.wrist.min(apart([p.at(j), p.at(j)], trunk));
        }
        if let [.., a, b] = &last[..] {
            for j in Joint::ALL {
                let rel = |p: &Pose| (p.at(j) - p.at(Joint::Pelvis)).as_vec3();
                let jolt = (rel(&p) - rel(b) * 2.0 + rel(a)).length();
                if jolt > w.jolt {
                    (w.jolt, w.at[2], w.at[3]) = (jolt, t, j as u8 as f32);
                }
                let turn = |p: &Pose, q: &Pose| {
                    let d = p.joint(j).rot * q.joint(j).rot.inverse();
                    if d.w < 0.0 {
                        (-d).to_scaled_axis()
                    } else {
                        d.to_scaled_axis()
                    }
                };
                let spin = (turn(&p, b) - turn(b, a)).length();
                if spin > w.spin {
                    (w.spin, w.at[4], w.at[5]) = (spin, t, j as u8 as f32);
                }
            }
            let h = Joint::Head;
            w.head = w
                .head
                .max((p.at(h) - b.at(h) * 2.0 + a.at(h)).length() as f32);
        }
        last.push(p);
    }
    w
}

fn east(speed: f32) -> Wish {
    Wish {
        velocity: Vec2::X * speed,
        ..Wish::default()
    }
}

fn show(w: &Worst) -> String {
    let mm = |x: f32| (x * 1e3).round();
    let deg = |x: (f32, f32)| (x.0.to_degrees().round(), x.1.to_degrees().round());
    format!(
        "slide {} hover {} sink {} trip {} mm, knee {:?} elbow {:?}, jolt {} head {} mm, spin {:.0}, wrist {} feet {} mm, at {:?}",
        mm(w.slide),
        mm(w.hover),
        mm(w.sink),
        mm(w.trip),
        deg(w.knee),
        deg(w.elbow),
        mm(w.jolt),
        mm(w.head),
        w.spin.to_degrees(),
        mm(w.wrist),
        mm(w.feet),
        w.at
    )
}

/// What holds for all movement on any ground.
fn check(what: &str, w: &Worst, scale: f32) {
    // Over a whole stand. In the frame where the weight goes from heel to ball neither is quite still.
    let ok = w.slide < 0.007
        && w.hover < 0.02
        && w.sink < 0.02
        && w.knee.0 > -0.01
        && w.knee.1 < 151f32.to_radians()
        && w.elbow.0 > 0.0
        && w.elbow.1 < 151f32.to_radians()
        && w.elbows_back
        && w.wrist > 0.11 * scale
        && w.feet > 0.04 * scale;
    assert!(ok, "{what}: {}", show(w));
}

const SPEEDS: [f32; 10] = [0.0, 0.3, 0.8, 1.4, 2.0, 2.6, 3.6, 5.0, 7.0, 9.5];

/// Steady movement is without a jolt too: the head goes evenly, and nothing jumps against the hips.
#[test]
fn walks_and_runs_on_slopes_without_sliding() {
    let mut bad = Vec::new();
    for (height, build) in [(1.75, 1.0), (1.1, 0.85), (2.1, 1.25)] {
        let body = Body {
            height_m: height,
            build,
            ..Body::default()
        };
        for (name, ground) in GROUNDS.into_iter().filter(|g| g.0 != "stairs") {
            for v in SPEEDS {
                if v > 5.5 && ["up", "down"].contains(&name) {
                    // `advance` does not let it go that fast there.
                    continue;
                }
                let v = v * body.scale().sqrt();
                let s = State::going(dvec2(0.1, 0.0), 0.0, v, 0.0, 3);
                let w = measure(&body, ground, s, 4.0, DT, |_| east(v));
                let what = format!("{height} m, {name}, {v} m/s");
                check(&what, &w, body.scale());
                // On rough ground no two steps are alike, less so the shorter the legs.
                let head = if name == "rough" { 0.028 } else { 0.018 };
                let calm =
                    w.head < head && w.trip < 0.01 && w.jolt < 0.16 * body.scale() + 0.02 * v;
                if !calm {
                    bad.push(format!("{what}: {}", show(&w)));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn climbs_steps() {
    let body = Body::default();
    for v in [0.8, 1.4, 2.0, 3.6] {
        for way in [1.0, -1.0] {
            let s = State::going(
                dvec2(0.1, 0.0),
                if way > 0.0 { 0.0 } else { std::f32::consts::PI },
                v,
                0.0,
                3,
            );
            let wish = Wish {
                yaw: s.yaw,
                velocity: s.velocity,
                ..Wish::default()
            };
            let w = measure(&body, GROUNDS[4].1, s, 4.0, DT, |_| wish);
            let what = format!("steps, {} m/s", v * way);
            check(&what, &w, 1.0);
            assert!(w.trip < 0.08 && w.head < 0.15, "{what}: {}", show(&w));
        }
    }
}

#[test]
fn changes_without_a_jump() {
    fn turn(yaw: f32, v: f32) -> Wish {
        Wish {
            yaw,
            velocity: Vec2::from_angle(yaw) * v,
            ..Wish::default()
        }
    }
    fn face(velocity: Vec2) -> Wish {
        Wish {
            velocity,
            ..Wish::default()
        }
    }
    type Say = fn(f32) -> Wish;
    // Each with the most the head may jolt, metres from frame to frame.
    let says: [(&str, f32, Say); 9] = [
        ("start and stop", 0.03, |t| {
            east(if t > 0.5 && t < 3.0 { 1.4 } else { 0.0 })
        }),
        ("run and stop", 0.05, |t| {
            east(if t > 0.5 && t < 3.0 { 6.0 } else { 0.0 })
        }),
        ("gears", 0.05, |t| {
            east([0.0, 1.4, 3.6, 9.5, 2.0, 0.5, 0.0][(t as usize).min(6)])
        }),
        ("turn on the spot", 0.01, |t| {
            turn(if t > 0.5 { 2.8 } else { 0.0 }, 0.0)
        }),
        ("bend", 0.03, |t| turn((t - 1.0).clamp(0.0, 3.0), 2.0)),
        ("back", 0.05, |t| {
            face(Vec2::X * if t < 2.0 { 1.2 } else { -1.0 })
        }),
        ("side", 0.01, |_| face(Vec2::Y * 0.9)),
        ("turn back", 0.06, |t| {
            if t < 2.0 {
                turn(0.0, 1.4)
            } else {
                turn(3.1, 1.4)
            }
        }),
        ("turn back running", 0.17, |t| {
            if t < 2.0 {
                turn(0.0, 3.6)
            } else {
                turn(3.1, 3.6)
            }
        }),
    ];
    for (what, head, say) in says {
        for (ground, rough) in [(GROUNDS[0].1, false), (GROUNDS[5].1, true)] {
            for dt in [DT, 2.0 * DT] {
                let s = State::standing(DVec2::ZERO, 0.0, 5);
                let w = measure(&Body::default(), ground, s, 7.0, dt, say);
                let what = format!("{what}, rough {rough}, {dt:.3} s");
                // The body turns over a foot that is coming down; it may roll a little further then.
                let slide = if what.contains("back") || dt > DT {
                    w.slide - 0.03
                } else {
                    w.slide - 0.005
                };
                check(&what, &Worst { slide, ..w }, 1.0);
                // Twice the time between frames, four times the change of the way.
                let share = (dt / DT).powi(2);
                assert!(
                    w.head < head * share && w.jolt < 0.32 * share,
                    "{what}: {}",
                    show(&w)
                );
            }
        }
    }
}

/// Having stopped, both feet stand side by side, and stay there.
#[test]
fn comes_to_rest() {
    for v in [0.5, 1.4, 5.0] {
        for stop in 0..8 {
            let body = Body::default();
            let mut s = State::standing(DVec2::ZERO, 0.0, 7);
            let mut f = Follower::default();
            let mut feet = [[DVec3::ZERO; 2]; 2];
            for k in 0..420 {
                let t = k as f32 * DT;
                s.advance(
                    &body,
                    &east(if t < 1.5 + 0.1 * stop as f32 { v } else { 0.0 }),
                    &|_| 0.0,
                    DT,
                );
                let p = f.follow(&s, &body, &|_| 0.0, DT);
                if k >= 418 {
                    feet[k - 418] = [p.at(Joint::FootL), p.at(Joint::FootR)];
                }
            }
            assert_eq!(s.velocity, Vec2::ZERO);
            let [l, r] = feet[1];
            assert!((0..2).all(|k| feet[0][k].distance(feet[1][k]) < 1e-4));
            assert!(
                (l.x - r.x).abs() < 0.07 && l.y - r.y > 0.12,
                "{v} {stop}: {l} {r}"
            );
        }
    }
}

/// Crowds have no follower: a state alone gives the pose, always the same one, and near that of the follower.
#[test]
fn the_same_state_gives_the_same_pose() {
    let body = Body::default();
    let ground = GROUNDS[5].1;
    for v in SPEEDS {
        let mut s = State::going(DVec2::ZERO, 0.4, v, 0.0, 11);
        let wish = Wish {
            yaw: 0.4,
            velocity: s.velocity,
            ..Wish::default()
        };
        let mut f = Follower::default();
        for k in 0..240 {
            s.advance(&body, &wish, &ground, DT);
            let (p, q) = (pose(&s, &body, &ground), f.follow(&s, &body, &ground, DT));
            assert_eq!(p, pose(&s.clone(), &body, &ground));
            for j in [Joint::FootL, Joint::FootR] {
                let off = p.at(j).distance(q.at(j));
                assert!(off < 0.13, "{v} m/s, frame {k}: {j:?} off by {off:.3} m");
            }
        }
    }
}

/// Looks where it is told, within what a neck can do.
#[test]
fn looks_at_things() {
    let body = Body::default();
    for a in 0..16 {
        let a = a as f64 * 0.39 - 3.0;
        let mut s = State::standing(DVec2::ZERO, 0.0, 1);
        s.look = Look::At(dvec2(a.cos() * 4.0, a.sin() * 4.0).extend(1.6));
        let p = pose(&s, &body, &|_| 0.0);
        let face = p.joint(Joint::Head).rot * Vec3::X;
        let turned = face.truncate().to_angle();
        let want = a as f32;
        if want.abs() < 1.2 {
            assert!((turned - want).abs() < 0.08, "{turned} for {want}");
        }
        assert!(turned.abs() < 1.45);
    }
}

/// A walker's foot clears flat ground by little: high in the middle of its way with the heel up, low before it lands.
#[test]
fn walks_without_high_steps() {
    let body = Body::default();
    for k in 0..32 {
        let phase = k as f64 / 32.0;
        let s = State::going(DVec2::ZERO, 0.0, 1.35, phase, 5);
        let p = pose(&s, &body, &|_| 0.0);
        let thigh = (p.at(Joint::ShinL) - p.at(Joint::ThighL)).as_vec3();
        let (lean, ankle) = (thigh.x.atan2(-thigh.z).to_degrees(), p.at(Joint::FootL).z);
        assert!(
            lean < 50.0 && ankle < 0.28,
            "{phase}: {lean} degrees, {ankle} m"
        );
        assert!(phase < 0.9 || ankle < 0.15, "{phase}: ankle at {ankle} m");
    }
}

/// Arms stay within what they can do, and nothing jumps, while figures go from one action to the next.
#[test]
fn acts_without_a_jump() {
    use Act::*;
    const ALL: [Act; 10] = [
        Nothing,
        Talk,
        Browse,
        Basket,
        Sack,
        Post,
        Drill,
        Duel(true),
        Sit,
        Haul,
    ];
    for (k, act) in ALL.into_iter().enumerate() {
        for next in ALL {
            for v in [0.0, 1.3] {
                if v > 0.0
                    && [act, next]
                        .iter()
                        .any(|a| matches!(a, Drill | Duel(_) | Sit))
                {
                    continue;
                }
                let body = Body::default();
                let s = State::standing(DVec2::ZERO, 0.0, 3 + k as u32);
                let w = measure(&body, GROUNDS[0].1, s, 9.0, DT, |t| Wish {
                    act: if t < 4.0 { act } else { next },
                    ..east(v)
                });
                let what = format!("{act:?} to {next:?} at {v} m/s");
                println!("{what}: {}", show(&w));
                check(&what, &w, 1.0);
                assert!(w.jolt < 0.20, "{what}: {}", show(&w));
            }
        }
    }
}

/// Down on a bench or on the ground, and up again.
#[test]
fn sits_down_and_gets_up() {
    let body = Body::default();
    for seat in [0.0, 0.25, 0.44] {
        let mut s = State::standing(DVec2::ZERO, 0.0, 4);
        s.seat = seat;
        let w = measure(&body, GROUNDS[0].1, s, 9.0, DT, |t| Wish {
            act: if t > 1.0 && t < 5.0 {
                Act::Sit
            } else {
                Act::Nothing
            },
            // It would rather go at once, but has to get up.
            ..east(if t > 5.0 { 1.3 } else { 0.0 })
        });
        println!("{seat}: {}", show(&w));
        check("sit", &w, 1.0);
        // The first step is as sudden as any.
        assert!(w.jolt < 0.10 && w.head < 0.02, "{seat}: {}", show(&w));
        (s.act, s.sat) = (Act::Sit, 1.0);
        let p = pose(&s, &body, &|_| 0.0);
        let hips = p.joint(Joint::Pelvis).pos.z;
        assert!((hips - seat - 0.10).abs() < 0.05, "{hips} over {seat}");
    }
}

/// In a fight they go forward and back while they thrust.
#[test]
fn fights_on_its_feet() {
    let s = State::standing(DVec2::ZERO, 0.0, 9);
    let w = measure(&Body::default(), GROUNDS[5].1, s, 20.0, DT, |t| Wish {
        act: Act::Drill,
        ..east(0.45 * (1.1 * t).sin())
    });
    // As for all changes of speed.
    let slide = w.slide - 0.005;
    check("fight", &Worst { slide, ..w }, 1.0);
    assert!(w.jolt < 0.10 && w.head < 0.03);
}

/// Both hands of a spearman are on the shaft, which points ahead, and the wrists are not bent too far.
#[test]
fn holds_a_spear() {
    let body = Body::default();
    for (act, both) in [(Act::Post, false), (Act::Drill, true)] {
        for k in 0..60 {
            let mut s = State::standing(DVec2::ZERO, 0.0, 1);
            (s.act, s.clock) = (act, k as f64 * 3.8 / 60.0);
            let p = pose(&s, &body, &|_| 0.0);
            let shaft = p.joint(Joint::Held);
            let along = shaft.rot * Vec3::Z;
            for (hand, fore, side) in [
                (Joint::HandR, Joint::ForearmR, -1.0f32),
                (Joint::HandL, Joint::ForearmL, 1.0),
            ] {
                if side > 0.0 && !both {
                    continue;
                }
                let h = p.joint(hand);
                let palm = h.pos + h.rot * Vec3::new(0.0, side * -0.0315, -0.080);
                let off = palm - shaft.pos;
                let off = (off - along * off.dot(along)).length();
                let across = (h.rot * Vec3::X).angle_between(along).to_degrees();
                let wrist = h.rot.angle_between(p.joint(fore).rot).to_degrees();
                println!(
                    "{act:?} {k} {hand:?}: off {off:.3} across {across:.0} wrist {wrist:.0} {along:.2}"
                );
                assert!(off < 0.02 && across < 55.0 && wrist < 105.0);
            }
            assert!(if both {
                along.x > 0.3 && along.y.abs() < 0.35
            } else {
                along.z > 0.99
            });
        }
    }
}

/// The shafts of two who fight meet when one strikes and the other parries, and nobody is hit.
#[test]
fn blows_meet() {
    let shaft = |p: &Pose| {
        let held = p.joint(Joint::Held);
        let end = |z: f32| p.origin + (held.pos + held.rot * Vec3::Z * z).as_dvec3();
        (end(-1.2), end(1.1))
    };
    for n in 0..12 {
        for (tall, small) in [(1.80, 1.68), (1.74, 1.74), (1.68, 1.80)] {
            let fighter = |first: bool, height_m: f32, clock: f64| {
                let at = DVec2::X * if first { 0.0 } else { 2.2 };
                let yaw = if first { 0.0 } else { std::f32::consts::PI };
                let mut s = State::standing(at, yaw, 1);
                (s.act, s.clock) = (Act::Duel(first), clock);
                let body = Body {
                    height_m,
                    ..Body::default()
                };
                pose(&s, &body, &|_| 0.0)
            };
            let (mut least, mut body) = (f64::MAX, f64::MAX);
            for k in 0..70 {
                let u = k as f64 / 70.0;
                let clock = (n as f64 + u) * crate::act::BLOW;
                let (a, b) = (fighter(true, tall, clock), fighter(false, small, clock));
                let ((a0, a1), (b0, b1)) = (shaft(&a), shaft(&b));
                let mut near = f64::MAX;
                for i in 0..=60 {
                    for j in 0..=60 {
                        let p = a0.lerp(a1, i as f64 / 60.0);
                        near = near.min(p.distance(b0.lerp(b1, j as f64 / 60.0)));
                    }
                }
                if (u - crate::act::MEET as f64).abs() < 0.06 {
                    least = least.min(near);
                }
                for (tip, other) in [(a1, &b), (b1, &a)] {
                    for j in [Joint::Head, Joint::Chest, Joint::Pelvis] {
                        let far = tip.distance(other.at(j));
                        body = body.min(far);
                    }
                }
            }
            println!("blow {n} at {tall} and {small}: shafts {least:.3} apart, body {body:.2}");
            assert!(least < 0.09 && body > 0.3);
        }
    }
}

/// A beast's feet stay where they stand, and reach the ground, while it walks, turns and stops; the cart stays behind.
#[test]
fn a_beast_treads_firmly() {
    use crate::beast::{Beast, Part, SHAFT, SHIN, Treader, leg};
    for (name, ground) in GROUNDS {
        if name == "stairs" {
            continue;
        }
        // Carts keep to slopes half as steep.
        let ground = |p: DVec2| 0.5 * ground(p);
        let mut b = Beast::standing(DVec2::ZERO, 0.0, 1.0, 3);
        let mut f = Treader::default();
        let mut last: Vec<Pose> = Vec::new();
        let (mut jolt, mut off, mut at, mut slack) = (0.0f32, 0.0f32, 0.0, 0.0f32);
        let mut stood = [None::<DVec3>; 6];
        for n in 0..60 * 40 {
            let t = n as f32 * DT;
            let go = if t < 2.0 || (20.0..26.0).contains(&t) {
                0.0
            } else {
                0.9
            };
            b.advance(go, if t < 10.0 { 0.0 } else { 2.5 }, DT);
            let p = f.follow(&b, &ground, DT);
            assert!(
                p.joints
                    .iter()
                    .all(|j| j.pos.is_finite() && j.rot.is_normalized())
            );
            for (k, stood) in stood.iter_mut().enumerate() {
                let (foot, stands) = f.foot(k);
                if !stands {
                    *stood = None;
                    continue;
                }
                assert!(stood.is_none_or(|s| s == foot), "{name}: foot {k} slides");
                *stood = Some(foot);
                let shin = p.joints[leg(k)[1]];
                let end = p.origin + (shin.pos + shin.rot * Vec3::NEG_Z * SHIN).as_dvec3();
                let miss = (end - foot - DVec3::Z * 0.06).length() as f32;
                if miss > off {
                    (off, at) = (miss, t);
                }
            }
            if let [.., q, r] = &last[..] {
                for j in 0..JOINTS {
                    // Against the body; wheels go round.
                    let rel = |p: &Pose| p.joints[j].pos;
                    if j != Part::Wheels as usize {
                        jolt = jolt.max((rel(&p) - rel(r) * 2.0 + rel(q)).length());
                    }
                }
            }
            // To where the shaft is tied, behind the rear.
            let (cart, rear) = (p.joints[Part::Cart as usize], p.joints[Part::Rear as usize]);
            let tied = rear.pos + rear.rot * Vec3::NEG_X * 0.85;
            let shaft = tied.truncate().distance(cart.pos.truncate());
            slack = slack.max((shaft - SHAFT).abs());
            last.push(p);
        }
        println!("{name}: jolt {jolt:.3}, feet off by {off:.3} at {at:.1} s, shaft by {slack:.3}");
        assert!(
            jolt < 0.035 && off < 0.012 && slack < 0.06,
            "{name}: jolt {jolt}, off {off} at {at}"
        );
        assert!(b.pos.length() > 10.0);
    }
}

/// The feet of a tarnback stand still, its legs reach them, its knees stay over its hips and its belly off the ground.
#[test]
fn a_tarnback_treads_firmly() {
    use crate::tarnback::{LEGS, LOWER, Part, SOLE, Tarnback, Treader, leg};
    let mut fails = Vec::new();
    for (name, ground) in GROUNDS {
        if name == "stairs" {
            continue;
        }
        // They keep to gentle slopes.
        let ground = |p: DVec2| 0.6 * ground(p);
        let mut b = Tarnback::standing(DVec2::ZERO, 0.0, 1.0, 5);
        let mut f = Treader::default();
        let mut last: Vec<Pose> = Vec::new();
        let (mut jolt, mut off, mut low) = (0.0f32, 0.0f32, f32::MAX);
        let mut stood = [None::<DVec3>; LEGS];
        for n in 0..60 * 100 {
            let t = n as f32 * DT;
            let go = if t < 3.0 { 0.0 } else { 1.1 };
            let rests = (50.0..70.0).contains(&t);
            b.advance(go, if t < 25.0 { 0.0 } else { 2.0 }, rests, DT);
            let p = f.follow(&b, &ground, DT);
            for (k, stood) in stood.iter_mut().enumerate() {
                let (foot, stands) = f.foot(k);
                let [upper, lower] = leg(k).map(|j| p.joints[j]);
                assert!(lower.pos.z > upper.pos.z, "{name}: knee {k} hangs at {t} s");
                if !stands {
                    *stood = None;
                    continue;
                }
                assert!(stood.is_none_or(|s| s == foot), "{name}: foot {k} slides");
                *stood = Some(foot);
                let end = p.origin + (lower.pos + lower.rot * Vec3::NEG_Z * LOWER).as_dvec3();
                off = off.max((end - foot - DVec3::Z * SOLE as f64).length() as f32);
            }
            let shell = p.origin + p.joints[Part::Shell as usize].pos.as_dvec3();
            low = low.min(shell.z as f32 - ground(shell.truncate()));
            if let [.., q, r] = &last[..] {
                for j in 0..JOINTS {
                    let rel = |p: &Pose| p.joints[j].pos;
                    jolt = jolt.max((rel(&p) - rel(r) * 2.0 + rel(q)).length());
                }
            }
            last.push(p);
        }
        println!("{name}: jolt {jolt:.3}, feet off by {off:.3}, shell {low:.2} m high at least");
        if !(jolt < 0.05 && off < 0.02 && low > 0.9) {
            fails.push(name);
        }
        assert!(b.pos.length() > 30.0);
    }
    assert!(fails.is_empty(), "{fails:?}");
}

/// Off the ground, over the top and down onto its feet, standing, walking or running.
#[test]
fn leaps_and_lands() {
    const G: f32 = 9.81;
    let body = Body::default();
    for v in [0.0f32, 1.4, 4.0] {
        let mut s = State::going(DVec2::ZERO, 0.0, v.max(0.01), 0.1, 6);
        let mut follower = Follower::default();
        let (mut z, mut most, mut top, mut under) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut act = Act::Nothing;
        let mut before: Option<[[DVec3; 3]; 2]> = None;
        for frame in 0..180 {
            if frame == 60 {
                (act, s.rise) = (Act::Leap, 3.4);
            }
            if act == Act::Leap {
                s.rise -= G * DT;
                z += s.rise * DT;
                if z <= 0.0 {
                    (act, s.rise, z) = (Act::Nothing, 0.0, 0.0);
                }
            }
            let wish = Wish { act, ..east(v) };
            let ground = |_: DVec2| z;
            s.advance(&body, &wish, &ground, DT);
            let p = follower.follow(&s, &body, &ground, DT);
            let now = [Joint::Head, Joint::HandL, Joint::FootR].map(|j| p.at(j));
            if let Some([a, b]) = before {
                // How far each is from where it would have gone on to.
                for k in 0..3 {
                    let d = (now[k] - (b[k] * 2.0 - a[k])).length() as f32;
                    if frame > 20 {
                        most = most.max(d);
                    }
                }
                before = Some([b, now]);
            } else {
                before = Some([now, now]);
            }
            top = top.max(p.at(Joint::Head).z as f32);
            let low = [Joint::FootL, Joint::FootR].map(|j| p.at(j).z as f32);
            under = under.min(low[0].min(low[1]));
        }
        println!("{v} m/s: jolt {most:.3} m, head up to {top:.2} m, ankle down to {under:.3} m");
        assert!(top > 2.0, "{top}");
        assert!(under > -0.01, "{under}");
        assert!(most < 0.12, "{v}: {most}");
    }
}

/// A long fall and a hard landing, then up, away through the air, and down again. No limb jumps, and none goes into the
/// ground.
#[test]
fn falls_and_flies_without_a_jump() {
    let body = Body::default();
    let mut s = State::standing(DVec2::ZERO, 0.3, 6);
    let mut follower = Follower::default();
    let mut z = 60.0f32;
    let mut before: Option<[[Vec3; 5]; 2]> = None;
    let (mut most, mut under, mut deep) = ((0.0f32, 0.0f32), 0.0f32, f32::MAX);
    let mut leans = [0.0f32; 2];
    // The ground stops it at once, and that may be seen.
    let mut hit = 0;
    for frame in 0..60 * 18 {
        let t = frame as f32 * DT;
        let flies = t > 7.0 && t < 14.0;
        let act = match (flies, z > 0.0) {
            (true, _) => Act::Fly,
            (_, true) => Act::Leap,
            _ => Act::Nothing,
        };
        // Up, on the spot, fast ahead with a turn, a dive and a stop.
        let (fast, up, yaw) = match t {
            ..7.0 => (0.0, 0.0, 0.3),
            ..9.0 => (0.0, 8.0, 0.3),
            ..11.0 => (25.0, 0.0, 1.8),
            ..12.0 => (14.0, -6.0, 1.8),
            _ => (0.0, 0.0, 1.8),
        };
        if flies {
            s.rise += ((up - s.rise) / 0.15).clamp(-17.0, 17.0) * DT;
        } else if z > 0.0 {
            s.rise -= 9.81 * DT;
        }
        z += s.rise * DT;
        if z <= 0.0 && s.rise < 0.0 {
            (z, s.rise, s.sunk) = (0.0, 0.0, 1.0);
            hit = frame;
        }
        s.below = z;
        let wish = Wish {
            velocity: Vec2::from_angle(yaw) * fast,
            yaw,
            act,
            ..Wish::default()
        };
        let ground = |_: DVec2| z;
        s.advance(&body, &wish, &ground, DT);
        let p = follower.follow(&s, &body, &ground, DT);
        use Joint::*;
        let now = [Head, HandL, HandR, FootL, FootR].map(|j| p.joint(j).pos);
        if let Some([a, b]) = before
            && frame > hit + 2
        {
            for k in 0..5 {
                let d = (now[k] - (b[k] * 2.0 - a[k])).length();
                most = if d > most.0 { (d, t) } else { most };
            }
        }
        before = Some([before.map_or(now, |b| b[1]), now]);
        if z == 0.0 {
            let low = now.iter().map(|p| p.z).fold(f32::MAX, f32::min);
            under = under.min(low);
            deep = deep.min(now[0].z);
        }
        leans[flies as usize] = leans[flies as usize].max(s.lean);
        assert!(p.joints.iter().all(|x| x.pos.is_finite()));
    }
    println!(
        "jolt {:.3} m after {:.2} s, down to {under:.3} m, head down to {deep:.2} m, leans {leans:?}",
        most.0, most.1
    );
    assert!(most.0 < 0.14 && under > -0.01, "{most:?} {under}");
    assert!(deep < 1.15 && leans[0] > 1.1 && leans[1] > 1.3);
    // On its feet again in the end.
    assert!(s.act == Act::Nothing && s.lean.abs() < 0.01 && before.unwrap()[1][0].z > 1.5);
}
