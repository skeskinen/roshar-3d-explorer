// Shared frame uniforms, lighting, shadows, sky dome, altitude-aware haze,
// and ACES filmic tone mapping for Simulated Roshar.
//
// All positions passed to clip/shadow matrices are camera-relative (`world - eye`),
// computed in f64 on CPU so orbital views (3,500 km) and ground views (1.7 m)
// both retain crisp precision across the 5,242 km continent.

struct Frame {
    view_proj: mat4x4<f32>,
    view_proj_inv: mat4x4<f32>,
    shadow: array<mat4x4<f32>, 2>,
    // xyz: unit vector toward sun; w: camera altitude above terrain (metres)
    sun_dir_alt: vec4<f32>,
    // rgb: linear sun light; w: cascade 0 end distance (metres)
    sun_light_c0: vec4<f32>,
    // rgb: linear sky ambient light; w: cascade 1 end distance (metres)
    sky_light_c1: vec4<f32>,
    // rgb: haze color; w: haze density at sea level (1/metre)
    haze_density: vec4<f32>,
    // xy: wind dir; z: wall clock seconds; w: highstorm intensity (0..1)
    wind_time_storm: vec4<f32>,
    // x: eye.z (f32); y: shadow strength (0..1); z: shadow texel (1/size); w: detail scale
    eye_z_shadow: vec4<f32>,
    // xy: eye world UV (0..1); zw: (1/WORLD_WIDTH_M, 1/WORLD_HEIGHT_M)
    world_uv_eye: vec4<f32>,
    // xy: texel size in metres (c0, c1); zw: depth scale (1/span) (c0, c1)
    cascade_scale: vec4<f32>,
    // xyz: point terrain detail is measured from, relative to the camera (normally zero)
    lod_eye: vec4<f32>,
    // x: how far the way into Shadesmar has gone (0..1); y: distance scale of the front (metres);
    // z: how much of its light and sky is there; w: how far night has come
    realm: vec4<f32>,
    // x: number of lights below; y: 1 in the Everstorm, which comes from the
    // west, and 2 where it meets a Highstorm; z: size of a
    // pixel at a distance of a metre; w: share of the sky behind a layer of cloud
    extra: vec4<f32>,
    // Fires and glows. xyz: relative to the camera; w: size
    light_at: array<vec4<f32>, 12>,
    light_rgb: array<vec4<f32>, 12>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow_map: texture_depth_2d_array;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

fn rel_clip(rel: vec3<f32>) -> vec4<f32> {
    return frame.view_proj * vec4<f32>(rel, 1.0);
}

// Share of Shadesmar at a point relative to the camera. The change spreads out from below it. In step
// with `shadesmar::ground_between`.
fn realm_at(rel_xy: vec2<f32>) -> f32 {
    let d = length(rel_xy);
    return clamp((frame.realm.x * 1.25 - d / (d + frame.realm.y)) * 4.0, 0.0, 1.0);
}

fn world_km(rel: vec2<f32>) -> vec2<f32> {
    return (frame.world_uv_eye.xy / frame.world_uv_eye.zw + rel) * 0.001;
}

// Height in kilometres, much steeper than the real hills.
fn far_folds(km: vec2<f32>, px: f32) -> f32 {
    var sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let size = 110.0 / exp2(f32(i) * 1.3);
        let seen = 1.0 - smoothstep(0.08, 0.25, px * 0.001 / size);
        let p = km / size;
        let turned = vec2<f32>(p.x * 0.8 - p.y * 0.6, (p.x * 0.6 + p.y * 0.8) * 0.55) + f32(i) * 7.3
            + noise2(p * 0.7) * 0.8;
        sum += (1.0 - abs(2.0 * noise2(turned) - 1.0)) * size * 0.11 * seen;
    }
    return sum;
}

// Its normal, for pixels `px` metres wide.
fn fold_normal(km: vec2<f32>, px: f32) -> vec3<f32> {
    let s = px * 0.0015;
    let f0 = far_folds(km, px);
    let fx = far_folds(km + vec2<f32>(s, 0.0), px);
    let fy = far_folds(km + vec2<f32>(0.0, s), px);
    return normalize(vec3<f32>(f0 - fx, f0 - fy, s));
}

