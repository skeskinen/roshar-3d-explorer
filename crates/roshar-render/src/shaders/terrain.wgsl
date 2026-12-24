// Terrain drawn from baked tiles.
//
// `bake.rs` resolves everything static about the ground (materials, tints, cliffs, snow, canopy,
// damp banks, occlusion) into colour, normal and shore maps. This shader fades each tile to its
// parent with distance, adds light, water, weather and haze, and close by (< 300 m) material detail
// expressed as a ratio to its own mean, so it never shifts the baked colour.
//
// A "source" is where a rectangle reads its maps: x = atlas slot, or -1 for the whole-world maps;
// yz = the rectangle's south-west corner in tile units (in regions for the world); w = its size in
// the same units (below 1 while a finer tile is still loading).

@group(1) @binding(0) var tile_colour: texture_2d_array<f32>;
@group(1) @binding(1) var tile_normal: texture_2d_array<f32>;
@group(1) @binding(2) var tile_ground: texture_2d<u32>;
@group(1) @binding(3) var tile_shore: texture_2d<f32>;
@group(1) @binding(4) var tile_water: texture_2d<f32>;
@group(1) @binding(5) var tile_height: texture_2d<f32>;
@group(1) @binding(6) var world_colour: texture_2d<f32>;
@group(1) @binding(7) var world_normal: texture_2d<f32>;
@group(1) @binding(8) var world_shore: texture_2d<f32>;
@group(1) @binding(9) var world_water: texture_2d<f32>;
@group(1) @binding(10) var world_height: texture_2d<f32>;
@group(1) @binding(11) var ground_array: texture_2d_array<f32>;
@group(1) @binding(12) var ground_normal_array: texture_2d_array<f32>;
@group(1) @binding(13) var tile_sampler: sampler;
@group(1) @binding(14) var material_sampler: sampler;

struct Vertex {
    // xy: 0..1 across the rectangle; z: 1 on the lower edge of a skirt
    @location(0) grid: vec4<f32>,
    // xy: south-west corner relative to the camera; z: edge length; w: skirt depth (m)
    @location(1) offset_size_skirt: vec4<f32>,
    // xy: south-west corner modulo 4096 m; zw: distances where fading to the parent starts and ends
    @location(2) local_fade: vec4<f32>,
    @location(3) own: vec4<f32>,
    @location(4) parent: vec4<f32>,
    // x: least fade (tiles that just arrived); y: 1 if the parent is loaded; z: 1 if water is near
    @location(5) state: vec4<f32>,
    // Per corner: Horneater geothermal, Nightwatcher valley, storm exposure, Purelake or Reshi
    @location(6) w00: vec4<f32>,
    @location(7) w10: vec4<f32>,
    @location(8) w01: vec4<f32>,
    @location(9) w11: vec4<f32>,
}

struct TerrainOut {
    @builtin(position) clip: vec4<f32>,
    // xyz: position relative to the camera; w: fade to the parent
    @location(0) rel_fade: vec4<f32>,
    // xy: metres, modulo 4096 at the corner; zw: grid
    @location(1) local_grid: vec4<f32>,
    @location(2) regional: vec4<f32>,
    @location(3) @interpolate(flat) own: vec4<f32>,
    @location(4) @interpolate(flat) parent: vec4<f32>,
    // x: parent loaded; y: water near
    @location(5) @interpolate(flat) flags: vec2<f32>,
    // Height in the physical world
    @location(6) high: f32,
}

fn read_shore(source: vec4<f32>, grid: vec2<f32>) -> vec4<f32> {
    let slot = i32(round(source.x));
    let p = source.yz + grid * source.w;
    var s: vec4<f32>;
    if slot < 0 {
        s = textureSampleLevel(world_shore, tile_sampler, (p * 32.0 + 0.5) / vec2<f32>(641.0, 385.0), 0.0);
    } else {
        let at = vec2<f32>(vec2<i32>(slot % 30, slot / 30)) * 68.0 + 1.5 + p * 64.0;
        s = textureSampleLevel(tile_shore, tile_sampler, at / vec2<f32>(textureDimensions(tile_shore)), 0.0);
    }
    return vec4<f32>((s.x - 0.5) * 32.0, s.yz, s.w * 24.0);
}

fn load_heights(slot: i32, at: vec2<i32>) -> vec2<f32> {
    if slot < 0 {
        return textureLoad(world_height, min(at, vec2<i32>(640, 384)), 0).rg;
    }
    let base = vec2<i32>(slot % 31, slot / 31) * 65;
    return textureLoad(tile_height, base + min(at, vec2<i32>(64, 64)), 0).rg;
}

// Own and parent height, interpolated on the source's own triangles between its vertices.
fn source_heights(source: vec4<f32>, grid: vec2<f32>) -> vec2<f32> {
    let slot = i32(round(source.x));
    let q = (source.yz + grid * source.w) * select(64.0, 32.0, slot < 0);
    let i = vec2<i32>(floor(q + 0.001));
    let f = max(q - vec2<f32>(i), vec2<f32>(0.0));
    let a = load_heights(slot, i);
    if max(f.x, f.y) < 0.002 {
        return a;
    }
    let d = load_heights(slot, i + vec2<i32>(1, 1));
    if f.x >= f.y {
        let b = load_heights(slot, i + vec2<i32>(1, 0));
        return a + (b - a) * f.x + (d - b) * f.y;
    }
    let c = load_heights(slot, i + vec2<i32>(0, 1));
    return a + (c - a) * f.y + (d - c) * f.x;
}

