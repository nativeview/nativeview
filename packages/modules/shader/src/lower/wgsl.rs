//! WGSL (WebGPU / wgpu) lowering and single-sourced std140/WGSL uniform block packing for
//! built-in presets.

use nativeview_abi::ColorRgba;

use crate::presets::{
    DEFAULT_AURORA_BG, DEFAULT_AURORA_PRIMARY, DEFAULT_AURORA_SECONDARY, DEFAULT_GLASS_TINT,
    DEFAULT_MESH_A, DEFAULT_MESH_B, DEFAULT_MESH_C, DEFAULT_MESH_D, DEFAULT_NOISE_BG,
    DEFAULT_NOISE_TINT, DEFAULT_RIPPLE_A, DEFAULT_RIPPLE_B, ShaderPreset, U_AMPLITUDE, U_AMOUNT,
    U_BACKGROUND, U_CENTER, U_COLOR_A, U_COLOR_B, U_COLOR_C, U_COLOR_D, U_DISPERSION, U_FREQUENCY,
    U_INTENSITY, U_PRIMARY, U_SCALE, U_SECONDARY, U_SPEED, U_TINT,
};
use crate::uniforms::{ShaderUniformsView, UniformNameHash, color_to_f32, sanitize_f32};

/// Maximum std140/WGSL uniform buffer byte size across all built-in [`ShaderPreset`]s.
pub const MAX_WGSL_PRESET_UNIFORM_BYTES: usize = 80;

/// Returns the exact 16-byte-aligned WGSL / std140 uniform buffer size in bytes for a built-in
/// [`ShaderPreset`], or `None` for [`ShaderPreset::Custom`].
#[inline]
pub const fn preset_wgsl_uniform_size(preset: ShaderPreset) -> Option<usize> {
    match preset {
        ShaderPreset::Custom => None,
        ShaderPreset::MeshGradient => Some(80),
        ShaderPreset::AuroraGlow => Some(80),
        ShaderPreset::RippleWave => Some(64),
        ShaderPreset::NoiseGrain => Some(64),
        ShaderPreset::ChromaticGlass => Some(48),
    }
}

#[inline]
fn write_f32(out: &mut [u8], offset: usize, v: f32) {
    out[offset..offset + 4].copy_from_slice(&sanitize_f32(v).to_le_bytes());
}

#[inline]
fn write_vec2(out: &mut [u8], offset: usize, v: [f32; 2]) {
    write_f32(out, offset, v[0]);
    write_f32(out, offset + 4, v[1]);
}

#[inline]
fn write_vec4(out: &mut [u8], offset: usize, v: [f32; 4]) {
    write_f32(out, offset, v[0]);
    write_f32(out, offset + 4, v[1]);
    write_f32(out, offset + 8, v[2]);
    write_f32(out, offset + 12, v[3]);
}

#[inline]
fn resolve_rgba(
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    default: ColorRgba,
) -> [f32; 4] {
    let def = color_to_f32(default);
    uniforms
        .and_then(|u| u.get_by_hash_and_name(hash, name))
        .and_then(|v| v.as_rgba_f32())
        .unwrap_or(def)
}

#[inline]
fn resolve_float(
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    default: f32,
) -> f32 {
    uniforms
        .and_then(|u| u.get_by_hash_and_name(hash, name))
        .and_then(|v| v.as_float())
        .unwrap_or(default)
}

#[inline]
fn resolve_vec2(
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    default: [f32; 2],
) -> [f32; 2] {
    uniforms
        .and_then(|u| u.get_by_hash_and_name(hash, name))
        .and_then(|v| v.as_vec2())
        .unwrap_or(default)
}

