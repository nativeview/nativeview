//! Multi-target shader lowering for built-in [`ShaderPreset`]s (`SkSL`, `GLSL ES 3.00`, `WGSL`,
//! `MSL`, `HLSL`, and aligned binary `SPIR-V`), compiled from single-source WESL shaders in
//! `packages/modules/shader/shaders/*.wesl`.

mod targets;
mod uniform_pack;

pub use uniform_pack::{
    MAX_WGSL_PRESET_UNIFORM_BYTES, WEBGL2_FULLSCREEN_VERT, pack_preset_wgsl_uniforms,
    pack_preset_wgsl_uniforms_with_overrides, preset_wgsl_uniform_size,
};

use crate::presets::ShaderPreset;
use crate::source::ShaderLanguage;

/// Lowers a built-in [`ShaderPreset`] into static target source for `lang` with zero allocations.
///
/// Returns `Some(...)` for all 5 text targets (`SkSL`, `GLSL ES 3.00`, `WGSL`, `MSL`, and `HLSL`)
/// across every built-in preset, and `None` for [`ShaderPreset::Custom`] or binary
/// [`ShaderLanguage::Spirv`] (use [`lower_preset_spirv`] for SPIR-V words).
#[inline]
pub const fn lower_preset(preset: ShaderPreset, lang: ShaderLanguage) -> Option<&'static str> {
    if !preset.is_builtin() {
        return None;
    }
    match lang {
        ShaderLanguage::Sksl => targets::sksl::lower(preset),
        ShaderLanguage::GlslEs300 => targets::glsl::lower(preset),
        ShaderLanguage::Wgsl => targets::wgsl::lower(preset),
        ShaderLanguage::Msl => targets::msl::lower(preset),
        ShaderLanguage::Hlsl => targets::hlsl::lower(preset),
        ShaderLanguage::Spirv => None,
    }
}

/// Lowers a built-in [`ShaderPreset`] into static aligned 32-bit `SPIR-V 1.3` words with zero
/// allocations.
///
/// Returns `None` for [`ShaderPreset::Custom`].
#[inline]
pub const fn lower_preset_spirv(preset: ShaderPreset) -> Option<&'static [u32]> {
    if !preset.is_builtin() {
        return None;
    }
    targets::spirv::lower(preset)
}
