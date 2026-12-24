//! Deflated binary codec for `WorldPack` (`RSHW`) and `ZonePack` (`RSHZ`).
//!
//! Heights are quantized to
//! decimetres (for LOD 0) or centimetres (for zones) and zigzag-delta encoded
//! along rows so `miniz_oxide` deflate achieves very tight compression.

use glam::{DVec2, DVec3, Quat, Vec2, Vec3, Vec4};

use crate::{
    Area, Biome, CityPlan, CityStyle, Civic, CivicKind, Doing, Effect, EffectKind, Event, Flatten,
    FlattenHeight, FlattenShape, Ground, Group, Hidden, Hide, LOD0_COVER_SIDE, LOD0_VERTS, Layer,
    Lore, LoreEntry, LoreKind, LoreTag, MacroLandmark, Material, NODE_QUADS, NODE_VERTS,
    NationMeta, NodeId, Paint, Patch, Place, PlaceKind, REGION_COUNT, RegionLod0, RiverMouth,
    RiverSpline, RoadSpline, RosharDate, Ruin, Scene, SceneLight, SceneSky, Settlement,
    SettlementKind, Shape, Ship, Solid, SpotOverride, Stream, Strip, Terrace, TerrainPack, Tower,
    Warcamp, Ward, Windblade, WorldPack, ZonePack,
};

pub const WORLD_MAGIC: [u8; 4] = *b"RSHW";
pub const ZONE_MAGIC: [u8; 4] = *b"RSHZ";
/// 3: eroded base terrain and `flatten` entries.
/// 4: `streams` of spots.
/// 5: city plans.
/// 6: lore.
/// 7: lore in world positions, with lines for the names.
/// 8: areas of the map layers.
/// 9: scenes.
/// 10: effects of spots.
/// 11: ruins and clouds of scenes.
/// 12: a scene with both storms, and lightning.
/// 13: wards, terraces, stairs and styles of cities, and ships.
/// 14: portable bridges.
/// 15: warcamps.
/// 16: cities that burnt down.
/// 20: people in scenes.
/// 21: borders of today's nations, with more than 255 corners.
/// 22: civic buildings, and roofs against the storms.
pub const PACK_VERSION: u32 = 23;
/// Zone packs dropped their object lists in version 3; world packs are unaffected.
pub const ZONE_VERSION: u32 = 3;

