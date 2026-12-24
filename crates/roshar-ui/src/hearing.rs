//! What there is to hear at the place of the camera: how loud each voice is, and steps and thunder as they come.

use std::{f64::consts::FRAC_PI_4, sync::Arc};

use glam::{DVec2, DVec3, Vec2};
use roshar_gen::Site;
use roshar_pack::{Ground, Material, SEA_LEVEL_M, WorldPack};
use roshar_render::{Nearby, Storm, View, Weather};
use roshar_sound::{Level, Levels, Shot, Sort, VARIANTS, Voice};

use crate::walk::Floor;

/// Seconds between looks at the surroundings.
const EVERY: f64 = 0.2;
/// Metres a second.
const SOUND: f32 = 343.0;

/// How loud everything together is, as the user wants it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Volume {
    #[default]
    Full,
    Low,
    Off,
}

impl Volume {
    pub fn next(self) -> Self {
        match self {
            Self::Full => Self::Low,
            Self::Low => Self::Off,
            Self::Off => Self::Full,
        }
    }

    /// As a factor for the samples. Places are rarely loud, and storms may come to the limit.
    pub fn share(self) -> f32 {
        match self {
            Self::Full => 1.7,
            Self::Low => 0.5,
            Self::Off => 0.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Sound on",
            Self::Low => "Sound low",
            Self::Off => "Sound off",
        }
    }
}

/// What the land gives, where the camera last was.
struct Land {
    at: DVec2,
    there: bool,
    site: Site,
    /// The way to the shore; as long as it is far, or null in the water.
    shore: Vec2,
    is_sea: bool,
    /// The way to the nearest river, how wide it is and the height of its water.
    river: Option<(Vec2, f32, f32)>,
    /// The way to the sea of beads.
    beads: Option<Vec2>,
}

#[derive(Default)]
pub(crate) struct Ears {
    since: f64,
    eye: Option<DVec3>,
    /// How fast the camera goes, m/s.
    speed: f64,
    land: Option<Land>,
    /// Until when lightning was heard of, as the time of the view.
    heard: f32,
    levels: Levels,
    /// What is still under way, with the seconds that it needs.
    coming: Vec<(f32, Shot)>,
    /// Seconds until the next thunder of a storm.
    thunder: f32,
    dice: u32,
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far to the right something is, seen from the camera, -1 to 1.
fn right(view: &View, way: Vec2) -> f32 {
    view.right().truncate().dot(way.normalize_or_zero())
}

/// What a step sounds like.
fn sort_of(ground: Ground) -> Sort {
    match ground {
        Ground::Ocean | Ground::PurelakeWater => Sort::Water,
        Ground::ShinGrass | Ground::Farmland => Sort::Grass,
        Ground::Snow => Sort::Snow,
        Ground::Shale | Ground::SteppeSoil | Ground::Sand | Ground::Road | Ground::TroddenEarth => {
            Sort::Earth
        }
        Ground::Cremstone
        | Ground::ChasmRock
        | Ground::HighlandRock
        | Ground::VolcanicRock
        | Ground::Cobble
        | Ground::Foundation => Sort::Stone,
    }
}

impl Land {
    fn of(world: &WorldPack, at: DVec2, there: bool) -> Self {
        let site = roshar_gen::site(world, at);
        let mut land = Self {
            at,
            there,
            site,
            shore: Vec2::ZERO,
            is_sea: false,
            river: None,
            beads: None,
        };
        if there {
            let is_beads = |p: DVec2| roshar_gen::shadesmar::ground_z(world, p) < 0.05;
            let ring =
                |far: f64| (0..8).map(move |k| DVec2::from_angle(k as f64 * FRAC_PI_4) * far);
            land.beads = std::iter::once(DVec2::ZERO)
                .chain([25.0, 70.0, 180.0, 450.0].into_iter().flat_map(ring))
                .find(|way| is_beads(at + *way))
                .map(|way| way.as_vec2());
            return land;
        }
        if site.shore_m.abs() < 6_000.0 {
            // Uphill on the distance to the shore is away from it.
            let step = (site.shore_m.abs() as f64 * 0.1).max(2.0);
            let [e, n] = [DVec2::X, DVec2::Y]
                .map(|d| roshar_gen::site(world, at + d * step).shore_m - site.shore_m);
            land.shore = Vec2::new(-e, -n).normalize_or_zero() * site.shore_m;
        }
        land.is_sea = match site.ground {
            Ground::Ocean => site.height < SEA_LEVEL_M + 0.5,
            Ground::PurelakeWater => false,
            // Land rises from the sea; lakes lie higher.
            _ => site.height < SEA_LEVEL_M + 40.0 + 0.2 * site.shore_m,
        };
        land.river = river(world, at);
        land
    }
}

fn river(world: &WorldPack, at: DVec2) -> Option<(Vec2, f32, f32)> {
    const REACH: f64 = 1_500.0;
    let mut best: Option<(f32, (Vec2, f32, f32))> = None;
    for r in &world.rivers {
        for (k, ends) in r.points.windows(2).enumerate() {
            let (a, b) = (ends[0] - at, ends[1] - at);
            if a.min(b).cmpgt(DVec2::splat(REACH)).any()
                || a.max(b).cmplt(DVec2::splat(-REACH)).any()
            {
                continue;
            }
            let way = b - a;
            let t = (-a.dot(way) / way.length_squared().max(1.0)).clamp(0.0, 1.0);
            let to = (a + way * t).as_vec2();
            let mix = |v: &[f32]| v[k] + (v[k + 1] - v[k]) * t as f32;
            let (wide, level) = (mix(&r.widths_m), mix(&r.heights_m));
            let away = to.length() - wide * 0.5;
            if best.is_none_or(|b| away < b.0) {
                best = Some((away, (to, wide, level)));
            }
        }
    }
    best.map(|b| b.1)
}

/// What the ears need to know about the moment.
pub(crate) struct Moment<'a> {
    pub world: &'a Arc<WorldPack>,
    pub view: &'a View,
    pub weather: &'a Weather,
    /// How far into Shadesmar.
    pub realm: f32,
    pub altitude: f64,
    pub nearby: &'a Nearby,
}

