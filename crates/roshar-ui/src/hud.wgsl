// The explorer's interface (WebGPU/WebGL2 safe). `params.x` is the kind of quad:
//   0  solid colour
//   1  text: y = range of the distance field in pixels, z = pixels to grow by (outlines)
//   2  rounded box: uv = pixels from its centre, yz = half its size, w = corner radius
//   3  one pixel frame of such a box
//   4  minimap picture
//   5  picture of the open entry
//   6  map layers: finds the ground under each pixel and draws areas, borders and the grid there

struct HudUniform {
    screen_size: vec2<f32>,
    /// How much of the areas and of the grid is showing.
    areas: f32,
    grid: f32,
    /// Position over the ground in world metres; then the view, sideways and up to its edges.
    eye: vec4<f32>,
    forward: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
}

@group(0) @binding(0) var<uniform> hud: HudUniform;
@group(0) @binding(1) var font_tex: texture_2d<f32>;
@group(0) @binding(2) var map_tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var picture_tex: texture_2d<f32>;
@group(0) @binding(5) var areas_tex: texture_2d<f32>;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) params: vec4<f32>,
    @location(3) color: vec4<f32>,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) params: vec4<f32>,
    @location(2) color: vec4<f32>,
}

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var out: VsOut;
    let ndc = v.pos / max(hud.screen_size, vec2(1.0)) * 2.0 - 1.0;
    out.clip = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    out.uv = v.uv;
    out.params = v.params;
    out.color = v.color;
    return out;
}

const WORLD: vec2<f32> = vec2(5242880.0, 3145728.0);
/// As in `areas.rs`.
const BORDER_REACH: f32 = 60000.0;
/// As in `geo.rs`: radians in a Rosharan degree, and the projection.
const DEGREE: f32 = 0.031415927;
const CENTRE: vec2<f32> = vec2(2655200.0, 1655200.0);
const CENTRE_LATITUDE: f32 = -0.50265482;
const RADIUS: f32 = 2373900.0;

/// `top` over what is there, both with premultiplied colours.
fn over(top: vec4<f32>, below: vec4<f32>) -> vec4<f32> {
    return top + below * (1.0 - top.a);
}

/// Direction from the eye through a pixel.
fn ray(at: vec2<f32>) -> vec3<f32> {
    let ndc = at / max(hud.screen_size, vec2(1.0)) * 2.0 - 1.0;
    return hud.forward.xyz + hud.right.xyz * ndc.x - hud.up.xyz * ndc.y;
}

/// Where the ray meets the land, in world metres.
fn ground(dir: vec3<f32>) -> vec2<f32> {
    return hud.eye.xy + dir.xy * (hud.eye.z / max(-dir.z, 1e-4));
}

/// Latitude and longitude, as `geo::degrees`.
fn degrees_at(p: vec2<f32>) -> vec2<f32> {
    let q = (p - CENTRE) / RADIUS;
    let rho = max(length(q), 1e-5);
    let s = sin(rho);
    let c = cos(rho);
    let s0 = sin(CENTRE_LATITUDE);
    let c0 = cos(CENTRE_LATITUDE);
    let latitude = asin(clamp(c * s0 + q.y * s * c0 / rho, -1.0, 1.0));
    return vec2(latitude, atan2(q.x * s, rho * c0 * c - q.y * s0 * s)) / DEGREE;
}

/// Lines at every `step` degrees; `pixel` is how many degrees one pixel spans.
fn grid_lines(at: vec2<f32>, step: f32, pixel: vec2<f32>, half_width: f32) -> vec2<f32> {
    let off = abs(fract(at / step + 0.5) - 0.5) * step;
    return clamp(half_width + 0.5 - off / pixel, vec2(0.0), vec2(1.0));
}

fn overlay(at: vec2<f32>) -> vec4<f32> {
    let dir = ray(at);
    let slant = -dir.z / length(dir);
    if slant < 0.02 {
        return vec4(0.0);
    }
    let depth = hud.eye.z / -dir.z;
    let p = ground(dir);
    // Metres on the ground under a pixel, across the view.
    let pixel = depth * 2.0 * length(hud.up.xyz) / hud.screen_size.y;
    let clear = smoothstep(0.07, 0.16, slant);
    var sum = vec4(0.0);

    let uv = vec2(p.x / WORLD.x, 1.0 - p.y / WORLD.y);
    let area = textureSampleLevel(areas_tex, samp, clamp(uv, vec2(0.0), vec2(1.0)), 0.0);
    let inside = max(area.r, max(area.g, area.b));
    if hud.areas > 0.0 && inside > 0.02 {
        let color = area.rgb / inside;
        // Stronger towards the border, as on old maps.
        let border = area.a * BORDER_REACH;
        let rim = 1.0 - smoothstep(0.0, 1.0, area.a);
        let fill = (0.20 + 0.24 * rim * rim) * inside;
        let half_width = max(1.1 * pixel, 3500.0);
        let edge = (1.0 - smoothstep(half_width, half_width + max(pixel, 2500.0), border)) * inside;
        sum = over(vec4(mix(color, vec3(1.0), 0.35), 1.0) * edge * 0.9, vec4(color, 1.0) * fill);
        sum = sum * hud.areas;
    }

    if hud.grid > 0.0 {
        // By hand, as derivatives aren't allowed inside a branch.
        let here = degrees_at(p);
        let dx = degrees_at(ground(ray(at + vec2(1.0, 0.0)))) - here;
        let dy = degrees_at(ground(ray(at + vec2(0.0, 1.0)))) - here;
        let span = max(sqrt(dx * dx + dy * dy), vec2(1e-7));
        // Single degrees only where there is room for them.
        let room = 1.0 - smoothstep(vec2(0.022), vec2(0.07), span);
        let great = grid_lines(here, 10.0, span, 0.7) * 0.65;
        let small = grid_lines(here, 1.0, span, 0.3) * 0.38 * room;
        let both = max(great, small);
        // Only around the continent, not over the pole and beyond.
        let beyond = max(abs(here.x + 10.0) - 40.3, abs(here.y) - 60.3);
        let line = max(both.x, both.y) * hud.grid * select(1.0, 0.0, beyond > 0.0);
        sum = over(vec4(vec3(0.93, 0.97, 1.0) * line, line), sum);
    }
    sum = sum * clear;
    return vec4(sum.rgb / max(sum.a, 1e-4), sum.a);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.params;
    var coverage = 1.0;
    if p.x > 5.5 {
        return overlay(in.clip.xy);
    } else if p.x > 4.5 {
        return in.color * textureSampleLevel(picture_tex, samp, in.uv, 0.0);
    } else if p.x > 3.5 {
        return in.color * textureSampleLevel(map_tex, samp, in.uv, 0.0);
    } else if p.x > 1.5 {
        let q = abs(in.uv) - p.yz + p.w;
        let d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - p.w;
        coverage = clamp(0.5 - d, 0.0, 1.0);
        if p.x > 2.5 {
            coverage -= clamp(-0.5 - d, 0.0, 1.0);
        }
    } else if p.x > 0.5 {
        let field = textureSampleLevel(font_tex, samp, in.uv, 0.0).r;
        coverage = clamp((field - 0.502) * p.y + p.z + 0.5, 0.0, 1.0);
    }
    return vec4(in.color.rgb, in.color.a * coverage);
}
