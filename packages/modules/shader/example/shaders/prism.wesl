import package::palette::blend_prism;

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uColorA: vec4<f32>,
    uColorB: vec4<f32>,
    uAccent: vec4<f32>,
    uIntensity: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let phase = u.iTime * 1.8 + (u.iScale - 1.0) * 0.25;
    let rgb = blend_prism(u.uColorA.rgb, u.uColorB.rgb, u.uAccent.rgb, uv, phase);
    let glow = 0.55 + 0.45 * clamp(u.uIntensity, 0.0, 1.5);
    return vec4<f32>(clamp(rgb * glow, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
