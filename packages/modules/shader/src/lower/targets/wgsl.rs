//! Compiled canonical WGSL (WebGPU / wgpu) built-in presets emitted from `packages/modules/shader/shaders/*.wesl`.
//!
//! Do not edit by hand; regenerate with:
//! `cargo run -p nativeview-shader-compiler --example gen_presets -- --write`

use crate::presets::ShaderPreset;

pub(crate) const fn lower(preset: ShaderPreset) -> Option<&'static str> {
    match preset {
        ShaderPreset::Custom => None,
        ShaderPreset::MeshGradient => Some(WGSL_MESH_GRADIENT),
        ShaderPreset::AuroraGlow => Some(WGSL_AURORA_GLOW),
        ShaderPreset::RippleWave => Some(WGSL_RIPPLE_WAVE),
        ShaderPreset::NoiseGrain => Some(WGSL_NOISE_GRAIN),
        ShaderPreset::ChromaticGlass => Some(WGSL_CHROMATIC_GLASS),
    }
}

const WGSL_MESH_GRADIENT: &str = r#"struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uColorA: vec4<f32>,
    uColorB: vec4<f32>,
    uColorC: vec4<f32>,
    uColorD: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> u: Uniforms;

fn package_common_1nv_uv(pos_1: vec4<f32>, res: vec2<f32>) -> vec2<f32> {
    return (pos_1.xy / max(res, vec2(1f)));
}

fn package_common_1nv_smoothstep01_(x: f32) -> f32 {
    let c = clamp(x, 0f, 1f);
    return ((c * c) * (3f - (2f * c)));
}

fn package_common_2nv_rgba_opaque(rgb: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(rgb, vec3(0f), vec3(1f)), 1f);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let _e3 = u.iResolution;
    let _e4 = package_common_1nv_uv(pos, _e3);
    let _e7 = u.iTime;
    let _e10 = u.uSpeed;
    let t = (_e7 * _e10);
    let _e21 = package_common_1nv_smoothstep01_((_e4.x + (0.12f * sin(((_e4.y * 3.1415927f) + t)))));
    let _e33 = package_common_1nv_smoothstep01_((_e4.y + (0.12f * cos(((_e4.x * 3.1415927f) - (t * 0.8f))))));
    let _e36 = u.uColorA;
    let _e40 = u.uColorB;
    let top = mix(_e36.xyz, _e40.xyz, _e21);
    let _e45 = u.uColorC;
    let _e49 = u.uColorD;
    let bot = mix(_e45.xyz, _e49.xyz, _e21);
    let _e53 = package_common_2nv_rgba_opaque(mix(top, bot, _e33));
    return _e53;
}
"#;

const WGSL_AURORA_GLOW: &str = r#"struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uPrimary: vec4<f32>,
    uSecondary: vec4<f32>,
    uBackground: vec4<f32>,
    uIntensity: f32,
}

@group(0) @binding(0)
var<uniform> u: Uniforms;

fn package_common_1nv_uv(pos_1: vec4<f32>, res: vec2<f32>) -> vec2<f32> {
    return (pos_1.xy / max(res, vec2(1f)));
}

fn package_common_2nv_rgba_opaque(rgb: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(rgb, vec3(0f), vec3(1f)), 1f);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let _e3 = u.iResolution;
    let _e4 = package_common_1nv_uv(pos, _e3);
    let _e7 = u.iTime;
    let _e10 = u.uSpeed;
    let t = (_e7 * _e10);
    let wave1_ = ((0.35f + (0.16f * sin(((_e4.x * 4.2f) + (t * 0.9f))))) + (0.08f * cos(((_e4.x * 7.5f) - (t * 0.6f)))));
    let wave2_ = ((0.62f + (0.14f * cos(((_e4.x * 3.4f) - (t * 0.7f))))) + (0.07f * sin(((_e4.x * 6.3f) + (t * 1.1f)))));
    let d1_ = (_e4.y - wave1_);
    let d2_ = (_e4.y - wave2_);
    let band1_ = exp(((-18f * d1_) * d1_));
    let band2_ = exp(((-14f * d2_) * d2_));
    let _e68 = u.uIntensity;
    let inten = clamp(_e68, 0f, 2f);
    let _e74 = u.uBackground;
    let _e78 = u.uPrimary;
    let _e83 = u.uSecondary;
    let rgb_1 = (_e74.xyz + (((_e78.xyz * band1_) + (_e83.xyz * band2_)) * inten));
    let _e89 = package_common_2nv_rgba_opaque(rgb_1);
    return _e89;
}
"#;

const WGSL_RIPPLE_WAVE: &str = r#"struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uColorA: vec4<f32>,
    uColorB: vec4<f32>,
    uCenter: vec2<f32>,
    uFrequency: f32,
    uAmplitude: f32,
}

