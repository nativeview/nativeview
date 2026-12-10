// Built-in RippleWave preset: concentric damped harmonic ripple.

import package::common::{nv_rgba_opaque, nv_uv};

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uColorA: vec4<f32>,
    uColorB: vec4<f32>,
    uCenter: vec2<f32>,
    uFrequency: f32,
    uAmplitude: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = nv_uv(pos, u.iResolution);
    let delta = uv - u.uCenter;
    let dist = sqrt(delta.x * delta.x + delta.y * delta.y);
    let wave = 0.5 + 0.5 * sin(dist * u.uFrequency - u.iTime * u.uSpeed);
    let atten = exp(-dist * 2.5);
    let k = clamp(wave * atten * u.uAmplitude + (1.0 - atten) * 0.25, 0.0, 1.0);
    return nv_rgba_opaque(mix(u.uColorA.rgb, u.uColorB.rgb, k));
}
