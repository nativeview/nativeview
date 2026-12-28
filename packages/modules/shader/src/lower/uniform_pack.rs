//! Shared fullscreen vertex shader and std140/WGSL uniform buffer packing for built-in
//! [`ShaderPreset`]s.

use nativeview_abi::{ColorRgba, NvParamOverride};

use crate::param_overrides::{resolve_f32, resolve_vec2, resolve_vec4};
use crate::presets::{
    DEFAULT_AURORA_BG, DEFAULT_AURORA_PRIMARY, DEFAULT_AURORA_SECONDARY, DEFAULT_GLASS_TINT,
    DEFAULT_MESH_A, DEFAULT_MESH_B, DEFAULT_MESH_C, DEFAULT_MESH_D, DEFAULT_NOISE_BG,
    DEFAULT_NOISE_TINT, DEFAULT_RIPPLE_A, DEFAULT_RIPPLE_B, ShaderPreset, U_AMPLITUDE, U_AMOUNT,
    U_BACKGROUND, U_CENTER, U_COLOR_A, U_COLOR_B, U_COLOR_C, U_COLOR_D, U_DISPERSION, U_FREQUENCY,
    U_INTENSITY, U_PRIMARY, U_SCALE, U_SECONDARY, U_SPEED, U_TINT,
};
use crate::uniforms::{ShaderUniformsView, UniformNameHash, color_to_f32, sanitize_f32};

/// Shared fullscreen-triangle GLSL ES 3.00 vertex shader used by WebGL2 fragment effects.
pub const WEBGL2_FULLSCREEN_VERT: &str = r#"#version 300 es
precision highp float;
void main() {
    vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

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
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    default: ColorRgba,
) -> [f32; 4] {
    resolve_vec4(overrides, uniforms, hash, name).unwrap_or_else(|| color_to_f32(default))
}

#[inline]
fn resolve_float(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    default: f32,
) -> f32 {
    resolve_f32(overrides, uniforms, hash, name).unwrap_or(default)
}

#[inline]
fn resolve_v2(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    default: [f32; 2],
) -> [f32; 2] {
    resolve_vec2(overrides, uniforms, hash, name).unwrap_or(default)
}

/// Packs `iResolution`, `iTime`, and preset uniforms (consulting sorted per-node `overrides`
/// before `uniforms`, then preset defaults) into `out` matching the exact WGSL `struct Uniforms`
/// layout emitted by [`crate::lower_preset`] for [`crate::ShaderLanguage::Wgsl`].
///
/// Performs **zero heap allocations**. Returns the byte count written, or `None` for
/// [`ShaderPreset::Custom`] or when `out.len()` is smaller than [`preset_wgsl_uniform_size`].
pub fn pack_preset_wgsl_uniforms_with_overrides(
    preset: ShaderPreset,
    width: f32,
    height: f32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    overrides: &[NvParamOverride],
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
            write_f32(
                out,
                12,
                resolve_float(overrides, uniforms, U_SPEED, "uSpeed", 1.0),
            );
            write_vec4(
                out,
                16,
                resolve_rgba(overrides, uniforms, U_COLOR_A, "uColorA", DEFAULT_MESH_A),
            );
            write_vec4(
                out,
                32,
                resolve_rgba(overrides, uniforms, U_COLOR_B, "uColorB", DEFAULT_MESH_B),
            );
            write_vec4(
                out,
                48,
                resolve_rgba(overrides, uniforms, U_COLOR_C, "uColorC", DEFAULT_MESH_C),
            );
            write_vec4(
                out,
                64,
                resolve_rgba(overrides, uniforms, U_COLOR_D, "uColorD", DEFAULT_MESH_D),
            );
        }
        ShaderPreset::AuroraGlow => {
            write_f32(
                out,
                12,
                resolve_float(overrides, uniforms, U_SPEED, "uSpeed", 1.0),
            );
            write_vec4(
                out,
                16,
                resolve_rgba(
                    overrides,
                    uniforms,
                    U_PRIMARY,
                    "uPrimary",
                    DEFAULT_AURORA_PRIMARY,
                ),
            );
            write_vec4(
                out,
                32,
                resolve_rgba(
                    overrides,
                    uniforms,
                    U_SECONDARY,
                    "uSecondary",
                    DEFAULT_AURORA_SECONDARY,
                ),
            );
            write_vec4(
                out,
                48,
                resolve_rgba(
                    overrides,
                    uniforms,
                    U_BACKGROUND,
                    "uBackground",
                    DEFAULT_AURORA_BG,
                ),
            );
            write_f32(
                out,
                64,
                resolve_float(overrides, uniforms, U_INTENSITY, "uIntensity", 0.85),
            );
            // Offsets 68..80 are zero-initialized std140 tail padding.
        }
        ShaderPreset::RippleWave => {
            write_f32(
                out,
                12,
                resolve_float(overrides, uniforms, U_SPEED, "uSpeed", 2.5),
            );
            write_vec4(
                out,
                16,
                resolve_rgba(overrides, uniforms, U_COLOR_A, "uColorA", DEFAULT_RIPPLE_A),
            );
            write_vec4(
                out,
                32,
                resolve_rgba(overrides, uniforms, U_COLOR_B, "uColorB", DEFAULT_RIPPLE_B),
            );
            write_vec2(
                out,
                48,
                resolve_v2(overrides, uniforms, U_CENTER, "uCenter", [0.5, 0.5]),
            );
            write_f32(
                out,
                56,
                resolve_float(overrides, uniforms, U_FREQUENCY, "uFrequency", 18.0),
            );
            write_f32(
                out,
                60,
                resolve_float(overrides, uniforms, U_AMPLITUDE, "uAmplitude", 0.65),
            );
        }
        ShaderPreset::NoiseGrain => {
            write_f32(
                out,
                12,
                resolve_float(overrides, uniforms, U_AMOUNT, "uAmount", 0.28),
            );
            write_vec4(
                out,
                16,
                resolve_rgba(overrides, uniforms, U_TINT, "uTint", DEFAULT_NOISE_TINT),
            );
            write_vec4(
                out,
                32,
                resolve_rgba(
                    overrides,
                    uniforms,
                    U_BACKGROUND,
                    "uBackground",
                    DEFAULT_NOISE_BG,
                ),
            );
            write_f32(
                out,
                48,
                resolve_float(overrides, uniforms, U_SCALE, "uScale", 64.0),
            );
            // Offsets 52..64 are zero-initialized std140 tail padding.
        }
        ShaderPreset::ChromaticGlass => {
            write_f32(
                out,
                12,
                resolve_float(overrides, uniforms, U_SPEED, "uSpeed", 1.0),
            );
            write_vec4(
                out,
                16,
                resolve_rgba(overrides, uniforms, U_TINT, "uTint", DEFAULT_GLASS_TINT),
            );
            write_f32(
                out,
                32,
                resolve_float(overrides, uniforms, U_DISPERSION, "uDispersion", 0.25),
            );
            write_f32(
                out,
                36,
                resolve_float(overrides, uniforms, U_INTENSITY, "uIntensity", 0.75),
            );
            // Offsets 40..48 are zero-initialized std140 tail padding.
        }
    }
    Some(size)
}

/// Packs `iResolution`, `iTime`, and preset uniforms (with defaults and 16-byte-aligned std140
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
    pack_preset_wgsl_uniforms_with_overrides(preset, width, height, time_s, uniforms, &[], out)
}