fn terrain_vertex(v: Vertex) -> TerrainOut {
    var heights = source_heights(v.own, v.grid.xy);
    let high = heights.x;
    let xy = v.offset_size_skirt.xy + v.grid.xy * v.offset_size_skirt.z;
    if frame.realm.x > 0.0 {
        let km = world_km(xy);
        let local = v.local_fade.xy + v.grid.xy * v.offset_size_skirt.z;
        let own = shade_height(km, local, read_shore(v.own, v.grid.xy));
        var shades = vec2<f32>(own);
        if v.state.y > 0.5 {
            shades.y = shade_height(km, local, read_shore(v.parent, v.grid.xy));
        }
        heights = mix(heights, shades, realm_at(xy));
    }
    let eye_z = frame.eye_z_shadow.x;
    // Measured to the parent's surface, which neighbours of every level agree on.
    let dist = length(vec3<f32>(xy, heights.y - eye_z) - frame.lod_eye.xyz);
    let fade = max(
        clamp((dist - v.local_fade.z) / (v.local_fade.w - v.local_fade.z), 0.0, 1.0),
        v.state.x,
    );
    let z = mix(heights.x, heights.y, fade) - v.grid.z * v.offset_size_skirt.w - eye_z;

    var out: TerrainOut;
    out.clip = rel_clip(vec3<f32>(xy, z));
    out.rel_fade = vec4<f32>(xy, z, fade);
    out.local_grid = vec4<f32>(v.local_fade.xy + v.grid.xy * v.offset_size_skirt.z, v.grid.xy);
    let t = v.own.yz - floor(v.own.yz) + v.grid.xy * v.own.w;
    out.regional = mix(mix(v.w00, v.w10, t.x), mix(v.w01, v.w11, t.x), t.y);
    out.own = v.own;
    out.parent = v.parent;
    out.flags = v.state.yz;
    out.high = high;
    return out;
}

@vertex
fn vs_main(v: Vertex) -> TerrainOut {
    return terrain_vertex(v);
}

@vertex
fn vs_shadow(v: Vertex) -> @builtin(position) vec4<f32> {
    return terrain_vertex(v).clip;
}

struct Baked {
    // Linear colour and roughness
    colour: vec4<f32>,
    // Normal x, y, occlusion, canopy
    normal: vec4<f32>,
    // Shore distance (m, positive in water), rapids, wetness, depth (m)
    shore: vec4<f32>,
}

fn read_baked(source: vec4<f32>, grid: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> Baked {
    let slot = i32(round(source.x));
    let p = source.yz + grid * source.w;
    var b: Baked;
    if slot < 0 {
        let uv = (p * 64.0 + 0.5) / vec2<f32>(1281.0, 769.0);
        b.colour = textureSampleLevel(world_colour, tile_sampler, uv, 0.0);
        b.normal = textureSampleLevel(world_normal, tile_sampler, uv, 0.0);
    } else {
        let cell = slot % 225;
        let layer = slot / 225;
        let uv = (vec2<f32>(vec2<i32>(cell % 15, cell / 15)) * 136.0 + 3.5 + p * 128.0) / 2048.0;
        // Anisotropic footprints may not reach past the gutter into another tile.
        let edge = min(min(p.x, 1.0 - p.x), min(p.y, 1.0 - p.y)) * 128.0;
        let texels = max(length(dx), length(dy)) * source.w * 128.0;
        let k = source.w * 128.0 / 2048.0 * min(1.0, 2.0 * (max(edge, 0.0) + 2.4) / max(texels, 0.01));
        b.colour = textureSampleGrad(tile_colour, tile_sampler, uv, layer, dx * k, dy * k);
        b.normal = textureSampleGrad(tile_normal, tile_sampler, uv, layer, dx * k, dy * k);
    }
    b.shore = read_shore(source, grid);
    return b;
}

fn read_water(source: vec4<f32>, grid: vec2<f32>) -> vec4<f32> {
    let slot = i32(round(source.x));
    let p = source.yz + grid * source.w;
    if slot < 0 {
        return textureSampleLevel(world_water, tile_sampler, (p * 16.0 + 0.5) / vec2<f32>(321.0, 193.0), 0.0);
    }
    let at = vec2<f32>(vec2<i32>(slot % 56, slot / 56)) * 36.0 + 1.5 + p * 32.0;
    return textureSampleLevel(tile_water, tile_sampler, at / vec2<f32>(textureDimensions(tile_water)), 0.0);
}

// Mean linear colour of each ground texture (in step with textures/ground.rs and bake.rs)
fn ground_mean(g: u32) -> vec3<f32> {
    switch g {
        case 0u { return vec3<f32>(0.018, 0.076, 0.164); }
        case 1u { return vec3<f32>(0.068, 0.329, 0.410); }
        case 2u { return vec3<f32>(0.217, 0.195, 0.158); }
        case 3u { return vec3<f32>(0.154, 0.142, 0.122); }
        case 4u { return vec3<f32>(0.124, 0.123, 0.113); }
        case 5u { return vec3<f32>(0.187, 0.178, 0.150); }
        case 6u { return vec3<f32>(0.266, 0.193, 0.118); }
        case 7u { return vec3<f32>(0.075, 0.131, 0.033); }
        case 8u { return vec3<f32>(0.161, 0.194, 0.066); }
        case 9u { return vec3<f32>(0.547, 0.618, 0.731); }
        case 10u { return vec3<f32>(0.114, 0.105, 0.114); }
        case 11u { return vec3<f32>(0.347, 0.291, 0.194); }
        case 12u { return vec3<f32>(0.174, 0.165, 0.157); }
        case 13u { return vec3<f32>(0.246, 0.212, 0.160); }
        case 14u { return vec3<f32>(0.204, 0.145, 0.089); }
        default { return vec3<f32>(0.210, 0.199, 0.179); }
    }
}

struct Detail {
    // Multiplier on the baked colour, mean 1
    ratio: vec3<f32>,
    // Tangent-space tilt
    tilt: vec2<f32>,
    rough: f32,
}

fn ground_detail(g: u32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, close: f32) -> Detail {
    var d = Detail(vec3<f32>(1.0), vec2<f32>(0.0), 0.0);
    if close > 0.004 {
        let c = textureSampleGrad(ground_array, material_sampler, uv * 0.25, g, dx * 0.25, dy * 0.25).rgb;
        let n = textureSampleGrad(ground_normal_array, material_sampler, uv * 0.25, g, dx * 0.25, dy * 0.25);
        d.ratio = mix(vec3<f32>(1.0), c / ground_mean(g), close);
        d.tilt = (n.xy * 2.0 - 1.0) * close;
        d.rough = (n.a - 0.8) * close * 0.5;
    }
    return d;
}

// Terrain coordinates restart every 4096 metres. Wrap each lattice
// corner, including the neighbour over the edge of the last cell.
fn terrain_noise(p: vec2<f32>, period: f32) -> f32 {
    let a = fract(floor(p) / period) * period;
    let b = fract((a + 1.0) / period) * period;
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash2(a), hash2(vec2<f32>(b.x, a.y)), s.x),
               mix(hash2(vec2<f32>(a.x, b.y)), hash2(b), s.x), s.y);
}