#[derive(Debug)]
pub struct DecodeError(pub String);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn write_roads(&mut self, roads: &[RoadSpline]) {
        self.u32(roads.len() as u32);
        for road in roads {
            self.text(&road.name);
            self.f32(road.width_m);
            self.u8(u8::from(road.paved));
            self.u32(road.points.len() as u32);
            self.write_points_delta(&road.points);
        }
    }

    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
    fn text(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.bytes(s.as_bytes());
    }
    fn vec2s(&mut self, v: &[Vec2]) {
        self.u32(v.len() as u32);
        v.iter()
            .flat_map(|p| p.to_array())
            .for_each(|c| self.f32(c));
    }
    fn dvec2(&mut self, v: DVec2) {
        self.f64(v.x);
        self.f64(v.y);
    }
    fn dvec3(&mut self, v: DVec3) {
        self.f64(v.x);
        self.f64(v.y);
        self.f64(v.z);
    }
    fn vec3(&mut self, v: Vec3) {
        self.f32(v.x);
        self.f32(v.y);
        self.f32(v.z);
    }
    fn quat(&mut self, q: Quat) {
        self.f32(q.x);
        self.f32(q.y);
        self.f32(q.z);
        self.f32(q.w);
    }
    fn write_heights_delta(&mut self, heights: &[f32], scale: f32) {
        self.u32(heights.len() as u32);
        let mut prev: i32 = 0;
        for &h in heights {
            let q = (h * scale).round() as i32;
            let d = q.wrapping_sub(prev);
            prev = q;
            self.u32(zigzag_i32(d));
        }
    }
    /// Positions to the decimetre as differences along the line.
    fn write_points_delta(&mut self, points: &[DVec2]) {
        let mut prev = (0i32, 0i32);
        for p in points {
            let q = ((p.x * 10.0).round() as i32, (p.y * 10.0).round() as i32);
            self.u32(zigzag_i32(q.0 - prev.0));
            self.u32(zigzag_i32(q.1 - prev.1));
            prev = q;
        }
    }
    fn vec2(&mut self, v: Vec2) {
        self.f32(v.x);
        self.f32(v.y);
    }
    fn write_spot(&mut self, sp: &SpotOverride) {
        self.text(&sp.name);
        self.dvec2(sp.center);
        self.f32(sp.radius_m);
        self.u32(sp.flatten.len() as u32);
        for f in &sp.flatten {
            self.write_flatten(f);
        }
        match sp.ground {
            Some(g) => {
                self.u8(1);
                self.u8(g as u8);
            }
            None => self.u8(0),
        }
        self.u8(u8::from(sp.clear_flora));
        self.u32(sp.solids.len() as u32);
        for s in &sp.solids {
            self.write_solid(s);
        }
        self.u32(sp.streams.len() as u32);
        for s in &sp.streams {
            self.u32(s.points.len() as u32);
            for v in s.points.iter().flat_map(|p| p.to_array()) {
                self.f32(v);
            }
        }
        self.u32(sp.effects.len() as u32);
        for e in &sp.effects {
            self.u8(e.kind as u8);
            self.vec3(e.pos);
            for v in [e.radius_m, e.height_m, e.strength] {
                self.f32(v);
            }
            self.vec3(e.tint.into());
        }
        self.u32(sp.ships.len() as u32);
        for s in &sp.ships {
            self.vec2(s.pos);
            self.f32(s.yaw);
            self.f32(s.length_m);
            self.u8(s.sails as u8);
            self.vec3(s.tint.into());
        }
        self.strips(&sp.bridges);
    }
    fn strips(&mut self, strips: &[Strip]) {
        self.u32(strips.len() as u32);
        for s in strips {
            self.vec2(s.from);
            self.vec2(s.to);
            self.f32(s.half_m);
        }
    }
    fn write_city(&mut self, c: &CityPlan) {
        self.text(&c.settlement);
        self.dvec2(c.center);
        self.vec2s(&c.wall);
        self.vec2s(&c.gates);
        for areas in [&c.parks, &c.blocks] {
            self.u32(areas.len() as u32);
            areas.iter().for_each(|a| self.vec2s(a));
        }
        self.u32(c.grounds.len() as u32);
        for (outline, ground) in &c.grounds {
            self.vec2s(outline);
            self.u8(*ground as u8);
        }
        self.u32(c.temples.len() as u32);
        c.temples.iter().for_each(|&t| self.vec3(t));
        self.u32(c.windblades.len() as u32);
        for b in &c.windblades {
            self.vec2s(&b.crest);
            self.f32(b.half_m);
            self.f32(b.height_m);
        }
        self.u32(c.wards.len() as u32);
        for w in &c.wards {
            self.vec2s(&w.outline);
            self.f32(w.yaw);
            self.vec2(w.block_m);
            self.f32(w.street_m);
            self.f32(w.taller);
        }
        self.u8(c.wall_ends.is_some() as u8);
        (c.wall_ends.iter().flatten()).for_each(|&p| self.vec2(p));
        self.u32(c.terraces.len() as u32);
        for t in &c.terraces {
            self.vec2s(&t.line);
            self.f32(t.parapet_m);
        }
        self.strips(&c.stairs);
        self.strips(&c.piers);
        self.u32(c.civics.len() as u32);
        for v in &c.civics {
            self.u8(v.kind as u8);
            self.vec2(v.pos);
            self.f32(v.yaw);
            self.f32(v.size);
        }
        let s = &c.style;
        for colours in [&s.houses, &s.roofs] {
            self.u32(colours.len() as u32);
            colours.iter().for_each(|&c| self.vec3(c.into()));
        }
        (s.roof_kinds.iter().chain(&s.storeys)).for_each(|&v| self.f32(v));
        self.f32(s.pitch);
        self.f32(s.wall_height_m);
        self.vec3(s.wall_tint.into());
        self.vec3(s.banner.into());
        self.u8(s.wall_rock as u8);
        self.u8(s.farms as u8);
        self.f32(s.burnt);
        self.f32(s.lee);
        for v in [s.plot_m[0], s.plot_m[1], s.depth_m, s.bronze_domes] {
            self.f32(v);
        }
        self.u8(s.front as u8);
        self.u32(s.cloth.len() as u32);
        s.cloth.iter().for_each(|&c| self.vec3(c.into()));
    }
    fn write_patch(&mut self, p: &Patch) {
        self.write_shape(&p.shape);
        self.vec2(p.center);
    }
    fn write_scene(&mut self, s: &Scene) {
        self.text(&s.event);
        self.write_spot(&s.place);
        self.u32(s.hide.len() as u32);
        for h in &s.hide {
            self.write_patch(&h.area);
            self.u8(h.what as u8);
        }
        self.u32(s.paint.len() as u32);
        for p in &s.paint {
            self.write_patch(&p.area);
            self.u8(p.ground as u8);
        }
        self.u32(s.ruin.len() as u32);
        for r in &s.ruin {
            self.write_patch(&r.area);
            self.f32(r.share);
        }
        self.u8(s.unburnt as u8);
        self.u8(s.tower.map_or(0, |t| t as u8 + 1));
        let l = &s.light;
        self.u8(l.sky as u8);
        for v in [l.sun, l.sun_light, l.sky_light, l.haze] {
            self.u8(v.is_some() as u8);
            self.vec3(v.unwrap_or_default());
        }
        self.u8(l.haze_per_metre.is_some() as u8);
        self.f32(l.haze_per_metre.unwrap_or_default());
        self.f32(l.clouds);
        self.vec3(s.eye);
        self.vec3(s.target);
        self.f32(s.fov);
        self.u32(s.people.len() as u32);
        for g in &s.people {
            self.write_patch(&g.area);
            self.u16(g.count);
            self.u8(g.doing as u8);
            self.u8(g.soldiers as u8);
            self.f32(g.facing);
            for v in [g.tint, g.against] {
                self.u8(v.is_some() as u8);
                self.vec3(v.unwrap_or_default());
            }
        }
    }
    fn write_shape(&mut self, shape: &FlattenShape) {
        match shape {
            FlattenShape::Circle { radius_m } => {
                self.u8(0);
                self.f32(*radius_m);
            }
            FlattenShape::Box { half, yaw } => {
                self.u8(1);
                self.vec2(*half);
                self.f32(*yaw);
            }
            FlattenShape::Polygon(pts) => {
                self.u8(2);
                self.u32(pts.len() as u32);
                pts.iter().for_each(|p| self.vec2(*p));
            }
        }
    }
    fn write_flatten(&mut self, f: &Flatten) {
        self.write_shape(&f.shape);
        self.vec2(f.center);
        self.f32(f.feather_m);
        let (tag, v) = match f.height {
            FlattenHeight::Ground(v) => (0, v),
            FlattenHeight::Absolute(v) => (1, v),
        };
        self.u8(tag);
        self.f32(v);
        self.f32(f.level_m);
    }
    fn indices(&mut self, v: &[u16]) {
        self.u32(v.len() as u32);
        v.iter().for_each(|&i| self.u16(i));
    }
    fn write_lore(&mut self, lore: &Lore) {
        self.u32(lore.tags.len() as u32);
        for t in &lore.tags {
            self.text(&t.id);
            self.text(&t.name);
            self.u8(t.book as u8);
        }
        self.u32(lore.entries.len() as u32);
        for e in &lore.entries {
            for text in [&e.id, &e.name, &e.text, &e.coppermind] {
                self.text(text);
            }
            self.indices(&e.related);
            match &e.kind {
                LoreKind::Place(p) => {
                    self.u8(0);
                    self.u8(p.kind as u8);
                    self.u8(p.shadesmar as u8);
                    self.dvec2(p.pos);
                    self.u32(p.label.len() as u32);
                    p.label.iter().for_each(|&v| self.dvec2(v));
                    self.u16(p.settlement.unwrap_or(u16::MAX));
                }
                LoreKind::Event(e) => {
                    self.u8(1);
                    self.u32(e.date.year as u32);
                    self.bytes(&[e.date.month, e.date.week, e.date.day]);
                    self.u8(e.circa as u8);
                    self.text(&e.chapter);
                    self.indices(&e.tags);
                    self.u8(e.shadesmar as u8);
                    self.u8(e.pos.is_some() as u8);
                    self.dvec2(e.pos.unwrap_or_default());
                }
                LoreKind::Character => self.u8(2),
                LoreKind::Group => self.u8(3),
            }
        }
        self.u32(lore.areas.len() as u32);
        for a in &lore.areas {
            self.u8(a.layer as u8);
            self.text(&a.name);
            a.color.iter().for_each(|&c| self.f32(c));
            for line in [&a.outline, &a.label] {
                self.u32(line.len() as u32);
                line.iter().for_each(|&v| self.dvec2(v));
            }
        }
    }
    fn write_solid(&mut self, s: &Solid) {
        self.vec3(s.pos);
        self.quat(s.rot);
        self.vec3(s.half);
        self.u8(s.shape as u8);
        self.u8(s.material as u8);
        self.u8(s.min_lod);
        self.f32(s.tint[0]);
        self.f32(s.tint[1]);
        self.f32(s.tint[2]);
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&e| e <= self.bytes.len())
            .ok_or_else(|| DecodeError("pack ends early".into()))?;
        let s = &self.bytes[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn has(&self, n: usize) -> Result<(), DecodeError> {
        if n > self.bytes.len() - self.at {
            return Err(DecodeError("pack ends early".into()));
        }
        Ok(())
    }
    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, DecodeError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, DecodeError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, DecodeError> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn text(&mut self) -> Result<String, DecodeError> {
        let n = self.u32()? as usize;
        let raw = self.take(n)?;
        String::from_utf8(raw.to_vec()).map_err(|_| DecodeError("invalid utf8".into()))
    }
    fn vec2s(&mut self) -> Result<Vec<Vec2>, DecodeError> {
        let n = self.u32()? as usize;
        self.has(n.saturating_mul(8))?;
        (0..n)
            .map(|_| Ok(Vec2::new(self.f32()?, self.f32()?)))
            .collect()
    }
    fn dvec2(&mut self) -> Result<DVec2, DecodeError> {
        Ok(DVec2::new(self.f64()?, self.f64()?))
    }
    fn dvec3(&mut self) -> Result<DVec3, DecodeError> {
        Ok(DVec3::new(self.f64()?, self.f64()?, self.f64()?))
    }
    fn vec3(&mut self) -> Result<Vec3, DecodeError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    fn quat(&mut self) -> Result<Quat, DecodeError> {
        Ok(Quat::from_xyzw(
            self.f32()?,
            self.f32()?,
            self.f32()?,
            self.f32()?,
        ))
    }
    fn read_heights_delta(&mut self, scale: f32) -> Result<Vec<f32>, DecodeError> {
        let n = self.u32()? as usize;
        let mut out = Vec::with_capacity(n);
        let mut prev: i32 = 0;
        let inv = 1.0 / scale;
        for _ in 0..n {
            let d = unzigzag_i32(self.u32()?);
            prev = prev.wrapping_add(d);
            out.push(prev as f32 * inv);
        }
        Ok(out)
    }
    fn read_roads(&mut self) -> Result<Vec<RoadSpline>, DecodeError> {
        let n = self.u32()? as usize;
        let mut roads = Vec::new();
        for _ in 0..n {
            let name = self.text()?;
            let width_m = self.f32()?;
            let paved = self.u8()? != 0;
            let np = self.u32()? as usize;
            self.has(np.saturating_mul(8))?;
            let mut points = vec![DVec2::ZERO; np];
            self.read_points_delta(&mut points)?;
            roads.push(RoadSpline {
                name,
                width_m,
                paved,
                points,
            });
        }
        Ok(roads)
    }

    fn read_points_delta(&mut self, points: &mut [DVec2]) -> Result<(), DecodeError> {
        let mut at = (0i32, 0i32);
        for p in points {
            at.0 = at.0.wrapping_add(unzigzag_i32(self.u32()?));
            at.1 = at.1.wrapping_add(unzigzag_i32(self.u32()?));
            *p = DVec2::new(at.0 as f64 * 0.1, at.1 as f64 * 0.1);
        }
        Ok(())
    }
    fn vec2(&mut self) -> Result<Vec2, DecodeError> {
        Ok(Vec2::new(self.f32()?, self.f32()?))
    }
    fn read_spot(&mut self) -> Result<SpotOverride, DecodeError> {
        let name = self.text()?;
        let center = self.dvec2()?;
        let radius_m = self.f32()?;
        let nf = self.u32()? as usize;
        let mut flatten = Vec::new();
        for _ in 0..nf {
            flatten.push(self.read_flatten()?);
        }
        let ground = if self.u8()? != 0 {
            Some(Ground::from_u8(self.u8()?).ok_or_else(|| DecodeError("bad spot ground".into()))?)
        } else {
            None
        };
        let clear_flora = self.u8()? != 0;
        let ns = self.u32()? as usize;
        let mut solids = Vec::with_capacity(ns);
        for _ in 0..ns {
            solids.push(self.read_solid()?);
        }
        let mut streams = Vec::new();
        for _ in 0..self.u32()? {
            let mut points = Vec::new();
            for _ in 0..self.u32()? {
                points.push(Vec4::new(
                    self.f32()?,
                    self.f32()?,
                    self.f32()?,
                    self.f32()?,
                ));
            }
            streams.push(Stream { points });
        }
        let mut effects = Vec::new();
        for _ in 0..self.u32()? {
            effects.push(Effect {
                kind: EffectKind::from_u8(self.u8()?)
                    .ok_or_else(|| DecodeError("bad effect".into()))?,
                pos: self.vec3()?,
                radius_m: self.f32()?,
                height_m: self.f32()?,
                strength: self.f32()?,
                tint: self.vec3()?.to_array(),
            });
        }
        let mut ships = Vec::new();
        for _ in 0..self.u32()? {
            ships.push(Ship {
                pos: self.vec2()?,
                yaw: self.f32()?,
                length_m: self.f32()?,
                sails: self.u8()? != 0,
                tint: self.vec3()?.to_array(),
            });
        }
        let bridges = self.strips()?;
        Ok(SpotOverride {
            ships,
            bridges,
            name,
            center,
            radius_m,
            flatten,
            ground,
            clear_flora,
            solids,
            streams,
            effects,
        })
    }
    fn strips(&mut self) -> Result<Vec<Strip>, DecodeError> {
        let mut out = Vec::new();
        for _ in 0..self.u32()? {
            out.push(Strip {
                from: self.vec2()?,
                to: self.vec2()?,
                half_m: self.f32()?,
            });
        }
        Ok(out)
    }
    fn read_city(&mut self) -> Result<CityPlan, DecodeError> {
        let settlement = self.text()?;
        let center = self.dvec2()?;
        let (wall, gates) = (self.vec2s()?, self.vec2s()?);
        let mut areas = [Vec::new(), Vec::new()];
        for list in &mut areas {
            for _ in 0..self.u32()? {
                list.push(self.vec2s()?);
            }
        }
        let [parks, blocks] = areas;
        let mut grounds = Vec::new();
        for _ in 0..self.u32()? {
            let outline = self.vec2s()?;
            let kind = self.u8()?;
            let ground = Ground::from_u8(kind)
                .ok_or_else(|| DecodeError(format!("bad ground of a city: {kind}")))?;
            grounds.push((outline, ground));
        }
        let mut temples = Vec::new();
        for _ in 0..self.u32()? {
            temples.push(self.vec3()?);
        }
        let mut windblades = Vec::new();
        for _ in 0..self.u32()? {
            windblades.push(Windblade {
                crest: self.vec2s()?,
                half_m: self.f32()?,
                height_m: self.f32()?,
            });
        }
        let mut wards = Vec::new();
        for _ in 0..self.u32()? {
            wards.push(Ward {
                outline: self.vec2s()?,
                yaw: self.f32()?,
                block_m: self.vec2()?,
                street_m: self.f32()?,
                taller: self.f32()?,
            });
        }
        let wall_ends = match self.u8()? {
            0 => None,
            _ => Some([self.vec2()?, self.vec2()?]),
        };
        let mut terraces = Vec::new();
        for _ in 0..self.u32()? {
            terraces.push(Terrace {
                line: self.vec2s()?,
                parapet_m: self.f32()?,
            });
        }
        let (stairs, piers) = (self.strips()?, self.strips()?);
        let mut civics = Vec::new();
        for _ in 0..self.u32()? {
            let kind = self.u8()?;
            civics.push(Civic {
                kind: CivicKind::from_u8(kind)
                    .ok_or_else(|| DecodeError(format!("bad civic building: {kind}")))?,
                pos: self.vec2()?,
                yaw: self.f32()?,
                size: self.f32()?,
            });
        }
        let mut style = CityStyle::default();
        for colours in [&mut style.houses, &mut style.roofs] {
            colours.clear();
            for _ in 0..self.u32()? {
                colours.push(self.vec3()?.to_array());
            }
        }
        for v in style.roof_kinds.iter_mut().chain(&mut style.storeys) {
            *v = self.f32()?;
        }
        style.pitch = self.f32()?;
        style.wall_height_m = self.f32()?;
        style.wall_tint = self.vec3()?.to_array();
        style.banner = self.vec3()?.to_array();
        style.wall_rock = self.u8()? != 0;
        style.farms = self.u8()? != 0;
        style.burnt = self.f32()?;
        style.lee = self.f32()?;
        style.plot_m = [self.f32()?, self.f32()?];
        (style.depth_m, style.bronze_domes) = (self.f32()?, self.f32()?);
        let front = Material::from_u8(self.u8()?);
        style.front = front.ok_or_else(|| DecodeError("bad material".into()))?;
        for _ in 0..self.u32()? {
            style.cloth.push(self.vec3()?.to_array());
        }
        Ok(CityPlan {
            settlement,
            center,
            wall,
            gates,
            parks,
            grounds,
            temples,
            blocks,
            wards,
            windblades,
            wall_ends,
            terraces,
            stairs,
            piers,
            civics,
            style,
        })
    }
    fn read_patch(&mut self) -> Result<Patch, DecodeError> {
        Ok(Patch {
            shape: self.read_shape()?,
            center: self.vec2()?,
        })
    }
    fn read_scene(&mut self) -> Result<Scene, DecodeError> {
        let bad = |what: &str| DecodeError(format!("bad {what} in a scene"));
        let event = self.text()?;
        let place = self.read_spot()?;
        let mut hide = Vec::new();
        for _ in 0..self.u32()? {
            hide.push(Hide {
                area: self.read_patch()?,
                what: Hidden::from_u8(self.u8()?).ok_or_else(|| bad("kind"))?,
            });
        }
        let mut paint = Vec::new();
        for _ in 0..self.u32()? {
            paint.push(Paint {
                area: self.read_patch()?,
                ground: Ground::from_u8(self.u8()?).ok_or_else(|| bad("ground"))?,
            });
        }
        let mut ruin = Vec::new();
        for _ in 0..self.u32()? {
            ruin.push(Ruin {
                area: self.read_patch()?,
                share: self.f32()?,
            });
        }
        let unburnt = self.u8()? != 0;
        let tower = match self.u8()? {
            0 => None,
            t => Some(Tower::from_u8(t - 1).ok_or_else(|| bad("tower"))?),
        };
        let sky = SceneSky::from_u8(self.u8()?).ok_or_else(|| bad("sky"))?;
        let mut colours = [None; 4];
        for c in &mut colours {
            let known = self.u8()? != 0;
            *c = known.then_some(self.vec3()?);
        }
        let known = self.u8()? != 0;
        let haze_per_metre = known.then_some(self.f32()?);
        let [sun, sun_light, sky_light, haze] = colours;
        Ok(Scene {
            event,
            place,
            hide,
            paint,
            ruin,
            unburnt,
            tower,
            light: SceneLight {
                sky,
                sun,
                sun_light,
                sky_light,
                haze,
                haze_per_metre,
                clouds: self.f32()?,
            },
            eye: self.vec3()?,
            target: self.vec3()?,
            fov: self.f32()?,
            people: {
                let mut people = Vec::new();
                for _ in 0..self.u32()? {
                    people.push(Group {
                        area: self.read_patch()?,
                        count: self.u16()?,
                        doing: Doing::from_u8(self.u8()?).ok_or_else(|| bad("group"))?,
                        soldiers: self.u8()? != 0,
                        facing: self.f32()?,
                        tint: {
                            let known = self.u8()? != 0;
                            known.then_some(self.vec3()?)
                        },
                        against: {
                            let known = self.u8()? != 0;
                            known.then_some(self.vec3()?)
                        },
                    });
                }
                people
            },
        })
    }
    fn read_shape(&mut self) -> Result<FlattenShape, DecodeError> {
        Ok(match self.u8()? {
            0 => FlattenShape::Circle {
                radius_m: self.f32()?,
            },
            1 => FlattenShape::Box {
                half: self.vec2()?,
                yaw: self.f32()?,
            },
            2 => {
                let n = self.u32()? as usize;
                FlattenShape::Polygon((0..n).map(|_| self.vec2()).collect::<Result<_, _>>()?)
            }
            _ => return Err(DecodeError("bad flatten shape".into())),
        })
    }
    fn read_flatten(&mut self) -> Result<Flatten, DecodeError> {
        let shape = self.read_shape()?;
        let center = self.vec2()?;
        let feather_m = self.f32()?;
        let height = match self.u8()? {
            0 => FlattenHeight::Ground(self.f32()?),
            1 => FlattenHeight::Absolute(self.f32()?),
            _ => return Err(DecodeError("bad flatten height".into())),
        };
        Ok(Flatten {
            shape,
            center,
            feather_m,
            height,
            level_m: self.f32()?,
        })
    }
    /// Indices into a list of `len` items.
    fn indices(&mut self, len: usize) -> Result<Vec<u16>, DecodeError> {
        let n = self.u32()? as usize;
        self.has(n * 2)?;
        let v = (0..n).map(|_| self.u16()).collect::<Result<Vec<_>, _>>()?;
        if v.iter().any(|&i| i as usize >= len) {
            return Err(DecodeError("bad lore index".into()));
        }
        Ok(v)
    }
    fn read_lore(&mut self) -> Result<Lore, DecodeError> {
        let mut tags = Vec::new();
        for _ in 0..self.u32()? {
            tags.push(LoreTag {
                id: self.text()?,
                name: self.text()?,
                book: self.u8()? != 0,
            });
        }
        let n = self.u32()? as usize;
        let mut entries = Vec::new();
        for _ in 0..n {
            let (id, name) = (self.text()?, self.text()?);
            let (text, coppermind) = (self.text()?, self.text()?);
            let related = self.indices(n)?;
            let kind = match self.u8()? {
                0 => LoreKind::Place(Place {
                    kind: PlaceKind::from_u8(self.u8()?)
                        .ok_or_else(|| DecodeError("bad place kind".into()))?,
                    shadesmar: self.u8()? != 0,
                    pos: self.dvec2()?,
                    label: self.line()?,
                    settlement: Some(self.u16()?).filter(|&s| s != u16::MAX),
                }),
                1 => LoreKind::Event(Event {
                    date: RosharDate {
                        year: self.u32()? as i32,
                        month: self.u8()?,
                        week: self.u8()?,
                        day: self.u8()?,
                    },
                    circa: self.u8()? != 0,
                    chapter: self.text()?,
                    tags: self.indices(tags.len())?,
                    shadesmar: self.u8()? != 0,
                    pos: {
                        let known = self.u8()? != 0;
                        known.then_some(self.dvec2()?)
                    },
                }),
                2 => LoreKind::Character,
                3 => LoreKind::Group,
                k => return Err(DecodeError(format!("bad lore kind {k}"))),
            };
            entries.push(LoreEntry {
                id,
                name,
                text,
                coppermind,
                kind,
                related,
            });
        }
        let mut areas = Vec::new();
        for _ in 0..self.u32()? {
            areas.push(Area {
                layer: match self.u8()? {
                    0 => Layer::Kingdoms,
                    1 => Layer::Control,
                    2 => Layer::Nations,
                    k => return Err(DecodeError(format!("bad layer {k}"))),
                },
                name: self.text()?,
                color: [self.f32()?, self.f32()?, self.f32()?],
                outline: self.line()?,
                label: self.line()?,
            });
        }
        Ok(Lore {
            tags,
            entries,
            areas,
        })
    }
    fn line(&mut self) -> Result<Vec<DVec2>, DecodeError> {
        let n = self.u32()?;
        (0..n).map(|_| self.dvec2()).collect()
    }
    fn read_solid(&mut self) -> Result<Solid, DecodeError> {
        let pos = self.vec3()?;
        let rot = self.quat()?;
        let half = self.vec3()?;
        let shape = Shape::from_u8(self.u8()?).ok_or_else(|| DecodeError("bad shape".into()))?;
        let material =
            Material::from_u8(self.u8()?).ok_or_else(|| DecodeError("bad material".into()))?;
        let min_lod = self.u8()?;
        let tint = [self.f32()?, self.f32()?, self.f32()?];
        Ok(Solid {
            pos,
            rot,
            half,
            shape,
            material,
            tint,
            min_lod,
        })
    }
}

