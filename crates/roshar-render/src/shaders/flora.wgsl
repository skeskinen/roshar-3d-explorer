// Instanced multi-LOD Roshar flora (`flora_fine` & `flora_coarse`) with
// Highstorm-reactive wind sway and translucent foliage lighting.

@group(1) @binding(0) var flora_array: texture_2d_array<f32>;
@group(1) @binding(1) var material_sampler: sampler;

struct FloraVert {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // x: layer index into flora_array (0..15); y: wind sway weight (0..1)
    @location(3) layer_and_sway: vec2<f32>,
}

struct FloraInst {
    // xyz: camera-relative foot position (m); w: yaw (radians)
    @location(4) pos_yaw: vec4<f32>,
    // x: radius (m); y: height (m); z: random phase/tint seed (0..1); w: fade (0..1)
    @location(5) scale_seed_fade: vec4<f32>,
}

struct FloraOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) layer_seed_fade: vec3<f32>,
    @location(4) sway_h: f32,
}

struct FloraShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: f32,
}

// Nothing that grows here shows in Shadesmar.
fn flora_gone(inst: FloraInst) -> bool {
    return frame.realm.x > 0.0 && realm_at(inst.pos_yaw.xy) >= 0.5;
}

fn flora_displaced(v: FloraVert, inst: FloraInst) -> vec3<f32> {
    let radius = inst.scale_seed_fade.x;
    let height = inst.scale_seed_fade.y;
    let seed = inst.scale_seed_fade.z;
    let sy = sin(inst.pos_yaw.w);
    let cy = cos(inst.pos_yaw.w);

    // Scale normalized mesh (height=1, foot at z=0) by (radius, radius, height)
    var local = vec3<f32>(v.position.x * radius, v.position.y * radius, v.position.z * height);
    let rot_xy = vec2<f32>(local.x * cy - local.y * sy, local.x * sy + local.y * cy);
    local = vec3<f32>(rot_xy, local.z);

    // Canonical Roshar flora Highstorm reaction:
    // 1) Native Roshar species (layers < 12: rockbud, shalebark, knobweed, pralla, lavis, stormtree)
    //    retract flexible tendrils/fronds (`layer_and_sway.y > 0.25`) tightly downward & inward toward
    //    their stony shells as `highstorm` approaches `1.0`. Shinovar trees (`layers >= 12`) do not retract.
    // 2) All foliage bends sharply westward (`-X`) with turbulent Highstorm gusts!
    let layer_idx = v.layer_and_sway.x;
    let sway_w = clamp(v.layer_and_sway.y, 0.0, 1.0);
    let time = frame.wind_time_storm.z;
    let storm = frame.wind_time_storm.w;
    let wind = frame.wind_time_storm.xy;

    var eff_sway = sway_w;
    if layer_idx < 11.5 && storm > 0.01 && sway_w > 0.25 {
        let retract_part = smoothstep(0.25, 0.82, sway_w);
        // Shelled Roshar flora (rockbuds, shalebark, knobweed, pralla, lavis: layers 0..9)
        // pull almost completely into their stony shells; StormTrees (layers 10..11) tuck crowns tight.
        let is_shell_plant = layer_idx < 9.5;
        let retract = smoothstep(0.08, 0.92, storm) * retract_part * select(0.55, 0.90, is_shell_plant);
        local.x *= 1.0 - retract * 0.80;
        local.y *= 1.0 - retract * 0.80;
        let shell_z = select(height * 0.42, height * 0.25, is_shell_plant);
        local.z = mix(local.z, min(local.z, shell_z), retract * 0.90);
        eff_sway *= 1.0 - retract * 0.55;
    }

    let phase = seed * 6.283185 + dot(inst.pos_yaw.xy, vec2<f32>(0.07, 0.05));
    let gust = sin(time * (1.8 + storm * 4.5) + phase) * 0.62
        + sin(time * (4.1 + storm * 6.8) + phase * 1.7) * 0.38;
    let storm_curve = storm * (0.45 + 0.55 * storm);
    let lean = mix(0.03, 0.42, storm_curve) * height * eff_sway * eff_sway;
    let osc = mix(0.025, 0.19, storm) * height * eff_sway * gust;
    let perp = vec2<f32>(-wind.y, wind.x);
    let bend = wind * (lean + osc) + perp * (osc * 0.32);
    local.x += bend.x;
    local.y += bend.y;
    local.z -= length(bend) * mix(0.18, 0.30, storm);

    return inst.pos_yaw.xyz + local;
}

