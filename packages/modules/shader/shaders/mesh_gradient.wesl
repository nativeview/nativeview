// Built-in MeshGradient preset: animated 4-corner smooth bilinear mesh gradient.

import package::common::{nv_rgba_opaque, nv_smoothstep01, nv_uv};

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uColorA: vec4<f32>,
    uColorB: vec4<f32>,
    uColorC: vec4<f32>,
    uColorD: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = nv_uv(pos, u.iResolution);
    let t = u.iTime * u.uSpeed;
    let sx = nv_smoothstep01(uv.x + 0.12 * sin(uv.y * 3.14159265 + t));
    let sy = nv_smoothstep01(uv.y + 0.12 * cos(uv.x * 3.14159265 - t * 0.8));
    let top = mix(u.uColorA.rgb, u.uColorB.rgb, sx);
    let bot = mix(u.uColorC.rgb, u.uColorD.rgb, sx);
    return nv_rgba_opaque(mix(top, bot, sy));
}
