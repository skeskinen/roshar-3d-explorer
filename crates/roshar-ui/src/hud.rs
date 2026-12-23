//! The Explorer HUD: telemetry card, compass, action pills, World Atlas drawer and clickable minimap.
//!
//! This is layout and hit testing only; `gpu::HudRenderer` draws the result.

use bytemuck::{Pod, Zeroable};
use glam::{DVec2, DVec3};
use roshar_pack::{
    Biome, Ground, LOD0_COVER_SIDE, REGION_COLS, REGION_ROWS, WORLD_HEIGHT_M, WORLD_WIDTH_M,
    WorldPack,
};
use roshar_render::{FrameStats, View};

use crate::{
    destinations::{Destination, curated_destinations},
    font8x8::glyph_uv,
};

pub(crate) const MAP_W: u32 = REGION_COLS * LOD0_COVER_SIDE; // 640
pub(crate) const MAP_H: u32 = REGION_ROWS * LOD0_COVER_SIDE; // 384
pub(crate) const MAX_VERTS: usize = 65_536;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct HudVertex {
    pos: [f32; 2],
    uv_mode: [f32; 4], // xy = uv, z = mode (0 solid, 1 font, 2 minimap), w = unused
    color: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// Interactive actions returned by HUD clicks.
#[derive(Clone, Debug)]
pub enum HudAction {
    TeleportDestination(usize),
    TeleportWorldXY(DVec2),
    ToggleAtlas,
    CycleWeather,
    SpeedDown,
    SpeedUp,
    ToggleOrbitGround,
    ToggleHud,
}

/// Live telemetry passed into HUD rendering each frame.
pub struct HudSnapshot<'a> {
    pub view: &'a View,
    pub alt_agl: f64,
    pub speed_mps: f64,
    pub speed_dial: f64,
    pub modifier_tag: &'static str,
    pub weather_label: &'static str,
    pub stats: FrameStats,
    /// `None` in still pictures, where a frame rate would mean nothing.
    pub fps: Option<f32>,
    pub cursor_px: Option<(f32, f32)>,
    pub active_dest: Option<usize>,
}

struct HitTarget {
    rect: Rect,
    action: HudAction,
}

pub struct ExplorerHud {
    pub visible: bool,
    pub atlas_open: bool,
    pub atlas_scroll: f32,
    pub selected_dest: usize,
    pub destinations: Vec<Destination>,

    pub(crate) verts: Vec<HudVertex>,
    hits: Vec<HitTarget>,
    minimap_rect: Rect,
    atlas_rect: Rect,
    pub(crate) screen_w: f32,
    pub(crate) screen_h: f32,
}

impl Default for ExplorerHud {
    fn default() -> Self {
        Self {
            visible: true,
            atlas_open: false,
            atlas_scroll: 0.0,
            selected_dest: 0,
            destinations: curated_destinations(),
            verts: Vec::with_capacity(16_384),
            hits: Vec::with_capacity(64),
            minimap_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            atlas_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            screen_w: 1280.0,
            screen_h: 720.0,
        }
    }
}

impl ExplorerHud {
    /// True if the screen coordinate sits over an interactive HUD panel (so mouse clicks/wheel
    /// shouldn't drag or zoom the 3D camera).
    pub fn wants_pointer(&self, px: f32, py: f32) -> bool {
        if !self.visible {
            return false;
        }
        if self.minimap_rect.contains(px, py) {
            return true;
        }
        if self.atlas_open && self.atlas_rect.contains(px, py) {
            return true;
        }
        self.hits.iter().any(|h| h.rect.contains(px, py))
    }

    pub fn scroll_atlas(&mut self, delta_lines: f32) {
        let max_scroll =
            ((self.destinations.len() as f32) * 44.0 - (self.atlas_rect.h - 46.0)).max(0.0);
        self.atlas_scroll = (self.atlas_scroll - delta_lines * 38.0).clamp(0.0, max_scroll);
    }