impl Ears {
    fn chance(&mut self) -> f32 {
        self.dice = (self.dice ^ 0x9E37_79B9).wrapping_mul(0x85EB_CA6B);
        self.dice ^= self.dice >> 13;
        (self.dice >> 8) as f32 / (1 << 24) as f32
    }

    fn shot(&mut self, sort: Sort, level: Level) -> Shot {
        Shot {
            sort,
            form: (self.chance() * VARIANTS as f32) as u32 % VARIANTS,
            speed: 0.94 + 0.12 * self.chance(),
            level,
        }
    }

    /// The time from which lightning is asked for.
    pub fn since(&self) -> f32 {
        self.heard
    }

    /// Someone's foot came down. `hard` is 1 in walking.
    pub fn step(&mut self, m: &Moment, (at, floor, hard): (DVec3, Floor, f32)) {
        let sort = match floor {
            Floor::Water => Sort::Water,
            Floor::Of(Material::Timber) => Sort::Wood,
            Floor::Of(Material::Prism | Material::Glass | Material::StormlightGlass) => Sort::Glass,
            Floor::Of(Material::Crop | Material::Canvas) => Sort::Grass,
            Floor::Of(_) => Sort::Stone,
            // Obsidian.
            Floor::Ground if m.realm > 0.5 => Sort::Glass,
            Floor::Ground => sort_of(roshar_gen::site(m.world, at.truncate()).ground),
        };
        let way = (at - m.view.eye).as_vec3();
        let gain = 0.30 * hard * (0.85 + 0.3 * self.chance());
        let level = Level::at(gain, 4.0, way.length(), right(m.view, way.truncate()));
        let shot = self.shot(sort, level);
        self.coming.push((0.0, shot));
    }

    pub fn listen(&mut self, m: &Moment, dt: f64) -> (Levels, Vec<Shot>) {
        let eye = m.view.eye;
        self.since += dt;
        if self.eye.is_none() || self.since >= EVERY {
            let went = self.eye.map_or(0.0, |e| e.distance(eye)) / self.since.max(1e-3);
            // A jump on the map is no flight.
            self.speed = if went < 3.0e6 { went } else { 0.0 };
            self.eye = Some(eye);
            self.since = 0.0;
            let there = m.realm > 0.5;
            let near = (m.altitude * 0.05).clamp(0.5, 50.0);
            let known = (self.land.as_ref())
                .is_some_and(|l| l.there == there && l.at.distance(eye.truncate()) < near);
            // Of what is on the ground nothing is heard from higher up.
            if m.altitude > 6_000.0 {
                self.land = None;
            } else if !known {
                self.land = Some(Land::of(m.world, eye.truncate(), there));
            }
            self.levels = levels(m, self.land.as_ref(), self.speed as f32);
        }
        self.flashes(m, dt as f32);
        let mut now = Vec::new();
        self.coming.retain_mut(|(late, shot)| {
            *late -= dt as f32;
            if *late <= 0.0 {
                now.push(*shot);
            }
            *late > 0.0
        });
        (self.levels, now)
    }

