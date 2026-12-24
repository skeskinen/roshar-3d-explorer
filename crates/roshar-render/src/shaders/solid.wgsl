// Instanced rendering of procedural architectural & rock shapes (`MeshLibrary::shapes`)
// for both `WorldPack::landmarks` (Urithiru spire, major city silhouettes) and active
// `ZonePack::solids`. All instance centers are camera-relative (f64 -> f32 on CPU).

@group(1) @binding(0) var surface_array: texture_2d_array<f32>;
@group(1) @binding(1) var material_sampler: sampler;

struct SolidVert {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
}

struct SolidInst {
    // xyz: camera-relative center (m); w: material, see `stands_there`
    @location(3) pos_mat: vec4<f32>,
    // xyzw: orientation quaternion
    @location(4) rot: vec4<f32>,
    // xyz: half extents (m); w: UV tiling scale
    @location(5) half_uv: vec4<f32>,
    // rgb: linear tint; w: emissive boost (for StormlightGlass)
    @location(6) tint_emissive: vec4<f32>,
}

struct SolidOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tint: vec3<f32>,
    @location(4) @interpolate(flat) mat_emissive: vec2<f32>,
    // Of a boulder: metres from its middle, moved by a number of its own.
    @location(5) local: vec3<f32>,
}

// A material's number has 64 added for a cylinder, and 128 for what stands in Shadesmar.
fn stands_there(inst: SolidInst) -> bool {
    return inst.pos_mat.w >= 128.0;
}

fn is_round(inst: SolidInst) -> bool {
    return inst.pos_mat.w % 128.0 >= 64.0;
}

fn in_shadesmar(inst: SolidInst) -> bool {
    return frame.realm.x > 0.0 && realm_at(inst.pos_mat.xy) >= 0.5;
}

fn quat_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn solid_local_pos_and_normal(v: SolidVert, inst: SolidInst) -> array<vec3<f32>, 2> {
    if is_round(inst) {
        let t = clamp(v.position.z * 0.5 + 0.5, 0.0, 1.0);
        let r = mix(inst.half_uv.x, inst.half_uv.y, t);
        let scaled = vec3<f32>(v.position.x * r, v.position.y * r, v.position.z * inst.half_uv.z);
        var n = v.normal;
        if abs(v.normal.z) < 0.9 {
            let slope = (inst.half_uv.x - inst.half_uv.y) / max(2.0 * inst.half_uv.z, 0.01);
            n = normalize(vec3<f32>(v.normal.xy, slope));
        }
        return array<vec3<f32>, 2>(scaled, n);
    }
    let scaled = v.position * inst.half_uv.xyz;
    let safe_half = max(abs(inst.half_uv.xyz), vec3<f32>(0.001));
    let n = normalize(v.normal / safe_half);
    return array<vec3<f32>, 2>(scaled, n);
}

