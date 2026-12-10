// Built-in ChromaticGlass preset: iridescent chromatic dispersion sheen.

import package::common::{nv_rgba_opaque, nv_uv};

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uTint: vec4<f32>,
    uDispersion: f32,
    uIntensity: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = nv_uv(pos, u.iResolution);
    let t = u.iTime * u.uSpeed;
    let phase = (uv.x * 0.7 + uv.y * 0.5) * 6.2831853 + t;
    let disp = u.uDispersion * 3.14159265;
    let irid = vec3<f32>(
        0.5 + 0.5 * sin(phase),
        0.5 + 0.5 * sin(phase + disp),
        0.5 + 0.5 * sin(phase + disp * 2.0)
    );
    let edge = 1.0 - 4.0 * min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    let sheen = clamp(edge, 0.0, 1.0) * 0.35 + 0.65 * (0.5 + 0.5 * cos((uv.x - uv.y) * 4.5 - t * 0.6));
    let k = clamp(u.uIntensity, 0.0, 1.0);
    let rgb = mix(u.uTint.rgb, irid, k * 0.55) + vec3<f32>(sheen * k * 0.22);
    return nv_rgba_opaque(rgb);
}
