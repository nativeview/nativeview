// Built-in AuroraGlow preset: flowing northern-lights ribbon waves.

import package::common::{nv_rgba_opaque, nv_uv};

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uPrimary: vec4<f32>,
    uSecondary: vec4<f32>,
    uBackground: vec4<f32>,
    uIntensity: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = nv_uv(pos, u.iResolution);
    let t = u.iTime * u.uSpeed;
    let wave1 = 0.35 + 0.16 * sin(uv.x * 4.2 + t * 0.9) + 0.08 * cos(uv.x * 7.5 - t * 0.6);
    let wave2 = 0.62 + 0.14 * cos(uv.x * 3.4 - t * 0.7) + 0.07 * sin(uv.x * 6.3 + t * 1.1);
    let d1 = uv.y - wave1;
    let d2 = uv.y - wave2;
    let band1 = exp(-18.0 * d1 * d1);
    let band2 = exp(-14.0 * d2 * d2);
    let inten = clamp(u.uIntensity, 0.0, 2.0);
    let rgb = u.uBackground.rgb + (u.uPrimary.rgb * band1 + u.uSecondary.rgb * band2) * inten;
    return nv_rgba_opaque(rgb);
}