// Material and texture coordinates. Facades and strata are laid out in metres.
fn surface_of(v: SolidVert, inst: SolidInst, mat: f32, rel_z: f32) -> vec3<f32> {
    let half = inst.half_uv.xyz;
    if mat == 10.0 || mat == 15.0 {
        if abs(v.normal.z) > 0.5 {
            return vec3<f32>(v.position.xy * half.xy * 0.25, 0.0);
        }
        let on_x = abs(v.normal.x) > 0.5;
        let width = 2.0 * select(half.x, half.y, on_x);
        let along = select(v.position.x, v.position.y, on_x) * 0.5 + 0.5;
        let bays = max(round(width / 3.0), 1.0);
        let storeys = max(round(2.0 * half.z / 3.3), 1.0);
        let at = inst.pos_mat.xy + frame.world_uv_eye.xy / frame.world_uv_eye.zw;
        // Whole turns of the texture tell the houses apart, see `lamps`.
        let house = floor(hash2(floor(fract(at / 512.0) * 512.0)) * 64.0) * 4.0;
        let shift = floor(fract(half.x * 7.31 + half.z * 3.17) * 4.0) + house;
        let up = (v.position.z * 0.5 + 0.5) * storeys;
        return vec3<f32>((along * bays + shift) * 0.25, 1.0 - up * 0.25, mat);
    }
    if mat == 11.0 {
        // Of the solid itself, not of its mesh, which may be stretched.
        let n = abs(v.normal.xy / max(half.xy, vec2<f32>(0.001)));
        let along = select(v.position.x * half.x, v.position.y * half.y, n.x > n.y);
        // The layers lie level through the whole city.
        return vec3<f32>(along / 40.0, -(rel_z + frame.sun_dir_alt.w) / 48.0, mat);
    }
    if mat == 12.0 {
        if abs(v.normal.z) > 0.5 {
            return vec3<f32>(v.position.xy * half.xy * 0.1, mat);
        }
        let on_x = abs(v.normal.x) > 0.5;
        let width = 2.0 * select(half.x, half.y, on_x);
        let along = select(v.position.x, v.position.y, on_x) * 0.5 + 0.5;
        let panes = max(round(width / 1.9), 1.0);
        let floors = max(round(2.0 * half.z / 4.572), 1.0);
        let at = inst.pos_mat.xy + frame.world_uv_eye.xy / frame.world_uv_eye.zw;
        let own = floor(hash2(floor(fract(at / 512.0) * 512.0)) * 64.0) * 4.0;
        let up = (v.position.z * 0.5 + 0.5) * floors;
        return vec3<f32>((along * panes + own) * 0.25, 1.0 - up * 0.25, mat);
    }
    if mat == 14.0 && abs(v.normal.z) < 0.5 {
        let on_x = abs(v.normal.x) > 0.5;
        let width = 2.0 * select(half.x, half.y, on_x);
        let along = select(v.position.x, v.position.y, on_x) * 0.5 + 0.5;
        let bays = max(round(width / 3.9), 1.0);
        let floors = max(round(2.0 * half.z / 4.572), 1.0);
        let at = inst.pos_mat.xyz + vec3<f32>(frame.world_uv_eye.xy / frame.world_uv_eye.zw, frame.eye_z_shadow.x);
        let own = floor(hash2(floor(at.xy * 0.37) + floor(at.z * 0.2) * 7.0) * 64.0) * 4.0;
        return vec3<f32>((along * bays + own) * 0.25, 1.0 - (v.position.z * 0.5 + 0.5) * floors * 0.5, mat);
    }
    if mat == 13.0 && abs(v.normal.z) > 0.5 {
        return vec3<f32>(v.position.xy * half.xy / 6.0, mat);
    }
    return vec3<f32>(v.uv * inst.half_uv.w, mat);
}

// Where people live, their souls show in Shadesmar as flames over the beads: one for some of the
// parts of each building. Returns the position relative to the camera; nothing if it has no flame.
fn flame(v: SolidVert, inst: SolidInst) -> vec4<f32> {
    // The part's mesh, pressed flat and turned to the camera; the fragment shader cuts the shape.
    let at = inst.pos_mat.xy + frame.world_uv_eye.xy / frame.world_uv_eye.zw;
    let seed = floor(fract(at / 512.0) * 1024.0);
    let h = vec3<f32>(hash2(seed), hash2(seed + 17.0), hash2(seed + 41.0));
    if h.z > 0.45 {
        return vec4<f32>(0.0);
    }
    let foot = inst.pos_mat.xy + (h.xy - 0.5) * 9.0;
    let dist = length(vec3<f32>(foot, frame.eye_z_shadow.x));
    // Never smaller than about two pixels.
    let size = max(0.16, dist * 0.0011);
    let time = frame.wind_time_storm.z;
    let sway = sin(time * 3.1 + h.x * 40.0) * 0.12 + sin(time * 5.3 + h.y * 40.0) * 0.07;
    let up = v.position.z * 0.5 + 0.5;
    let z = 1.3 + h.y * 0.8 + (up * 3.0 - 0.6) * size;
    let away = normalize(foot + vec2<f32>(0.001, 0.0));
    let right = vec2<f32>(away.y, -away.x);
    let xy = foot + right * (v.position.x + sway * up * up * 2.5) * size + away * v.position.y * size * 0.02;
    return vec4<f32>(xy, z - frame.eye_z_shadow.x, 1.0);
}

