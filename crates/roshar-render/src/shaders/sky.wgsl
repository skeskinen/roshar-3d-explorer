// Fullscreen reversed-Z sky dome (depth = 0.0 at infinity).
// Adapts seamlessly from Roshar ground atmosphere (clouds, sun, three moons,
// canonical Stormlight Archive eastern Highstorm stormwall with towering boiling
// charcoal-black thunderheads, dense advancing rain curtain, internal sheet lightning,
// asymmetric razor-thin branching lightning forks, and fine wind-driven rain needles)
// to orbital space.

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> SkyOut {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0;
    var out: SkyOut;
    out.clip = vec4<f32>(corner, 0.0, 1.0);
    out.ndc = corner;
    return out;
}

fn moon_disc(dir: vec3<f32>, moon_dir: vec3<f32>, radius_cos: f32, tint: vec3<f32>) -> vec3<f32> {
    let d = dot(dir, moon_dir);
    let disc = smoothstep(radius_cos - 0.00015, radius_cos + 0.00008, d);
    if disc <= 0.0 {
        return vec3<f32>(0.0);
    }
    let limb = clamp((d - radius_cos) / max(1.0 - radius_cos, 0.0001), 0.0, 1.0);
    let crater = 0.82 + 0.18 * noise2(dir.xy * 180.0 + dir.zz * 90.0);
    return tint * disc * (0.45 + 0.55 * sqrt(limb)) * crater;
}

// Stars at one size, `cells` of space for one of them. Zero to about one.
fn star_layer(dir: vec3<f32>, cells: f32, share: f32, px: f32) -> vec3<f32> {
    let p = dir * cells;
    let cell = floor(p);
    let h = vec3<f32>(
        hash2(cell.xy + cell.z * 17.31),
        hash2(cell.yz + cell.x * 31.73 + 5.1),
        hash2(cell.zx + cell.y * 23.57 + 9.7),
    );
    let pick = hash2(vec2<f32>(h.x * 91.7 + cell.x, h.y * 57.3 + cell.y * 1.7 + cell.z));
    if pick > share {
        return vec3<f32>(0.0);
    }
    let at = normalize(cell + 0.2 + h * 0.6);
    // On the sphere it may have left the cell, or be cut by its side.
    let inside = abs(at * cells - cell - 0.5);
    if max(inside.x, max(inside.y, inside.z)) > 0.5 - px * cells * 2.0 {
        return vec3<f32>(0.0);
    }
    let bright = pow(1.0 - pick / share, 5.0) * 0.92 + 0.08;
    let size = px * (0.62 + bright * 0.75);
    let away = length(dir - at) / size;
    let twinkle = 0.82 + 0.18 * sin(frame.wind_time_storm.z * (2.0 + h.x * 5.0) + h.y * 40.0);
    let tint = mix(vec3<f32>(1.0, 0.80, 0.62), vec3<f32>(0.70, 0.84, 1.0), h.z);
    return tint * exp(-away * away) * bright * twinkle;
}

// The night sky: stars, a pale band of them, and across it the red scar that is named after Taln.
fn night_sky(dir: vec3<f32>) -> vec3<f32> {
    let px = frame.extra.z;
    var sum = star_layer(dir, 34.0, 0.13, px) * 2.6
        + star_layer(dir, 90.0, 0.10, px) * 0.8
        + star_layer(dir, 210.0, 0.16, px * 0.85) * 0.30;
    let pole = normalize(vec3<f32>(0.62, -0.30, 0.38));
    let along = vec2<f32>(dot(dir, normalize(cross(pole, vec3<f32>(0.0, 0.0, 1.0)))), dir.z);
    let off = dot(dir, pole) + (noise2(along * 3.1) - 0.5) * 0.12;
    let dust = fbm2(along * 7.0 + 3.0);
    let band = exp(-off * off * 52.0) * (0.25 + 0.95 * smoothstep(0.25, 0.70, dust))
        * (1.0 - 0.75 * exp(-off * off * 900.0) * smoothstep(0.35, 0.6, fbm2(along * 11.0)));
    sum += vec3<f32>(0.026, 0.032, 0.052) * band;
    let scar_at = normalize(vec3<f32>(0.50, 0.58, 0.55));
    let scar_way = normalize(vec3<f32>(-0.55, 0.15, 0.60) - scar_at * dot(vec3<f32>(-0.55, 0.15, 0.60), scar_at));
    let to = dir - scar_at;
    let q = vec2<f32>(dot(to, scar_way), dot(to, cross(scar_at, scar_way)));
    let wide = q.y + (noise2(vec2<f32>(q.x * 14.0, 2.0)) - 0.5) * 0.05;
    let scar = exp(-wide * wide * 1400.0) * exp(-q.x * q.x * 16.0) * smoothstep(0.0, 0.3, dot(dir, scar_at));
    sum += vec3<f32>(0.085, 0.012, 0.014) * scar * (0.4 + 1.1 * fbm2(q * 24.0));
    sum += star_layer(dir, 150.0, 0.5, px * 0.8) * vec3<f32>(1.0, 0.25, 0.22) * scar * 1.6;
    return sum * smoothstep(-0.01, 0.16, dir.z);
}

