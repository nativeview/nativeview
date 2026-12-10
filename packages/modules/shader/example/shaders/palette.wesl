fn blend_prism(color_a: vec3<f32>, color_b: vec3<f32>, accent: vec3<f32>, uv: vec2<f32>, phase: f32) -> vec3<f32> {
    let diag = 0.5 + 0.5 * sin((uv.x * 5.0 - uv.y * 4.0) + phase);
    let band = 0.5 + 0.5 * cos((uv.x * 3.0 + uv.y * 7.0) - phase * 0.7);
    let base = mix(color_a, color_b, diag);
    @if(vivid)
    return clamp(mix(base, accent, band * 0.65) + vec3<f32>(0.04, 0.02, 0.06), vec3<f32>(0.0), vec3<f32>(1.0));
    @if(!vivid)
    return clamp(mix(base, accent, band * 0.35), vec3<f32>(0.0), vec3<f32>(1.0));
}
