//! Loader for `world/terrain/`: the coastline, mountain mask and river lines traced from the
//! official map, plus the hand-tuned range heights, `plain` entries and Shattered Plains extent.
//!
//! These files are self-contained; no illustration is needed to build terrain from them.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use glam::DVec2;
use roshar_pack::{WORLD_HEIGHT_M, WORLD_WIDTH_M};
use serde::Deserialize;

/// How high the summits of a traced range are near a polyline of points.
#[derive(Clone, Debug, Deserialize)]
pub struct RangeControl {
    pub name: String,
    pub peak_m: f32,
    /// `0` continuous crests, `1` separate hill groups with low basins between them.
    #[serde(default)]
    pub broken: f32,
    /// World kilometres, x east / y north.
    pub points_km: Vec<DVec2>,
}

/// Naturally flat country, imposed before erosion.
#[derive(Clone, Debug, Deserialize)]
pub struct PlainControl {
    pub name: String,
    /// World metres.
    pub center: DVec2,
    pub radius_km: f64,
    /// Intended relief within roughly 10 km.
    pub relief_m: f32,
    /// Height of the floor of a basin, which also cuts into ranges.
    pub level_m: Option<f32>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ShatteredPlainsControl {
    /// World metres.
    pub center: DVec2,
    pub radius_km: f64,
    pub elevation_m: f32,
    pub relief_m: f32,
}

/// An inland lake on the traced coastline and the height of its surface.
#[derive(Clone, Debug, Deserialize)]
pub struct LakeControl {
    pub name: String,
    /// World metres; any point on the lake.
    pub at: DVec2,
    pub level_m: f32,
}

/// Centre line of a river drawn on the map, mouth first.
#[derive(Clone, Debug, Deserialize)]
pub struct DrawnRiver {
    pub name: String,
    pub points_km: Vec<DVec2>,
}

/// Traced mountain cover, `0..1`, row 0 = south, spanning the whole world frame.
#[derive(Clone, Debug)]
pub struct MountainMask {
    pub width: usize,
    pub height: usize,
    pub cover: Vec<f32>,
}

impl MountainMask {
    fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() > 8 && &bytes[..4] == b"RSHM",
            "not a mountain mask"
        );
        let dim = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]) as usize;
        let (width, height) = (dim(4), dim(6));
        ensure!(width >= 2 && height >= 2, "mountain mask is too small");
        let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes[8..], width * height)
            .map_err(|e| anyhow::anyhow!("mountain mask inflate failed: {e:?}"))?;
        ensure!(raw.len() == width * height, "mountain mask is truncated");
        Ok(Self {
            width,
            height,
            cover: raw.iter().map(|v| *v as f32 / 63.0).collect(),
        })
    }

    /// Bilinear cover at a world position in metres.
    pub fn sample(&self, p: DVec2) -> f32 {
        let g = |v: f64, size: f64, n: usize| {
            let t = (v / size * n as f64 - 0.5).clamp(0.0, n as f64 - 1.0);
            let i = (t as usize).min(n - 2);
            (i, (t - i as f64) as f32)
        };
        let (x, tx) = g(p.x, WORLD_WIDTH_M, self.width);
        let (y, ty) = g(p.y, WORLD_HEIGHT_M, self.height);
        let at = |x: usize, y: usize| self.cover[y * self.width + x];
        let lo = at(x, y) + (at(x + 1, y) - at(x, y)) * tx;
        let hi = at(x, y + 1) + (at(x + 1, y + 1) - at(x, y + 1)) * tx;
        lo + (hi - lo) * ty
    }
}

/// Landform of open country outside the ranges; everywhere else it is rolling hills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CountryStyle {
    /// Higher and more deeply cut than the default.
    Highland,
    /// Ridges and hollows drawn out along the storm winds.
    Storm,
    /// Hard caps over soft rock: plateaus and mesas with dry valleys between them.
    Mesa,
    /// Low, rounded hills.
    Soft,
}

/// Discs of `radius_km` around `points_km` with one landform.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountryControl {
    pub name: String,
    pub style: CountryStyle,
    pub points_km: Vec<DVec2>,
    pub radius_km: f64,
}

