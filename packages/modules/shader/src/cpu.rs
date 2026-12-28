//! Deterministic zero-allocation CPU reference evaluator for built-in [`ShaderPreset`]s.
//!
//! Matches the exact formulas of the lowered SkSL, GLSL ES 3.00, WGSL, and MSL shaders so
//! headless golden tests and Canvas2D fallback rendering produce deterministic pixels.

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

#[inline]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn to_u8(v: f32) -> u8 {
    let clamped = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (clamped * 255.0 + 0.5) as u8
}

#[inline]
fn rgb_or(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    def: ColorRgba,
) -> [f32; 3] {
    let c = resolve_vec4(overrides, uniforms, hash, name).unwrap_or_else(|| color_to_f32(def));
    [c[0], c[1], c[2]]
}

#[inline]
fn float_or(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    def: f32,
) -> f32 {
    resolve_f32(overrides, uniforms, hash, name).unwrap_or(def)
}

#[inline]
fn vec2_or(
    overrides: &[NvParamOverride],
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    name: &str,
    def: [f32; 2],
) -> [f32; 2] {
    resolve_vec2(overrides, uniforms, hash, name).unwrap_or(def)
}

#[derive(Clone, Copy)]
enum ResolvedPresetParams {
    Custom,
    MeshGradient {
        ca: [f32; 3],
        cb: [f32; 3],
        cc: [f32; 3],
        cd: [f32; 3],
        speed: f32,
    },
    AuroraGlow {
        primary: [f32; 3],
        secondary: [f32; 3],
        bg: [f32; 3],
        intensity: f32,
        speed: f32,
    },
    RippleWave {
        ca: [f32; 3],
        cb: [f32; 3],
        center: [f32; 2],
        freq: f32,
        amp: f32,
        speed: f32,
    },
    NoiseGrain {
        tint: [f32; 3],
        bg: [f32; 3],
        amount: f32,
        scale: f32,
    },
    ChromaticGlass {
        tint: [f32; 3],
        dispersion: f32,
        intensity: f32,
        speed: f32,
    },
}

#[inline]
fn resolve_preset_params(
    preset: ShaderPreset,
    uniforms: Option<ShaderUniformsView<'_>>,
    overrides: &[NvParamOverride],
) -> ResolvedPresetParams {
    match preset {
        ShaderPreset::Custom => ResolvedPresetParams::Custom,
        ShaderPreset::MeshGradient => ResolvedPresetParams::MeshGradient {
            ca: rgb_or(overrides, uniforms, U_COLOR_A, "uColorA", DEFAULT_MESH_A),
            cb: rgb_or(overrides, uniforms, U_COLOR_B, "uColorB", DEFAULT_MESH_B),
            cc: rgb_or(overrides, uniforms, U_COLOR_C, "uColorC", DEFAULT_MESH_C),
            cd: rgb_or(overrides, uniforms, U_COLOR_D, "uColorD", DEFAULT_MESH_D),
            speed: float_or(overrides, uniforms, U_SPEED, "uSpeed", 1.0),
        },
        ShaderPreset::AuroraGlow => ResolvedPresetParams::AuroraGlow {
            primary: rgb_or(
                overrides,
                uniforms,
                U_PRIMARY,
                "uPrimary",
                DEFAULT_AURORA_PRIMARY,
            ),
            secondary: rgb_or(
                overrides,
                uniforms,
                U_SECONDARY,
                "uSecondary",
                DEFAULT_AURORA_SECONDARY,
            ),
            bg: rgb_or(
                overrides,
                uniforms,
                U_BACKGROUND,
                "uBackground",
                DEFAULT_AURORA_BG,
            ),
            intensity: float_or(overrides, uniforms, U_INTENSITY, "uIntensity", 0.85)
                .clamp(0.0, 2.0),
            speed: float_or(overrides, uniforms, U_SPEED, "uSpeed", 1.0),
        },
        ShaderPreset::RippleWave => ResolvedPresetParams::RippleWave {
            ca: rgb_or(overrides, uniforms, U_COLOR_A, "uColorA", DEFAULT_RIPPLE_A),
            cb: rgb_or(overrides, uniforms, U_COLOR_B, "uColorB", DEFAULT_RIPPLE_B),
            center: vec2_or(overrides, uniforms, U_CENTER, "uCenter", [0.5, 0.5]),
            freq: float_or(overrides, uniforms, U_FREQUENCY, "uFrequency", 18.0),
            amp: float_or(overrides, uniforms, U_AMPLITUDE, "uAmplitude", 0.65),
            speed: float_or(overrides, uniforms, U_SPEED, "uSpeed", 2.5),
        },
        ShaderPreset::NoiseGrain => ResolvedPresetParams::NoiseGrain {
            tint: rgb_or(overrides, uniforms, U_TINT, "uTint", DEFAULT_NOISE_TINT),
            bg: rgb_or(
                overrides,
                uniforms,
                U_BACKGROUND,
                "uBackground",
                DEFAULT_NOISE_BG,
            ),
            amount: float_or(overrides, uniforms, U_AMOUNT, "uAmount", 0.28).clamp(0.0, 1.0),
            scale: float_or(overrides, uniforms, U_SCALE, "uScale", 64.0).max(1.0),
        },
        ShaderPreset::ChromaticGlass => ResolvedPresetParams::ChromaticGlass {
            tint: rgb_or(overrides, uniforms, U_TINT, "uTint", DEFAULT_GLASS_TINT),
            dispersion: float_or(overrides, uniforms, U_DISPERSION, "uDispersion", 0.25),
            intensity: float_or(overrides, uniforms, U_INTENSITY, "uIntensity", 0.75)
                .clamp(0.0, 1.0),
            speed: float_or(overrides, uniforms, U_SPEED, "uSpeed", 1.0),
        },
    }
}

