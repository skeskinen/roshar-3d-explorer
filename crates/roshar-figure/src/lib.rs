//! Figures and how they move, without any drawing. See `docs/characters.md`.
//!
//! A [`State`] says where a figure is and what it does; [`pose`] turns it into a [`Pose`], the same one every time.
//! A [`Follower`] does the same for a figure close by and remembers where its feet stand, so that they stay put
//! when it speeds up, turns or stops.
//!
//! Frames: `x` forward, `y` left, `z` up, in metres; the world's `x` is east and its `y` north.

mod act;
mod aloft;
pub mod beast;
mod follow;
mod gait;
pub mod sheetwing;
mod skeleton;
mod solve;
mod state;
pub mod tarnback;
mod tread;

pub use act::{Act, BLOW, MEET};
pub use follow::Follower;
pub use gait::stride_length;
pub use skeleton::{Body, JOINTS, Joint};
pub use solve::{Hold, Pose, Targets, Xf};
pub use state::{Look, State, Wish};

use glam::DVec2;

/// The pose of a figure in `state` on ground of the given height.
pub fn pose(state: &State, body: &Body, ground: &impl Fn(DVec2) -> f32) -> Pose {
    let feet = state.lifted(state::steps(state, body, ground), body);
    let targets = state::targets(state, body, &feet);
    state.tilted(solve::solve(state, body, &targets, None))
}

#[cfg(test)]
mod tests;