@fragment
fn fs_main(in: TerrainOut) -> @location(0) vec4<f32> {
    let rel = in.rel_fade.xyz;
    let fade = in.rel_fade.w;
    let xy = in.local_grid.xy;
    let grid = in.local_grid.zw;
    let dist = length(rel);
    let alt = frame.sun_dir_alt.w;
    let time = frame.wind_time_storm.z;
    let wind = frame.wind_time_storm.xy;
    let storm = frame.wind_time_storm.w;
    let world_z = rel.z + frame.eye_z_shadow.x;
    let horneater = in.regional.x;
    let nightwatcher = in.regional.y;

    let dx = dpdx(xy);
    let dy = dpdy(xy);
    let dgx = dpdx(grid);
    let dgy = dpdy(grid);
    let dz = vec2<f32>(dpdx(world_z), dpdy(world_z));
    let px = max(length(dx), length(dy));
    let facet = cross(dpdx(rel), dpdy(rel));

    let looks = dist * frame.eye_z_shadow.w;
    let close = 1.0 - smoothstep(60.0, 240.0, looks);
    let near = 1.0 - smoothstep(150.0, 300.0, looks);
    let far_blend = smoothstep(450.0, 4500.0, looks);

    // Close up, material borders wander off the straight lines of the sample grid.
    var wander = vec2<f32>(0.0);
    if near > 0.004 {
        wander = vec2<f32>(
            noise2(xy * 0.55) * 0.6 + noise2(xy * 1.7 + vec2<f32>(19.4, 7.2)) * 0.4 - 0.5,
            noise2(xy * 0.55 + vec2<f32>(11.3, 5.7)) * 0.6 + noise2(xy * 1.7 + vec2<f32>(3.1, 14.9)) * 0.4 - 0.5,
        ) * near;
    }

    var b: Baked;
    if in.flags.x > 0.5 && fade > 0.996 {
        b = read_baked(in.parent, grid, dgx, dgy);
    } else {
        // `wander` is about +-0.5; texels of the finest level are 0.5 m.
        let shift = wander * select(0.0, 1.4 / 128.0, in.own.x > -0.5);
        b = read_baked(in.own, grid + shift, dgx, dgy);
        if in.flags.x > 0.5 && fade > 0.004 {
            let p = read_baked(in.parent, grid, dgx, dgy);
            b.colour = mix(b.colour, p.colour, fade);
            b.normal = mix(b.normal, p.normal, fade);
            b.shore = mix(b.shore, p.shore, fade);
        }
    }
    let realm = realm_at(rel.xy);
    var beyond = vec3<f32>(0.0);
    if realm > 0.0 {
        beyond = shadesmar_colour(in, b, px, facet);
        if realm >= 1.0 {
            return vec4<f32>(display(hazed(beyond, rel)), 1.0);
        }
    }
    let nxy = b.normal.xy * 2.0 - 1.0;
    let macro_normal = normalize(vec3<f32>(nxy, sqrt(max(1.0 - dot(nxy, nxy), 0.02))));
    let slope = 1.0 - macro_normal.z;
    let ao = b.normal.z;
    let canopy = b.normal.w;
    let shore = b.shore.x;
    let rapids = b.shore.y;
    let wetness = b.shore.z;

    // The shoreline is the zero line of a filtered distance, so it is smooth at any zoom.
    var ripple_edge = 0.0;
    if abs(shore) < 3.0 && px < 1.0 {
        ripple_edge = (noise2(xy * 0.42 + vec2<f32>(3.7, 9.2)) * 0.65
            + noise2(xy * 1.15 + vec2<f32>(17.4, 5.1)) * 0.35 - 0.5) * 0.44;
    }
    let aa = clamp(px * 0.30, 0.0, 2.2);
    var water = 0.0;
    var body = vec4<f32>(0.0);
    if in.flags.y > 0.5 && shore > -2.5 {
        body = read_water(in.own, grid);
        if in.flags.x > 0.5 && fade > 0.004 {
            body = mix(body, read_water(in.parent, grid), fade);
        }
        // Inland water never climbs a cliff.
        water = smoothstep(-0.30 - aa * 0.5, 0.40 + aa * 0.5, shore + ripple_edge)
            * mix(1.0, smoothstep(0.78, 0.88, macro_normal.z), body.a);
    }
    let inland = body.a;
    let submerged = water > 0.996;

    var colour = vec3<f32>(0.0);
    var sun = 1.0 - canopy * 0.55;
    let level = smoothstep(0.24, 0.74, macro_normal.z);
    if !submerged {
        var albedo = b.colour.rgb;
        var rough = b.colour.a;
        var normal = macro_normal;
        var crevice = 1.0;

        if close > 0.004 && slope < 0.38 && in.own.x > -0.5 {
            let slot = i32(round(in.own.x));
            let q = clamp((in.own.yz + grid * in.own.w) * 64.0 + wander * 0.9, vec2<f32>(0.0), vec2<f32>(64.0));
            let g = textureLoad(tile_ground, vec2<i32>(slot % 30, slot / 30) * 68 + 1 + vec2<i32>(round(q)), 0).r;
            let flat_w = 1.0 - smoothstep(0.14, 0.38, slope);
            let d = ground_detail(g, xy, dx, dy, close * flat_w);
            albedo *= d.ratio;
            rough += d.rough;
            normal = normalize(vec3<f32>(macro_normal.xy + d.tilt, macro_normal.z));
        }

        let cliff = smoothstep(0.14, 0.38, slope);
        if cliff > 0.004 {
            let volcanic = smoothstep(0.05, 0.92, horneater);
            let alpine = world_z > 2000.0;
            var tint = vec3<f32>(1.0);
            // Uneven sedimentary layers. Individual lenses pinch out, and
            // weathered high rock shows only a trace of the bedding.
            let weathering = 1.0 - 0.78 * smoothstep(1250.0, 2450.0, world_z);
            let vis = (1.0 - smoothstep(vec3<f32>(0.12), vec3<f32>(0.40), length(dz) / vec3<f32>(8.7, 2.4, 0.64)))
                * mix(1.0, 0.25, volcanic) * (1.0 - 0.88 * in.regional.w) * weathering;
            var ledge = 0.0;
            if vis.x > 0.004 {
                let broad = terrain_noise(xy / 64.0, 64.0);
                let grain = terrain_noise(xy / 16.0, 256.0);
                let sz = world_z + (broad - 0.5) * 3.2 + (grain - 0.5) * 1.1;
                let along = (xy.x + xy.y) / 64.0;
                let lens = smoothstep(0.18, 0.76, terrain_noise(vec2<f32>(along, sz * 0.064), 64.0));
                let v = vis * mix(vec3<f32>(0.38, 0.16, 0.15), vec3<f32>(0.92, 0.90, 0.80), lens);
                let bedding = terrain_noise(vec2<f32>(sz * 0.036, along * 0.5), 32.0);
                let p = sz + (bedding - 0.5) * 9.0;
                let p1 = p * 0.72;
                let p2 = p * 2.65 + sin(p1) * 0.8;
                let p3 = p * 9.8 + sin(p2) * 0.5;
                let s1 = sin(p1) * v.x;
                let s2 = sin(p2) * v.y;
                ledge = cos(p1) * 0.14 * v.x + cos(p2) * 0.28 * v.y + cos(p3) * 0.23 * v.z;
                crevice = 1.0 - (smoothstep(0.64, 0.9, abs(s2)) * 0.17 + smoothstep(0.74, 0.9, abs(s1)) * 0.08);
                tint = (1.0 + vec3<f32>(0.110, 0.094, 0.066) * s1)
                    * (1.0 + 0.12 * s2 + 0.07 * sin(p3) * v.z) * crevice;
            }
            var bump = vec3<f32>(0.0);
            if near > 0.004 {
                // One projection, along whichever axis the wall faces more.
                let faces_x = abs(macro_normal.x) + wander.x * 0.1 > abs(macro_normal.y);
                let scale = vec2<f32>(0.125, 0.20);
                let uv = vec2<f32>(select(xy.x, xy.y, faces_x), world_z) * scale;
                let ux = vec2<f32>(select(dx.x, dx.y, faces_x), dz.x) * scale;
                let uy = vec2<f32>(select(dy.x, dy.y, faces_x), dz.y) * scale;
                let layer = select(select(4u, 5u, alpine), 10u, volcanic >= 1.0);
                var ratio = textureSampleGrad(ground_array, material_sampler, uv, layer, ux, uy).rgb / ground_mean(layer);
                var tilt = textureSampleGrad(ground_normal_array, material_sampler, uv, layer, ux, uy).xy;
                if volcanic > 0.0 && volcanic < 1.0 {
                    let lava = textureSampleGrad(ground_array, material_sampler, uv, 10u, ux, uy).rgb;
                    ratio = mix(ratio, lava / ground_mean(10u), volcanic);
                    tilt = mix(tilt, textureSampleGrad(ground_normal_array, material_sampler, uv, 10u, ux, uy).xy, volcanic);
                }
                tint *= mix(vec3<f32>(1.0), ratio, near);
                let t = (tilt * 2.0 - 1.0) * near;
                bump = select(vec3<f32>(t.x, 0.0, t.y), vec3<f32>(0.0, t.x, t.y), faces_x) * 0.78;
            }
            albedo *= mix(vec3<f32>(1.0), tint, cliff);
            let n = normalize(macro_normal + bump + vec3<f32>(0.0, 0.0, ledge * 0.38));
            normal = normalize(mix(normal, n, cliff));
        }

        // A Highstorm drenches what the bake left dry. Snow sheds water; sheer walls only darken.
        let bank = max(wetness, smoothstep(-9.0, -0.15, shore) * (1.0 - far_blend));
        var wet = bank;
        if storm > 0.01 {
            let snow = smoothstep(0.38, 0.58, b.colour.b);
            wet = clamp(max(bank, storm * 0.85 * mix(0.55, 1.0, in.regional.z)) + storm * (1.0 - ao) * 0.30, 0.0, 1.0)
                * (1.0 - snow * 0.85);
            let k = 0.46 * mix(0.62, 1.0, level);
            albedo *= (1.0 - k * max(wet, bank)) / (1.0 - k * bank);
            let film = 1.0 - smoothstep(0.04, 0.22, slope);
            rough = mix(rough, mix(0.42, 0.18, film), max(wet - bank, 0.0) * level * 0.86);
        }
        let gloss = wet * level;
        let puddle = smoothstep(0.45, 0.95, gloss) * (1.0 - smoothstep(0.03, 0.18, slope));
        normal = normalize(mix(normal, macro_normal, puddle * 0.50));
        if storm > 0.05 && gloss > 0.12 && far_blend < 0.92 {
            // Sheets of rain water driven west across the rock
            let uv = vec2<f32>(xy.x * 0.52 + time * 4.4, xy.y * 2.1);
            let s1 = noise2(uv);
            let s2 = noise2(uv * 2.3 + vec2<f32>(time * 3.2, 4.7));
            let sheet = smoothstep(0.54, 0.88, s1 * 0.62 + s2 * 0.38) * storm * gloss * (1.0 - far_blend);
            normal = normalize(normal + vec3<f32>((s1 - 0.5) * 0.12, (s2 - 0.5) * 0.16, 0.0) * sheet);
            rough = mix(rough, 0.09, sheet * 0.72);
        }

        sun = sunlit(rel, normal, sun);
        let sky = clamp((1.0 - canopy * 0.45) * (0.55 + 0.45 * ao) * mix(1.0, crevice, cliff * 0.65)
            * (1.0 - canopy * nightwatcher * 0.22), 0.16, 1.0);
        colour = lit_colour(albedo, normal, sun, sky) + albedo * fire_light(rel, normal);

        // Sheen of wet stone, snow and paving
        let spec = 1.0 - far_blend * 0.82;
        let view_dir = -rel / max(dist, 0.001);
        let sun_dir = frame.sun_dir_alt.xyz;
        let half_v = normalize(view_dir + sun_dir);
        let damp = mix(0.28, 1.0, level);
        let smooth_f = 1.0 - clamp(rough, mix(0.46, 0.09, level), 0.98);
        let smooth2 = smooth_f * smooth_f;
        let power = mix(8.0, 112.0, smooth2);
        let schlick = 0.04 + 0.96 * pow(1.0 - max(dot(view_dir, half_v), 0.0), 5.0);
        let sun_spec = min(pow(max(dot(normal, half_v), 0.0), power) * (power + 2.0) * 0.036 * schlick
            * max(dot(normal, sun_dir), 0.0) * sun, 0.85);
        colour += frame.sun_light_c0.rgb * (sun_spec * spec * damp);
        let fresnel = mix(0.03, 0.055, gloss)
            + mix(0.26, 0.56, gloss) * pow(1.0 - max(dot(normal, view_dir), 0.0), 4.2);
        let sheen = fresnel * smooth2 * spec;
        if sheen > 0.002 {
            let r = reflect(-view_dir, normal);
            colour += sky_dome(vec3<f32>(r.xy, max(r.z, 0.03))) * (sheen * mix(0.18, 0.58, gloss) * damp * sky)
                + storm_flash(vec3<f32>(0.14, 0.20, 0.40)) * (smoothstep(-0.15, 0.85, from_storm(r).x) * sheen * gloss * storm * 0.34);
        }
    } else {
        sun = sunlit(rel, vec3<f32>(0.0, 0.0, 1.0), sun);
    }

    if water > 0.004 {
        colour = mix(colour, water_colour(in, b, body, macro_normal, px, sun, far_blend), water);
    }

    // Vapour drifting off Horneater pools
    if horneater > 0.15 && (water > 0.02 || wetness > 0.32) && far_blend < 0.85 {
        let rim = (1.0 - smoothstep(0.15, 0.90, water)) * smoothstep(0.01, 0.20, water)
            + smoothstep(0.32, 0.85, wetness) * (1.0 - water) * 0.65;
        let zone = clamp(rim * 0.95 + water * 0.32, 0.0, 1.0);
        let uv = vec2<f32>(dot(xy, wind) * 0.032 - time * 0.12, dot(xy, vec2<f32>(-wind.y, wind.x)) * 0.095);
        let steam = smoothstep(0.46, 0.86, fbm2(uv + vec2<f32>(2.1, time * 0.06)) * 0.65
            + noise2(uv * 2.4 + vec2<f32>(7.3, -time * 0.14)) * 0.35) * zone * horneater * (1.0 - far_blend * 0.78);
        let steam_col = mix(frame.sky_light_c1.rgb * 0.75, vec3<f32>(0.34, 0.42, 0.44), 0.55 + 0.35 * sun);
        colour = mix(colour, steam_col, steam * 0.28);
    }

    // Humid mist pooled in the Nightwatcher's valley
    if nightwatcher > 0.05 && alt < 45000.0 {
        let hollow = clamp(1.15 - ao * 0.65 + wetness * 0.35 + canopy * 0.25, 0.25, 1.0);
        let wisp = 0.72 + 0.28 * fbm2(xy * 0.012 + vec2<f32>(time * 0.025, -time * 0.018) + vec2<f32>(4.2, 9.7));
        let mist = clamp((0.08 + 0.10 * smoothstep(25.0, 420.0, dist)) * hollow * wisp, 0.0, 0.52)
            * nightwatcher * (1.0 - smoothstep(8000.0, 45000.0, alt));
        let mist_col = mix(vec3<f32>(0.105, 0.215, 0.175), vec3<f32>(0.220, 0.340, 0.295),
            0.35 + 0.65 * clamp(sun * 0.6 + 0.4, 0.0, 1.0)) * (1.0 - storm * 0.45);
        colour = mix(colour, mist_col, mist);
    }

    if realm > 0.0 {
        colour = mix(colour, beyond, realm) + realm_edge(realm);
    }
    return vec4<f32>(display(hazed(colour, rel)), 1.0);
}

