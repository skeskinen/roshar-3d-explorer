//! Eroded continental base terrain: offline solve, compact pack encoding and runtime sampling.
//!
//! ```text
//! world/terrain/*  --solve()-->  BaseMap  --encode()-->  bytes in the world pack
//!                                bytes  --decode()-->  BaseMap  --TerrainBase::new-->  sample(p, cell)
//! ```
//!
//! `land.rs` is the only user of the sampler.

mod amplify;
mod chasms;
mod codec;
mod grid;
mod solve;
#[cfg(test)]
mod tests;

pub use amplify::{BaseSample, RiverFall, RiverLine, TerrainBase};
pub use chasms::{ChasmField, ChasmSample};
pub use codec::{decode, encode};
pub use grid::Grid;
pub use solve::{Coast, solve};

const SEED: u64 = 0x6E0_1061;

/// Spacing the shipped map is solved at, metres.
pub const BASE_SPACING_M: f64 = 2_560.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Surface {
    Land = 0,
    Sea = 1,
    Purelake = 2,
    Lake = 3,
}

/// One river stem, headwater first; the last node is its confluence or water-body node.
#[derive(Clone, Debug, PartialEq)]
pub struct BaseRiver {
    pub nodes: Vec<u32>,
    pub area_km2: Vec<f32>,
    /// Follows a river drawn on the official map.
    pub drawn: bool,
}

/// Solved node heights and river network.
#[derive(Clone, Debug)]
pub struct BaseMap {
    pub grid: Grid,
    /// Ground height; lake nodes hold the lake level, sea and Purelake nodes are at or below 1 m.
    pub z: Vec<f32>,
    /// Signed distance to the shore, kilometres, positive on land, clamped near 5.6.
    pub shore: Vec<f32>,
    pub surface: Vec<Surface>,
    /// Largest catchment first, so a stem always precedes its tributaries.
    pub rivers: Vec<BaseRiver>,
}
