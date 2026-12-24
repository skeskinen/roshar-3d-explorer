//! Everything there is to hear, made from noise and sines when the program starts, as the textures and meshes are.
//!
//! [`Voice`]s go on for as long as they are wanted: wind, storm, surf, a crowd. [`Shot`]s are heard once: a step, thunder.
//! Whoever knows the place says how loud each should be ([`Levels`]); [`Mixer`] makes samples of it for the sound card
//! or a file. A browser mixes the same sounds itself.

mod mixer;
mod ring;
mod shots;
mod voices;

pub use mixer::{Mixer, wav};
pub use shots::{Shot, Sort, VARIANTS, shot};
pub use voices::voice;

/// Samples a second of all sounds.
pub const RATE: u32 = 32_000;

/// Left and right.
pub type Stereo = [Vec<f32>; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Voice {
    /// Air over open land.
    Wind,
    /// The tones it makes in clefts and at heights.
    Howl,
    /// The roar of a highstorm.
    Storm,
    Rain,
    /// Waves on a shore.
    Surf,
    /// A river, or small waves against stone.
    Stream,
    Falls,
    Leaves,
    /// Many people, none of whom can be understood.
    Crowd,
    Fire,
    /// The sea of glass beads in Shadesmar.
    Beads,
    /// The stillness of Shadesmar.
    Hum,
}

impl Voice {
    pub const COUNT: usize = 12;
    pub const ALL: [Voice; Self::COUNT] = [
        Voice::Wind,
        Voice::Howl,
        Voice::Storm,
        Voice::Rain,
        Voice::Surf,
        Voice::Stream,
        Voice::Falls,
        Voice::Leaves,
        Voice::Crowd,
        Voice::Fire,
        Voice::Beads,
        Voice::Hum,
    ];
}

/// How one voice is heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// 1 is as loud as it gets.
    pub gain: f32,
    /// From the left (-1) to the right (1).
    pub pan: f32,
    /// Higher tones than this are lost on the way, Hz.
    pub cutoff: f32,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            gain: 0.0,
            pan: 0.0,
            cutoff: 14_000.0,
        }
    }
}

impl Level {
    /// Of something `far` metres away that is loud up to `near`. `right` is its direction, -1 to 1.
    pub fn at(gain: f32, near: f32, far: f32, right: f32) -> Self {
        let away = far.max(near) / near;
        Self {
            gain: gain / away,
            // What is all around comes from everywhere.
            pan: right * (1.0 - 1.0 / away) * 0.8,
            cutoff: 14_000.0 / (1.0 + far / 500.0),
        }
    }

    /// The louder of two, for several rivers and one sound of a river.
    pub fn or(self, other: Self) -> Self {
        if other.gain > self.gain { other } else { self }
    }
}

/// All voices at a moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Levels(pub [Level; Voice::COUNT]);

impl std::ops::Index<Voice> for Levels {
    type Output = Level;

    fn index(&self, v: Voice) -> &Level {
        &self.0[v as usize]
    }
}

impl std::ops::IndexMut<Voice> for Levels {
    fn index_mut(&mut self, v: Voice) -> &mut Level {
        &mut self.0[v as usize]
    }
}