// Sea, Purelake, geothermal pools and rivers. The body colour is baked; motion, foam, whitewater,
// reflections and glitter are live, and fade out before they become finer than a pixel.
fn water_colour(
    in: TerrainOut,
    b: Baked,
    body: vec4<f32>,
    macro_normal: vec3<f32>,
    px: f32,
    sun: f32,
    far_blend: f32,
) -> vec3<f32> {
    let rel = in.rel_fade.xyz;
    let xy = in.local_grid.xy;
    let alt = frame.sun_dir_alt.w;
    let time = frame.wind_time_storm.z;
    let wind = frame.wind_time_storm.xy;
    let storm = frame.wind_time_storm.w;
    let view = normalize(-rel);
    let inland = body.a;
    let purelake = in.regional.w * inland;
    let geothermal = in.regional.x * inland * (1.0 - purelake);
    let river = clamp(inland - purelake - geothermal, 0.0, 1.0);
    let rapids = b.shore.y;
    let orbital = smoothstep(5000.0, 200000.0, alt);
    let ripple_fade = mix(1.0, 0.08, smoothstep(800.0, 120000.0, alt)) * (1.0 - smoothstep(1.5, 8.0, px));

    // Rapids run downhill; calm water drifts with the wind.
    let fall = length(macro_normal.xy);
    let along = mix(wind, macro_normal.xy / max(fall, 1e-4),
        smoothstep(0.12, 0.38, rapids) * smoothstep(0.008, 0.04, fall));
    let flow = select(wind, normalize(along), length(along) > 1e-3);
    let across = vec2<f32>(-flow.y, flow.x);
    let f = vec2<f32>(dot(xy, flow), dot(xy, across));

    var ripple = vec2<f32>(0.0);
    if ripple_fade > 0.004 {
        if river < 0.996 {
            let rp = xy * 0.22 + wind * time * 0.65;
            ripple = vec2<f32>(
                noise2(rp) + 0.5 * noise2(rp * 2.3 + vec2<f32>(4.1, 1.7)) - 0.75,
                noise2(rp.yx * 1.15 - wind * time * 0.52) + 0.5 * noise2(rp.yx * 2.7 - vec2<f32>(2.9, 6.3)) - 0.75,
            ) * mix(0.095, 0.052, purelake);
        }
        if river > 0.004 {
            let speed = 0.65 + rapids * 2.8;
            let p1 = vec2<f32>(f.x * 0.24 - time * speed, f.y * 0.62);
            let p2 = vec2<f32>(f.x * 0.58 - time * speed * 1.45, f.y * 1.35) + vec2<f32>(5.7, 2.3);
            let r = vec2<f32>(
                noise2(p1) + 0.5 * noise2(p2) - 0.75,
                noise2(p1 * 1.25 + vec2<f32>(11.3, 3.1)) + 0.5 * noise2(p2 * 1.15 - vec2<f32>(4.1, 8.2)) - 0.75,
            );
            ripple = mix(ripple, (flow * r.x + across * r.y * 1.25) * (0.075 + rapids * 0.18), river);
        }
    }
    let base_up = normalize(mix(vec3<f32>(0.0, 0.0, 1.0), macro_normal, river * smoothstep(0.15, 0.65, rapids) * 0.55));
    let n = normalize(base_up + vec3<f32>(ripple * ripple_fade, 0.0));
    let mirror = reflect(-view, n);
    let fresnel = 0.035 + 0.85 * pow(1.0 - max(dot(view, n), 0.0), 4.6);

    var base = body.rgb * body.rgb;
    base = mix(base, vec3<f32>(0.028, 0.056, 0.082), storm * 0.55 * river);
    let detail = 1.0 - smoothstep(6.0, 40.0, px);
    if purelake > 0.004 && detail > 0.004 {
        // Pale limestone slabs, drainage furrows and moving light on a knee-deep bed
        let caustic = 0.86 + 0.26 * (noise2(xy * 0.36 + wind * time * 0.24) * 0.60
            + noise2(xy * 0.68 - wind * time * 0.19 + vec2<f32>(6.3, 2.7)) * 0.40);
        let slab = smoothstep(0.34, 0.72, fbm2(xy * 0.042 + vec2<f32>(5.2, 1.9)) * 0.75
            + noise2(xy * 0.24 + vec2<f32>(11.7, 4.3)) * 0.25);
        let warp = vec2<f32>(fbm2(xy * 0.011 + vec2<f32>(2.1, 7.4)), fbm2(xy * 0.011 + vec2<f32>(14.3, 3.8))) * 28.0 - 14.0;
        let furrow = 1.0 - smoothstep(0.06, 0.34, abs(noise2((xy + warp) * 0.022) - 0.5) * 2.0);
        let sink = smoothstep(0.62, 0.86, fbm2(xy * 0.018 + vec2<f32>(19.1, 6.2)));
        var bed = mix(vec3<f32>(0.050, 0.225, 0.262), vec3<f32>(0.138, 0.288, 0.288), slab * 0.34);
        bed = mix(bed, vec3<f32>(0.028, 0.152, 0.198), clamp(furrow * 0.65 + sink * 0.35, 0.0, 1.0) * 0.46);
        base = mix(base, bed * caustic, purelake * detail);
    }
    if geothermal > 0.004 {
        base *= 1.0 + (noise2(xy * 0.24 + vec2<f32>(time * 0.10, -time * 0.14)) - 0.5) * 0.24 * geothermal * detail;
        base = mix(base, vec3<f32>(0.048, 0.195, 0.148),
            (1.0 - smoothstep(0.0, 4.5, max(b.shore.x, 0.0))) * 0.62 * geothermal);
    }

    var white = 0.0;
    if river > 0.004 && far_blend < 0.996 {
        let rapid = smoothstep(0.12, 0.85, rapids);
        let n1 = noise2(vec2<f32>(f.x * 0.45 - time * (1.8 + rapids * 3.2), f.y * 1.15));
        let n2 = noise2(vec2<f32>(f.x * 1.15 - time * (2.8 + rapids * 4.5), f.y * 2.35) + vec2<f32>(4.2, 9.1));
        let lap = smoothstep(-0.05, 0.18, b.shore.x) * (1.0 - smoothstep(0.28, 0.75, b.shore.x))
            * smoothstep(0.46, 0.82, n1 * 0.55 + n2 * 0.45) * (0.14 + 0.22 * rapid) * (1.0 - smoothstep(0.3, 1.5, px));
        white = clamp(rapid * (0.28 * rapid + 0.62 * smoothstep(0.36, 0.76, n1 * 0.62 + n2 * 0.38)) + lap, 0.0, 0.90)
            * river * (1.0 - far_blend * 0.72);
        base = mix(base, mix(vec3<f32>(0.76, 0.84, 0.88), vec3<f32>(0.44, 0.50, 0.58), storm * 0.65), white);
    }
    // Breakers hug the last metre or so of depth.
    let surf = (1.0 - inland) * (1.0 - smoothstep(0.35, 1.5, b.shore.w)) * (1.0 - smoothstep(1.5, 6.0, px));
    if surf > 0.005 {
        let foam = noise2(xy * 0.34 + wind * time * 0.35) * 0.55
            + noise2(xy * 1.10 - wind * time * 0.50 + vec2<f32>(3.7, 9.1)) * 0.45;
        base = mix(base, vec3<f32>(0.62, 0.70, 0.76), surf * smoothstep(0.44, 0.74, foam) * 0.60);
    }

    var lit = lit_colour(base, n, sun, 1.0) + base * fire_light(rel, n);
    lit += vec3<f32>(0.004, 0.036, 0.026) * (geothermal * (0.60 + 0.40 * sun));
    let still = mix(mix(0.68, 0.32, orbital), 0.70, inland) + 0.12 * purelake - 0.14 * geothermal;
    let glint = pow(max(dot(mirror, frame.sun_dir_alt.xyz), 0.0), mix(240.0, 140.0, orbital))
        * sun * mix(1.8, 0.16, orbital) * (1.0 - white * 0.85) * (1.0 - storm * 0.85);
    return mix(lit, sky_dome(vec3<f32>(mirror.xy, max(mirror.z, 0.02))), fresnel * mix(still, 0.16, white))
        + frame.sun_light_c0.rgb * glint;
}