    pub fn move_selection(&mut self, delta: i32) {
        let len = self.destinations.len() as i32;
        if len == 0 {
            return;
        }
        self.selected_dest = (self.selected_dest as i32 + delta).rem_euclid(len) as usize;
        // Keep selection scrolled into view
        let item_top = self.selected_dest as f32 * 44.0;
        let view_h = (self.atlas_rect.h - 52.0).max(88.0);
        if item_top < self.atlas_scroll {
            self.atlas_scroll = item_top;
        } else if item_top + 44.0 > self.atlas_scroll + view_h {
            self.atlas_scroll = item_top + 44.0 - view_h;
        }
    }

    /// Handle left click at `(px, py)` in physical pixels.
    pub fn handle_click(&self, px: f32, py: f32) -> Option<HudAction> {
        if !self.visible {
            return None;
        }
        for h in self.hits.iter().rev() {
            if h.rect.contains(px, py) {
                return Some(h.action.clone());
            }
        }
        if self.minimap_rect.contains(px, py) {
            let u = ((px - self.minimap_rect.x) / self.minimap_rect.w.max(1.0)).clamp(0.0, 1.0);
            let v_top = ((py - self.minimap_rect.y) / self.minimap_rect.h.max(1.0)).clamp(0.0, 1.0);
            let world_x = u as f64 * WORLD_WIDTH_M;
            let world_y = (1.0 - v_top as f64) * WORLD_HEIGHT_M;
            return Some(HudAction::TeleportWorldXY(DVec2::new(world_x, world_y)));
        }
        None
    }

