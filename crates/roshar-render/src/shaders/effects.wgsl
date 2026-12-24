// Smoke, fire, embers, dust and glowing Light. Every particle follows a path that depends only on the
// time, so nothing is stored between frames. Colours are premultiplied: flames and glows add to the
// picture, smoke covers it.

struct PuffIn {
    // xyz: foot of the effect, relative to the camera; w: radius
    @location(0) foot: vec4<f32>,
    // x: height; y: kind; z: phase; w: seed
    @location(1) shape: vec4<f32>,
    // rgb: tint; w: density
    @location(2) tint: vec4<f32>,
}

struct PuffOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tint: vec4<f32>,
    // x: kind; y: seed; z: age (0..1); w: height
    @location(3) @interpolate(flat) look: vec4<f32>,
    // Fades out into the ground.
    @location(4) above: f32,
}

const SMOKE: u32 = 0u;
const FIRE: u32 = 1u;
const EMBERS: u32 = 2u;
const DUST: u32 = 3u;
const STORMLIGHT: u32 = 4u;
const VOIDLIGHT: u32 = 5u;
const LIGHTNING: u32 = 6u;
const SPREN: u32 = 7u;
const STORM: u32 = 8u;
// The light in the air around fire, lightning, and Stormlight or Voidlight.
const HALO: u32 = 9u;

const TAU: f32 = 6.2831853;

struct Facing {
    right: vec3<f32>,
    up: vec3<f32>,
    toward: vec3<f32>,
}

