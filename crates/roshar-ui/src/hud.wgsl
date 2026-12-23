// The explorer's interface (WebGPU/WebGL2 safe). `params.x` is the kind of quad:
//   0  solid colour
//   1  text: y = range of the distance field in pixels, z = pixels to grow by (outlines)
//   2  rounded box: uv = pixels from its centre, yz = half its size, w = corner radius
//   3  one pixel frame of such a box
//   4  minimap picture
//   5  picture of the open entry

struct HudUniform {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> hud: HudUniform;
@group(0) @binding(1) var font_tex: texture_2d<f32>;
@group(0) @binding(2) var map_tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var picture_tex: texture_2d<f32>;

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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.params;
    var coverage = 1.0;
    if p.x > 4.5 {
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