@vertex
fn vs_main(v: FloraVert, inst: FloraInst) -> FloraOut {
    let rel_pos = flora_displaced(v, inst);
    let sy = sin(inst.pos_yaw.w);
    let cy = cos(inst.pos_yaw.w);
    let rn = normalize(vec3<f32>(
        v.normal.x * cy - v.normal.y * sy,
        v.normal.x * sy + v.normal.y * cy,
        v.normal.z,
    ));

    var out: FloraOut;
    out.clip = select(rel_clip(rel_pos), vec4<f32>(0.0), flora_gone(inst));
    out.rel_pos = rel_pos;
    out.normal = rn;
    out.uv = v.uv;
    out.layer_seed_fade = vec3<f32>(v.layer_and_sway.x, inst.scale_seed_fade.z, inst.scale_seed_fade.w);
    out.sway_h = clamp(v.position.z, 0.0, 1.0);
    return out;
}

@vertex
fn vs_shadow(v: FloraVert, inst: FloraInst) -> FloraShadowOut {
    var out: FloraShadowOut;
    out.clip = select(rel_clip(flora_displaced(v, inst)), vec4<f32>(0.0), flora_gone(inst));
    out.uv = v.uv;
    out.layer = v.layer_and_sway.x;
    return out;
}

@fragment
fn fs_shadow(in: FloraShadowOut) {
    let layer = u32(clamp(round(in.layer), 0.0, 15.0));
    let alpha = textureSample(flora_array, material_sampler, in.uv, layer).a;
    if alpha < 0.38 {
        discard;
    }
}

@fragment
fn fs_main(in: FloraOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let layer = u32(clamp(round(in.layer_seed_fade.x), 0.0, 15.0));
    let tex = textureSample(flora_array, material_sampler, in.uv, layer);
    if tex.a < 0.35 {
        discard;
    }

    var n = normalize(in.normal);
    if !front {
        n = -n;
    }

    // Subtle organic per-instance hue/value variation + Highstorm rain-wet darkening
    let s = in.layer_seed_fade.y;
    let storm = frame.wind_time_storm.w;
    let tint = mix(vec3<f32>(0.86, 0.90, 0.84), vec3<f32>(1.12, 1.06, 0.94), s);
    let albedo = tex.rgb * tint * mix(1.0, 0.68, storm * 0.85);

    // Odd layers are foliage/tendrils (translucent), even layers are bark/carapace shells
    let is_foliage = (layer & 1u) == 1u;
    let shade = 0.55 + 0.45 * in.sway_h;
    let sun = sunlit(in.rel_pos, n, 1.0);

    var colour: vec3<f32>;
    if is_foliage {
        colour = albedo * foliage_light(n, shade, sun);
    } else {
        colour = lit_colour(albedo, n, sun, shade);
        // Rain-slick specular sheen on wet stony rockbud shells & stormtree bark
        if storm > 0.05 {
            let view = normalize(-in.rel_pos);
            let fresnel = 0.05 + 0.42 * pow(1.0 - max(dot(view, n), 0.0), 3.6);
            let refl = sky_dome(reflect(-view, n));
            colour += refl * (fresnel * storm * 0.48 * shade);
        }
    }

    colour += albedo * fire_light(in.rel_pos, n) * shade;
    return vec4<f32>(display(hazed(colour, in.rel_pos)), 1.0);
}
