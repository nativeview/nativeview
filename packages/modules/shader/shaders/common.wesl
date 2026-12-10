// Shared helpers for Native View Engine built-in portable fragment shader presets.

fn nv_uv(pos: vec4<f32>, res: vec2<f32>) -> vec2<f32> {
    return pos.xy / max(res, vec2<f32>(1.0));
}

fn nv_smoothstep01(x: f32) -> f32 {
    let c = clamp(x, 0.0, 1.0);
    return c * c * (3.0 - 2.0 * c);
}

fn nv_rgba_opaque(rgb: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
