//! WGSL (WebGPU / wgpu) lowering for built-in presets.

use crate::presets::ShaderPreset;

pub(super) const fn lower(preset: ShaderPreset) -> Option<&'static str> {
    match preset {
        ShaderPreset::Custom => None,
        ShaderPreset::MeshGradient => Some(WGSL_MESH_GRADIENT),
        ShaderPreset::AuroraGlow => Some(WGSL_AURORA_GLOW),
        ShaderPreset::RippleWave => Some(WGSL_RIPPLE_WAVE),
        ShaderPreset::NoiseGrain => Some(WGSL_NOISE_GRAIN),
        ShaderPreset::ChromaticGlass => Some(WGSL_CHROMATIC_GLASS),
    }
}

const WGSL_MESH_GRADIENT: &str = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uColorA: vec4<f32>,
    uColorB: vec4<f32>,
    uColorC: vec4<f32>,
    uColorD: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let res = max(u.iResolution, vec2<f32>(1.0));
    let uv = pos.xy / res;
    let t = u.iTime * u.uSpeed;
    let wx = clamp(uv.x + 0.12 * sin(uv.y * 3.1415926 + t), 0.0, 1.0);
    let wy = clamp(uv.y + 0.12 * cos(uv.x * 3.1415926 - t * 0.8), 0.0, 1.0);
    let sx = wx * wx * (3.0 - 2.0 * wx);
    let sy = wy * wy * (3.0 - 2.0 * wy);
    let top = mix(u.uColorA.rgb, u.uColorB.rgb, sx);
    let bot = mix(u.uColorC.rgb, u.uColorD.rgb, sx);
    let rgb = clamp(mix(top, bot, sy), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}
"#;

const WGSL_AURORA_GLOW: &str = r#"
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
    let res = max(u.iResolution, vec2<f32>(1.0));
    let uv = pos.xy / res;
    let t = u.iTime * u.uSpeed;
    let wave1 = 0.35 + 0.16 * sin(uv.x * 4.2 + t * 0.9) + 0.08 * cos(uv.x * 7.5 - t * 0.6);
    let wave2 = 0.62 + 0.14 * cos(uv.x * 3.4 - t * 0.7) + 0.07 * sin(uv.x * 6.3 + t * 1.1);
    let d1 = uv.y - wave1;
    let d2 = uv.y - wave2;
    let band1 = exp(-18.0 * d1 * d1);
    let band2 = exp(-14.0 * d2 * d2);
    let inten = clamp(u.uIntensity, 0.0, 2.0);
    let rgb = clamp(u.uBackground.rgb + (u.uPrimary.rgb * band1 + u.uSecondary.rgb * band2) * inten, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}
"#;

const WGSL_RIPPLE_WAVE: &str = r#"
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
    let res = max(u.iResolution, vec2<f32>(1.0));
    let uv = pos.xy / res;
    let delta = uv - u.uCenter;
    let dist = sqrt(delta.x * delta.x + delta.y * delta.y);
    let wave = 0.5 + 0.5 * sin(dist * u.uFrequency - u.iTime * u.uSpeed);
    let atten = exp(-dist * 2.5);
    let k = clamp(wave * atten * u.uAmplitude + (1.0 - atten) * 0.25, 0.0, 1.0);
    let rgb = clamp(mix(u.uColorA.rgb, u.uColorB.rgb, k), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}
"#;

const WGSL_NOISE_GRAIN: &str = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uAmount: f32,
    uTint: vec4<f32>,
    uBackground: vec4<f32>,
    uScale: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let res = max(u.iResolution, vec2<f32>(1.0));
    let uv = pos.xy / res;
    let sc = max(u.uScale, 1.0);
    let gx = floor(uv.x * sc);
    let gy = floor(uv.y * sc);
    let grain = 0.5 + 0.5 * sin(gx * 12.9898 + gy * 78.233 + u.iTime * 1.7) * cos(gx * 37.719 - gy * 19.137);
    let k = clamp(grain * clamp(u.uAmount, 0.0, 1.0), 0.0, 1.0);
    let rgb = clamp(mix(u.uBackground.rgb, u.uTint.rgb, k), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}
"#;

const WGSL_CHROMATIC_GLASS: &str = r#"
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
    let res = max(u.iResolution, vec2<f32>(1.0));
    let uv = pos.xy / res;
    let t = u.iTime * u.uSpeed;
    let phase = (uv.x * 0.7 + uv.y * 0.5) * 6.2831853 + t;
    let disp = u.uDispersion * 3.1415926;
    let irid = vec3<f32>(
        0.5 + 0.5 * sin(phase),
        0.5 + 0.5 * sin(phase + disp),
        0.5 + 0.5 * sin(phase + disp * 2.0)
    );
    let edge = 1.0 - 4.0 * min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    let sheen = clamp(edge, 0.0, 1.0) * 0.35 + 0.65 * (0.5 + 0.5 * cos((uv.x - uv.y) * 4.5 - t * 0.6));
    let k = clamp(u.uIntensity, 0.0, 1.0);
    let rgb = clamp(mix(u.uTint.rgb, irid, k * 0.55) + vec3<f32>(sheen * k * 0.22), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}
"#;