// Level obsidian, as it goes on around the map.
fn level_obsidian(rel: vec3<f32>, px: f32) -> vec3<f32> {
    let v = normalize(-rel);
    var n = vec3<f32>(0.0, 0.0, 1.0);
    let far = smoothstep(120.0, 600.0, px);
    if far > 0.0 {
        n = normalize(mix(n, fold_normal(world_km(rel.xy), px), far));
    }
    let r = reflect(-v, n);
    let mirror = shade_dome(vec3<f32>(r.xy, max(r.z, 0.02)));
    let fresnel = 0.05 + 0.75 * pow(1.0 - max(dot(n, v), 0.0), 4.0);
    let half_n = max(dot(n, normalize(v + frame.sun_dir_alt.xyz)), 0.0);
    let shine = pow(half_n, 90.0) * 0.25 + pow(half_n, 12.0) * 0.045;
    return lit_colour(vec3<f32>(0.020, 0.019, 0.025), n, 1.0, 1.0) + mirror * fresnel * 2.0
        + frame.sun_light_c0.rgb * shine * far;
}

// Stormlight along the front.
fn realm_edge(share: f32) -> vec3<f32> {
    let k = pow(4.0 * share * (1.0 - share), 14.0);
    return vec3<f32>(0.10, 0.38, 0.85) * k * 0.45;
}

fn hash2(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(0.1031, 0.1030));
    q += dot(q, q.yx + 33.33);
    return fract((q.x + q.y) * q.x);
}

fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash2(i), hash2(i + vec2<f32>(1.0, 0.0)), s.x),
        mix(hash2(i + vec2<f32>(0.0, 1.0)), hash2(i + vec2<f32>(1.0, 1.0)), s.x),
        s.y,
    );
}

fn fbm2(p: vec2<f32>) -> f32 {
    var q = p;
    var sum = 0.0;
    var amp = 0.5;
    for (var i = 0; i < 4; i++) {
        sum += amp * noise2(q);
        q = vec2<f32>(q.x * 1.6 - q.y * 1.2, q.x * 1.2 + q.y * 1.6) + vec2<f32>(13.7, 29.3);
        amp *= 0.5;
    }
    return sum;
}

// Light of fires, Stormlight and Voidlight on a surface.
fn fire_light(rel: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let count = i32(frame.extra.x);
    for (var i = 0; i < count; i++) {
        let light = frame.light_at[i];
        let way = light.xyz - rel;
        let d2 = dot(way, way);
        let s2 = light.w * light.w;
        // It ends at 30 times its size.
        let end = 1.0 - d2 / (s2 * 900.0);
        if end > 0.0 {
            let face = max(dot(normal, way) / sqrt(d2 + s2 * 0.1) * 0.7 + 0.3, 0.0);
            sum += frame.light_rgb[i].rgb * (face * end * end * s2 / (d2 + s2));
        }
    }
    return sum;
}

// Share of the Everstorm in the last direction that `from_storm` was asked for, where both storms rage.
var<private> ever_there: f32 = 0.0;

// Highstorms come from the east and the Everstorm from the west: a direction as if it were the former.
fn from_storm(dir: vec3<f32>) -> vec3<f32> {
    if frame.extra.y > 1.5 {
        // One wall on either side, thin where they meet.
        ever_there = 1.0 - smoothstep(-0.22, 0.22, dir.x);
        return vec3<f32>(abs(dir.x) * 1.2 - 0.2, dir.yz);
    }
    return vec3<f32>(select(dir.x, -dir.x, frame.extra.y > 0.5), dir.yz);
}

fn everstorm() -> f32 {
    return select(min(frame.extra.y, 1.0), ever_there, frame.extra.y > 1.5);
}

// The colour of a Highstorm's clouds in the current storm: the Everstorm's are blacker, with some red.
fn storm_grey(colour: vec3<f32>) -> vec3<f32> {
    return mix(colour, vec3<f32>(colour.b * 0.50, colour.r * 0.64, colour.r * 0.74), everstorm());
}

