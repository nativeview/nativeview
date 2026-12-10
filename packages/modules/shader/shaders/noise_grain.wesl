// Built-in NoiseGrain preset: deterministic film-grain dithering texture.

import package::common::{nv_rgba_opaque, nv_uv};

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uAmount: f32,
    uTint: vec4<f32>,
    uBackground: vec4<f32>,
    uScale: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = nv_uv(pos, u.iResolution);
    let sc = max(u.uScale, 1.0);
    let gx = floor(uv.x * sc);
    let gy = floor(uv.y * sc);
    let grain = 0.5 + 0.5 * sin(gx * 12.9898 + gy * 78.233 + u.iTime * 1.7) * cos(gx * 37.719 - gy * 19.137);
    let k = clamp(grain * clamp(u.uAmount, 0.0, 1.0), 0.0, 1.0);
    return nv_rgba_opaque(mix(u.uBackground.rgb, u.uTint.rgb, k));
}