// A full moon at night, `radius` across the sky (radians), with its glow in the air.
fn night_moon(dir: vec3<f32>, at: vec3<f32>, radius: f32, tint: vec3<f32>) -> vec4<f32> {
    let away = length(dir - at) / radius;
    let edge = frame.extra.z * 1.2 / radius;
    let disc = 1.0 - smoothstep(1.0 - edge, 1.0 + edge, away);
    let glow = exp(-away * 0.55) * 0.10 + exp(-away * 0.12) * 0.028;
    var face = vec3<f32>(0.0);
    if disc > 0.0 {
        let side = normalize(cross(at, vec3<f32>(0.0, 0.0, 1.0)));
        let p = vec2<f32>(dot(dir - at, side), dot(dir - at, cross(side, at))) / radius;
        let seas = smoothstep(0.42, 0.62, fbm2(p * 1.7 + tint.xy * 9.0));
        let pits = noise2(p * 9.0 + tint.yz * 21.0);
        let round = sqrt(max(1.0 - away * away, 0.0));
        face = tint * (1.0 - 0.42 * seas) * (0.86 + 0.24 * pits) * (0.62 + 0.38 * round) * 1.25;
    }
    return vec4<f32>(mix(tint * glow, face, disc), disc);
}

fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

// Asymmetric, razor-thin multi-segmented branching lightning fork in (azimuth, elevation) space:
// returns vec3(incandescent_core, tight_electric_halo, soft_cloud_scatter).
// Uses a smoothly windowed envelope so NO bounding-box seam can ever appear in the sky!
fn branching_bolt(
    p: vec2<f32>,
    top_az: f32,
    top_elev: f32,
    bot_elev: f32,
    zig_scale: f32,
    seed: f32,
) -> vec3<f32> {
    let dx_box = abs(p.x - top_az);
    if dx_box > 0.52 || p.y < bot_elev - 0.22 || p.y > top_elev + 0.26 {
        return vec3<f32>(0.0);
    }

    var d_trunk = 10.0;
    var d_branch = 10.0;
    var curr = vec2<f32>(top_az, top_elev);

    for (var i = 1; i <= 9; i++) {
        let fi = f32(i);
        let t = fi / 9.0;
        let h1 = hash2(vec2<f32>(seed * 13.7 + fi * 5.3, seed + 2.1));
        let h2 = hash2(vec2<f32>(seed * 7.1 + fi * 9.7, seed + 17.3));
        let zig = ((h1 - 0.5) * 0.058 + (h2 - 0.5) * 0.016) * zig_scale;
        let next = vec2<f32>(curr.x + zig, mix(top_elev, bot_elev, t));
        d_trunk = min(d_trunk, seg_dist(p, curr, next));

        // Delicate secondary diagonal forks splitting cleanly off trunk elbows
        if i == 2 || i == 5 || i == 7 {
            let side = select(-1.0, 1.0, fract(seed * 3.17 + fi * 0.618) > 0.5);
            var b_curr = next;
            let segs = select(3, 4, i == 5);
            for (var j = 1; j <= 4; j++) {
                if j > segs {
                    break;
                }
                let fj = f32(j);
                let bh = hash2(vec2<f32>(seed * 19.3 + fi * 11.1 + fj * 3.7, seed + fj * 8.9));
                let dx = side * (0.016 + 0.022 * bh) * zig_scale;
                let dy = -(0.020 + 0.020 * fract(bh * 7.3));
                let b_next = b_curr + vec2<f32>(dx, dy);
                d_branch = min(d_branch, seg_dist(p, b_curr, b_next));
                b_curr = b_next;
            }
        }
        curr = next;
    }

    // Smooth outer window guarantees zero hard cutoff at box boundary
    let env_x = 1.0 - smoothstep(0.30, 0.52, dx_box);
    let env_y = smoothstep(bot_elev - 0.22, bot_elev - 0.04, p.y)
        * (1.0 - smoothstep(top_elev + 0.06, top_elev + 0.26, p.y));
    let env = env_x * env_y;

    // Razor-thin incandescent filament core + tight sapphire halo + broad soft cloud illumination
    let core = (exp(-d_trunk * 2400.0) * 2.8 + exp(-d_branch * 3600.0) * 1.45) * env;
    let halo = (exp(-d_trunk * 420.0) * 0.34 + exp(-d_branch * 680.0) * 0.14) * env;
    let glow = (exp(-d_trunk * 14.0) * 0.28 + exp(-d_branch * 22.0) * 0.10) * env;
    return vec3<f32>(core, halo, glow);
}