// The same for its lightning.
fn storm_flash(colour: vec3<f32>) -> vec3<f32> {
    let red = colour.b * vec3<f32>(1.0, 0.09, 0.05) + colour.r * vec3<f32>(0.0, 0.16, 0.10);
    return mix(colour, red, everstorm());
}

// x: how much of the sun a layer lets through. y: 1 well inside of what it covers, 0 from its edge on.
fn shadow_layer(rel: vec3<f32>, normal: vec3<f32>, layer: i32) -> vec2<f32> {
    let texel_m = select(frame.cascade_scale.y, frame.cascade_scale.x, layer == 0);
    let depth_scale = select(frame.cascade_scale.w, frame.cascade_scale.z, layer == 0);
    let ndl = clamp(dot(normal, frame.sun_dir_alt.xyz), 0.0, 1.0);
    let sin_t = sqrt(max(1.0 - ndl * ndl, 0.0));
    let bias_m = min(texel_m * (0.45 + 1.35 * sin_t), max(texel_m * 2.5, 0.35));
    let at = rel + normal * bias_m;
    let clip = frame.shadow[layer] * vec4<f32>(at, 1.0);
    let out = max(abs(clip.x), abs(clip.y));
    if out >= 0.99 || clip.z <= 0.0 || clip.z >= 1.0 {
        return vec2<f32>(1.0, 0.0);
    }
    let uv = clip.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let depth = clip.z - 0.35 * texel_m * depth_scale;
    let t = frame.eye_z_shadow.z;
    let lo = uv - 0.5 * t;
    let hi = uv + 0.5 * t;
    let a = textureSampleCompareLevel(shadow_map, shadow_sampler, lo, layer, depth);
    let b = textureSampleCompareLevel(shadow_map, shadow_sampler, vec2<f32>(hi.x, lo.y), layer, depth);
    let c = textureSampleCompareLevel(shadow_map, shadow_sampler, vec2<f32>(lo.x, hi.y), layer, depth);
    let d = textureSampleCompareLevel(shadow_map, shadow_sampler, hi, layer, depth);
    return vec2<f32>((a + b + c + d) * 0.25, 1.0 - smoothstep(0.90, 0.99, out));
}

fn sunlit(rel: vec3<f32>, normal: vec3<f32>, fallback_shade: f32) -> f32 {
    let strength = frame.eye_z_shadow.y;
    if strength <= 0.001 {
        return fallback_shade;
    }
    let dist = length(rel);
    let c0 = frame.sun_light_c0.w;
    let c1 = frame.sky_light_c1.w;
    if dist >= c1 {
        return fallback_shade;
    }
    var near = vec2<f32>(1.0, 0.0);
    if dist < c0 {
        near = shadow_layer(rel, normal, 0);
        near.y *= 1.0 - smoothstep(c0 * 0.80, c0, dist);
        if near.y >= 1.0 {
            return mix(fallback_shade, near.x, strength);
        }
    }
    let far = shadow_layer(rel, normal, 1);
    let share = far.y * (1.0 - smoothstep(c1 * 0.80, c1, dist));
    let lit = mix(mix(fallback_shade, far.x, share), near.x, near.y);
    return mix(fallback_shade, lit, strength);
}

fn lit_colour(albedo: vec3<f32>, normal: vec3<f32>, sun: f32, occlusion: f32) -> vec3<f32> {
    let direct = max(dot(normal, frame.sun_dir_alt.xyz), 0.0) * sun;
    let up = normal.z * 0.5 + 0.5;
    let storm = frame.wind_time_storm.w;
    // Warm cremstone ground bounce on clear days; cool slate bounce in a Highstorm
    let bounce_tint = mix(vec3<f32>(0.26, 0.22, 0.16), storm_grey(vec3<f32>(0.12, 0.14, 0.20)), storm);
    let bounce = bounce_tint * length(frame.sky_light_c1.rgb);
    let ambient = mix(bounce, frame.sky_light_c1.rgb, up)
        * (1.0 + 0.22 * dot(normal.xy, frame.sun_dir_alt.xy) * (1.0 - storm));
    return albedo * (frame.sun_light_c0.rgb * direct + ambient * occlusion);
}