#[inline]
fn eval_resolved_preset(params: &ResolvedPresetParams, u: f32, v: f32, time: f32) -> [u8; 4] {
    let rgb = match *params {
        ResolvedPresetParams::Custom => return [15, 23, 42, 255],
        ResolvedPresetParams::MeshGradient {
            ca,
            cb,
            cc,
            cd,
            speed,
        } => {
            let t = time * speed;
            let wx = (u + 0.12 * (v * core::f32::consts::PI + t).sin()).clamp(0.0, 1.0);
            let wy = (v + 0.12 * (u * core::f32::consts::PI - t * 0.8).cos()).clamp(0.0, 1.0);
            let sx = wx * wx * (3.0 - 2.0 * wx);
            let sy = wy * wy * (3.0 - 2.0 * wy);
            let top = mix3(ca, cb, sx);
            let bot = mix3(cc, cd, sx);
            mix3(top, bot, sy)
        }
        ResolvedPresetParams::AuroraGlow {
            primary,
            secondary,
            bg,
            intensity,
            speed,
        } => {
            let t = time * speed;
            let wave1 =
                0.35 + 0.16 * (u * 4.2 + t * 0.9).sin() + 0.08 * (u * 7.5 - t * 0.6).cos();
            let wave2 =
                0.62 + 0.14 * (u * 3.4 - t * 0.7).cos() + 0.07 * (u * 6.3 + t * 1.1).sin();
            let d1 = v - wave1;
            let d2 = v - wave2;
            let band1 = (-18.0 * d1 * d1).exp();
            let band2 = (-14.0 * d2 * d2).exp();
            [
                bg[0] + (primary[0] * band1 + secondary[0] * band2) * intensity,
                bg[1] + (primary[1] * band1 + secondary[1] * band2) * intensity,
                bg[2] + (primary[2] * band1 + secondary[2] * band2) * intensity,
            ]
        }
        ResolvedPresetParams::RippleWave {
            ca,
            cb,
            center,
            freq,
            amp,
            speed,
        } => {
            let dx = u - center[0];
            let dy = v - center[1];
            let dist = (dx * dx + dy * dy).sqrt();
            let wave = 0.5 + 0.5 * (dist * freq - time * speed).sin();
            let atten = (-dist * 2.5).exp();
            let k = (wave * atten * amp + (1.0 - atten) * 0.25).clamp(0.0, 1.0);
            mix3(ca, cb, k)
        }
        ResolvedPresetParams::NoiseGrain {
            tint,
            bg,
            amount,
            scale,
        } => {
            let gx = (u * scale).floor();
            let gy = (v * scale).floor();
            let grain = 0.5
                + 0.5
                    * (gx * 12.9898 + gy * 78.233 + time * 1.7).sin()
                    * (gx * 37.719 - gy * 19.137).cos();
            let k = (grain * amount).clamp(0.0, 1.0);
            mix3(bg, tint, k)
        }
        ResolvedPresetParams::ChromaticGlass {
            tint,
            dispersion,
            intensity,
            speed,
        } => {
            let t = time * speed;
            let phase = (u * 0.7 + v * 0.5) * core::f32::consts::TAU + t;
            let disp = dispersion * core::f32::consts::PI;
            let irid = [
                0.5 + 0.5 * phase.sin(),
                0.5 + 0.5 * (phase + disp).sin(),
                0.5 + 0.5 * (phase + disp * 2.0).sin(),
            ];
            let edge = 1.0 - 4.0 * u.min(1.0 - u).min(v.min(1.0 - v));
            let sheen =
                edge.clamp(0.0, 1.0) * 0.35 + 0.65 * (0.5 + 0.5 * ((u - v) * 4.5 - t * 0.6).cos());
            let base = mix3(tint, irid, intensity * 0.55);
            let add = sheen * intensity * 0.22;
            [base[0] + add, base[1] + add, base[2] + add]
        }
    };

    [to_u8(rgb[0]), to_u8(rgb[1]), to_u8(rgb[2]), 255]
}

