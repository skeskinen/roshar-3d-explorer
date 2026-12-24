// People. Every figure is a row of a float texture: three texels per joint with the matrix that takes the
// resting body to where it is, relative to the camera, then its colours, then the pieces it has.

@group(1) @binding(0) var rows: texture_2d<f32>;

struct FigureVert {
    // At rest, metres.
    @location(0) position: vec3<f32>,
    // w: how open the place is to the sky
    @location(1) normal: vec4<f32>,
    @location(2) joints: vec4<u32>,
    @location(3) weights: vec4<f32>,
    // Stuff, colour, piece, and nothing.
    @location(4) kind: vec4<u32>,
    @location(5) row: u32,
}

struct FigureOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) rest: vec3<f32>,
    @location(3) open: f32,
    @location(4) @interpolate(flat) colour: vec4<f32>,
    @location(5) @interpolate(flat) stuff_seed: vec2<f32>,
}

fn row_at(row: u32, x: i32) -> vec4<f32> {
    return textureLoad(rows, vec2<i32>(x, i32(row)), 0);
}

struct Placed {
    pos: vec3<f32>,
    normal: vec3<f32>,
    // Zero for a piece that this figure does not have.
    there: f32,
}

fn placed(v: FigureVert) -> Placed {
    var a = vec4<f32>(0.0);
    var b = vec4<f32>(0.0);
    var c = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let w = v.weights[i];
        if w > 0.0 {
            let j = i32(v.joints[i]) * 3;
            a += row_at(v.row, j) * w;
            b += row_at(v.row, j + 1) * w;
            c += row_at(v.row, j + 2) * w;
        }
    }
    let p = vec4<f32>(v.position, 1.0);
    var out: Placed;
    out.pos = vec3<f32>(dot(a, p), dot(b, p), dot(c, p));
    out.normal = vec3<f32>(dot(a.xyz, v.normal.xyz), dot(b.xyz, v.normal.xyz), dot(c.xyz, v.normal.xyz));
    let about = row_at(v.row, JOINTS * 3 + SLOTS);
    let has = u32(about.x);
    out.there = select(0.0, 1.0, v.kind.z == 0u || ((has >> v.kind.z) & 1u) == 1u);
    // Everyone is in one of the two worlds only.
    if (frame.realm.x > 0.0 && realm_at(out.pos.xy) >= 0.5) != (about.z > 0.5) {
        out.there = 0.0;
    }
    return out;
}

@vertex
fn vs_main(v: FigureVert) -> FigureOut {
    let at = placed(v);
    var out: FigureOut;
    out.clip = rel_clip(at.pos) * at.there;
    out.rel_pos = at.pos;
    out.normal = at.normal;
    out.rest = v.position;
    out.open = v.normal.w;
    out.colour = row_at(v.row, JOINTS * 3 + i32(v.kind.y));
    out.stuff_seed = vec2<f32>(f32(v.kind.x), row_at(v.row, JOINTS * 3 + SLOTS).y);
    return out;
}

@vertex
fn vs_shadow(v: FigureVert) -> @builtin(position) vec4<f32> {
    let at = placed(v);
    return rel_clip(at.pos) * at.there;
}

fn hash3(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let x0 = mix(mix(hash3(i), hash3(i + vec3<f32>(1.0, 0.0, 0.0)), s.x),
        mix(hash3(i + vec3<f32>(0.0, 1.0, 0.0)), hash3(i + vec3<f32>(1.0, 1.0, 0.0)), s.x), s.y);
    let x1 = mix(mix(hash3(i + vec3<f32>(0.0, 0.0, 1.0)), hash3(i + vec3<f32>(1.0, 0.0, 1.0)), s.x),
        mix(hash3(i + vec3<f32>(0.0, 1.0, 1.0)), hash3(i + vec3<f32>(1.0, 1.0, 1.0)), s.x), s.y);
    return mix(x0, x1, s.z);
}

// How much of a pattern with features of `size` metres can be seen in pixels `px` metres wide.
fn seen(size: f32, px: f32) -> f32 {
    return 1.0 - smoothstep(0.25, 0.8, px / size);
}

// The normal of a surface that `height` metres are added to, from how that changes over the screen.
fn bumped(n: vec3<f32>, rel: vec3<f32>, height: f32) -> vec3<f32> {
    let px = dpdx(rel);
    let py = dpdy(rel);
    let r1 = cross(py, n);
    let r2 = cross(n, px);
    let det = dot(px, r1);
    let g = (dpdx(height) * r1 + dpdy(height) * r2) * sign(det);
    return normalize(abs(det) * n - g);
}