fn foliage_light(normal: vec3<f32>, shade: f32, sun: f32) -> vec3<f32> {
    let facing = dot(normal, frame.sun_dir_alt.xyz);
    let front = 0.20 + 0.80 * max(facing, 0.0);
    let through = max(-facing, 0.0) * vec3<f32>(0.55, 0.50, 0.22);
    let direct = frame.sun_light_c0.rgb * (front + through) * (sun * shade);
    let ambient = frame.sky_light_c1.rgb * (0.30 + 0.70 * shade) * (normal.z * 0.28 + 0.72);
    return direct + ambient;
}

// The sky of Shadesmar without its clouds: black, with a cold glow low down towards the sun.
fn shade_dome(direction: vec3<f32>) -> vec3<f32> {
    let low = pow(1.0 - clamp(direction.z, 0.0, 1.0), 5.0);
    let toward = clamp(dot(direction, frame.sun_dir_alt.xyz) * 0.5 + 0.5, 0.0, 1.0);
    let glow = pow(toward, 6.0);
    return vec3<f32>(0.004, 0.005, 0.012)
        + vec3<f32>(0.030, 0.042, 0.085) * low * (0.35 + 1.1 * glow)
        + vec3<f32>(0.10, 0.12, 0.17) * pow(toward, 24.0) * 0.6;
}

fn sky_dome(direction: vec3<f32>) -> vec3<f32> {
    let share = frame.realm.z;
    if share >= 1.0 {
        return shade_dome(direction);
    }
    return mix(physical_dome(direction), shade_dome(direction), share);
}

fn physical_dome(direction: vec3<f32>) -> vec3<f32> {
    let storm_side = from_storm(direction).x;
    let alt = frame.sun_dir_alt.w;
    let storm = frame.wind_time_storm.w;
    let impact = smoothstep(0.80, 0.98, storm);
    let space = smoothstep(35000.0, 280000.0, alt);

    let elev = clamp(direction.z, 0.0, 1.0);
    let high = 1.0 - elev;

    let night = frame.realm.w;
    let clear_zenith = mix(vec3<f32>(0.065, 0.205, 0.60), vec3<f32>(0.0025, 0.0045, 0.0125), night);
    let storm_zenith = mix(vec3<f32>(0.026, 0.036, 0.078), vec3<f32>(0.012, 0.017, 0.034), impact);
    let ground_zenith = mix(clear_zenith, storm_grey(storm_zenith), storm);

    let clear_horizon = frame.haze_density.rgb * vec3<f32>(0.92, 0.98, 1.04);
    let east_w = smoothstep(-0.25, 0.65, storm_side);
    let storm_horizon = mix(
        vec3<f32>(0.13, 0.16, 0.23),
        vec3<f32>(0.055, 0.070, 0.115),
        max(east_w * 0.72, impact * 0.85),
    );
    let ground_horizon = mix(clear_horizon, storm_grey(storm_horizon), storm);

    // Space backdrop: deep velvety orbital blue-black with luminous blue limb
    let space_zenith = vec3<f32>(0.002, 0.005, 0.015);
    let space_limb = vec3<f32>(0.045, 0.14, 0.34) * (1.0 - night * 0.9);

    let zenith = mix(ground_zenith, space_zenith, space);
    let horizon = mix(ground_horizon, space_limb, space);
    let power = mix(3.0, 6.0, space);
    var col = mix(zenith, horizon, pow(high, power));
    let cloudy = frame.extra.w * (1.0 - space);
    col = mix(col, frame.haze_density.rgb * mix(0.38, 1.0, pow(high, 4.0)), cloudy);

    // Mie solar forward scattering (muted in Highstorms)
    let toward = clamp(dot(direction, frame.sun_dir_alt.xyz), 0.0, 1.0);
    let glow = toward * toward;
    col += vec3<f32>(1.0, 0.78, 0.46) * (glow * glow * 0.34 * (1.0 - storm * 0.88) * (1.0 - space * 0.75) * (1.0 - cloudy * 0.85) * (1.0 - night * 0.97));

    // Subtle cool electric sky-flash bounce along the eastern stormwall horizon for wet reflections
    if storm > 0.01 && space < 0.5 {
        let east_band = smoothstep(0.15, 0.90, storm_side) * (1.0 - smoothstep(0.02, 0.45, elev)) * (1.0 - space * 2.0);
        col += storm_flash(vec3<f32>(0.06, 0.09, 0.17)) * east_band * storm;
    }
    return col;
}