// Lattice corners restart with the terrain's coordinates every 4096 m.
fn wrapped_hash(cell: vec2<f32>, size: f32) -> vec3<f32> {
    let period = 4096.0 / size;
    let c = fract(cell / period) * period;
    return vec3<f32>(hash2(c), hash2(c + 57.0), hash2(c.yx + 113.0));
}

// Nearest of scattered points: broken glass has flat faces with sharp edges between them.
fn shard(xy: vec2<f32>, size: f32) -> vec3<f32> {
    let p = xy / size;
    let base = floor(p);
    var best = 9.0;
    var found = vec3<f32>(0.5);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let cell = base + vec2<f32>(f32(x), f32(y));
            let h = wrapped_hash(cell, size);
            let d = cell + h.xy - p;
            let near = dot(d, d);
            if near < best {
                best = near;
                found = h;
            }
        }
    }
    return found;
}

// Width of a bead in metres.
const BEAD: f32 = 0.03125;

fn jewel(h: f32) -> vec3<f32> {
    return 0.5 + 0.5 * cos(6.2831853 * (vec3<f32>(h) + vec3<f32>(0.0, 0.33, 0.67)));
}

// Beads of one lattice: x, y tilt; z hue.
fn bead_glint(xy: vec2<f32>, size: f32, half_v: vec3<f32>) -> vec3<f32> {
    // Each row starts somewhere else, or the lattice would show.
    var cell = xy / size;
    cell.x += hash2(vec2<f32>(fract(floor(cell.y) * size / 4096.0) * 4096.0, size));
    let h = wrapped_hash(floor(cell), size);
    let n = normalize(vec3<f32>((h.xy - 0.5) * 1.5, 1.0));
    let away = length(fract(cell) - 0.5);
    let spec = pow(max(dot(n, half_v), 0.0), 90.0) * (1.0 - smoothstep(0.10, 0.28, away)) * 2.4 * step(0.45, h.z);
    return mix(vec3<f32>(1.0), jewel(h.z), 0.7) * spec + jewel(h.z) * (h.x * h.y * 0.05) / (1.0 + size);
}