// Delicate horizontal spider-lightning filament arcing inside the churning thunderhead shelf.
fn horizontal_crawler(p: vec2<f32>, az0: f32, az1: f32, base_elev: f32, seed: f32) -> vec3<f32> {
    let lo_x = min(az0, az1);
    let hi_x = max(az0, az1);
    let dx_out = max(max(lo_x - p.x, p.x - hi_x), 0.0);
    let dy_out = abs(p.y - base_elev);
    if dx_out > 0.34 || dy_out > 0.26 {
        return vec3<f32>(0.0);
    }

    var d_main = 10.0;
    var d_twig = 10.0;
    var curr = vec2<f32>(az0, base_elev);

    for (var i = 1; i <= 7; i++) {
        let fi = f32(i);
        let t = fi / 7.0;
        let h = hash2(vec2<f32>(seed * 11.3 + fi * 6.7, seed + 9.4));
        let next = vec2<f32>(mix(az0, az1, t), base_elev + (h - 0.5) * 0.036);
        d_main = min(d_main, seg_dist(p, curr, next));
        if i == 3 || i == 5 {
            let dir_y = select(-1.0, 1.0, i == 5);
            let t_end = next + vec2<f32>((h - 0.5) * 0.042, dir_y * (0.022 + 0.018 * h));
            d_twig = min(d_twig, seg_dist(p, next, t_end));
        }
        curr = next;
    }

    let env = (1.0 - smoothstep(0.16, 0.34, dx_out)) * (1.0 - smoothstep(0.12, 0.26, dy_out));
    let core = (exp(-d_main * 2700.0) * 1.85 + exp(-d_twig * 3800.0) * 1.05) * env;
    let halo = (exp(-d_main * 480.0) * 0.24 + exp(-d_twig * 720.0) * 0.10) * env;
    let glow = exp(-d_main * 15.0) * 0.22 * env;
    return vec3<f32>(core, halo, glow);
}

// Black sky, a small far sun that never moves, and long thin clouds that all point at it.
fn shade_sky(dir: vec3<f32>) -> vec3<f32> {
    let sun = frame.sun_dir_alt.xyz;
    let toward = dot(dir, sun);
    var colour = shade_dome(dir);
    colour += vec3<f32>(1.0, 0.98, 0.92) * (smoothstep(0.99990, 0.99994, toward) * 6.0
        + pow(max(toward, 0.0), 4000.0) * 0.9 + pow(max(toward, 0.0), 260.0) * 0.12);
    // Position around the sun: the angle, and the distance from it.
    let side = normalize(cross(sun, vec3<f32>(0.0, 0.0, 1.0)));
    let top = cross(side, sun);
    let across = vec2<f32>(dot(dir, side), dot(dir, top));
    let away = acos(clamp(toward, -1.0, 1.0));
    let turn = across / max(length(across), 1e-4);
    let time = frame.wind_time_storm.z;
    // On a circle around the noise there is no seam.
    let streak = noise2(turn * 13.0 + vec2<f32>(away * 1.1 - time * 0.004, 31.0)) * 0.45
        + noise2(turn * 41.0 + vec2<f32>(3.0, away * 2.3 - time * 0.006)) * 0.33
        + noise2(turn * 113.0 + vec2<f32>(away * 4.1, 17.0)) * 0.22;
    let broken = noise2(turn * 2.6 + vec2<f32>(away * 3.1, away * 1.9 + 5.0)) * 0.7
        + noise2(turn * 7.0 + vec2<f32>(away * 6.3, 9.0)) * 0.3;
    let cloud = smoothstep(0.42, 0.86, streak) * smoothstep(0.34, 0.74, broken)
        * smoothstep(0.02, 0.16, dir.z) * smoothstep(0.03, 0.25, away);
    let lit = vec3<f32>(0.10, 0.12, 0.17) + vec3<f32>(0.26, 0.27, 0.30) * exp(-away * 1.4);
    return mix(colour, lit, cloud * 0.75);
}