fn sky_colour(direction: vec3<f32>) -> vec3<f32> {
    let storm = frame.wind_time_storm.w;
    let toward = clamp(dot(direction, frame.sun_dir_alt.xyz), 0.0, 1.0);
    let sun_disc = pow(toward, 7500.0) * 11.0 + pow(toward, 180.0) * 0.65;
    return sky_dome(direction) + frame.sun_light_c0.rgb * sun_disc * (1.0 - storm * 0.92) * (1.0 - frame.extra.w)
        * (1.0 - frame.realm.w);
}

// Mean of `exp(-z / scale)` along a straight path between heights `a` and `b`.
fn layer_mean(a: f32, b: f32, scale: f32) -> f32 {
    let d = (b - a) / scale;
    if abs(d) < 0.02 {
        return exp(-(a + b) * 0.5 / scale);
    }
    return (exp(-a / scale) - exp(-b / scale)) / d;
}

// Clear air is hazy down low and thin above, so valleys fill first and peaks stand clear of it.
fn air_density(rel_z: f32) -> f32 {
    let eye = max(frame.eye_z_shadow.x, 0.0);
    let end = max(frame.eye_z_shadow.x + rel_z, 0.0);
    return 0.62 * layer_mean(eye, end, 1100.0) + 0.38 * layer_mean(eye, end, 7000.0);
}

fn haze_at(rel: vec3<f32>) -> vec4<f32> {
    let alt = frame.sun_dir_alt.w;
    let storm = frame.wind_time_storm.w;
    let time = frame.wind_time_storm.z;
    let dist = length(rel);
    let dir = rel / max(dist, 0.001);
    let space = smoothstep(30000.0, 260000.0, alt);
    let max_haze = mix(0.92, 0.16, space);

    // Directional eastern storm-curtain fog & wind-sheared rain mist during Highstorms
    var eff_density = frame.haze_density.w * mix(air_density(rel.z), 1.0, min(storm * 2.0, 1.0));
    var horizon = sky_dome(vec3<f32>(dir.xy, max(dir.z * 0.35, 0.02)));

    if storm > 0.01 && space < 0.35 {
        let ground_w = 1.0 - space / 0.35;
        let east_look = smoothstep(-0.15, 0.85, from_storm(dir).x);
        let impact = smoothstep(0.78, 1.0, storm);

        // Looking east (+X) stares into the solid advancing curtain of torrential rain
        eff_density *= 1.0 + storm * east_look * 0.95 + impact * 0.55;

        // Wind-sheared billowing rain mist & spray sweeping east -> west across the landscape
        let mist_p = vec2<f32>(dir.y * 4.5 + dir.x * 1.4 - time * 0.28, dir.z * 5.2 + dist * 0.0018);
        let mist_wisp = noise2(mist_p) * 0.65 + noise2(mist_p * 2.2 + vec2<f32>(-time * 0.42, 3.7)) * 0.35;
        let rain_wall_col = mix(
            vec3<f32>(0.072, 0.092, 0.138),
            vec3<f32>(0.038, 0.050, 0.082),
            impact,
        ) * (0.84 + 0.32 * mist_wisp);
        horizon = mix(horizon, storm_grey(rain_wall_col), clamp(storm * (0.48 + 0.46 * east_look) * ground_w, 0.0, 0.94));
    }

    let raw_amount = 1.0 - exp(-dist * eff_density);
    let amount = min(raw_amount, max_haze);
    return vec4<f32>(horizon, amount);
}

fn hazed(colour: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let h = haze_at(rel);
    return mix(colour, h.rgb, h.a);
}

// ACES filmic tone curve (linear scene -> linear display before sRGB encode)
fn display(colour: vec3<f32>) -> vec3<f32> {
    // Clear days sit low enough that snow and white walls keep detail; storm light is lifted
    // so drenched ground and buildings stay readable.
    let exposure = mix(0.76, 1.02, frame.wind_time_storm.w);
    let x = max(colour, vec3<f32>(0.0)) * exposure;
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}
