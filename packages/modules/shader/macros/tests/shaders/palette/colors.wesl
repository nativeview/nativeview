fn blend_tint(base: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    @if(vivid)
    return clamp(base + vec3<f32>(0.25, uv.x * 0.25, 0.1), vec3<f32>(0.0), vec3<f32>(1.0));
    @if(!vivid)
    return clamp(base * 0.5 + vec3<f32>(0.0, uv.x * 0.25, 0.1), vec3<f32>(0.0), vec3<f32>(1.0));
}
