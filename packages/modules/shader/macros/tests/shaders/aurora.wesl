import package::palette::colors::blend_tint;
import package::math::waves::pulse;

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uColorA: vec4<f32>,
    uCenter: vec2<f32>,
    uSpeed: f32,
    uMode: i32,
    uWeights: vec3<f32>,
    uSteps: i32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let shifted = clamp(uv + (u.uCenter - vec2<f32>(0.5)) * 0.1, vec2<f32>(0.0), vec2<f32>(1.0));
    let tinted = blend_tint(u.uColorA.rgb, shifted);
    let boost = pulse(u.iTime, u.uSpeed) * u.iScale;
    let mode_add = select(0.0, 0.1, u.uMode == 1);
    let step_add = f32(u.uSteps) * 0.02 + dot(u.uWeights, vec3<f32>(0.0, 0.0, 0.0));
    let rgb = clamp(tinted + vec3<f32>(mode_add, step_add, boost), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}