/// Water body kinds of [`Coastline`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Water {
    Sea,
    Purelake,
    Lake,
}

/// Traced coastline on a node grid with nodes at `(x * dx, y * dx)`, row 0 = south.
#[derive(Clone, Debug)]
pub struct Coastline {
    pub width: usize,
    pub height: usize,
    pub dx: f64,
    /// Signed distance to the shore in kilometres, positive on land, clamped to `REACH_KM`.
    pub shore_km: Vec<f32>,
    kind: Vec<u8>,
}

impl Coastline {
    /// Distance step of the packed form, and its clamp.
    pub const STEP_KM: f32 = 0.8;
    pub const REACH_KM: f32 = 5.6;

    fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() > 12 && &bytes[..4] == b"RSHC",
            "not a coastline"
        );
        let dim = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]) as usize;
        let (width, height) = (dim(4), dim(6));
        let dx = f32::from_le_bytes(bytes[8..12].try_into()?) as f64;
        ensure!(
            width >= 2 && height >= 2 && dx.is_finite() && dx > 0.0,
            "bad coastline header"
        );
        let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes[12..], width * height)
            .map_err(|e| anyhow::anyhow!("coastline inflate failed: {e:?}"))?;
        ensure!(raw.len() == width * height, "coastline is truncated");
        Ok(Self {
            width,
            height,
            dx,
            shore_km: raw
                .iter()
                .map(|v| ((v & 15) as f32 - 8.0) * Self::STEP_KM)
                .collect(),
            kind: raw.iter().map(|v| v >> 4).collect(),
        })
    }

    /// Shore distance (km) and water body at the node nearest to `p` metres; `None` on land.
    pub fn at(&self, p: DVec2) -> (f32, Option<Water>) {
        let near = |v: f64, n: usize| (v / self.dx).round().clamp(0.0, n as f64 - 1.0) as usize;
        let i = near(p.y, self.height) * self.width + near(p.x, self.width);
        let water = match self.kind[i] {
            _ if self.shore_km[i] > 0.0 => None,
            2 => Some(Water::Purelake),
            3 => Some(Water::Lake),
            _ => Some(Water::Sea),
        };
        (self.shore_km[i], water)
    }
}

#[derive(Clone, Debug)]
pub struct TerrainControls {
    pub coast: Coastline,
    pub lakes: Vec<LakeControl>,
    pub mountains: MountainMask,
    pub ranges: Vec<RangeControl>,
    pub plains: Vec<PlainControl>,
    pub countries: Vec<CountryControl>,
    pub shattered: ShatteredPlainsControl,
    pub rivers: Vec<DrawnRiver>,
}

/// Load `world/terrain/{coast.bin,mountains.bin,rivers.toml,controls.toml}`.
pub fn load_terrain_controls(world_dir: &Path) -> Result<TerrainControls> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Controls {
        range: Vec<RangeControl>,
        #[serde(default)]
        plain: Vec<PlainControl>,
        #[serde(default)]
        country: Vec<CountryControl>,
        #[serde(default)]
        lake: Vec<LakeControl>,
        shattered_plains: ShatteredPlainsControl,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Rivers {
        rivers: Vec<DrawnRiver>,
    }
    let dir = world_dir.join("terrain");
    let read = |n: &str| std::fs::read(dir.join(n)).with_context(|| format!("reading {n}"));
    let text = |n: &str| -> Result<String> { Ok(String::from_utf8(read(n)?)?) };
    let c: Controls = toml::from_str(&text("controls.toml")?).context("parsing controls.toml")?;
    let r: Rivers = toml::from_str(&text("rivers.toml")?).context("parsing rivers.toml")?;
    ensure!(
        c.range.iter().any(|r| !r.points_km.is_empty()),
        "no range heights"
    );
    Ok(TerrainControls {
        coast: Coastline::decode(&read("coast.bin")?)?,
        lakes: c.lake,
        mountains: MountainMask::decode(&read("mountains.bin")?)?,
        ranges: c.range,
        plains: c.plain,
        countries: c.country,
        shattered: c.shattered_plains,
        rivers: r.rivers,
    })
}