    /// Thunder of lightning nearby and of the storm, and heavy steps.
    fn flashes(&mut self, m: &Moment, dt: f32) {
        self.heard = m.view.time;
        for way in &m.nearby.lightning {
            let far = way.length();
            let sort = if far < 900.0 {
                Sort::Crack
            } else {
                Sort::Thunder
            };
            let level = Level::at(0.8, 700.0, far, right(m.view, way.truncate()));
            let shot = self.shot(sort, level);
            self.coming.push((far / SOUND, shot));
        }
        for (way, size) in &m.nearby.treads {
            let level = Level::at(0.75, 14.0, way.length(), right(m.view, way.truncate()));
            let gain = level.gain * size * (0.8 + 0.4 * self.chance());
            let shot = self.shot(Sort::Giant, Level { gain, ..level });
            self.coming.push((way.length() / SOUND, shot));
        }
        for way in &m.nearby.blows {
            let gain = 0.45 * (0.6 + 0.6 * self.chance());
            let level = Level::at(gain, 5.0, way.length(), right(m.view, way.truncate()));
            let shot = self.shot(Sort::Clash, level);
            self.coming.push((way.length() / SOUND, shot));
        }
        for way in &m.nearby.cries {
            let level = Level::at(0.35, 25.0, way.length(), right(m.view, way.truncate()));
            let shot = self.shot(Sort::Cry, level);
            self.coming.push((way.length() / SOUND, shot));
        }
        let storm = m.weather.highstorm * (1.0 - m.realm) * thin(m.altitude as f32);
        if storm < 0.2 {
            self.thunder = 1.5;
            return;
        }
        self.thunder -= dt;
        if self.thunder > 0.0 {
            return;
        }
        let over = smooth(0.80, 0.98, m.weather.highstorm);
        self.thunder = (3.0 + 9.0 * self.chance()) * (1.0 - 0.55 * over);
        let close = self.chance() < 0.4 * over;
        let gain = storm * (0.35 + 0.35 * over) * (0.6 + 0.6 * self.chance());
        let side = if over > 0.5 {
            2.0 * self.chance() - 1.0
        } else {
            right(m.view, from(m.weather))
        };
        let sort = if close { Sort::Crack } else { Sort::Thunder };
        let shot = self.shot(
            sort,
            Level {
                gain,
                pan: side * 0.6,
                cutoff: 14_000.0,
            },
        );
        self.coming.push((0.0, shot));
    }
}

/// How much of a sound the air still carries at this height above the ground.
fn thin(altitude: f32) -> f32 {
    1.0 - smooth(
        3.0f32.ln(),
        60.0f32.ln(),
        (altitude / 1_000.0).max(0.01).ln(),
    )
}

/// Where a storm comes from.
fn from(weather: &Weather) -> Vec2 {
    match weather.storm {
        Storm::Ever => Vec2::NEG_X,
        _ => Vec2::X,
    }
}