fn zigzag_i32(d: i32) -> u32 {
    ((d << 1) ^ (d >> 31)) as u32
}

fn unzigzag_i32(z: u32) -> i32 {
    ((z >> 1) as i32) ^ -((z & 1) as i32)
}

/// Encode a `WorldPack` into a deflated binary blob.
pub fn encode_world(world: &WorldPack) -> Vec<u8> {
    let mut w = Writer::default();
    w.u64(world.seed);

    // Nations
    w.u32(world.nations.len() as u32);
    for n in &world.nations {
        w.u16(n.id);
        w.text(&n.slug);
        w.text(&n.name);
        w.u8(n.primary_biome as u8);
        w.f32(n.pop_density);
        w.f32(n.storm_exposure);
        w.f32(n.arch_tint[0]);
        w.f32(n.arch_tint[1]);
        w.f32(n.arch_tint[2]);
        w.dvec2(n.center);
    }

    // Regions (LOD 0)
    assert_eq!(world.regions.len(), REGION_COUNT);
    w.u32(world.regions.len() as u32);
    for r in &world.regions {
        w.u8(r.id.lod);
        w.u32(r.id.x);
        w.u32(r.id.y);
        w.u16(r.nation_id);
        w.u8(r.dominant_biome as u8);
        w.f32(r.min_z);
        w.f32(r.max_z);
        w.write_heights_delta(&r.heights, 10.0); // decimetres
        for &g in &r.cover {
            w.u8(g as u8);
        }
        for &b in &r.biomes {
            w.u8(b as u8);
        }
        w.bytes(&r.population);
        w.bytes(&r.storm_exposure);
    }

    // Settlements
    w.u32(world.settlements.len() as u32);
    for s in &world.settlements {
        w.text(&s.name);
        w.u16(s.region_id);
        w.dvec2(s.pos);
        w.u8(s.kind as u8);
        w.u32(s.population);
        w.u8(u8::from(s.has_oathgate));
        w.u32(s.seed);
    }

    // Roads
    w.write_roads(&world.roads);
    w.write_roads(&world.streets);

    // Rivers
    w.u32(world.rivers.len() as u32);
    for riv in &world.rivers {
        w.text(&riv.name);
        w.f32(riv.width_m);
        w.u8(riv.strahler);
        match riv.mouth {
            RiverMouth::Ocean => {
                w.u8(0);
                w.u32(0);
            }
            RiverMouth::Purelake => {
                w.u8(1);
                w.u32(0);
            }
            RiverMouth::Confluence(parent) => {
                w.u8(2);
                w.u32(parent);
            }
            RiverMouth::Chasm => {
                w.u8(3);
                w.u32(0);
            }
        }
        w.u32(riv.points.len() as u32);
        w.write_points_delta(&riv.points);
        w.write_heights_delta(&riv.heights_m, 100.0);
        w.write_heights_delta(&riv.widths_m, 10.0);
    }

    // Spot overrides
    w.u32(world.spots.len() as u32);
    world.spots.iter().for_each(|sp| w.write_spot(sp));
    w.u32(world.scenes.len() as u32);
    world.scenes.iter().for_each(|scene| w.write_scene(scene));

    // Macro landmarks
    w.u32(world.landmarks.len() as u32);
    for lm in &world.landmarks {
        w.text(&lm.name);
        w.dvec3(lm.pos);
        w.u32(lm.solids.len() as u32);
        for s in &lm.solids {
            w.write_solid(s);
        }
    }

    w.u32(world.cities.len() as u32);
    world.cities.iter().for_each(|c| w.write_city(c));
    w.u32(world.warcamps.len() as u32);
    for c in &world.warcamps {
        w.text(&c.name);
        w.dvec2(c.center);
        w.f32(c.radius_m);
        w.f32(c.rim_m);
        w.u32(c.gates.len() as u32);
        c.gates.iter().for_each(|&g| w.f32(g));
        w.vec3(c.tint.into());
        w.f32(c.order);
        w.u32(c.crews);
        w.u32(c.seed);
    }

    w.write_lore(&world.lore);

    let t = &world.terrain;
    w.dvec2(t.shattered_center);
    w.f64(t.shattered_radius_km);
    w.f32(t.shattered_elevation_m);
    w.f32(t.shattered_relief_m);
    w.u32(t.plains.len() as u32);
    for (center, radius_km) in &t.plains {
        w.dvec2(*center);
        w.f64(*radius_km);
    }
    w.u32(t.base.len() as u32);
    w.bytes(&t.base);

    let compressed = miniz_oxide::deflate::compress_to_vec(&w.0, 6);
    let mut out = Vec::with_capacity(12 + compressed.len());
    out.extend_from_slice(&WORLD_MAGIC);
    out.extend_from_slice(&PACK_VERSION.to_le_bytes());
    out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    out.extend_from_slice(&compressed);
    out
}