/// Packs `iResolution`, `iTime`, and preset uniforms (with defaults and explicit 16-byte-aligned
/// tail padding) into `out` matching the exact WGSL `struct Uniforms` layout emitted by
/// [`crate::lower_preset`] for [`crate::ShaderLanguage::Wgsl`].
///
/// Performs **zero heap allocations**. Returns the byte count written, or `None` for
/// [`ShaderPreset::Custom`] or when `out.len()` is smaller than [`preset_wgsl_uniform_size`].
pub fn pack_preset_wgsl_uniforms(
    preset: ShaderPreset,
    width: f32,
    height: f32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    out: &mut [u8],
) -> Option<usize> {
    let size = preset_wgsl_uniform_size(preset)?;
    if out.len() < size {
        return None;
    }
    out[..size].fill(0);
    write_vec2(out, 0, [width, height]);
    write_f32(out, 8, time_s);

    match preset {
        ShaderPreset::Custom => return None,
        ShaderPreset::MeshGradient => {
            write_f32(out, 12, resolve_float(uniforms, U_SPEED, "uSpeed", 1.0));
            write_vec4(out, 16, resolve_rgba(uniforms, U_COLOR_A, "uColorA", DEFAULT_MESH_A));
            write_vec4(out, 32, resolve_rgba(uniforms, U_COLOR_B, "uColorB", DEFAULT_MESH_B));
            write_vec4(out, 48, resolve_rgba(uniforms, U_COLOR_C, "uColorC", DEFAULT_MESH_C));
            write_vec4(out, 64, resolve_rgba(uniforms, U_COLOR_D, "uColorD", DEFAULT_MESH_D));
        }
        ShaderPreset::AuroraGlow => {
            write_f32(out, 12, resolve_float(uniforms, U_SPEED, "uSpeed", 1.0));
            write_vec4(out, 16, resolve_rgba(uniforms, U_PRIMARY, "uPrimary", DEFAULT_AURORA_PRIMARY));
            write_vec4(out, 32, resolve_rgba(uniforms, U_SECONDARY, "uSecondary", DEFAULT_AURORA_SECONDARY));
            write_vec4(out, 48, resolve_rgba(uniforms, U_BACKGROUND, "uBackground", DEFAULT_AURORA_BG));
            write_f32(out, 64, resolve_float(uniforms, U_INTENSITY, "uIntensity", 0.85));
            // Offsets 68..80 are zero-initialized explicit `_pad0.._pad2`.
        }
        ShaderPreset::RippleWave => {
            write_f32(out, 12, resolve_float(uniforms, U_SPEED, "uSpeed", 2.5));
            write_vec4(out, 16, resolve_rgba(uniforms, U_COLOR_A, "uColorA", DEFAULT_RIPPLE_A));
            write_vec4(out, 32, resolve_rgba(uniforms, U_COLOR_B, "uColorB", DEFAULT_RIPPLE_B));
            write_vec2(out, 48, resolve_vec2(uniforms, U_CENTER, "uCenter", [0.5, 0.5]));
            write_f32(out, 56, resolve_float(uniforms, U_FREQUENCY, "uFrequency", 18.0));
            write_f32(out, 60, resolve_float(uniforms, U_AMPLITUDE, "uAmplitude", 0.65));
        }
        ShaderPreset::NoiseGrain => {
            write_f32(out, 12, resolve_float(uniforms, U_AMOUNT, "uAmount", 0.28));
            write_vec4(out, 16, resolve_rgba(uniforms, U_TINT, "uTint", DEFAULT_NOISE_TINT));
            write_vec4(out, 32, resolve_rgba(uniforms, U_BACKGROUND, "uBackground", DEFAULT_NOISE_BG));
            write_f32(out, 48, resolve_float(uniforms, U_SCALE, "uScale", 64.0));
            // Offsets 52..64 are zero-initialized explicit `_pad0.._pad2`.
        }
        ShaderPreset::ChromaticGlass => {
            write_f32(out, 12, resolve_float(uniforms, U_SPEED, "uSpeed", 1.0));
            write_vec4(out, 16, resolve_rgba(uniforms, U_TINT, "uTint", DEFAULT_GLASS_TINT));
            write_f32(out, 32, resolve_float(uniforms, U_DISPERSION, "uDispersion", 0.25));
            write_f32(out, 36, resolve_float(uniforms, U_INTENSITY, "uIntensity", 0.75));
            // Offsets 40..48 are zero-initialized explicit `_pad0.._pad1`.
        }
    }
    Some(size)
}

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
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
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
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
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
    _pad0: f32,
    _pad1: f32,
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