@vertex
fn vs_main(v: SolidVert, inst: SolidInst) -> SolidOut {
    let there = stands_there(inst);
    if in_shadesmar(inst) != there {
        var soul: SolidOut;
        var at = vec4<f32>(0.0);
        if !there {
            at = flame(v, inst);
        }
        soul.clip = select(vec4<f32>(0.0), rel_clip(at.xyz), at.w > 0.5);
        soul.rel_pos = at.xyz;
        soul.normal = vec3<f32>(0.0, 0.0, 1.0);
        soul.uv = vec2<f32>(v.position.x, v.position.z * 0.5 + 0.5);
        soul.tint = vec3<f32>(0.0);
        soul.mat_emissive = vec2<f32>(-1.0, 0.0);
        soul.local = vec3<f32>(0.0);
        return soul;
    }
    let pn = solid_local_pos_and_normal(v, inst);
    let rel_pos = inst.pos_mat.xyz + quat_rotate(inst.rot, pn[0]);
    let world_n = normalize(quat_rotate(inst.rot, pn[1]));
    let mat_f = inst.pos_mat.w % 64.0;

    var out: SolidOut;
    out.clip = rel_clip(rel_pos);
    out.rel_pos = rel_pos;
    out.normal = world_n;
    let own = fract(inst.half_uv.x * vec3<f32>(7.31, 3.17, 5.71)) * 8.0;
    out.local = rel_pos - inst.pos_mat.xyz + own;
    let surface = surface_of(v, inst, mat_f, rel_pos.z);
    out.uv = surface.xy;
    out.tint = inst.tint_emissive.rgb;
    // Below zero, lamps burn behind the windows whatever the time of day.
    out.mat_emissive = vec2<f32>(surface.z, select(inst.tint_emissive.w, -1.0, there && inst.tint_emissive.w < 0.5));
    return out;
}

@vertex
fn vs_shadow(v: SolidVert, inst: SolidInst) -> @builtin(position) vec4<f32> {
    if in_shadesmar(inst) != stands_there(inst) {
        return vec4<f32>(0.0);
    }
    // Light falls through windows.
    if inst.half_uv.w < 0.0 {
        return vec4<f32>(0.0);
    }
    let pn = solid_local_pos_and_normal(v, inst);
    let rel_pos = inst.pos_mat.xyz + quat_rotate(inst.rot, pn[0]);
    return rel_clip(rel_pos);
}

// Light behind some of the windows of a facade at night. The windows are where `Material::Facade`
// draws them.
fn lamps(uv: vec2<f32>, height: f32, soft: f32) -> vec3<f32> {
    let cell = vec2<f32>(floor(uv.x * 4.0), floor(uv.y * 4.0));
    let x = abs(fract(uv.x * 4.0) - 0.5);
    let up = 1.0 - fract(uv.y * 4.0);
    let row = cell.y - 4.0 * floor(cell.y / 4.0);
    let bay = cell.x - 2.0 * floor(cell.x / 2.0);
    if row > 2.5 && bay < 0.5 {
        return vec3<f32>(0.0);
    }
    let h = hash2(vec2<f32>(cell.x * 1.7, floor(height * 4.0) * 3.3) + 11.0);
    let near = 1.0 - smoothstep(0.12, 0.45, soft);
    let pane = (1.0 - smoothstep(0.13 - soft * 0.5, 0.13 + soft * 0.5, x))
        * smoothstep(0.30 - soft * 0.5, 0.30 + soft * 0.5, up)
        * (1.0 - smoothstep(0.69 - soft * 0.5, 0.69 + soft * 0.5, up));
    let bars = 1.0 - (1.0 - smoothstep(0.012, 0.022 + soft, x)) * 0.7 * near;
    let lit = step(h, 0.34) * (0.45 + 1.6 * fract(h * 37.0));
    // Candles and lamps, and here and there the cold light of spheres.
    let warm = mix(vec3<f32>(1.0, 0.50, 0.15), vec3<f32>(1.0, 0.66, 0.30), fract(h * 91.0));
    let tint = select(warm, vec3<f32>(0.42, 0.72, 1.0), fract(h * 53.0) > 0.86);
    return tint * lit * mix(0.10, pane * bars, near);
}