@group(0) @binding(0)
var<uniform> u: Uniforms;

fn package_common_1nv_uv(pos_1: vec4<f32>, res: vec2<f32>) -> vec2<f32> {
    return (pos_1.xy / max(res, vec2(1f)));
}

fn package_common_2nv_rgba_opaque(rgb: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(rgb, vec3(0f), vec3(1f)), 1f);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let _e3 = u.iResolution;
    let _e4 = package_common_1nv_uv(pos, _e3);
    let _e7 = u.uCenter;
    let delta = (_e4 - _e7);
    let dist = sqrt(((delta.x * delta.x) + (delta.y * delta.y)));
    let _e19 = u.uFrequency;
    let _e23 = u.iTime;
    let _e26 = u.uSpeed;
    let wave = (0.5f + (0.5f * sin(((dist * _e19) - (_e23 * _e26)))));
    let atten = exp((-(dist) * 2.5f));
    let _e41 = u.uAmplitude;
    let k = clamp((((wave * atten) * _e41) + ((1f - atten) * 0.25f)), 0f, 1f);
    let _e53 = u.uColorA;
    let _e57 = u.uColorB;
    let _e60 = package_common_2nv_rgba_opaque(mix(_e53.xyz, _e57.xyz, k));
    return _e60;
}
"#;

const WGSL_NOISE_GRAIN: &str = r#"struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uAmount: f32,
    uTint: vec4<f32>,
    uBackground: vec4<f32>,
    uScale: f32,
}

@group(0) @binding(0)
var<uniform> u: Uniforms;

fn package_common_1nv_uv(pos_1: vec4<f32>, res: vec2<f32>) -> vec2<f32> {
    return (pos_1.xy / max(res, vec2(1f)));
}

fn package_common_2nv_rgba_opaque(rgb: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(rgb, vec3(0f), vec3(1f)), 1f);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let _e3 = u.iResolution;
    let _e4 = package_common_1nv_uv(pos, _e3);
    let _e7 = u.uScale;
    let sc = max(_e7, 1f);
    let gx = floor((_e4.x * sc));
    let gy = floor((_e4.y * sc));
    let _e23 = u.iTime;
    let grain = (0.5f + ((0.5f * sin((((gx * 12.9898f) + (gy * 78.233f)) + (_e23 * 1.7f)))) * cos(((gx * 37.719f) - (gy * 19.137f)))));
    let _e41 = u.uAmount;
    let k = clamp((grain * clamp(_e41, 0f, 1f)), 0f, 1f);
    let _e51 = u.uBackground;
    let _e55 = u.uTint;
    let _e58 = package_common_2nv_rgba_opaque(mix(_e51.xyz, _e55.xyz, k));
    return _e58;
}
"#;

const WGSL_CHROMATIC_GLASS: &str = r#"struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uSpeed: f32,
    uTint: vec4<f32>,
    uDispersion: f32,
    uIntensity: f32,
}

@group(0) @binding(0)
var<uniform> u: Uniforms;

fn package_common_1nv_uv(pos_1: vec4<f32>, res: vec2<f32>) -> vec2<f32> {
    return (pos_1.xy / max(res, vec2(1f)));
}

fn package_common_2nv_rgba_opaque(rgb: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(rgb, vec3(0f), vec3(1f)), 1f);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let _e3 = u.iResolution;
    let _e4 = package_common_1nv_uv(pos, _e3);
    let _e7 = u.iTime;
    let _e10 = u.uSpeed;
    let t = (_e7 * _e10);
    let phase = ((((_e4.x * 0.7f) + (_e4.y * 0.5f)) * 6.2831855f) + t);
    let _e24 = u.uDispersion;
    let disp = (_e24 * 3.1415927f);
    let irid = vec3<f32>((0.5f + (0.5f * sin(phase))), (0.5f + (0.5f * sin((phase + disp)))), (0.5f + (0.5f * sin((phase + (disp * 2f))))));
    let edge = (1f - (4f * min(min(_e4.x, (1f - _e4.x)), min(_e4.y, (1f - _e4.y)))));
    let sheen = ((clamp(edge, 0f, 1f) * 0.35f) + (0.65f * (0.5f + (0.5f * cos((((_e4.x - _e4.y) * 4.5f) - (t * 0.6f)))))));
    let _e85 = u.uIntensity;
    let k = clamp(_e85, 0f, 1f);
    let _e91 = u.uTint;
    let rgb_1 = (mix(_e91.xyz, irid, (k * 0.55f)) + vec3(((sheen * k) * 0.22f)));
    let _e101 = package_common_2nv_rgba_opaque(rgb_1);
    return _e101;
}
"#;
