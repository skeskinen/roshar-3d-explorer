// Endless outer ocean horizon skirt surrounding Roshar's 5,242 km x 3,145 km world bounds.
// Seamless with terrain.wgsl's deep ocean shading so orbital and coastal views never show
// a sharp map rectangle floating in space.

struct OceanIn {
    @location(0) rel_pos: vec3<f32>,
    @location(1) edge_fade: f32,
}

struct OceanOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    @location(1) edge_fade: f32,
}

@vertex
fn vs_main(in: OceanIn) -> OceanOut {
    var out: OceanOut;
    out.rel_pos = in.rel_pos;
    // Around the map, Shadesmar goes on as level obsidian.
    out.rel_pos.z += 40.0 * realm_at(in.rel_pos.xy);
    out.clip = rel_clip(out.rel_pos);
    out.edge_fade = in.edge_fade;
    return out;
}

@fragment
fn fs_main(in: OceanOut) -> @location(0) vec4<f32> {
    let dist = length(in.rel_pos);
    let view = normalize(-in.rel_pos);
    let alt = frame.sun_dir_alt.w;
    let time = frame.wind_time_storm.z;
    let wind = frame.wind_time_storm.xy;

    // Gentle ripples fading smoothly at orbital altitude
    let ripple_amp = mix(0.06, 0.008, smoothstep(500.0, 80000.0, alt));
    let p = in.rel_pos.xy * 0.015 + wind * time * 0.4;
    let r = vec2<f32>(
        noise2(p) - 0.5,
        noise2(p.yx * 1.37 - wind * time * 0.3) - 0.5,
    );
    let n = normalize(vec3<f32>(r * ripple_amp, 1.0));
    let mirror = reflect(-view, n);

    let fresnel = 0.035 + 0.85 * pow(1.0 - max(dot(view, n), 0.0), 4.6);
    // Match terrain.wgsl's warm northern Reshi Sea deep azure envelope so the map border stays seamless
    let world_xy = (frame.world_uv_eye.xy / frame.world_uv_eye.zw) + in.rel_pos.xy;
    let reshi_geo = smoothstep(1980000.0, 2220000.0, world_xy.y)
        * (1.0 - smoothstep(2850000.0, 3250000.0, world_xy.y))
        * smoothstep(1600000.0, 2050000.0, world_xy.x)
        * (1.0 - smoothstep(3200000.0, 3550000.0, world_xy.x));
    let deep_base = mix(
        vec3<f32>(0.014, 0.052, 0.125),
        vec3<f32>(0.014, 0.060, 0.139),
        reshi_geo,
    );
    let lit_water = lit_colour(deep_base, n, 1.0, 1.0);
    let refl = sky_dome(vec3<f32>(mirror.xy, max(mirror.z, 0.02)));
    let orbital_fade = smoothstep(5000.0, 200000.0, alt);
    let glint_pow = mix(240.0, 140.0, orbital_fade);
    let glint_amp = mix(1.8, 0.16, orbital_fade);
    let glint = pow(max(dot(mirror, frame.sun_dir_alt.xyz), 0.0), glint_pow)
        * glint_amp * (1.0 - frame.wind_time_storm.w * 0.85);
    var col = mix(lit_water, refl, fresnel * mix(0.68, 0.32, orbital_fade))
        + frame.sun_light_c0.rgb * glint;

    let px = max(length(dpdx(in.rel_pos.xy)), length(dpdy(in.rel_pos.xy)));
    let realm = realm_at(in.rel_pos.xy);
    if realm > 0.0 {
        col = mix(col, level_obsidian(in.rel_pos, px), realm) + realm_edge(realm);
    }
    col = hazed(col, in.rel_pos);
    // Softly blend far outer edge into sky/space horizon
    let sky_edge = sky_dome(-view);
    col = mix(col, sky_edge, clamp(in.edge_fade, 0.0, 1.0));
    return vec4<f32>(display(col), 1.0);
}