@fragment
fn fs_main(in: FigureOut) -> @location(0) vec4<f32> {
    let stuff = u32(in.stuff_seed.x + 0.5);
    let p = in.rest + in.stuff_seed.y * 7.0;
    let px = max(length(fwidth(in.rest)), 1e-5);
    var n = normalize(in.normal);
    let view = normalize(-in.rel_pos);
    var albedo = in.colour.rgb;
    // Strength and sharpness of the shine, and how much of the surroundings it mirrors.
    var shine = 0.04;
    var sharp = 24.0;
    var mirror = 0.0;
    // Light that goes round the edge of the shadow.
    var soft = 0.0;
    var height = 0.0;

    switch stuff {
        case 0u: {
            let blotch = noise3(p * 34.0) * 0.6 + noise3(p * 90.0) * 0.4;
            albedo *= mix(vec3<f32>(1.0), vec3<f32>(0.94, 0.86, 0.84) + blotch * vec3<f32>(0.10, 0.22, 0.24), 0.7);
            shine = 0.10;
            sharp = 18.0;
            soft = 1.0;
        }
        case 1u: {
            // Strands run down and back.
            let strand = noise3(vec3<f32>(p.x * 170.0, p.y * 260.0, p.z * 26.0));
            let lock = noise3(vec3<f32>(p.x * 45.0, p.y * 60.0, p.z * 9.0));
            let fine = seen(0.005, px);
            albedo *= 0.62 + 0.5 * lock + (strand - 0.5) * 0.7 * fine;
            height = (strand * 0.0011 * fine + lock * 0.0035) * seen(0.015, px);
            shine = 0.05;
            sharp = 14.0;
        }
        case 2u: {
            // Weave, and folds that hang.
            let weave = sin(p.x * 2100.0) * sin(p.z * 2100.0) + sin(p.y * 2100.0) * 0.5;
            albedo *= 1.0 + weave * 0.05 * seen(0.003, px);
            let q = vec3<f32>(p.xy * 17.0, p.z * 7.0) + noise3(p * 6.0) * 2.2;
            let fold = noise3(q) + 0.5 * noise3(q * 2.1 + 3.7);
            height = fold * 0.010 * seen(0.05, px);
            albedo *= 0.86 + 0.20 * fold;
            shine = 0.015;
            sharp = 8.0;
        }
        case 3u: {
            let grain = noise3(p * 420.0) * seen(0.0025, px) + noise3(p * 60.0);
            albedo *= 0.72 + 0.32 * grain;
            height = noise3(p * vec3<f32>(24.0, 24.0, 34.0)) * 0.004 * seen(0.03, px);
            shine = 0.14;
            sharp = 22.0;
        }
        case 4u: {
            albedo *= 0.82 + 0.3 * noise3(p * 130.0);
            shine = 0.9;
            sharp = 70.0;
            mirror = 0.75;
        }
        case 6u: {
            // Shell grows in rings, and wears.
            let ring = noise3(vec3<f32>(p.x * 90.0, p.y * 5.0, p.z * 9.0));
            let worn = noise3(p * 7.0) * 0.6 + noise3(p * 31.0) * 0.4;
            // Large ones are mottled.
            let old = noise3(p * 1.7) * noise3(p * 0.6 + 5.0);
            albedo *= 0.52 + 0.34 * ring * seen(0.012, px) + 0.46 * worn + 0.42 * old;
            height = (ring * 0.0022 * seen(0.012, px) + noise3(p * 48.0) * 0.0022) * seen(0.02, px);
            shine = 0.07;
            sharp = 18.0;
        }
        case 7u: {
            let grain = noise3(vec3<f32>(p.x * 9.0, p.y * 120.0, p.z * 120.0));
            let board = noise3(vec3<f32>(p.x * 0.7, floor(p.y * 4.1), floor(p.z * 6.6)) * 3.7);
            albedo *= 0.52 + 0.36 * board + 0.42 * mix(0.5, grain, seen(0.008, px));
            height = grain * 0.0014 * seen(0.008, px);
            shine = 0.05;
            sharp = 12.0;
        }
        default: {
            shine = 0.9;
            sharp = 300.0;
            mirror = 0.10;
        }
    }
    let raised = bumped(n, in.rel_pos, height);
    n = select(n, raised, height != 0.0);

    let storm = frame.wind_time_storm.w;
    if storm > 0.01 && stuff != 5u {
        albedo *= 1.0 - 0.42 * storm * select(0.4, 1.0, stuff == 2u);
        shine = max(shine, 0.22 * storm);
    }

    let sun_dir = frame.sun_dir_alt.xyz;
    let sun = sunlit(in.rel_pos, n, 1.0);
    let open = clamp(in.open, 0.0, 1.0);
    var colour = lit_colour(albedo, n, sun, open) + albedo * fire_light(in.rel_pos, n) * (0.4 + 0.6 * open);
    if soft > 0.0 {
        // Light in the skin comes out redder beside the edge of the shadow.
        let facing = dot(n, sun_dir);
        let round = max((facing + 0.30) / 1.30, 0.0) - max(facing, 0.0);
        colour += albedo * vec3<f32>(1.0, 0.42, 0.26) * frame.sun_light_c0.rgb * round * sun * 0.55;
    }
    let half_n = max(dot(n, normalize(view + sun_dir)), 0.0);
    let edge = pow(1.0 - max(dot(n, view), 0.0), 4.0);
    let tint = select(vec3<f32>(1.0), albedo * 1.6, stuff == 4u);
    let lit = max(dot(n, sun_dir), 0.0);
    colour += frame.sun_light_c0.rgb * tint * (pow(half_n, sharp) * shine * sun * smoothstep(0.0, 0.2, lit));
    if mirror > 0.0 {
        colour = mix(colour, sky_dome(reflect(-view, n)) * tint * open, mirror * (0.6 + 0.4 * edge));
    } else {
        colour += frame.sky_light_c1.rgb * (edge * shine * 1.6 * open);
    }
    return vec4<f32>(display(hazed(colour, in.rel_pos)), 1.0);
}