fn facing(rel: vec3<f32>) -> Facing {
    let toward = -normalize(rel);
    let right = normalize(vec3<f32>(-toward.y, toward.x + 1e-4, 0.0));
    return Facing(right, cross(toward, right), toward);
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, in: PuffIn) -> PuffOut {
    let kind = u32(in.shape.y);
    let height = in.shape.x;
    let radius = in.foot.w;
    let storm = frame.wind_time_storm.w;
    let wind = frame.wind_time_storm.xy * (1.0 + 1.6 * storm);

    // How long a particle lives.
    var life = 1.0;
    switch kind {
        case SMOKE: { life = 2.0 + height / (3.0 + 0.013 * height); }
        case FIRE: { life = 0.55 + 0.35 * sqrt(height); }
        case EMBERS: { life = 1.4 + height * 0.16; }
        case DUST: { life = 7.0 + height * 0.5; }
        case STORMLIGHT, VOIDLIGHT: { life = 1.8 + height * 0.35; }
        case LIGHTNING: { life = 1.7 + 1.9 * in.shape.w; }
        case SPREN: { life = 11.0; }
        case STORM: { life = 46.0; }
        default: {}
    }
    let turns = frame.wind_time_storm.z / life + in.shape.z;
    let age = fract(turns);
    // Another path every time.
    let seed = fract(in.shape.w + floor(turns) * 0.7548777);
    let r1 = hash2(vec2<f32>(seed * 251.0, 3.7));
    let r2 = hash2(vec2<f32>(seed * 193.0, 11.3));
    let r3 = hash2(vec2<f32>(seed * 317.0, 23.9));
    let r4 = hash2(vec2<f32>(seed * 157.0, 41.1));
    let disc = vec2<f32>(cos(r1 * TAU), sin(r1 * TAU)) * sqrt(r2) * radius;

    var at = vec3<f32>(disc, 0.0);
    var half_size = vec2<f32>(radius);
    var fade = 1.0;
    switch kind {
        case SMOKE: {
            let rise = 1.0 - pow(1.0 - age, 1.5);
            let lean = wind * (0.42 * height * pow(age, 1.3));
            let wobble = vec2<f32>(sin(age * 7.0 + r3 * TAU), cos(age * 5.0 + r4 * TAU)) * (0.045 * height * age);
            at = vec3<f32>(disc * 0.7 + lean + wobble, height * rise * (1.0 - 0.55 * storm));
            half_size = vec2<f32>(radius * 0.65 + height * (0.11 + 0.07 * r3) * pow(age, 0.75));
            fade = smoothstep(0.0, 0.05, age) * (1.0 - smoothstep(0.35, 1.0, age));
        }
        case FIRE: {
            let grown = smoothstep(0.0, 0.25, age) * (1.0 - 0.45 * smoothstep(0.5, 1.0, age));
            // Highest in the middle.
            let tall = height * (0.55 + 0.45 * r3) * (1.0 - 0.45 * r2) * grown;
            let wide = min(radius * 0.75, height * 0.27) * (0.7 + 0.6 * r4);
            half_size = vec2<f32>(wide * (0.5 + 0.5 * grown), tall * 0.62);
            at = vec3<f32>(disc * 0.8 + wind * (tall * 0.22 * age), tall * (0.42 + 0.35 * age));
            fade = smoothstep(0.0, 0.12, age) * (1.0 - smoothstep(0.55, 1.0, age));
        }
        case EMBERS: {
            let swirl = vec2<f32>(sin(age * 9.0 + r3 * TAU), sin(age * 11.0 + r4 * TAU)) * (0.07 * height * age);
            at = vec3<f32>(disc * 0.8 + swirl + wind * (height * 0.45 * age * age), height * (0.35 + 0.65 * r3) * pow(age, 0.85));
            half_size = vec2<f32>(0.035 + 0.045 * r4);
            fade = (1.0 - smoothstep(0.5, 1.0, age)) * (0.55 + 0.45 * sin(age * 40.0 + r1 * TAU));
        }
        case DUST: {
            let size = height * (0.45 + 0.55 * age) * (0.7 + 0.6 * r3);
            at = vec3<f32>(disc + wind * ((age - 0.4) * height * 2.2), size * 0.35 + height * 0.35 * r4 * age);
            half_size = vec2<f32>(size * 1.5, size * 0.85);
            fade = smoothstep(0.0, 0.25, age) * (1.0 - smoothstep(0.45, 1.0, age));
        }
        case STORMLIGHT, VOIDLIGHT: {
            let curl = vec2<f32>(cos(age * 6.0 + r3 * TAU), sin(age * 6.0 + r3 * TAU)) * radius * 0.45;
            at = vec3<f32>(disc * 0.55 + curl * age, height * (0.1 + 0.8 * age * (0.5 + 0.5 * r4)));
            half_size = vec2<f32>(radius * 0.55 + height * 0.07, radius * 0.5 + height * 0.22);
            fade = smoothstep(0.0, 0.22, age) * (1.0 - smoothstep(0.45, 1.0, age));
        }
        case SPREN: {
            // They bob up and down on a crooked round.
            let way = vec2<f32>(sin(age * 8.0 + r3 * TAU), cos(age * 6.0 + r4 * TAU)) * 1.6;
            at = vec3<f32>(disc + way, 0.4 + height * r3 * 0.9 + 0.35 * sin(age * 21.0 + r4 * TAU));
            half_size = vec2<f32>(0.085 + 0.07 * r4);
            fade = smoothstep(0.0, 0.12, age) * (1.0 - smoothstep(0.85, 1.0, age));
        }
        case STORM: {
            // It turns without ever moving on, wider at the top.
            let a = r1 * TAU + frame.wind_time_storm.z * 0.011 + age * 0.12;
            let up = height * (0.08 + 0.74 * r3);
            let out_m = radius * (1.0 + 0.10 * (r2 - 0.5)) + 0.35 * up * r4;
            at = vec3<f32>(vec2<f32>(cos(a), sin(a)) * out_m, up);
            half_size = vec2<f32>(0.62, 0.40) * height * (0.75 + 0.5 * r4);
            fade = smoothstep(0.0, 0.2, age) * (1.0 - smoothstep(0.8, 1.0, age));
        }
        case LIGHTNING: {
            at = vec3<f32>(0.0, 0.0, height * 0.5);
            half_size = vec2<f32>(radius, height * 0.5);
            fade = sqrt(max(1.0 - age / 0.13, 0.0));
        }
        default: {
            // A halo is steady but for its flicker.
            at = vec3<f32>(0.0, 0.0, height * 0.45);
            half_size = vec2<f32>(radius * 2.2 + height * 1.6);
        }
    }

    var middle = in.foot.xyz + at;
    let dist = length(middle);
    if kind == EMBERS || kind == SPREN {
        // Never smaller than a pixel, but then fainter.
        let least = dist * frame.extra.z * 0.75;
        fade *= clamp(half_size.x / least, 0.12, 1.0);
        half_size = max(half_size, vec2<f32>(least));
    } else if kind != LIGHTNING {
        // Nothing covers the whole picture just because the camera is in it.
        let size = max(half_size.x, half_size.y);
        fade *= smoothstep(0.35, 1.5, dist / size);
        // Forward a little, so that walls do not cut it in a straight line.
        middle -= normalize(middle) * min(size * 0.4, dist * 0.3);
    }
    let turn = facing(middle);
    var up = turn.up;
    if kind == LIGHTNING {
        up = vec3<f32>(0.0, 0.0, 1.0);
    } else if kind == FIRE {
        up = normalize(up + vec3<f32>(0.0, 0.0, 1.2));
    }

    let corner = vec2<f32>(f32((0x16u >> index) & 1u), f32((0x34u >> index) & 1u)) * 2.0 - 1.0;
    let rel = middle + turn.right * (corner.x * half_size.x) + up * (corner.y * half_size.y);
    let hidden = fade * in.tint.w < 0.004 || (frame.realm.x > 0.0 && realm_at(in.foot.xy) > 0.1);

    var out: PuffOut;
    out.clip = select(rel_clip(rel), vec4<f32>(0.0), hidden);
    out.rel_pos = rel;
    out.uv = corner;
    out.tint = vec4<f32>(in.tint.rgb, in.tint.w * fade);
    // Lightning tells its brightness instead of its age.
    out.look = vec4<f32>(in.shape.y, seed, select(age, fade, kind == LIGHTNING), height);
    out.above = (rel.z - in.foot.z) / max(half_size.y * 0.35, 0.05);
    return out;
}