    /// Lay out this frame's interface: what `HudRenderer` draws and what clicks can hit.
    pub fn layout(&mut self, world: &WorldPack, width: u32, height: u32, snap: &HudSnapshot<'_>) {
        self.screen_w = width.max(1) as f32;
        self.screen_h = height.max(1) as f32;
        self.verts.clear();
        self.hits.clear();
        self.minimap_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.atlas_rect = Rect::new(0.0, 0.0, 0.0, 0.0);

        if !self.visible {
            // Subtle tiny corner hint so user remembers F1 brings HUD back
            self.push_panel(
                Rect::new(self.screen_w - 118.0, 12.0, 106.0, 22.0),
                [0.05, 0.08, 0.12, 0.55],
                [0.30, 0.65, 0.85, 0.35],
            );
            self.push_text(
                self.screen_w - 108.0,
                19.0,
                1.0,
                "[F1] SHOW HUD",
                [0.80, 0.90, 0.98, 0.80],
            );
            return;
        }

        let hover = snap.cursor_px.unwrap_or((-1000.0, -1000.0));
        let (nation_name, biome_label) = current_nation_biome(world, snap.view.eye.truncate());
        let nearest = nearest_settlement_info(world, snap.view.eye.truncate());

        // 1. Top-Left Telemetry & Location Card
        let tl = Rect::new(14.0, 14.0, 356.0, 96.0);
        self.push_panel(tl, [0.04, 0.07, 0.11, 0.78], [0.24, 0.62, 0.86, 0.55]);
        // Accent left bar
        self.push_rect(Rect::new(tl.x, tl.y, 4.0, tl.h), [0.18, 0.78, 0.96, 0.95]);
        let nation = nation_name.to_uppercase();
        let title_line = format!("{nation} - {biome_label}");
        let title = if title_line.len() <= 33 {
            &title_line
        } else {
            &nation
        };
        let x = tl.x + 14.0;
        self.push_text(
            x,
            tl.y + 8.0,
            1.25,
            &truncate_str(title, 33),
            [0.95, 0.98, 1.0, 1.0],
        );

        // Keep absolute coordinates near the top, even in a cropped screenshot.
        let xyz = coordinate_line(snap.view.eye);
        self.push_text(x, tl.y + 26.0, 1.0, &xyz, [1.0, 0.88, 0.53, 1.0]);
        let hdg = heading_deg(snap.view.yaw);
        let agl = if snap.alt_agl < 100.0 {
            format!("{:.1} m", snap.alt_agl)
        } else {
            format_dist(snap.alt_agl)
        };
        let pose = format!(
            "AGL {agl}  HDG {hdg:05.1} {}  PITCH {:+.1}",
            compass_cardinal(hdg),
            snap.view.pitch.to_degrees()
        );
        self.push_text(x, tl.y + 40.0, 1.0, &pose, [0.76, 0.94, 1.0, 1.0]);

        if let Some((sname, dist_m, bearing)) = nearest {
            let near_str = if dist_m < 1_800.0 {
                format!("At: {} ({})", sname, format_dist(dist_m))
            } else {
                format!("Nearest: {} ({} {})", sname, format_dist(dist_m), bearing)
            };
            self.push_text(
                x,
                tl.y + 54.0,
                1.0,
                &truncate_str(&near_str, 41),
                [0.90, 0.93, 0.98, 0.95],
            );
        }

        let spd_str = format!(
            "FOV {:.1}  SPD {}/s {:.2}x {}",
            snap.view.fov.to_degrees(),
            format_dist(snap.speed_mps),
            snap.speed_dial,
            snap.modifier_tag
        );
        self.push_text(
            x,
            tl.y + 67.0,
            1.0,
            &truncate_str(&spd_str, 41),
            [0.56, 0.94, 0.82, 0.95],
        );

        let mut perf_str = snap.fps.map_or(String::new(), |f| format!("{f:.0}FPS | "));
        perf_str += &format!(
            "LOD {} | TILES {}/{}",
            snap.stats.max_lod_active, snap.stats.cached_zones, snap.stats.terrain_slots,
        );
        if snap.stats.streaming_queued > 0 {
            perf_str += &format!(" Q{}", snap.stats.streaming_queued);
        }
        self.push_text(
            x,
            tl.y + 80.0,
            1.0,
            &truncate_str(&perf_str, 41),
            [0.62, 0.72, 0.82, 0.88],
        );

        // 2. Top-Center Dynamic Compass Strip (if wide enough)
        if self.screen_w >= 960.0 {
            let cw = 290.0;
            let cx = (self.screen_w - cw) * 0.5;
            let comp = Rect::new(cx, 14.0, cw, 34.0);
            self.push_panel(comp, [0.04, 0.07, 0.11, 0.74], [0.24, 0.62, 0.86, 0.45]);
            self.draw_compass(comp, world, snap.view);
        }

        // 3. Top-Right Clickable Quick-Action Pill Bar
        let mut rx = self.screen_w - 14.0;
        let py = 14.0;
        let ph = 28.0;
        let pills: Vec<(String, f32, HudAction, bool)> = vec![
            ("[F1]".into(), 48.0, HudAction::ToggleHud, false),
            (
                if snap.alt_agl > 40_000.0 {
                    "[G] GROUND".into()
                } else {
                    "[G] ORBIT".into()
                },
                96.0,
                HudAction::ToggleOrbitGround,
                false,
            ),
            ("[+]".into(), 34.0, HudAction::SpeedUp, false),
            ("[-]".into(), 34.0, HudAction::SpeedDown, false),
            (
                format!("[H] {}", short_weather(snap.weather_label)),
                104.0,
                HudAction::CycleWeather,
                snap.weather_label != "Clear",
            ),
            (
                "[M] ATLAS".into(),
                92.0,
                HudAction::ToggleAtlas,
                self.atlas_open,
            ),
        ];
        for (label, pw, action, active) in pills {
            rx -= pw;
            let r = Rect::new(rx, py, pw, ph);
            let is_hov = r.contains(hover.0, hover.1);
            let bg = if active {
                [0.12, 0.36, 0.54, 0.90]
            } else if is_hov {
                [0.14, 0.24, 0.36, 0.88]
            } else {
                [0.04, 0.07, 0.11, 0.76]
            };
            let border = if active || is_hov {
                [0.34, 0.82, 1.0, 0.90]
            } else {
                [0.24, 0.56, 0.78, 0.45]
            };
            self.push_panel(r, bg, border);
            let tx = r.x + ((r.w - label.len() as f32 * 8.0) * 0.5).max(5.0);
            self.push_text(tx, r.y + 10.0, 1.0, &label, [0.92, 0.97, 1.0, 0.98]);
            self.hits.push(HitTarget { rect: r, action });
            rx -= 6.0;
        }

        // 4. Collapsible World Atlas & Fast-Travel Drawer (Left side below telemetry)
        if self.atlas_open {
            let aw = 356.0;
            let ay = 120.0;
            let ah = (self.screen_h - ay - 46.0).clamp(180.0, 560.0);
            let ar = Rect::new(14.0, ay, aw, ah);
            self.atlas_rect = ar;
            self.push_panel(ar, [0.03, 0.06, 0.10, 0.86], [0.28, 0.68, 0.92, 0.65]);
            self.push_rect(Rect::new(ar.x, ar.y, ar.w, 28.0), [0.08, 0.18, 0.28, 0.92]);
            self.push_text(
                ar.x + 12.0,
                ar.y + 10.0,
                1.0,
                "ROSHAR WORLD ATLAS (Click or Enter)",
                [0.82, 0.94, 1.0, 1.0],
            );

            let list_top = ar.y + 34.0;
            let list_bot = ar.y + ar.h - 10.0;
            let row_h = 44.0;
            let max_scroll =
                ((self.destinations.len() as f32) * row_h - (list_bot - list_top)).max(0.0);
            self.atlas_scroll = self.atlas_scroll.clamp(0.0, max_scroll);

            for i in 0..self.destinations.len() {
                let (d_name, d_region, d_blurb, d_hotkey) = {
                    let d = &self.destinations[i];
                    (d.name, d.region, d.blurb, d.hotkey)
                };
                let ry = list_top + i as f32 * row_h - self.atlas_scroll;
                if ry + row_h - 4.0 < list_top || ry > list_bot - 16.0 {
                    continue;
                }
                let item_r = Rect::new(ar.x + 8.0, ry, ar.w - 22.0, row_h - 4.0);
                let is_hov = item_r.contains(hover.0, hover.1);
                let is_sel = i == self.selected_dest || snap.active_dest == Some(i);
                let bg = if is_hov {
                    [0.14, 0.30, 0.44, 0.90]
                } else if is_sel {
                    [0.09, 0.22, 0.34, 0.85]
                } else {
                    [0.06, 0.10, 0.16, 0.72]
                };
                let bdr = if is_hov || is_sel {
                    [0.38, 0.84, 1.0, 0.85]
                } else {
                    [0.18, 0.32, 0.44, 0.45]
                };
                self.push_panel(item_r, bg, bdr);

                let name_line = if let Some(hk) = d_hotkey {
                    format!("[{}] {}  ({})", hk, d_name, d_region)
                } else {
                    format!("{}  ({})", d_name, d_region)
                };
                self.push_text(
                    item_r.x + 8.0,
                    item_r.y + 7.0,
                    1.0,
                    &truncate_str(&name_line, 39),
                    if is_hov || is_sel {
                        [1.0, 0.95, 0.72, 1.0]
                    } else {
                        [0.92, 0.96, 1.0, 0.96]
                    },
                );
                self.push_text(
                    item_r.x + 8.0,
                    item_r.y + 22.0,
                    1.0,
                    &truncate_str(d_blurb, 40),
                    [0.64, 0.78, 0.88, 0.88],
                );
                self.hits.push(HitTarget {
                    rect: item_r,
                    action: HudAction::TeleportDestination(i),
                });
            }

            // Scrollbar indicator
            if max_scroll > 1.0 {
                let track_h = (list_bot - list_top).max(20.0);
                let thumb_h = (track_h * (track_h / (track_h + max_scroll))).clamp(22.0, track_h);
                let thumb_y = list_top + (self.atlas_scroll / max_scroll) * (track_h - thumb_h);
                self.push_rect(
                    Rect::new(ar.x + ar.w - 9.0, list_top, 4.0, track_h),
                    [0.10, 0.18, 0.26, 0.65],
                );
                self.push_rect(
                    Rect::new(ar.x + ar.w - 9.0, thumb_y, 4.0, thumb_h),
                    [0.35, 0.78, 0.96, 0.88],
                );
            }
        }

        // 5. Bottom-Right Interactive Roshar Minimap (Clickable Teleport!)
        let mw = (self.screen_w * 0.24).clamp(240.0, 340.0);
        let mh = mw * (MAP_H as f32 / MAP_W as f32);
        let outer_w = mw + 12.0;
        let outer_h = mh + 34.0;
        let mr_outer = Rect::new(
            self.screen_w - outer_w - 14.0,
            self.screen_h - outer_h - 14.0,
            outer_w,
            outer_h,
        );
        let mr = Rect::new(mr_outer.x + 6.0, mr_outer.y + 6.0, mw, mh);
        self.minimap_rect = mr;

        self.push_panel(mr_outer, [0.04, 0.07, 0.11, 0.84], [0.28, 0.66, 0.90, 0.62]);
        self.push_textured_rect(mr, 2.0, [1.0, 1.0, 1.0, 0.96]);

        // Settlement & Oathgate pins on minimap
        for s in &world.settlements {
            let u = (s.pos.x / WORLD_WIDTH_M).clamp(0.0, 1.0) as f32;
            let v = (1.0 - (s.pos.y / WORLD_HEIGHT_M).clamp(0.0, 1.0)) as f32;
            let px = mr.x + u * mr.w;
            let py = mr.y + v * mr.h;
            let sz = if s.has_oathgate { 4.0 } else { 2.4 };
            let col = if s.has_oathgate {
                [1.0, 0.86, 0.28, 0.95]
            } else {
                [0.95, 0.92, 0.85, 0.65]
            };
            self.push_rect(Rect::new(px - sz * 0.5, py - sz * 0.5, sz, sz), col);
        }

        // Live camera position + heading cone on minimap
        let cu = (snap.view.eye.x / WORLD_WIDTH_M).clamp(0.0, 1.0) as f32;
        let cv = (1.0 - (snap.view.eye.y / WORLD_HEIGHT_M).clamp(0.0, 1.0)) as f32;
        let cx = mr.x + cu * mr.w;
        let cy = mr.y + cv * mr.h;
        let (sy, cy_ang) = snap.view.yaw.sin_cos();
        let dir = [cy_ang, -sy]; // screen +Y is south
        let left_ang = snap.view.yaw + 0.42;
        let right_ang = snap.view.yaw - 0.42;
        let cone_len = 18.0;
        self.push_tri(
            [cx, cy],
            [
                cx + left_ang.cos() * cone_len,
                cy - left_ang.sin() * cone_len,
            ],
            [
                cx + right_ang.cos() * cone_len,
                cy - right_ang.sin() * cone_len,
            ],
            [0.18, 0.92, 1.0, 0.42],
        );
        self.push_rect(
            Rect::new(cx - 3.5, cy - 3.5, 7.0, 7.0),
            [0.02, 0.08, 0.14, 0.95],
        );
        self.push_rect(
            Rect::new(cx - 2.2, cy - 2.2, 4.4, 4.4),
            [0.20, 0.96, 1.0, 1.0],
        );
        let _ = dir;

        // Minimap footer: hover nation/settlement or click hint
        let map_footer = if mr.contains(hover.0, hover.1) {
            let hu = ((hover.0 - mr.x) / mr.w).clamp(0.0, 1.0) as f64;
            let hv = (1.0 - ((hover.1 - mr.y) / mr.h).clamp(0.0, 1.0)) as f64;
            let hxy = DVec2::new(hu * WORLD_WIDTH_M, hv * WORLD_HEIGHT_M);
            let (hn, _) = current_nation_biome(world, hxy);
            if let Some((hs, hd, _)) = nearest_settlement_info(world, hxy)
                && hd < 160_000.0
            {
                format!("Click -> {} ({})", hs, hn)
            } else {
                format!("Click -> {}", hn)
            }
        } else {
            "Click map to teleport anywhere".to_string()
        };
        self.push_text(
            mr_outer.x + 8.0,
            mr.y + mr.h + 9.0,
            1.0,
            &truncate_str(&map_footer, (mw / 8.0) as usize),
            [0.78, 0.92, 1.0, 0.92],
        );

        // 6. Bottom-Left Compact Controls Strip
        let hint = "WASD Fly | Space/C Up/Dn | Shift 4x | F 16x | Alt 0.2x | [/] Speed | M Atlas | H Storm | G Orbit";
        let hint_w = (hint.len() as f32 * 8.0 + 18.0).min(mr_outer.x - 24.0);
        if hint_w > 180.0 {
            let hr = Rect::new(14.0, self.screen_h - 34.0, hint_w, 22.0);
            self.push_panel(hr, [0.04, 0.07, 0.11, 0.68], [0.22, 0.50, 0.72, 0.35]);
            self.push_text(
                hr.x + 9.0,
                hr.y + 7.0,
                1.0,
                &truncate_str(hint, ((hint_w - 18.0) / 8.0) as usize),
                [0.74, 0.84, 0.92, 0.88],
            );
        }
    }

