fn mix_card(uv: vec2<f32>, gain: f32) -> vec3<f32> {
    return clamp(vec3<f32>(uv.x * gain, uv.y, 0.5), vec3<f32>(0.0), vec3<f32>(1.0));
}