// Lamps behind a window or before a wall in the tower that would be `warm`. A tint with a hue of its own
// colours them; dark tints put them out, very bright ones let them blaze.
fn lamplight(warm: vec3<f32>, tint: vec3<f32>) -> vec3<f32> {
    let most = max(max(tint.r, tint.g), tint.b);
    let hue = tint / max(most, 0.01);
    let own = smoothstep(0.35, 0.55, 1.0 - min(min(hue.r, hue.g), hue.b));
    return mix(warm, hue * hue, own) * smoothstep(0.45, 0.60, most) * (1.0 + 1.5 * blaze(tint));
}

fn blaze(tint: vec3<f32>) -> f32 {
    return smoothstep(1.25, 1.45, max(max(tint.r, tint.g), tint.b));
}

// Rooms of the tower that are lit: a few of the floors of a window, over some of its panes.
fn rooms(uv: vec2<f32>, soft: f32, tint: vec3<f32>) -> vec3<f32> {
    let floor_at = floor(uv.y * 4.0);
    let pane = floor(uv.x * 4.0);
    let up = 1.0 - fract(uv.y * 4.0);
    let x = abs(fract(uv.x * 4.0) - 0.5);
    let room = vec2<f32>(floor(pane * 0.5), floor_at);
    let h = hash2(room * vec2<f32>(1.7, 3.3) + 5.0);
    let near = 1.0 - smoothstep(0.15, 0.5, soft);
    let open = (1.0 - smoothstep(0.46 - soft * 0.5, 0.46 + soft * 0.5, x))
        * smoothstep(0.07 - soft * 0.5, 0.07 + soft * 0.5, up)
        * (1.0 - smoothstep(0.62 - soft * 0.5, 0.62 + soft * 0.5, up));
    let some = 0.36 + 0.6 * blaze(tint);
    let lit = step(h, some) * (0.5 + 1.4 * fract(h * 37.0));
    let warm = mix(vec3<f32>(1.0, 0.56, 0.20), vec3<f32>(1.0, 0.80, 0.52), fract(h * 91.0));
    return lamplight(warm, tint) * lit * mix(0.3 * some, open, near);
}

// How bright the stone of a boulder is, and its normal. The texture lies over it from three sides.
fn boulder(at: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let p = at / 2.6;
    let px = dx / 2.6;
    let py = dy / 2.6;
    var w = pow(abs(n), vec3<f32>(5.0));
    w /= w.x + w.y + w.z;
    let a = textureSampleGrad(surface_array, material_sampler, p.yz, 17u, px.yz, py.yz).rgb;
    let b = textureSampleGrad(surface_array, material_sampler, p.xz + 0.37, 17u, px.xz, py.xz).rgb;
    let c = textureSampleGrad(surface_array, material_sampler, p.xy + 0.71, 17u, px.xy, py.xy).rgb;
    let lean = vec3<f32>(0.0, a.gb - 0.5) * w.x + vec3<f32>(b.g - 0.5, 0.0, b.b - 0.5) * w.y
        + vec3<f32>(c.gb - 0.5, 0.0) * w.z;
    let tone = a.r * w.x + b.r * w.y + c.r * w.z;
    return vec4<f32>(normalize(n + lean * 2.0), tone);
}