// How far a bolt strays to the side at a height (0..1). It strikes in the middle.
fn bolt(y: f32, seed: f32) -> f32 {
    let s = seed * 113.0;
    let way = (noise2(vec2<f32>(y * 3.0, s)) - 0.5) * 1.1 + (noise2(vec2<f32>(y * 11.0, s + 7.0)) - 0.5) * 0.36
        + (noise2(vec2<f32>(y * 37.0, s + 19.0)) - 0.5) * 0.11;
    return way * smoothstep(0.0, 0.35, y);
}

// Flames from red at the edge to nearly white inside.
fn hot(heat: f32) -> vec3<f32> {
    let low = mix(vec3<f32>(0.75, 0.07, 0.01), vec3<f32>(2.2, 0.42, 0.03), smoothstep(0.08, 0.40, heat));
    return mix(low, vec3<f32>(3.8, 1.75, 0.42), smoothstep(0.45, 1.05, heat));
}

@fragment
fn fs_main(in: PuffOut) -> @location(0) vec4<f32> {
    let kind = u32(in.look.x);
    let seed = in.look.y;
    let age = in.look.z;
    let time = frame.wind_time_storm.z;
    let uv = in.uv;
    let r = length(uv);
    // Derivatives are only defined outside the branches.
    let px = max(fwidth(uv.x), 1e-4);
    let air = haze_at(in.rel_pos);
    let ground = smoothstep(0.0, 1.0, in.above);

    if kind == SMOKE || kind == DUST || kind == STORM {
        // Lumps that turn slowly.
        let a = seed * TAU + (seed - 0.5) * age * 3.0;
        let turned = vec2<f32>(uv.x * cos(a) - uv.y * sin(a), uv.x * sin(a) + uv.y * cos(a));
        let p = turned * 1.7 + seed * 37.0;
        let lumps = noise2(p) * 0.55 + noise2(p * 2.3 + 5.1) * 0.29 + noise2(p * 5.1 + 9.7) * 0.16;
        let body = smoothstep(0.05, 0.75, (1.0 - r) + (lumps - 0.5) * 1.15) * (1.0 - smoothstep(0.80, 1.0, r));
        let turn = facing(in.rel_pos);
        let bulge = uv * (1.0 + (lumps - 0.5) * 1.4);
        let n = normalize(turn.right * bulge.x + turn.up * bulge.y + turn.toward * sqrt(max(1.15 - r * r, 0.05)));
        let around = dot(n, frame.sun_dir_alt.xyz) * 0.5 + 0.5;
        let light = frame.sun_light_c0.rgb * (around * around * (0.45 + 0.55 * lumps) * 0.85)
            + frame.sky_light_c1.rgb * (0.65 + 0.35 * n.z)
            + fire_light(in.rel_pos, n);
        let thin = in.tint.rgb * mix(1.0, 1.7, select(age, lumps, kind == STORM));
        let colour = mix(thin * light, air.rgb, air.a);
        let alpha = body * ground * clamp(in.tint.w, 0.0, 0.92);
        return vec4<f32>(display(colour) * alpha, alpha);
    }

    let clear = 1.0 - air.a;
    if kind == FIRE {
        let y = uv.y * 0.5 + 0.5;
        let run = time * 3.2 / sqrt(max(in.look.w, 0.4));
        // Large fires show more tongues, not larger ones.
        let many = clamp(sqrt(in.look.w * 0.6), 1.0, 2.6);
        let bend = noise2(vec2<f32>(uv.x * 1.3 + seed * 91.0, y * 1.9 * many - run)) - 0.5;
        let fine = noise2(vec2<f32>(uv.x * 2.6 * many + seed * 47.0, y * 2.4 * many - run * 1.9)) * 0.6
            + noise2(vec2<f32>(uv.x * 5.8 * many + seed * 71.0, y * 4.3 * many - run * 3.1)) * 0.4;
        let x = uv.x + bend * 1.5 * y;
        let wide = pow(1.0 - y, 0.75) * smoothstep(0.0, 0.22, y + 0.04) * 0.85 + 0.02;
        let heat = (1.0 - abs(x) / wide) * (1.12 - 0.62 * y) - (fine - 0.22) * (0.55 + 0.85 * y);
        let alpha = smoothstep(0.02, 0.42, heat) * in.tint.w * ground * 0.85;
        return vec4<f32>(display(hot(clamp(heat, 0.0, 1.0)) * clear) * alpha, alpha * 0.8 * clear);
    }
    if kind == LIGHTNING {
        let y = uv.y * 0.5 + 0.5;
        // Up to two forks leave the bolt on its way down.
        var off = abs(uv.x - bolt(y, seed));
        for (var i = 0; i < 2; i++) {
            let k = f32(i);
            let from_y = 0.72 - 0.27 * k - 0.1 * seed;
            let down = from_y - y;
            if down > 0.0 && down < 0.34 {
                let side = select(-1.0, 1.0, fract(seed * 7.3 + k * 0.5) > 0.5);
                let x = bolt(from_y, seed) + side * down * 1.5 + (bolt(y * 1.7, seed + 0.3 + k) - bolt(from_y * 1.7, seed + 0.3 + k)) * 0.5;
                off = min(off, abs(uv.x - x) * 1.6 + down * 0.02);
            }
        }
        let wide = max(0.012, px * 0.8);
        let core = exp(-off * off / (wide * wide));
        let glow = exp(-off * 9.0) * 0.16 * (1.0 - smoothstep(0.75, 1.0, abs(uv.x)));
        // It vanishes in the clouds.
        let k = (core + glow) * in.look.z * smoothstep(1.0, 0.86, y);
        return vec4<f32>(display((in.tint.rgb * 2.2 + core * core * core * 0.5) * clear) * min(k, 1.0), 0.0);
    }
    if kind == EMBERS {
        let glow = exp(-r * r * 2.5) * (1.0 - smoothstep(0.8, 1.0, r)) * min(in.tint.w, 1.0);
        return vec4<f32>(display(vec3<f32>(4.0, 1.25, 0.22) * clear) * glow, 0.0);
    }
    if kind == SPREN {
        let glow = exp(-r * r * 9.0) + 0.35 * exp(-r * r * 2.5) * (1.0 - smoothstep(0.7, 1.0, r));
        return vec4<f32>(display((in.tint.rgb * in.tint.rgb * 1.2 + 0.02) * clear) * min(glow * in.tint.w, 1.0), 0.0);
    }
    if kind == HALO {
        let k = max(1.0 - r, 0.0);
        return vec4<f32>(in.tint.rgb * (k * k * k * in.tint.w * clear), 0.0);
    }

    // Stormlight steams off in luminous threads. Voidlight is dark, with a violet rim.
    let p = vec2<f32>(uv.x * 1.6 + seed * 53.0, uv.y * 1.1 - time * 0.35);
    let warp = noise2(p + 3.3) - 0.5;
    let thread = 1.0 - abs(2.0 * noise2(p * 1.5 + warp * 1.6) - 1.0);
    let edge = (1.0 - smoothstep(0.25, 1.0, r)) * ground * in.tint.w;
    let mist = noise2(p * 0.9 + 8.8);
    if kind == STORMLIGHT {
        let k = edge * (pow(thread, 5.0) * 0.62 + mist * 0.13);
        return vec4<f32>(display(in.tint.rgb * 2.6 * clear) * k, k * 0.25);
    }
    let k = edge * (pow(thread, 9.0) * 0.42 + mist * 0.03);
    let dark = edge * smoothstep(0.10, 0.65, mist) * 0.62;
    return vec4<f32>(display(vec3<f32>(0.42, 0.03, 1.7) * clear) * k, min(dark, 1.0) * clear);
}