fn levels(m: &Moment, land: Option<&Land>, speed: f32) -> Levels {
    let (view, weather) = (m.view, m.weather);
    let high = m.altitude as f32;
    let here = 1.0 - m.realm;
    let air = thin(high);
    let storm = weather.highstorm * here;
    let over = smooth(0.80, 0.98, weather.highstorm);
    let mut out = Levels::default();
    let round = |gain: f32| Level {
        gain,
        ..Level::default()
    };

    let site = land.map(|l| l.site).filter(|_| m.realm < 0.5);
    let sheltered =
        site.map_or(0.0, |s| s.sheltered.max(s.chasm)) * (1.0 - smooth(5.0, 80.0, high));
    let chasm = site.map_or(0.0, |s| s.chasm) * (1.0 - smooth(2.0, 60.0, high));
    // Rushing past the ears in flight.
    let rush = smooth(0.0, 1.0, speed / (150.0 + high * 1.5)) * smooth(15.0, 60.0, speed);
    let rush = rush.max(0.8 * smooth(6.0, 45.0, speed) * (1.0 - smooth(150.0, 900.0, high)));
    let mountain = smooth(2_500.0, 6_000.0, view.eye.z as f32);
    let blows =
        (0.13 + 0.10 * smooth(8.0, 500.0, high) + 0.14 * mountain) * (1.0 - 0.6 * sheltered);
    out[Voice::Wind] = round((blows * here + 0.22 * rush + 0.5 * storm) * air);
    out[Voice::Howl] = round((0.14 * chasm + 0.10 * mountain + 0.30 * storm) * here * air);

    let side = right(view, from(weather));
    let roar = 0.42 * smooth(0.0, 0.7, storm) + 0.60 * over * here;
    out[Voice::Storm] = Level {
        gain: roar * air * (1.0 - 0.3 * chasm),
        // It is on its way, and then all around.
        pan: side * 0.6 * (1.0 - over),
        cutoff: 450.0 + 9_000.0 * over,
    };
    out[Voice::Rain] = round(0.50 * over * here * (1.0 - smooth(300.0, 4_000.0, high)));

    // From here on things have places.
    let place = |gain: f32, near: f32, way: Vec2, below: f32| {
        Level::at(gain, near, way.length().hypot(below), right(view, way))
    };
    if let Some(land) = land.filter(|_| m.realm < 0.5) {
        let s = &land.site;
        let shore = if s.shore_m > 0.0 {
            land.shore
        } else {
            land.shore * 0.5
        };
        if s.shore_m.abs() < 6_000.0 {
            if land.is_sea {
                out[Voice::Surf] = place(0.75 * here, 28.0, shore, high);
            } else {
                // Lakes lap at their shores.
                out[Voice::Stream] = place(0.22 * here, 8.0, shore, high);
            }
        }
        if s.ground == Ground::PurelakeWater {
            out[Voice::Stream] = place(0.22 * here, 8.0, Vec2::ZERO, high);
        }
        if let Some((way, wide, level)) = land.river {
            let to_edge = way * (1.0 - 0.5 * wide / way.length().max(0.5 * wide));
            let below = view.eye.z as f32 - level;
            let near = 7.0 + 0.4 * wide;
            let flows = place(
                (0.35 + 0.35 * (wide / 80.0).min(1.0)) * here,
                near,
                to_edge,
                below,
            );
            out[Voice::Stream] = out[Voice::Stream].or(flows);
        }
        let breeze = 0.35 + 0.65 * storm;
        out[Voice::Leaves] = round(
            0.42 * smooth(0.12, 0.8, s.canopy) * breeze * here / (1.0 + (high / 45.0).powi(2)),
        );
    }

    let near = m.nearby;
    if let Some((way, drop)) = near.fall {
        let gain = 0.95 * smooth(0.0, 60.0, drop + 12.0);
        out[Voice::Falls] = Level::at(
            gain,
            14.0 + 0.5 * drop,
            way.length(),
            right(view, way.truncate()),
        );
    }
    let fires = near.fires.iter().map(|(way, radius)| {
        let gain = 0.30 + 0.35 * smooth(0.3, 4.0, *radius);
        Level::at(
            gain,
            2.5 + 2.0 * radius,
            way.length(),
            right(view, way.truncate()),
        )
    });
    out[Voice::Fire] = fires.fold(Level::default(), Level::or);

    let up = 1.0 / (1.0 + (high / 14.0).powi(2));
    let people = near.people * up;
    let crowd = Level {
        gain: 0.55 * people * people / (people * people + 30.0),
        pan: 0.6 * right(view, near.towards) * near.towards.length() / near.people.max(1e-3),
        ..Level::default()
    };
    out[Voice::Crowd] = if here > 0.5 {
        crowd.or(town(m))
    } else {
        Level::default()
    };

    if m.realm > 0.0 {
        out[Voice::Hum] = round(0.20 * m.realm * air);
        if let Some(way) = land.and_then(|l| l.beads) {
            out[Voice::Beads] = place(0.45 * m.realm, 14.0, way, high);
        }
    }
    out
}

