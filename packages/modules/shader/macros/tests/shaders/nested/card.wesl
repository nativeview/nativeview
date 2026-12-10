import package::helper::mix_card;

struct Uniforms {
    iResolution: vec2<f32>,
    uGain: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn card_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    return vec4<f32>(mix_card(uv, u.uGain), 1.0);
}