@fragment
fn fs_main(in: SkyOut) -> @location(0) vec4<f32> {
    let near = frame.view_proj_inv * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(near.xyz / near.w);
    let realm = frame.realm.z;
    if realm >= 1.0 {
        return vec4<f32>(display(shade_sky(dir)), 1.0);
    }
    let alt = frame.sun_dir_alt.w;
    let storm = frame.wind_time_storm.w;
    let impact = smoothstep(0.80, 0.98, storm);
    let time = frame.wind_time_storm.z;
    let space = smoothstep(45000.0, 260000.0, alt);

    var colour = sky_colour(dir);

    let night = frame.realm.w;
    if night > 0.01 {
        colour += night_sky(dir) * night * (1.0 - storm) * (1.0 - frame.extra.w);
    }

    // Subtle orbital starfield when high in the stratosphere/space
    if space > 0.05 {
        let star_grid = floor(dir.xy * 260.0 + dir.zz * 190.0);
        let h = hash2(star_grid);
        if h > 0.994 {
            let cell_f = fract(dir.xy * 260.0 + dir.zz * 190.0) - 0.5;
            let spark = exp(-dot(cell_f, cell_f) * 38.0);
            let brightness = (h - 0.994) / 0.006;
            colour += vec3<f32>(0.85, 0.92, 1.0) * spark * brightness * space * 0.85;
        }
    }

    // Roshar's three moons: Salas (violet), Nomon (pale blue), Mishim (pale green)
    let moon_vis = (1.0 - storm * 0.96) * (1.0 - frame.extra.w) * smoothstep(-0.05, 0.15, dir.z);
    if night > 0.01 {
        let salas = night_moon(dir, normalize(vec3<f32>(-0.62, 0.34, 0.40)), 0.013, vec3<f32>(0.74, 0.52, 1.0));
        let nomon = night_moon(dir, normalize(vec3<f32>(-0.42, -0.66, 0.62)), 0.026, vec3<f32>(0.72, 0.90, 1.18));
        let mishim = night_moon(dir, normalize(vec3<f32>(0.18, 0.72, 0.52)), 0.010, vec3<f32>(0.62, 1.0, 0.74));
        let lit = salas.rgb * 0.8 + nomon.rgb + mishim.rgb * 0.8;
        let discs = max(salas.w, max(nomon.w, mishim.w));
        colour = mix(colour, lit, discs * night * moon_vis) + lit * (1.0 - discs) * night * moon_vis;
    } else if moon_vis > 0.02 {
        let salas = normalize(vec3<f32>(-0.48, 0.52, 0.70));
        let nomon = normalize(vec3<f32>(-0.22, -0.64, 0.73));
        let mishim = normalize(vec3<f32>(0.18, 0.72, 0.67));
        colour += moon_disc(dir, salas, 0.99972, vec3<f32>(0.55, 0.38, 0.72)) * moon_vis * 0.55;
        colour += moon_disc(dir, nomon, 0.99964, vec3<f32>(0.52, 0.72, 0.96)) * moon_vis * 0.65;
        colour += moon_disc(dir, mishim, 0.99978, vec3<f32>(0.58, 0.82, 0.66)) * moon_vis * 0.50;
    }

    // Fair-weather & pre-storm overhead cloud deck (visible below 65 km altitude)
    let cloud_alt_fade = 1.0 - smoothstep(18000.0, 65000.0, alt);
    if dir.z > 0.01 && cloud_alt_fade > 0.01 {
        let drift = frame.wind_time_storm.xy * time * mix(0.006, 0.028, storm) + frame.world_uv_eye.xy * 18.0;
        let p = dir.xy * (1.35 / (dir.z + 0.12)) + drift;
        let q = vec2<f32>(p.x * 0.8 - p.y * 0.6, p.x * 0.6 + p.y * 0.8);
        let mass = noise2(p) * 0.52 + noise2(q * 2.45) * 0.28 + noise2(p * 5.4) * 0.14;
        let visible = smoothstep(0.01, 0.22, dir.z) * cloud_alt_fade;
        let cloudy = frame.extra.w;
        let thresh = mix(mix(0.50, 0.02, cloudy), 0.14, storm);
        let cover = smoothstep(thresh, thresh + 0.18, mass) * visible;
        let thick = smoothstep(thresh + 0.06, thresh + 0.32, mass);
        let glow = max(dot(dir, frame.sun_dir_alt.xyz), 0.0);

        let clear_cloud = frame.sky_light_c1.rgb * 1.15
            + frame.sun_light_c0.rgb * mix(0.45, 0.14, thick) * (0.85 + 0.45 * glow) * (1.0 - night * 0.45);
        let storm_cloud = mix(
            vec3<f32>(0.014, 0.017, 0.032) + vec3<f32>(0.034, 0.036, 0.062) * (1.0 - thick),
            vec3<f32>(0.006, 0.008, 0.016) + vec3<f32>(0.018, 0.022, 0.040) * (1.0 - thick),
            impact,
        );
        // A closed layer: heavy lumps, a little lighter where it is thin.
        let lumps = noise2(q * 1.9 + 3.7) * 0.6 + noise2(p * 4.6 + 1.3) * 0.4;
        let grey = frame.haze_density.rgb * mix(0.85, 0.20, smoothstep(0.22, 0.78, mass * 0.6 + lumps * 0.4));
        let fair_cloud = mix(clear_cloud, grey, cloudy);
        let cloud_col = mix(fair_cloud, storm_grey(storm_cloud), storm);
        colour = mix(colour, cloud_col, cover * mix(0.88, 0.99, storm));
    }

    // Canonical Stormlight Archive Highstorm: towering boiling charcoal-black eastern (+X) stormwall!
    if storm > 0.01 && cloud_alt_fade > 0.01 {
        let dir = from_storm(dir);
        // Seam-free coordinates across the eastern hemisphere (zero discontinuity at dir.y == 0)
        let east_u = dir.y / (max(dir.x, 0.0) + 0.72);
        let az = atan2(dir.y, max(dir.x, 0.001));
        let east_factor = smoothstep(-0.24, 0.36, dir.x);
        // In Highstorm Impact, churning black thunderheads surge smoothly overhead across the entire sky
        let wall_presence = clamp(mix(east_factor, 1.0, impact * smoothstep(-0.02, 0.28, dir.z)), 0.0, 1.0);

        // Multi-octave domain-warped boiling cumulonimbus thunderheads (no horizontal cap ring!)
        let wall_uv = vec2<f32>(east_u * 2.4 + time * 0.022, dir.z * 3.8 - time * 0.016);
        let warp = vec2<f32>(
            fbm2(wall_uv + vec2<f32>(3.1, 7.4)) - 0.48,
            fbm2(wall_uv + vec2<f32>(11.7, 2.3)) - 0.48,
        ) * 0.78;
        let billow_lo = fbm2(wall_uv + warp);
        let billow_hi = fbm2(wall_uv * 2.75 + warp * 1.45 + vec2<f32>(8.3, 14.1));
        let billow_fine = noise2(wall_uv * 6.2 + warp * 1.8 + vec2<f32>(19.4, 5.2));
        let billow = billow_lo * 0.56 + billow_hi * 0.32 + billow_fine * 0.12;
        let billow_up = fbm2(wall_uv + warp + vec2<f32>(0.0, 0.16));
        let lobe_lit = clamp(0.48 + (billow_up - billow_lo) * 2.6, 0.0, 1.0);

        // Tall monumental approaching wall (0.40..0.68) surging all the way overhead in Impact mode
        let approach_top = 0.40 + 0.26 * billow;
        let top_edge = mix(approach_top, 1.35, impact);
        let wall_height = (1.0 - smoothstep(top_edge - 0.12, top_edge + 0.16, dir.z))
            * smoothstep(-0.14, 0.02, dir.z);
        let wall_mask = clamp(wall_presence * wall_height * storm * cloud_alt_fade, 0.0, 1.0);

        // Deep menacing charcoal-black thunderhead turrets & subtle organic rolling shelf collar
        let shelf_z = mix(0.14, 0.10, impact) + (billow_lo - 0.5) * 0.07;
        let shelf_collar = smoothstep(shelf_z - 0.06, shelf_z + 0.01, dir.z)
            * (1.0 - smoothstep(shelf_z + 0.02, shelf_z + 0.11, dir.z))
            * east_factor;

        let abyss_black = mix(vec3<f32>(0.005, 0.007, 0.015), vec3<f32>(0.003, 0.005, 0.011), impact);
        let charcoal_mid = mix(vec3<f32>(0.024, 0.028, 0.048), vec3<f32>(0.014, 0.018, 0.032), impact);
        let turret_rim = mix(vec3<f32>(0.062, 0.068, 0.102), vec3<f32>(0.034, 0.040, 0.066), impact);
        let shelf_lip = mix(vec3<f32>(0.095, 0.105, 0.148), vec3<f32>(0.052, 0.062, 0.095), impact);

        var wall_col = mix(abyss_black, charcoal_mid, smoothstep(0.24, 0.78, billow) * (0.45 + 0.55 * lobe_lit));
        wall_col = mix(wall_col, turret_rim, smoothstep(0.55, 0.88, billow) * lobe_lit * 0.55);
        // Dark brooding underbelly beneath the roll cloud, stormy rim along the organic shelf edge
        let shelf_belly = (1.0 - smoothstep(shelf_z - 0.04, shelf_z + 0.02, dir.z))
            * smoothstep(shelf_z - 0.09, shelf_z - 0.02, dir.z)
            * east_factor;
        wall_col = mix(wall_col, abyss_black * 0.65, shelf_belly * 0.85);
        wall_col = mix(wall_col, shelf_lip, shelf_collar * smoothstep(0.40, 0.78, billow_hi) * 0.65);

        // Dense advancing grey-slate curtain of torrential rain dropping from the cloud base to the ground
        let under_shelf = (1.0 - smoothstep(shelf_z - 0.05, shelf_z + 0.04, dir.z))
            * smoothstep(-0.08, 0.01, dir.z);
        let rain_u = east_u * 22.0 + dir.z * 8.5;
        let rain_v = dir.z * 3.5 + time * 1.0;
        let rain_shafts = noise2(vec2<f32>(east_u * 5.8 + dir.z * 2.0, 2.3)) * 0.55
            + noise2(vec2<f32>(rain_u, rain_v)) * 0.30
            + noise2(vec2<f32>(rain_u * 2.4, rain_v * 1.6 + 4.1)) * 0.15;
        let curtain_col = mix(
            vec3<f32>(0.078, 0.096, 0.132),
            vec3<f32>(0.048, 0.062, 0.092),
            impact,
        ) * (0.72 + 0.56 * rain_shafts);
        let curtain_w = under_shelf * east_factor * (0.64 + 0.24 * rain_shafts);
        wall_col = mix(wall_col, curtain_col, clamp(curtain_w, 0.0, 0.86));

        wall_col = storm_grey(wall_col);

        // Asymmetric internal cloud-cavity sheet lightning + razor-thin branching forks!
        if dir.x > 0.02 {
            let p_sky = vec2<f32>(az, dir.z);
            let cavity = 0.22 + 0.78 * smoothstep(0.32, 0.82, billow_hi);

            // Three asymmetric internal cloud-cavity discharges illuminating billowing thunderheads from inside
            let s1_d = (p_sky - vec2<f32>(-0.36, 0.24)) * vec2<f32>(3.8, 6.2);
            let s2_d = (p_sky - vec2<f32>(0.16, 0.29)) * vec2<f32>(3.0, 5.4);
            let s3_d = (p_sky - vec2<f32>(0.44, 0.19)) * vec2<f32>(4.4, 7.0);

            let p1 = 0.52 + 0.48 * pow(0.5 + 0.5 * sin(time * 2.1 + 0.4), 2.0);
            let p2 = 0.70 + 0.30 * pow(0.5 + 0.5 * sin(time * 2.7 + 2.3), 2.0);
            let p3 = 0.45 + 0.55 * pow(0.5 + 0.5 * sin(time * 1.8 + 4.1), 2.0);

            let sheet1 = exp(-dot(s1_d, s1_d)) * p1 * 0.72;
            let sheet2 = exp(-dot(s2_d, s2_d)) * p2 * 1.15;
            let sheet3 = exp(-dot(s3_d, s3_d)) * p3 * 0.58;
            let sheet_sum = (sheet1 + sheet2 + sheet3) * east_factor * mix(0.95, 1.35, impact);

            // Red light fills the clouds less.
            let sheet_glow = mix(1.0, 0.42, everstorm());
            wall_col += storm_flash(vec3<f32>(0.34, 0.48, 1.18)) * (sheet_glow * sheet_sum * cavity * 0.95);
            wall_col += storm_flash(vec3<f32>(0.82, 0.94, 1.55))
                * (sheet_glow * pow(clamp(sheet_sum, 0.0, 2.0), 2.0) * smoothstep(0.48, 0.86, billow_hi) * 0.48);

            // Asymmetric, varied-scale razor-thin branching lightning forks (1 hero + 1 distant + 1 anvil crawler)
            let b_hero = branching_bolt(p_sky, 0.20, 0.36, -0.01, 1.05, 29.3 + floor(time * 0.45));
            let b_far = branching_bolt(p_sky, -0.45, 0.27, -0.01, 0.80, 11.7 + floor(time * 0.35));
            let c_shelf = horizontal_crawler(p_sky, -0.22, 0.08, 0.19, 81.2 + floor(time * 0.50));

            let bolt_gain = mix(0.95, 1.25, impact);
            let total = (b_hero * 1.15 + b_far * 0.52 + c_shelf * 0.58) * bolt_gain;

            // Local cloud illumination + tight sapphire halo + razor-thin white-hot core
            wall_col += storm_flash(vec3<f32>(0.24, 0.36, 0.90)) * total.z * (0.45 + 0.55 * billow) * east_factor;
            wall_col += storm_flash(vec3<f32>(0.45, 0.68, 1.60)) * total.y * east_factor;
            wall_col += storm_flash(vec3<f32>(2.40, 2.65, 3.60)) * total.x * east_factor;
        }

        colour = mix(colour, wall_col, wall_mask * 0.98);

        // Highstorm Impact: fine, subtle pixel-space parallel slanted rain needles & blowing spray mist!
        if impact > 0.02 {
            let px = in.clip.xy;
            // Rotate ~24 deg for fierce wind-driven rain needles without any polar fanning
            let rx = px.x * 0.913 + px.y * 0.407;
            let ry = -px.x * 0.407 + px.y * 0.913;

            let n1 = noise2(vec2<f32>(rx * 0.44 - time * 18.0, ry * 0.014 + time * 26.0));
            let n2 = noise2(vec2<f32>(rx * 0.82 - time * 12.0 + 19.3, ry * 0.024 + time * 19.0 + 41.7));
            let mask1 = noise2(vec2<f32>(rx * 0.045, ry * 0.008 + time * 4.0));
            let needle1 = smoothstep(0.84, 0.985, n1) * smoothstep(0.35, 0.75, mask1) * 0.65;
            let needle2 = smoothstep(0.86, 0.99, n2) * 0.45;
            let rain_needles = (needle1 + needle2) * impact * cloud_alt_fade;

            let spray_uv = vec2<f32>(east_u * 2.8 - time * 0.35, dir.z * 4.5 + east_u * 0.6);
            let spray = smoothstep(0.38, 0.85, fbm2(spray_uv)) * impact
                * (1.0 - smoothstep(-0.04, 0.32, dir.z)) * cloud_alt_fade;

            colour += vec3<f32>(0.15, 0.19, 0.28) * rain_needles * 0.24;
            colour = mix(colour, vec3<f32>(0.055, 0.070, 0.105), spray * 0.22);
        }
    }

    if realm > 0.0 {
        colour = mix(colour, shade_sky(dir), realm);
    }
    return vec4<f32>(display(colour), 1.0);
}