/// Decode a `WorldPack` from a deflated binary blob.
pub fn decode_world(bytes: &[u8]) -> Result<WorldPack, DecodeError> {
    if bytes.len() < 12 {
        return Err(DecodeError("world pack too short".into()));
    }
    if bytes[0..4] != WORLD_MAGIC {
        return Err(DecodeError("bad world pack magic".into()));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != PACK_VERSION {
        return Err(DecodeError(format!(
            "world pack has version {version} but this build needs {PACK_VERSION}; \
             rebuild it with `cargo run --release -p roshar-build`"
        )));
    }
    let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if 12 + len > bytes.len() {
        return Err(DecodeError("truncated world pack payload".into()));
    }
    let raw = miniz_oxide::inflate::decompress_to_vec(&bytes[12..12 + len])
        .map_err(|e| DecodeError(format!("inflate world pack failed: {e:?}")))?;
    let mut r = Reader::new(&raw);

    let seed = r.u64()?;
    let n_nations = r.u32()? as usize;
    let mut nations = Vec::with_capacity(n_nations);
    for _ in 0..n_nations {
        let id = r.u16()?;
        let slug = r.text()?;
        let name = r.text()?;
        let primary_biome =
            Biome::from_u8(r.u8()?).ok_or_else(|| DecodeError("bad biome".into()))?;
        let pop_density = r.f32()?;
        let storm_exposure = r.f32()?;
        let arch_tint = [r.f32()?, r.f32()?, r.f32()?];
        let center = r.dvec2()?;
        nations.push(NationMeta {
            id,
            slug,
            name,
            primary_biome,
            pop_density,
            storm_exposure,
            arch_tint,
            center,
        });
    }

    let n_regions = r.u32()? as usize;
    if n_regions != REGION_COUNT {
        return Err(DecodeError(format!(
            "expected {REGION_COUNT} regions, got {n_regions}"
        )));
    }
    let cover_len = (LOD0_COVER_SIDE * LOD0_COVER_SIDE) as usize;
    let mut regions = Vec::with_capacity(n_regions);
    for _ in 0..n_regions {
        let id = NodeId::new(r.u8()?, r.u32()?, r.u32()?);
        let nation_id = r.u16()?;
        let dominant_biome =
            Biome::from_u8(r.u8()?).ok_or_else(|| DecodeError("bad region biome".into()))?;
        let min_z = r.f32()?;
        let max_z = r.f32()?;
        let heights = r.read_heights_delta(10.0)?;
        if heights.len() != LOD0_VERTS * LOD0_VERTS {
            return Err(DecodeError("bad lod0 height grid length".into()));
        }
        let mut cover = Vec::with_capacity(cover_len);
        for _ in 0..cover_len {
            cover.push(Ground::from_u8(r.u8()?).ok_or_else(|| DecodeError("bad ground".into()))?);
        }
        let mut biomes = Vec::with_capacity(cover_len);
        for _ in 0..cover_len {
            biomes.push(Biome::from_u8(r.u8()?).ok_or_else(|| DecodeError("bad biome".into()))?);
        }
        let population = r.take(cover_len)?.to_vec();
        let storm_exposure = r.take(cover_len)?.to_vec();
        regions.push(RegionLod0 {
            id,
            nation_id,
            dominant_biome,
            heights,
            cover,
            biomes,
            population,
            storm_exposure,
            min_z,
            max_z,
        });
    }

    let n_settlements = r.u32()? as usize;
    let mut settlements = Vec::with_capacity(n_settlements);
    for _ in 0..n_settlements {
        let name = r.text()?;
        let region_id = r.u16()?;
        let pos = r.dvec2()?;
        let kind = SettlementKind::from_u8(r.u8()?)
            .ok_or_else(|| DecodeError("bad settlement kind".into()))?;
        let population = r.u32()?;
        let has_oathgate = r.u8()? != 0;
        let seed = r.u32()?;
        settlements.push(Settlement {
            name,
            region_id,
            pos,
            kind,
            population,
            has_oathgate,
            seed,
        });
    }

    let roads = r.read_roads()?;
    let streets = r.read_roads()?;

    let n_rivers = r.u32()? as usize;
    let mut rivers = Vec::with_capacity(n_rivers);
    for _ in 0..n_rivers {
        let name = r.text()?;
        let width_m = r.f32()?;
        let strahler = r.u8()?;
        let mouth_tag = r.u8()?;
        let mouth_arg = r.u32()?;
        let mouth = match mouth_tag {
            0 => RiverMouth::Ocean,
            1 => RiverMouth::Purelake,
            2 => RiverMouth::Confluence(mouth_arg),
            3 => RiverMouth::Chasm,
            _ => return Err(DecodeError("bad river mouth tag".into())),
        };
        let np = r.u32()? as usize;
        // Each point takes 8 bytes, so a corrupt count fails before it allocates.
        r.has(np.saturating_mul(8))?;
        let mut points = vec![DVec2::ZERO; np];
        r.read_points_delta(&mut points)?;
        let heights_m = r.read_heights_delta(100.0)?;
        let widths_m = r.read_heights_delta(10.0)?;
        rivers.push(RiverSpline {
            name,
            width_m,
            points,
            heights_m,
            widths_m,
            strahler,
            mouth,
        });
    }

    let n_spots = r.u32()? as usize;
    let mut spots = Vec::with_capacity(n_spots);
    for _ in 0..n_spots {
        spots.push(r.read_spot()?);
    }
    let mut scenes = Vec::new();
    for _ in 0..r.u32()? {
        scenes.push(r.read_scene()?);
    }

    let n_landmarks = r.u32()? as usize;
    let mut landmarks = Vec::with_capacity(n_landmarks);
    for _ in 0..n_landmarks {
        let name = r.text()?;
        let pos = r.dvec3()?;
        let ns = r.u32()? as usize;
        let mut solids = Vec::with_capacity(ns);
        for _ in 0..ns {
            solids.push(r.read_solid()?);
        }
        landmarks.push(MacroLandmark { name, pos, solids });
    }

    let mut cities = Vec::new();
    for _ in 0..r.u32()? {
        cities.push(r.read_city()?);
    }
    let mut warcamps = Vec::new();
    for _ in 0..r.u32()? {
        warcamps.push(Warcamp {
            name: r.text()?,
            center: r.dvec2()?,
            radius_m: r.f32()?,
            rim_m: r.f32()?,
            gates: (0..r.u32()?).map(|_| r.f32()).collect::<Result<_, _>>()?,
            tint: r.vec3()?.to_array(),
            order: r.f32()?,
            crews: r.u32()?,
            seed: r.u32()?,
        });
    }

    let lore = r.read_lore()?;

    let terrain = TerrainPack {
        shattered_center: r.dvec2()?,
        shattered_radius_km: r.f64()?,
        shattered_elevation_m: r.f32()?,
        shattered_relief_m: r.f32()?,
        plains: {
            let n = r.u32()? as usize;
            r.has(n * 24)?;
            (0..n)
                .map(|_| Ok((r.dvec2()?, r.f64()?)))
                .collect::<Result<_, DecodeError>>()?
        },
        base: {
            let n = r.u32()? as usize;
            r.take(n)?.to_vec()
        },
    };

    Ok(WorldPack {
        terrain,
        derived: Default::default(),
        seed,
        nations,
        regions,
        settlements,
        roads,
        streets,
        rivers,
        spots,
        landmarks,
        cities,
        warcamps,
        lore,
        scenes,
        scene: None,
        era: Default::default(),
    })
}

/// Encode a `ZonePack` (`LOD 1..=12`) into a deflated binary blob.
pub fn encode_zone(zone: &ZonePack) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(zone.id.lod);
    w.u32(zone.id.x);
    w.u32(zone.id.y);
    w.f32(zone.min_z);
    w.f32(zone.max_z);
    w.write_heights_delta(&zone.heights, 100.0); // centimetres
    for &g in &zone.cover {
        w.u8(g as u8);
    }
    for &b in &zone.biomes {
        w.u8(b as u8);
    }
    w.bytes(&zone.canopy);
    w.bytes(&zone.wetness);
    w.bytes(&zone.shore_sdf);
    w.bytes(&zone.water_flow);

    let compressed = miniz_oxide::deflate::compress_to_vec(&w.0, 6);
    let mut out = Vec::with_capacity(12 + compressed.len());
    out.extend_from_slice(&ZONE_MAGIC);
    out.extend_from_slice(&ZONE_VERSION.to_le_bytes());
    out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    out.extend_from_slice(&compressed);
    out
}

