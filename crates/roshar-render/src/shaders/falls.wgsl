// Falling and running water outside the terrain mesh, and the spray at the foot of a fall.

struct FallIn {
    @location(0) rel_pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) foam: f32,
    @location(3) alpha: f32,
}

struct FallOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) foam: f32,
    @location(3) alpha: f32,
}

@vertex
fn vs_main(in: FallIn) -> FallOut {
    var out: FallOut;
    out.clip = select(rel_clip(in.rel_pos), vec4<f32>(0.0), frame.realm.x > 0.0 && realm_at(in.rel_pos.xy) > 0.1);
    out.rel_pos = in.rel_pos;
    out.uv = in.uv;
    out.foam = in.foam;
    out.alpha = in.alpha;
    return out;
}

@fragment
fn fs_main(in: FallOut) -> @location(0) vec4<f32> {
    let time = frame.wind_time_storm.z;
    let storm = frame.wind_time_storm.w;
    let view = normalize(-in.rel_pos);
    // Derivatives have to be taken before any branch.
    let across_px = fwidth(in.uv.x);
    let face = cross(dpdx(in.rel_pos), dpdy(in.rel_pos));
    let white = mix(vec3<f32>(0.80, 0.87, 0.91), vec3<f32>(0.46, 0.52, 0.60), storm * 0.65);

    if in.foam < -0.5 {
        let phase = in.foam * 37.0;
        let r = length(in.uv);
        let puff = noise2(in.uv * 1.9 + vec2<f32>(phase, phase * 1.7 - time * 0.42)) * 0.6
            + noise2(in.uv * 4.3 + vec2<f32>(phase * 2.3, -time * 0.85)) * 0.4;
        let a = (1.0 - smoothstep(0.15, 1.0, r)) * smoothstep(0.18, 0.72, puff) * 0.55;
        let lit = lit_colour(white, vec3<f32>(0.0, 0.0, 1.0), sunlit(in.rel_pos, vec3<f32>(0.0, 0.0, 1.0), 0.8), 1.0);
        return vec4<f32>(display(hazed(lit, in.rel_pos)), a);
    }

    var n = normalize(face + vec3<f32>(0.0, 0.0, 1e-9));
    n = select(-n, n, dot(n, view) > 0.0);
    // Strands: long in the direction of the water, and moving with it.
    let run = in.uv.y - time;
    let fine = 1.0 - smoothstep(0.25, 1.2, across_px);
    let s1 = noise2(vec2<f32>(in.uv.x * 0.55, run * 1.5));
    let s2 = noise2(vec2<f32>(in.uv.x * 1.9 + 7.3, run * 3.1));
    let s3 = mix(0.5, noise2(vec2<f32>(in.uv.x * 5.2 + 3.1, run * 5.5)), fine);
    let strand = s1 * 0.42 + s2 * 0.34 + s3 * 0.24;

    let foam = clamp(in.foam, 0.0, 1.0);
    let broken = foam * smoothstep(0.60 - 0.30 * foam, 0.90 - 0.22 * foam, strand + 0.08 * foam);
    let deep = mix(vec3<f32>(0.030, 0.150, 0.215), vec3<f32>(0.028, 0.056, 0.082), storm * 0.55);
    // Thin water lets the light through.
    let body = mix(deep, vec3<f32>(0.24, 0.42, 0.50) * (1.0 - 0.45 * storm), foam * 0.75);
    // Water scatters light around the sheet: soften the shading of its face.
    let soft = normalize(mix(n, vec3<f32>(0.0, 0.0, 1.0), 0.45));
    let sun = sunlit(in.rel_pos, soft, 0.75);
    var col = lit_colour(mix(body, white, broken), soft, sun, 1.0);

    let calm = 1.0 - foam;
    let wave = vec2<f32>(
        noise2(vec2<f32>(in.uv.x * 1.6, run * 1.9)) - 0.5,
        noise2(vec2<f32>(in.uv.x * 2.7 + 9.0, run * 2.6)) - 0.5,
    ) * 0.10 * fine;
    let mirror = reflect(-view, normalize(n + vec3<f32>(wave, 0.0) * calm));
    let fresnel = 0.035 + 0.85 * pow(1.0 - max(dot(view, n), 0.0), 4.6);
    let glint = pow(max(dot(mirror, frame.sun_dir_alt.xyz), 0.0), 240.0) * sun * calm * (1.0 - storm * 0.85);
    col = mix(col, sky_dome(vec3<f32>(mirror.xy, max(mirror.z, 0.02))), fresnel * 0.7 * calm)
        + frame.sun_light_c0.rgb * glint;

    let solid = mix(1.0, 0.62 + 0.38 * smoothstep(0.18, 0.52, strand), foam);
    // Edges of a sheet fray.
    let edge = smoothstep(0.0, 1.0, in.alpha * 1.5 - (1.0 - in.alpha) * strand);
    return vec4<f32>(display(hazed(col, in.rel_pos)), solid * edge);
}