/// Evaluates a built-in [`ShaderPreset`] at normalized coordinates `(u, v)` (`(0, 0)` top-left,
/// `(1, 1)` bottom-right) and `time_s`, consulting sorted per-node `overrides` before `uniforms`.
///
/// Performs **zero heap allocations** (`CountingAlloc == 0`). For [`ShaderPreset::Custom`], returns
/// an opaque dark slate fallback `[15, 23, 42, 255]`.
pub fn eval_preset_rgba_with_overrides(
    preset: ShaderPreset,
    u: f32,
    v: f32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    overrides: &[NvParamOverride],
) -> [u8; 4] {
    let params = resolve_preset_params(preset, uniforms, overrides);
    eval_resolved_preset(&params, sanitize_f32(u), sanitize_f32(v), sanitize_f32(time_s))
}

/// Evaluates a built-in [`ShaderPreset`] at normalized coordinates `(u, v)` (`(0, 0)` top-left,
/// `(1, 1)` bottom-right) and `time_s`, returning premultiplied-equivalent 8-bit `[r, g, b, a]`.
///
/// Performs **zero heap allocations** (`CountingAlloc == 0`). For [`ShaderPreset::Custom`], returns
/// an opaque dark slate fallback `[15, 23, 42, 255]`.
pub fn eval_preset_rgba(
    preset: ShaderPreset,
    u: f32,
    v: f32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
) -> [u8; 4] {
    eval_preset_rgba_with_overrides(preset, u, v, time_s, uniforms, &[])
}

/// Evaluates `preset` into a caller-supplied tightly packed RGBA8 buffer (`width * height * 4`
/// bytes), consulting sorted per-node `overrides` before `uniforms` once per frame. Performs zero
/// heap allocations.
///
/// Returns `false` if `width == 0`, `height == 0`, or `out.len() < width * height * 4`.
pub fn render_preset_rgba_buffer_with_overrides(
    preset: ShaderPreset,
    width: u32,
    height: u32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    overrides: &[NvParamOverride],
    out: &mut [u8],
) -> bool {
    let Some(pixel_count) = (width as usize).checked_mul(height as usize) else {
        return false;
    };
    let Some(byte_len) = pixel_count.checked_mul(4) else {
        return false;
    };
    if width == 0 || height == 0 || out.len() < byte_len {
        return false;
    }
    let params = resolve_preset_params(preset, uniforms, overrides);
    let time = sanitize_f32(time_s);
    let inv_w = 1.0 / (width as f32);
    let inv_h = 1.0 / (height as f32);
    let mut offset = 0usize;
    for y in 0..height {
        let v = (y as f32 + 0.5) * inv_h;
        for x in 0..width {
            let u = (x as f32 + 0.5) * inv_w;
            let rgba = eval_resolved_preset(&params, u, v, time);
            out[offset..offset + 4].copy_from_slice(&rgba);
            offset += 4;
        }
    }
    true
}

/// Evaluates `preset` into a caller-supplied tightly packed RGBA8 buffer (`width * height * 4`
/// bytes) using pixel centers `((x + 0.5) / width, (y + 0.5) / height)` matching GPU/Skia
/// rasterization. Performs zero heap allocations.
///
/// Returns `false` if `width == 0`, `height == 0`, or `out.len() < width * height * 4`.
pub fn render_preset_rgba_buffer(
    preset: ShaderPreset,
    width: u32,
    height: u32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    out: &mut [u8],
) -> bool {
    render_preset_rgba_buffer_with_overrides(preset, width, height, time_s, uniforms, &[], out)
}