@fragment
fn fs_main(in: SolidOut) -> @location(0) vec4<f32> {
    var n = normalize(in.normal);
    let mat = u32(clamp(round(in.mat_emissive.x), 0.0, 17.0));
    let local_dx = dpdx(in.local);
    let local_dy = dpdy(in.local);
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let uv_px = max(abs(uv_dx.x) + abs(uv_dy.x), abs(uv_dx.y) + abs(uv_dy.y));
    var uv = in.uv;
    if mat == 10u || mat == 15u {
        // Only the lowest storey has doors: above the fourth, those with windows repeat.
        let storey = floor((1.0 - uv.y) * 4.0);
        uv.y += 0.75 * max(floor((storey - 1.0) / 3.0), 0.0);
    }
    var tex = vec3<f32>(1.0);
    if mat == 17u {
        let stone = boulder(in.local, local_dx, local_dy, n);
        // Level layers, which show on its sides.
        let layers = noise2(vec2<f32>(in.local.z * 5.0, in.local.x * 0.25 + in.local.y * 0.2)) - 0.5;
        let tone = stone.w + layers * 0.22 * (1.0 - n.z * n.z);
        // Crem lies on top, dark dirt in the hollows.
        let dust = smoothstep(0.55, 0.95, stone.z) * smoothstep(0.25, 0.6, tone);
        tex = mix(vec3<f32>(0.42, 0.40, 0.38), vec3<f32>(1.45, 1.46, 1.48), clamp(tone, 0.0, 1.0));
        tex = mix(tex, vec3<f32>(1.38, 1.30, 1.16), dust * 0.6);
        n = stone.xyz;
    } else {
        tex = textureSampleGrad(surface_array, material_sampler, uv, mat, uv_dx, uv_dy).rgb;
    }
    let storm = frame.wind_time_storm.w;
    let time = frame.wind_time_storm.z;
    if in.mat_emissive.x < -0.5 {
        // Round below, drawn out to a tip above.
        let up = in.uv.y;
        let wide = min(sqrt(max(up, 0.0) * 5.0), 1.0) * pow(max(1.0 - up, 0.0), 0.75) * 0.92 + 0.03;
        let side = abs(in.uv.x) / wide;
        // Where a pixel is as wide as the flame, all of it counts.
        if side > 1.0 && abs(uv_dx.x) + abs(uv_dy.x) < 0.6 {
            discard;
        }
        let core = (1.0 - min(side, 1.0) * 0.8) * (1.0 - up);
        let hot = mix(vec3<f32>(1.3, 0.36, 0.05), vec3<f32>(2.4, 1.7, 0.8), core);
        return vec4<f32>(display(hazed(hot, in.rel_pos)), 1.0);
    }
    let is_stormlight = mat == 9u || in.mat_emissive.y > 0.01;

    var albedo = tex * in.tint;

    // Highstorm rain drenching on masonry, cremstone, timber, and storm-sloped roofs
    var wet = 0.0;
    if storm > 0.01 && !is_stormlight {
        // Roofs (+Z) and eastern stormward faces (+X) take the brunt of the Highstorm deluge
        let rain_hit = clamp(n.z * 0.78 + max(from_storm(n).x, 0.0) * 0.55 + 0.30, 0.25, 1.0);
        let porous = select(0.90, 0.50, mat == 5u || mat == 6u);
        wet = storm * rain_hit * porous;
        albedo *= mix(vec3<f32>(1.0), vec3<f32>(0.54, 0.56, 0.60), wet);
    }

    let sun = sunlit(in.rel_pos, n, 1.0);
    // Subtle vertical ambient occlusion toward building undersides
    let occ = 0.72 + 0.28 * clamp(n.z * 0.5 + 0.5, 0.0, 1.0);
    var colour = lit_colour(albedo, n, sun, occ) + albedo * fire_light(in.rel_pos, n);

    let night = select(frame.realm.w, 1.0, in.mat_emissive.y < -0.5);
    if (mat == 10u || mat == 15u) && night > 0.01 {
        colour += lamps(uv, in.uv.y, uv_px * 4.0) * night * 1.15;
    }

    if mat == 16u {
        // Light that is caught in the glass leaves it where the glass is seen edge on.
        let view = normalize(-in.rel_pos);
        let rim = pow(1.0 - abs(dot(view, n)), 2.0);
        let spec = pow(max(dot(n, normalize(view + frame.sun_dir_alt.xyz)), 0.0), 90.0) * (0.3 + 0.7 * sun);
        let glow = in.tint * tex.r * (0.16 + 0.95 * rim);
        colour = colour * 0.55 + glow + sky_dome(reflect(-view, n)) * (0.06 + 0.5 * rim)
            + frame.sun_light_c0.rgb * spec * 0.55;
    }

    if mat == 12u {
        // Panes mirror the sky, more the flatter one looks along them.
        let view = normalize(-in.rel_pos);
        let glass = clamp((tex.b - tex.r) * 14.0, 0.0, 1.0);
        let fresnel = 0.16 + 0.74 * pow(1.0 - max(dot(view, n), 0.0), 3.0);
        let refl = sky_dome(reflect(-view, n));
        let spec = pow(max(dot(n, normalize(view + frame.sun_dir_alt.xyz)), 0.0), 220.0) * sun;
        colour = mix(colour, refl * 0.85, fresnel * glass) + frame.sun_light_c0.rgb * spec * glass;
        if abs(n.z) < 0.5 {
            colour += rooms(in.uv, uv_px * 4.0, in.tint) * (0.10 + max(night, storm * 0.6) * 2.0);
        }
    }

    if mat == 14u && abs(n.z) < 0.5 {
        // The light of the lamps between every other pair of doors, and of some of the windows.
        let bay = in.uv.x * 4.0;
        let up = (1.0 - fract(in.uv.y)) * 9.144;
        let off = vec2<f32>((fract(bay * 0.5) - 0.5) * 7.8, up - 3.1);
        let pool = exp(-dot(off, off) * vec2<f32>(0.10, 0.9).x) * 0.85 + 0.20;
        let warm = lamplight(vec3<f32>(1.0, 0.58, 0.26), in.tint);
        colour += albedo * warm * pool * (1.0 - 0.45 * night);
        let window = vec2<f32>(floor(bay), floor(in.uv.y));
        let h = hash2(window * vec2<f32>(1.7, 3.3) + 9.0);
        let x = abs(fract(bay) - 0.5) * 3.9;
        let z = up - 5.572;
        let open = (1.0 - smoothstep(0.92, 0.98, x)) * smoothstep(0.02, 0.08, z)
            * (1.0 - smoothstep(0.92, 0.98, length(vec2<f32>(x, max(z - 1.6, 0.0)))));
        colour += warm * open * step(h, 0.4) * (0.35 + 0.5 * fract(h * 37.0));
    }

    // Metallic bronze sheen on Oathgate rings & domes (Material::Bronze = 6)
    if mat == 6u {
        let view = normalize(-in.rel_pos);
        let half_v = normalize(view + frame.sun_dir_alt.xyz);
        let spec = pow(max(dot(n, half_v), 0.0), 42.0) * sun;
        let fresnel = 0.08 + 0.45 * pow(1.0 - max(dot(view, n), 0.0), 3.5);
        let refl = sky_dome(reflect(-view, n));
        colour = mix(colour, refl * albedo * 1.4, fresnel * 0.55)
            + frame.sun_light_c0.rgb * vec3<f32>(1.0, 0.84, 0.55) * spec * 0.75;
    }

    // Rain-slick specular sky glint & flowing sheet sheen on drenched roofs and walls in Highstorms
    if wet > 0.02 && mat != 6u {
        let view = normalize(-in.rel_pos);
        let ndv = max(dot(view, n), 0.0);
        let fresnel = 0.045 + 0.55 * pow(1.0 - ndv, 3.6);
        let refl_dir = reflect(-view, n);
        let refl = sky_dome(vec3<f32>(refl_dir.xy, max(refl_dir.z, 0.03)));
        let half_v = normalize(view + frame.sun_dir_alt.xyz);
        let is_stone_or_roof = mat == 0u || mat == 1u || mat == 2u || mat == 4u || mat == 7u;
        let spec_pow = select(26.0, 58.0, is_stone_or_roof);
        let spec = pow(max(dot(n, half_v), 0.0), spec_pow) * (0.35 + 0.65 * sun);
        let roof_shine = mix(0.55, 1.0, smoothstep(0.15, 0.72, n.z));
        let streak = 0.80 + 0.35 * noise2(vec2<f32>(in.uv.x * 2.2, in.uv.y * 0.7 + time * 1.8));
        // Subtle eastern lightning/stormwall specular reflection on wet stone & slate roofs
        let east_flash = smoothstep(-0.1, 0.85, from_storm(refl_dir).x) * storm * 0.30;
        colour += (refl * 0.95 + storm_flash(vec3<f32>(0.24, 0.34, 0.62)) * east_flash)
            * (fresnel * wet * roof_shine * streak * 0.78)
            + frame.sun_light_c0.rgb * (spec * wet * roof_shine * 0.60);
    }

    // Luminous infused Stormlight glass, Towerlight windows & trench lanterns (Material::StormlightGlass = 9):
    // Default/cool-blue tints blaze classic electric sapphire-cyan tuned for ACES; custom green/warm tints
    // (Urithiru cyan-green Towerlight [0.45, 1.0, 0.78], Yeddaw warm lanterns) preserve hue without ACES white-clipping!
    if is_stormlight {
        let pulse = 0.90 + 0.10 * sin(time * 2.5 + in.uv.x * 1.9);
        let storm_boost = 1.0 + storm * 1.35 + storm * storm * 0.45;

        let raw_tint = max(in.tint, vec3<f32>(0.02));
        let tint_max = max(max(raw_tint.r, raw_tint.g), raw_tint.b);
        let tint_norm = raw_tint / tint_max;
        let tint_gain = clamp(tint_max, 0.35, 1.15);

        // Preserve classic electric sapphire-cyan for default [1,1,1] and standard blue-dominant Stormlight tints,
        // smoothly transitioning to hue-faithful saturated emission when green (Towerlight) or red (warm lantern) leads blue,
        // or for violet Voidlight, with more red than green.
        let custom_hue = clamp(max(max(tint_norm.r, tint_norm.g) - tint_norm.b, tint_norm.r - tint_norm.g) * 7.0, 0.0, 1.0);
        let sapphire_emit = vec3<f32>(0.035, 0.34, 1.50);
        let custom_sat = pow(tint_norm, vec3<f32>(3.2));
        let custom_lum = max(dot(custom_sat, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.12);
        let custom_emit = custom_sat * (1.22 / max(pow(custom_lum, 0.30), 0.75)) * tint_gain;
        let emit_col = mix(sapphire_emit, custom_emit, custom_hue);

        let facet_lum = dot(tex, vec3<f32>(0.2126, 0.7152, 0.0722));
        let tex_mod = mix(tex, vec3<f32>(facet_lum), custom_hue);
        let glow = emit_col * pulse * storm_boost * max(in.mat_emissive.y, 1.0);
        let core_mask = mix(smoothstep(0.45, 0.90, tex.b), smoothstep(0.55, 0.92, facet_lum), custom_hue);
        let core_col = mix(vec3<f32>(0.04, 0.24, 0.65), emit_col * 0.42, custom_hue);
        let hot_core = core_col * core_mask * storm * 0.48;

        // Keep base diffuse subtle so Stormlight / Towerlight / warm lanterns stay rich & saturated through ACES
        colour = colour * 0.28 + glow * (0.76 + 0.24 * tex_mod) + hot_core;
    }

    var out_col = hazed(colour, in.rel_pos);
    if is_stormlight && storm > 0.01 {
        // Let blazing Stormlight gem-windows pierce partially through storm rain-mist
        let h = haze_at(in.rel_pos);
        out_col = mix(colour, h.rgb, h.a * 0.38);
    }

    return vec4<f32>(display(out_col), 1.0);
}