/// The murmur of a town from outside or above.
fn town(m: &Moment) -> Level {
    let eye = m.view.eye.truncate();
    let quiet = (1.0 - 0.85 * m.weather.night) * (1.0 - smooth(0.0, 0.7, m.weather.highstorm));
    let murmur = m.world.settlements.iter().filter_map(|s| {
        let way = (s.pos - eye).as_vec2();
        let size = (s.population as f32 / 100_000.0).sqrt().min(1.5);
        let wide = 60.0 + 700.0 * size;
        let far = (way.length() - wide).max(0.0).hypot(m.altitude as f32);
        (far < 8_000.0).then(|| {
            let level = Level::at(
                0.16 * size.sqrt() * quiet,
                60.0 + 80.0 * size,
                far,
                right(m.view, way),
            );
            // Single voices are lost first.
            Level {
                cutoff: level.cutoff * 0.25,
                ..level
            }
        })
    });
    murmur.fold(Level::default(), Level::or)
}

/// What is loud enough to matter.
#[cfg(test)]
fn heard(levels: &Levels) -> Vec<(Voice, f32)> {
    let mut all: Vec<_> = Voice::ALL.iter().map(|v| (*v, levels[*v].gain)).collect();
    all.retain(|v| v.1 > 0.02);
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(xy: DVec2, z: f64) -> View {
        View {
            eye: xy.extend(z),
            yaw: 0.0,
            pitch: 0.0,
            fov: 1.0,
            aspect: 1.7,
            time: 0.0,
        }
    }

    #[test]
    fn places_sound_like_themselves() {
        let Some(world) = crate::built_world() else {
            return;
        };
        let hear = |x: f64, y: f64, high: f64, weather: Weather, realm: f32| {
            let xy = DVec2::new(x, y);
            let ground = if realm > 0.5 {
                roshar_gen::shadesmar::ground_z(&world, xy)
            } else {
                roshar_gen::camera_ground_z(&world, xy)
            };
            let view = at(xy, ground + high);
            let moment = Moment {
                world: &world,
                view: &view,
                weather: &weather,
                realm,
                altitude: high,
                nearby: &Nearby::default(),
            };
            let start = std::time::Instant::now();
            let levels = Ears::default().listen(&moment, 0.1).0;
            println!(
                "{xy} {high} m: {:?} in {:?}",
                heard(&levels),
                start.elapsed()
            );
            levels
        };
        let clear = Weather::default;
        // In orbit there is nothing at all.
        assert!(heard(&hear(4_108_288.0, 1_699_840.0, 900_000.0, clear(), 0.0)).is_empty());
        // The quays of Kharbranth, the Purelake, a forest in Shinovar, and the wind on a high mountain.
        let quay = hear(3_083_650.0, 839_500.0, 2.0, clear(), 0.0);
        assert!(quay[Voice::Surf].gain > 0.02);
        let lake = hear(2_281_472.0, 1_691_648.0, 2.0, clear(), 0.0);
        assert!(lake[Voice::Stream].gain > 0.1 && lake[Voice::Surf].gain == 0.0);
        // Above Kholinar its murmur, but not from high up.
        let town =
            |high: f64| hear(4_108_288.0, 1_699_840.0, high, clear(), 0.0)[Voice::Crowd].gain;
        assert!(town(150.0) > 0.03 && town(3_000.0) < 0.02);
        // A storm drowns everything, first from the east and then all around.
        let far = hear(4_108_288.0, 1_699_840.0, 2.0, Weather::highstorm(), 0.0);
        let near = hear(
            4_108_288.0,
            1_699_840.0,
            2.0,
            Weather::highstorm_impact(),
            0.0,
        );
        assert!(near[Voice::Storm].gain > 1.8 * far[Voice::Storm].gain);
        assert!(near[Voice::Rain].gain > 0.4 && far[Voice::Rain].gain == 0.0);
        // The camera looks east, so it is ahead and not to a side; Shadesmar has beads instead of weather.
        assert!(far[Voice::Storm].pan.abs() < 0.05);
        let shade = hear(4_108_288.0, 1_699_840.0, 2.0, clear(), 1.0);
        assert!(shade[Voice::Hum].gain > 0.1 && shade[Voice::Wind].gain < 0.05);
    }

    #[test]
    fn rivers_are_heard_from_their_banks() {
        let Some(world) = crate::built_world() else {
            return;
        };
        let mut checked = 0;
        for r in world.rivers.iter().step_by(9) {
            let k = r.points.len() / 2;
            let xy = r.points[k];
            let (way, wide, _) = river(&world, xy).unwrap();
            assert!(way.length() <= 0.6 * wide, "{}: {way} {wide}", r.name);
            checked += 1;
        }
        assert!(checked > 5, "{checked}");
    }
}
