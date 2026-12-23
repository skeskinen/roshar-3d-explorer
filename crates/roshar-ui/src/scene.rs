//! Which scene is on, how one gets into it, and when it is over.

use glam::{DVec2, DVec3};
use roshar_gen::camera_ground_z;
use roshar_pack::{Scene, WorldPack};
use roshar_render::{View, Weather};

use crate::destinations::look_at;

/// Its light fades out over this distance beyond the area.
const FADE_M: f64 = 25_000.0;
/// It is over this far beyond the area.
const LEAVE_M: f64 = 40_000.0;
/// Seconds in which the light follows.
const LIGHT_S: f64 = 1.2;

/// The light of a scene and how the camera came to it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stage {
    light: Option<Weather>,
    /// How much of the light there is.
    share: f32,
    /// The camera has been there; leaving ends the scene.
    arrived: bool,
}

/// Index of the scene of an event.
pub fn scene_of_event(world: &WorldPack, event: &str) -> Option<usize> {
    world.scenes.iter().position(|s| s.event == event)
}

/// Where one arrives.
pub fn scene_view(world: &WorldPack, scene: &Scene, aspect: f32, time: f32) -> View {
    let at = |p: glam::Vec3| -> DVec3 {
        let xy: DVec2 = scene.center() + p.truncate().as_dvec2();
        xy.extend(camera_ground_z(world, xy) + p.z as f64)
    };
    look_at(at(scene.eye), at(scene.target), scene.fov, aspect, time)
}

/// Distance of the camera from the area of the scene, 0 inside.
fn distance(world: &WorldPack, scene: &Scene, eye: DVec3) -> f64 {
    let area = scene.area();
    let middle = (area.center).extend(camera_ground_z(world, area.center));
    (eye.distance(middle) - area.radius_m * 1.5).max(0.0)
}

impl Stage {
    pub fn start(&mut self, scene: &Scene) {
        self.light = Some(Weather::of_scene(&scene.light));
        self.arrived = false;
    }

    /// Follow the camera for `dt` seconds. Returns whether the scene is over. `flying` tells that
    /// the camera is still on its way.
    pub fn advance(&mut self, world: &WorldPack, eye: DVec3, flying: bool, dt: f64) -> bool {
        let away = (world.active_scene()).map(|s| distance(world, s, eye));
        let goal = away.map_or(0.0, |d| 1.0 - d / FADE_M).max(0.0) as f32;
        let step = (dt / LIGHT_S) as f32;
        self.share += (goal - self.share).clamp(-step, step);
        self.arrived |= away == Some(0.0);
        away.is_some_and(|d| d > LEAVE_M && (self.arrived || !flying))
    }

    /// The weather with the scene's light in it.
    pub fn light(&self, weather: Weather) -> Weather {
        match &self.light {
            Some(light) if self.share > 0.0 => {
                let t = self.share;
                weather.towards(light, t * t * (3.0 - 2.0 * t))
            }
            _ => weather,
        }
    }

    /// Do without the scene's light, for other weather.
    pub fn drop_light(&mut self) {
        self.light = None;
    }
}