// Slope of smooth noise with cells `size` metres wide, which repeats like the terrain's coordinates.
fn noise_slope(xy: vec2<f32>, size: f32) -> vec2<f32> {
    let p = xy / size;
    let cell = floor(p);
    let f = p - cell;
    let period = 4096.0 / size;
    let at = vec4<f32>(cell, cell + 1.0);
    let w = fract(at / period) * period + size;
    let a = hash2(w.xy);
    let b = hash2(w.zy);
    let c = hash2(w.xw);
    let d = hash2(w.zw);
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let k = a - b - c + d;
    return du * vec2<f32>(b - a + k * u.y, c - a + k * u.x);
}

// Slow waves in the beads: slope of the surface.
fn bead_swell(xy: vec2<f32>, px: f32) -> vec2<f32> {
    let time = frame.wind_time_storm.z;
    var slope = vec2<f32>(0.0);
    var size = 128.0;
    for (var i = 0; i < 5; i++) {
        let seen = 1.0 - smoothstep(0.08, 0.35, px / size);
        // Each size drifts its own way.
        let way = vec2<f32>(cos(f32(i) * 2.4), sin(f32(i) * 2.4)) * sqrt(size) * 0.12;
        slope += noise_slope(xy + way * time + f32(i) * 37.0, size) * 0.13 * seen;
        size *= 0.5;
    }
    return slope;
}