    fn draw_compass(&mut self, r: Rect, world: &WorldPack, view: &View) {
        let hdg = heading_deg(view.yaw); // 0=N, 90=E, 180=S, 270=W
        let center_x = r.x + r.w * 0.5;
        let px_per_deg = r.w / 130.0; // ±65° visible window

        // Center notch
        self.push_rect(
            Rect::new(center_x - 1.0, r.y + 2.0, 2.0, 7.0),
            [0.25, 0.94, 1.0, 0.95],
        );

        const CARDINALS: [(f32, &str); 8] = [
            (0.0, "N"),
            (45.0, "NE"),
            (90.0, "E"),
            (135.0, "SE"),
            (180.0, "S"),
            (225.0, "SW"),
            (270.0, "W"),
            (315.0, "NW"),
        ];
        for (deg, lbl) in CARDINALS {
            let diff = wrap_deg180(deg - hdg);
            if diff.abs() <= 58.0 {
                let x = center_x + diff * px_per_deg;
                let col = if lbl == "E" {
                    [0.98, 0.62, 0.42, 0.95] // Origin of Highstorms!
                } else if lbl.len() == 1 {
                    [0.94, 0.98, 1.0, 0.95]
                } else {
                    [0.64, 0.76, 0.86, 0.75]
                };
                self.push_text(x - (lbl.len() as f32 * 4.0), r.y + 11.0, 1.0, lbl, col);
            }
        }

        // Nearby Oathgate / Capital pips along bottom of compass strip
        let eye_xy = view.eye.truncate();
        for s in &world.settlements {
            if !s.has_oathgate {
                continue;
            }
            let d = s.pos - eye_xy;
            let dist = d.length();
            if !(500.0..=900_000.0).contains(&dist) {
                continue;
            }
            let bearing_yaw = d.y.atan2(d.x) as f32;
            let bearing_hdg = heading_deg(bearing_yaw);
            let diff = wrap_deg180(bearing_hdg - hdg);
            if diff.abs() <= 60.0 {
                let x = center_x + diff * px_per_deg;
                let alpha = (1.0 - (dist / 900_000.0) as f32 * 0.6).clamp(0.35, 1.0);
                self.push_rect(
                    Rect::new(x - 2.0, r.y + r.h - 7.0, 4.0, 4.0),
                    [1.0, 0.84, 0.28, alpha],
                );
            }
        }
    }

