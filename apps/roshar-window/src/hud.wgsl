// Crisp 2D Explorer HUD, World Atlas & Interactive Minimap shader (WebGPU/WebGL2 safe).
//
// `uv_mode.z`:
//   0.0 = solid colored UI quad / line / compass tick
//   1.0 = 8x8 bitmap font atlas (alpha in `.r`)
//   2.0 = Roshar continental minimap texture (RGBA)

struct HudUniform {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> hud: HudUniform;
@group(0) @binding(1) var font_tex: texture_2d<f32>;
@group(0) @binding(2) var map_tex: texture_2d<f32>;
@group(0) @binding(3) var ui_samp: sampler;
@group(0) @binding(4) var map_samp: sampler;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv_mode: vec4<f32>,
    @location(2) color: vec4<f32>,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) mode: f32,
    @location(2) color: vec4<f32>,
}

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var out: VsOut;
    let ndc = vec2<f32>(
        (v.pos.x / max(hud.screen_size.x, 1.0)) * 2.0 - 1.0,
        1.0 - (v.pos.y / max(hud.screen_size.y, 1.0)) * 2.0,
    );
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = v.uv_mode.xy;
    out.mode = v.uv_mode.z;
    out.color = v.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let font_a = textureSampleLevel(font_tex, ui_samp, in.uv, 0.0).r;
    let map_col = textureSampleLevel(map_tex, map_samp, in.uv, 0.0);
    if in.mode < 0.5 {
        return in.color;
    }
    if in.mode < 1.5 {
        if font_a < 0.1 {
            discard;
        }
        return vec4<f32>(in.color.rgb, in.color.a * font_a);
    }
    return vec4<f32>(map_col.rgb * in.color.rgb, map_col.a * in.color.a);
}