fn shadesmar_colour(in: TerrainOut, b: Baked, px: f32, facet: vec3<f32>) -> vec3<f32> {
    let rel = in.rel_fade.xyz;
    let xy = in.local_grid.xy;
    let km = world_km(rel.xy);
    let view_dir = normalize(-rel);
    let sun_dir = frame.sun_dir_alt.xyz;
    let half_v = normalize(view_dir + sun_dir);
    let time = frame.wind_time_storm.z;
    let blur = clamp(px * 0.3, 0.0, 3.0);
    let solid = smoothstep(-0.5 - blur, 0.5 + blur, b.shore.x);

    var ground = vec3<f32>(0.0);
    if solid > 0.0 {
        let e = max(px, 0.6);
        let h0 = obsidian_height(km, xy, b.shore.w);
        let hx = obsidian_height(km + vec2<f32>(e * 0.001, 0.0), xy + vec2<f32>(e, 0.0), b.shore.w);
        let hy = obsidian_height(km + vec2<f32>(0.0, e * 0.001), xy + vec2<f32>(0.0, e), b.shore.w);
        var n = normalize(vec3<f32>(h0 - hx, h0 - hy, e));
        // From high up the hills are smaller than a pixel. Broad folds take their place.
        let far = smoothstep(120.0, 600.0, px);
        if far > 0.0 {
            n = normalize(mix(n, fold_normal(km, px), far));
        }
        // On the banks the mesh knows better.
        let mesh_n = normalize(facet) * select(-1.0, 1.0, facet.z > 0.0);
        n = normalize(mix(mesh_n, n, max(smoothstep(6.0, 12.0, b.shore.x), smoothstep(1.0, 4.0, px))));
        var tilt = vec2<f32>(0.0);
        let coarse = 1.0 - smoothstep(4.0, 16.0, px);
        if coarse > 0.0 {
            tilt += (shard(xy, 32.0).xy - 0.5) * 0.34 * coarse;
        }
        let fine = 1.0 - smoothstep(0.3, 1.2, px);
        if fine > 0.0 {
            tilt += (shard(xy + vec2<f32>(11.0, 5.0), 2.0).xy - 0.5) * 0.09 * fine;
        }
        n = normalize(n + vec3<f32>(tilt, 0.0));
        let ndv = max(dot(n, view_dir), 0.0);
        let sun = sunlit(rel, n, 1.0);
        let fresnel = 0.05 + 0.75 * pow(1.0 - ndv, 4.0);
        let r = reflect(-view_dir, n);
        let shine = pow(max(dot(n, half_v), 0.0), 90.0) * (0.5 - 0.25 * far) + pow(max(dot(n, half_v), 0.0), 12.0) * 0.045;
        ground = lit_colour(vec3<f32>(0.020, 0.019, 0.025), n, sun, 1.0)
            + shade_dome(vec3<f32>(r.xy, max(r.z, 0.02))) * fresnel * 2.0
            + frame.sun_light_c0.rgb * shine * sun;
        // Thin edges let some light through.
        ground += vec3<f32>(0.012, 0.007, 0.022) * pow(1.0 - ndv, 2.0);
        let world = vec2<f32>(5242.88, 3145.728);
        let edge = min(km, world - km);
        ground = mix(level_obsidian(rel, px), ground, smoothstep(0.0, 160.0, min(edge.x, edge.y)));
    }

    var beads = vec3<f32>(0.0);
    if solid < 1.0 {
        // The deepest beads lie where mountains stand in the physical world.
        let deep = smoothstep(150.0, 2400.0, in.high);
        var albedo = mix(vec3<f32>(0.034, 0.088, 0.105), vec3<f32>(0.007, 0.015, 0.030), deep);
        // Every bead is the soul of something: they take a little of its colour.
        albedo = mix(albedo, min(b.colour.rgb, vec3<f32>(0.3)) * vec3<f32>(0.32, 0.40, 0.42), 0.35);
        let patches = noise2(km / 37.0) * 0.4 + noise2(km * 0.21) * 0.3 + noise2(km * 1.7 + vec2<f32>(time * 0.002, 0.0)) * 0.3;
        albedo *= 0.55 + 0.9 * patches;
        var n = vec3<f32>(0.0, 0.0, 1.0);
        if px < 45.0 {
            n = normalize(vec3<f32>(-bead_swell(xy, px), 1.0));
        }
        // Single beads underfoot, then ever larger patches that glint as one.
        let size = max(px * 3.0, BEAD);
        let level = log2(size);
        let s0 = exp2(floor(level));
        let k = fract(level) * step(BEAD * 1.001, size);
        let glint = mix(bead_glint(xy, s0, half_v), bead_glint(xy, s0 * 2.0, half_v), k)
            * (1.0 - smoothstep(0.15, 2.5, px));
        let close = 1.0 - smoothstep(0.0035, 0.012, px);
        var occlusion = 1.0;
        var glass = vec3<f32>(0.0);
        if close > 0.0 {
            // Every other row is shifted by half a bead.
            var p = xy / BEAD;
            p.x += 0.5 * fract(floor(p.y) * 0.5) * 2.0;
            let q = fract(p) - 0.5;
            let ball = sqrt(max(1.0 - dot(q, q) * 4.0, 0.0));
            let h = wrapped_hash(floor(p), BEAD);
            let round_n = normalize(vec3<f32>(q * 2.0, ball + 0.12));
            n = normalize(mix(n, round_n, close));
            occlusion = mix(1.0, 0.14 + 0.86 * ball, close);
            let tone = 0.35 + 1.3 * jewel(h.z);
            albedo = mix(albedo, albedo * tone, close);
            // Light goes through and gathers at the far side; the near side mirrors the sun.
            let through = pow(max(dot(-round_n.xy, sun_dir.xy), 0.0), 3.0) * ball;
            let mirror = pow(max(dot(round_n, half_v), 0.0), 220.0);
            glass = (albedo * through * 5.0 + vec3<f32>(mirror * 1.6)) * close;
        }
        let ndv = max(dot(n, view_dir), 0.0);
        let sun = sunlit(rel, n, 1.0);
        let r = reflect(-view_dir, n);
        let fresnel = 0.04 + 0.5 * pow(1.0 - ndv, 4.0);
        beads = lit_colour(albedo, n, sun, 1.0) * occlusion
            + (glint * (1.0 - close) * 0.8 + glass) * frame.sun_light_c0.rgb * sun
            + shade_dome(vec3<f32>(r.xy, max(r.z, 0.02))) * fresnel
            + frame.sun_light_c0.rgb * pow(max(dot(n, half_v), 0.0), 40.0) * 0.16 * sun;
        // A pale line of small beads washed up on the shore.
        let near_shore = smoothstep(-7.0 - blur * 2.0, -0.5, b.shore.x) * (1.0 - smoothstep(20.0, 200.0, px));
        beads += albedo * near_shore * 0.5;
    }
    return mix(beads, ground, solid);
}