    fn push_panel(&mut self, r: Rect, fill: [f32; 4], border: [f32; 4]) {
        self.push_rect(r, fill);
        let t = 1.0;
        self.push_rect(Rect::new(r.x, r.y, r.w, t), border);
        self.push_rect(Rect::new(r.x, r.y + r.h - t, r.w, t), border);
        self.push_rect(Rect::new(r.x, r.y, t, r.h), border);
        self.push_rect(Rect::new(r.x + r.w - t, r.y, t, r.h), border);
    }

    fn push_rect(&mut self, r: Rect, color: [f32; 4]) {
        self.push_quad(
            r.x,
            r.y,
            r.x + r.w,
            r.y + r.h,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            color,
        );
    }

    fn push_textured_rect(&mut self, r: Rect, mode: f32, color: [f32; 4]) {
        self.push_quad(
            r.x,
            r.y,
            r.x + r.w,
            r.y + r.h,
            0.0,
            0.0,
            1.0,
            1.0,
            mode,
            color,
        );
    }

    fn push_tri(&mut self, a: [f32; 2], b: [f32; 2], c: [f32; 2], color: [f32; 4]) {
        if self.verts.len() + 3 > MAX_VERTS {
            return;
        }
        let uv = [0.0, 0.0, 0.0, 0.0];
        self.verts.push(HudVertex {
            pos: a,
            uv_mode: uv,
            color,
        });
        self.verts.push(HudVertex {
            pos: b,
            uv_mode: uv,
            color,
        });
        self.verts.push(HudVertex {
            pos: c,
            uv_mode: uv,
            color,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn push_quad(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        u0: f32,
        v0: f32,
        u1: f32,
        v1: f32,
        mode: f32,
        color: [f32; 4],
    ) {
        if self.verts.len() + 6 > MAX_VERTS {
            return;
        }
        let v00 = HudVertex {
            pos: [x0, y0],
            uv_mode: [u0, v0, mode, 0.0],
            color,
        };
        let v10 = HudVertex {
            pos: [x1, y0],
            uv_mode: [u1, v0, mode, 0.0],
            color,
        };
        let v01 = HudVertex {
            pos: [x0, y1],
            uv_mode: [u0, v1, mode, 0.0],
            color,
        };
        let v11 = HudVertex {
            pos: [x1, y1],
            uv_mode: [u1, v1, mode, 0.0],
            color,
        };
        self.verts
            .extend_from_slice(&[v00, v10, v11, v00, v11, v01]);
    }

    fn push_text(&mut self, x: f32, y: f32, scale: f32, text: &str, color: [f32; 4]) {
        let step = 8.0 * scale;
        let shadow = [0.0, 0.0, 0.0, color[3] * 0.72];
        for (i, ch) in text.bytes().enumerate() {
            if ch == b' ' {
                continue;
            }
            let (u0, v0, u1, v1) = glyph_uv(ch);
            let gx = x + i as f32 * step;
            // Crisp 1 px drop-shadow for readability over snow & bright skies
            self.push_quad(
                gx + 1.0,
                y + 1.0,
                gx + step + 1.0,
                y + step + 1.0,
                u0,
                v0,
                u1,
                v1,
                1.0,
                shadow,
            );
            self.push_quad(gx, y, gx + step, y + step, u0, v0, u1, v1, 1.0, color);
        }
    }
}

pub fn current_nation_biome(world: &WorldPack, xy: DVec2) -> (String, &'static str) {
    if xy.x < 0.0 || xy.x > WORLD_WIDTH_M || xy.y < 0.0 || xy.y > WORLD_HEIGHT_M {
        return ("Endless Ocean".into(), "Open Sea");
    }
    let (g, b, _, _, _) = world.sample_macro_cell(xy);
    if g == Ground::Ocean || b == Biome::Ocean {
        return ("Roshar Ocean".into(), "Open Sea");
    }
    if b == Biome::NightwatcherValley {
        return ("The Valley".into(), "Nightwatcher's Forest");
    }
    if b == Biome::Purelake || g == Ground::PurelakeWater {
        return ("The Purelake".into(), "Shallow Inland Sea");
    }
    let nation = world
        .nations
        .iter()
        .filter(|n| !matches!(n.primary_biome, Biome::Ocean | Biome::Purelake))
        .min_by(|a, b_n| {
            let da = a.center.distance_squared(xy);
            let db = b_n.center.distance_squared(xy);
            da.total_cmp(&db)
        })
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "Roshar".into());

    let bl = match b {
        Biome::Ocean => "Ocean",
        Biome::AlethiHeartland => "Alethi Heartland",
        Biome::ShatteredPlains => "Shattered Plains",
        Biome::StormBarrens => "Storm Barrens",
        Biome::Frostlands => "Frostlands Tundra",
        Biome::VedenHighlands => "Veden Highlands",
        Biome::HorneaterPeaks => "Horneater Calderas",
        Biome::TowerMountains => "Tower Mountains",
        Biome::Purelake => "Purelake",
        Biome::MakabakSteppe => "Makabak Steppe",
        Biome::Shinovar => "Shinovar",
        Biome::MistedMountains => "Misted Mountains",
        Biome::StormCoast => "Storm Coast",
        Biome::ReshiArchipelago => "Reshi Isles",
        Biome::AimianRuins => "Scouring Ruins",
        Biome::NightwatcherValley => "Nightwatcher's Forest",
    };
    (nation, bl)
}

pub fn nearest_settlement_info(
    world: &WorldPack,
    xy: DVec2,
) -> Option<(String, f64, &'static str)> {
    let best = world.settlements.iter().min_by(|a, b| {
        a.pos
            .distance_squared(xy)
            .total_cmp(&b.pos.distance_squared(xy))
    })?;
    let d = best.pos - xy;
    let dist = d.length();
    let bearing_hdg = heading_deg(d.y.atan2(d.x) as f32);
    Some((best.name.clone(), dist, compass_cardinal(bearing_hdg)))
}

/// Convert math yaw (0=East, +CCW) to compass heading degrees (0=North, 90=East, 180=South, 270=West).
pub fn heading_deg(yaw_rad: f32) -> f32 {
    (90.0 - yaw_rad.to_degrees()).rem_euclid(360.0)
}

fn wrap_deg180(mut d: f32) -> f32 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d < -180.0 {
        d += 360.0;
    }
    d
}

fn compass_cardinal(hdg: f32) -> &'static str {
    const NAMES: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let idx = (((hdg + 22.5) / 45.0).floor() as usize) % 8;
    NAMES[idx]
}

