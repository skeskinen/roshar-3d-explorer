//! Pack encoding: companded heights, MED prediction, byte planes, deflate; rivers as chain codes.

use roshar_lore::terrain::Coastline;

use super::{BaseMap, BaseRiver, Grid, Surface};

/// Height step is `1 m` at sea level and grows by `1 m` per this many metres.
const COMPAND_M: f32 = 1_000.0;
const DIRS: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

fn quantise(z: f32) -> i32 {
    (COMPAND_M * (z.max(0.0) / COMPAND_M).ln_1p()).round() as i32
}

fn restore(q: i32) -> f32 {
    COMPAND_M * (q as f32 / COMPAND_M).exp_m1()
}

fn predict(q: &[i32], w: usize, i: usize) -> i32 {
    let (x, y) = (i % w, i / w);
    let west = if x > 0 { q[i - 1] } else { 0 };
    let south = if y > 0 { q[i - w] } else { 0 };
    let corner = if x > 0 && y > 0 { q[i - w - 1] } else { 0 };
    if corner >= west.max(south) {
        west.min(south)
    } else if corner <= west.min(south) {
        west.max(south)
    } else {
        west + south - corner
    }
}

fn has_height(s: Surface) -> bool {
    matches!(s, Surface::Land | Surface::Lake)
}

/// Serialise a map. Heights are stored for land and lakes; the sea floor is derived at load.
pub fn encode(m: &BaseMap) -> Vec<u8> {
    let g = &m.grid;
    let land = |i: usize| has_height(m.surface[i]);
    let q: Vec<i32> = (0..g.len())
        .map(|i| if land(i) { quantise(m.z[i]) } else { 0 })
        .collect();
    let (mut lo, mut hi) = (Vec::new(), Vec::new());
    for i in (0..g.len()).filter(|i| land(*i)) {
        let r = q[i] - predict(&q, g.w, i);
        let zz = ((r << 1) ^ (r >> 31)) as u32;
        lo.push(zz as u8);
        hi.push((zz >> 8) as u8);
    }
    // Shore distance in steps, above 8 on land, with the water kind in the upper bits.
    let coast: Vec<u8> = (0..g.len())
        .map(|i| {
            let k = (m.shore[i] / Coastline::STEP_KM).round().clamp(-7.0, 7.0) as i32;
            let kind = m.surface[i];
            let k = if kind == Surface::Land {
                k.max(1)
            } else {
                k.min(0)
            };
            (k + 8) as u8 | (kind as u8) << 4
        })
        .collect();
    let mut riv = (m.rivers.len() as u32).to_le_bytes().to_vec();
    for r in &m.rivers {
        riv.extend((r.nodes.len() as u16).to_le_bytes());
        riv.push(r.drawn as u8);
        riv.extend(r.nodes[0].to_le_bytes());
    }
    for r in &m.rivers {
        for n in r.nodes.windows(2) {
            let d = n[1] as i64 - n[0] as i64;
            let k = DIRS
                .iter()
                .position(|(x, y)| *x as i64 + *y as i64 * g.w as i64 == d);
            riv.push(k.expect("river nodes are 8-connected") as u8);
        }
    }
    for r in &m.rivers {
        let mut last = 0u8;
        for a in &r.area_km2 {
            let v = (a.max(1.0).log2() * 10.0).round() as u8;
            riv.push(v.wrapping_sub(last));
            last = v;
        }
    }
    let mut out = b"RSB4".to_vec();
    out.extend((g.w as u16).to_le_bytes());
    out.extend((g.h as u16).to_le_bytes());
    out.extend((g.dx as f32).to_le_bytes());
    for part in [&coast, &lo, &hi, &riv] {
        let c = miniz_oxide::deflate::compress_to_vec(part, 9);
        out.extend((part.len() as u32).to_le_bytes());
        out.extend((c.len() as u32).to_le_bytes());
        out.extend(c);
    }
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("base terrain data is truncated".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u16(&mut self) -> Result<usize, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize)
    }
    fn u32(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }
    fn part(&mut self, limit: usize) -> Result<Vec<u8>, String> {
        let (raw, packed) = (self.u32()?, self.u32()?);
        if raw > limit {
            return Err("base terrain section is too large".into());
        }
        let v = miniz_oxide::inflate::decompress_to_vec_with_limit(self.take(packed)?, raw)
            .map_err(|e| format!("base terrain inflate failed: {e:?}"))?;
        if v.len() == raw {
            Ok(v)
        } else {
            Err("base terrain section is truncated".into())
        }
    }
}

pub fn decode(bytes: &[u8]) -> Result<BaseMap, String> {
    let mut r = Reader(bytes);
    if r.take(4)? != b"RSB4" {
        return Err("not a base terrain map".into());
    }
    let (w, h) = (r.u16()?, r.u16()?);
    let dx = f32::from_le_bytes(r.take(4)?.try_into().unwrap()) as f64;
    if w < 8 || h < 8 || !(dx.is_finite() && dx > 0.0) {
        return Err("bad base terrain header".into());
    }
    let grid = Grid { w, h, dx };
    let n = grid.len();
    let (coast, lo, hi) = (r.part(n)?, r.part(n)?, r.part(n)?);
    let riv = r.part(16 * n)?;

    let mut surface = Vec::with_capacity(n);
    for c in &coast {
        surface.push(match c >> 4 {
            0 => Surface::Land,
            1 => Surface::Sea,
            2 => Surface::Purelake,
            3 => Surface::Lake,
            _ => return Err("bad surface kind".into()),
        });
    }
    let shore = coast
        .iter()
        .map(|c| ((c & 15) as f32 - 8.0) * Coastline::STEP_KM)
        .collect();
    let land = surface.iter().filter(|s| has_height(**s)).count();
    if surface.len() != n || lo.len() != land || hi.len() != land {
        return Err("base terrain sections disagree".into());
    }
    let mut q = vec![0i32; n];
    let mut z = vec![0.0f32; n];
    let mut k = 0;
    for i in 0..n {
        if has_height(surface[i]) {
            let zz = lo[k] as u32 | (hi[k] as u32) << 8;
            q[i] = predict(&q, w, i) + ((zz >> 1) as i32 ^ -((zz & 1) as i32));
            z[i] = restore(q[i]).max(1.0);
            k += 1;
        }
    }

    let mut r = Reader(&riv);
    let count = r.u32()?;
    let mut heads = Vec::new();
    for _ in 0..count {
        heads.push((r.u16()?, r.take(1)?[0] != 0, r.u32()?));
    }
    let mut rivers = Vec::with_capacity(heads.len());
    for (len, drawn, start) in heads {
        let mut nodes = vec![start as u32];
        let (mut x, mut y) = ((start % w) as i32, (start / w) as i32);
        for d in r.take(len.saturating_sub(1))? {
            let (ox, oy) = DIRS[(*d & 7) as usize];
            (x, y) = (x + ox, y + oy);
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                return Err("river leaves the grid".into());
            }
            nodes.push(y as u32 * w as u32 + x as u32);
        }
        if start >= n || len < 2 {
            return Err("bad river header".into());
        }
        rivers.push(BaseRiver {
            nodes,
            area_km2: Vec::with_capacity(len),
            drawn,
        });
    }
    for v in &mut rivers {
        let mut last = 0u8;
        for d in r.take(v.nodes.len())? {
            last = last.wrapping_add(*d);
            v.area_km2.push((last as f32 / 10.0).exp2());
        }
    }
    Ok(BaseMap {
        grid,
        z,
        shore,
        surface,
        rivers,
    })
}
