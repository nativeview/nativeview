//! Multi-target shader lowering for built-in [`ShaderPreset`]s (SkSL, GLSL ES 3.00, WGSL, MSL).

mod glsl;
mod msl;
mod sksl;
mod wgsl;

pub use glsl::WEBGL2_FULLSCREEN_VERT;
pub use wgsl::{
    MAX_WGSL_PRESET_UNIFORM_BYTES, pack_preset_wgsl_uniforms, preset_wgsl_uniform_size,
};

use crate::presets::ShaderPreset;
use crate::source::ShaderLanguage;

/// Lowers a built-in [`ShaderPreset`] into static target source for `lang` with zero allocations.
///
/// Returns `None` for [`ShaderPreset::Custom`].
#[inline]
pub const fn lower_preset(preset: ShaderPreset, lang: ShaderLanguage) -> Option<&'static str> {
    if !preset.is_builtin() {
        return None;
    }
    match lang {
        ShaderLanguage::Sksl => sksl::lower(preset),
        ShaderLanguage::GlslEs300 => glsl::lower(preset),
        ShaderLanguage::Wgsl => wgsl::lower(preset),
        ShaderLanguage::Msl => msl::lower(preset),
        ShaderLanguage::Hlsl | ShaderLanguage::Spirv => None,
    }
}