fn short_weather(lbl: &str) -> &'static str {
    if lbl.contains("IMPACT") {
        "IMPACT"
    } else if lbl.contains("HIGHSTORM") {
        "STORM"
    } else {
        "CLEAR"
    }
}

/// World metres in the order accepted by `roshar-view --eye`. Distinguish
/// absolute elevation from clearance above the terrain on the next line.
fn coordinate_line(p: DVec3) -> String {
    format!("X {:.1} Y {:.1} Z {:.1} m", p.x, p.y, p.z)
}

pub fn format_dist(m: f64) -> String {
    if m >= 100_000.0 {
        format!("{:.0} km", m / 1000.0)
    } else if m >= 10_000.0 {
        format!("{:.1} km", m / 1000.0)
    } else if m >= 1_000.0 {
        format!("{:.2} km", m / 1000.0)
    } else {
        format!("{:.0} m", m)
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(2)).collect();
        out.push_str("..");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_positions_fit_the_hud_in_world_metres() {
        let p = DVec3::new(2_642_870.8, 1_148_973.6, 205.5);
        assert_eq!(coordinate_line(p), "X 2642870.8 Y 1148973.6 Z 205.5 m");
        let extreme = DVec3::new(WORLD_WIDTH_M, WORLD_HEIGHT_M, 5_500_000.0);
        for eye in [p, extreme, -extreme] {
            assert!(coordinate_line(eye).len() <= 41);
        }
    }
}