/// Decode a `ZonePack` from a deflated binary blob.
pub fn decode_zone(bytes: &[u8]) -> Result<ZonePack, DecodeError> {
    if bytes.len() < 12 || bytes[0..4] != ZONE_MAGIC {
        return Err(DecodeError("bad zone pack header".into()));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != ZONE_VERSION {
        return Err(DecodeError(format!(
            "unsupported zone pack version {version}"
        )));
    }
    let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if 12 + len > bytes.len() {
        return Err(DecodeError("truncated zone pack payload".into()));
    }
    let raw = miniz_oxide::inflate::decompress_to_vec(&bytes[12..12 + len])
        .map_err(|e| DecodeError(format!("inflate zone pack failed: {e:?}")))?;
    let mut r = Reader::new(&raw);

    let id = NodeId::new(r.u8()?, r.u32()?, r.u32()?);
    let min_z = r.f32()?;
    let max_z = r.f32()?;
    let heights = r.read_heights_delta(100.0)?;
    if heights.len() != NODE_VERTS * NODE_VERTS {
        return Err(DecodeError("bad zone height grid length".into()));
    }
    let cells = (NODE_QUADS * NODE_QUADS) as usize;
    let mut cover = Vec::with_capacity(cells);
    for _ in 0..cells {
        cover.push(Ground::from_u8(r.u8()?).ok_or_else(|| DecodeError("bad zone ground".into()))?);
    }
    let mut biomes = Vec::with_capacity(cells);
    for _ in 0..cells {
        biomes.push(Biome::from_u8(r.u8()?).ok_or_else(|| DecodeError("bad zone biome".into()))?);
    }
    let canopy = r.take(NODE_VERTS * NODE_VERTS)?.to_vec();
    let wetness = r.take(cells)?.to_vec();
    let shore_sdf = r.take(NODE_VERTS * NODE_VERTS)?.to_vec();
    let water_flow = r.take(NODE_VERTS * NODE_VERTS)?.to_vec();

    Ok(ZonePack {
        id,
        heights,
        cover,
        biomes,
        canopy,
        wetness,
        shore_sdf,
        water_flow,
        min_z,
        max_z,
    })
}
