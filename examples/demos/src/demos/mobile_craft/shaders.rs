//! Compile-time 6-target WESL shader binding and typed uniform builder for the mobile-craft
//! electric-blue curved-ripple hero card (`ripple_card.wesl`).

use nativeview_shader::{ShaderUniformValue, ShaderUniforms, ShaderView};
use nativeview_shader_macros::include_shader;

include_shader! {
    /// Procedural electric-blue curved-ripple hero card shader compiled across all 6 GPU targets.
    pub struct RippleCardShader;
    path = "shaders/mobile_craft/ripple_card.wesl";
    root = "shaders/mobile_craft";
    targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
}

/// Default normalized pointer anchor (upper-right resting highlight when hovered without coords).
pub const RIPPLE_POINTER_DEFAULT: [f32; 2] = [0.68, 0.32];

/// Typed uniform and playback state for [`RippleCardShader`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RippleCardParams {
    /// Additive contour phase offset in seconds (`0.0` in steady state while native GPU `iTime`
    /// drives zero-allocation continuous drift).
    pub time_s: f32,
    /// Polarity cross-fade (`0.0` = vibrant electric-blue light card, `1.0` = deep cobalt/sapphire
    /// dark card).
    pub dark: f32,
    /// Pointer hover bloom intensity (`0.0..=1.0`).
    pub hover: f32,
    /// Active press luminance/depth feedback (`0.0..=1.0`).
    pub press: f32,
    /// Normalized pointer position within the card bounds (`[0.0..=1.0, 0.0..=1.0]`).
    pub pointer: [f32; 2],
    /// Enables continuous native GPU `iTime` playback (`false` under `ReducedMotion`).
    pub animate: bool,
    /// Pauses native GPU `iTime` in place without snapping back to `0.0` when `ReducedMotion`
    /// toggles on.
    pub paused: bool,
}

impl Default for RippleCardParams {
    #[inline]
    fn default() -> Self {
        Self {
            time_s: 0.0,
            dark: 0.0,
            hover: 0.0,
            press: 0.0,
            pointer: RIPPLE_POINTER_DEFAULT,
            animate: true,
            paused: false,
        }
    }
}

impl RippleCardParams {
    /// Constructs deterministic light/dark hero card parameters with zero hover or press bloom.
    #[inline]
    #[must_use]
    pub const fn new(time_s: f32, dark: f32) -> Self {
        Self {
            time_s,
            dark,
            hover: 0.0,
            press: 0.0,
            pointer: RIPPLE_POINTER_DEFAULT,
            animate: false,
            paused: false,
        }
    }

    /// Configures native GPU animation playback for the active `ReducedMotion` preference.
    #[inline]
    #[must_use]
    pub const fn reduced_motion(mut self, reduced: bool) -> Self {
        self.animate = !reduced;
        self.paused = reduced;
        self
    }

    /// Packs typed uniforms for direct rendering or shader verification tests.
    #[must_use]
    pub fn uniforms(self) -> ShaderUniforms {
        let mut u = ShaderUniforms::new();
        u.set("uPointer", ShaderUniformValue::Vec2(self.pointer));
        u.set("uTime", ShaderUniformValue::Float(self.time_s));
        u.set("uDark", ShaderUniformValue::Float(self.dark));
        u.set("uHover", ShaderUniformValue::Float(self.hover));
        u.set("uPress", ShaderUniformValue::Float(self.press));
        u
    }

    /// Builds a [`ShaderView`] clipped cleanly to the card's rounded bounds.
    #[must_use]
    pub fn into_view(self) -> ShaderView {
        RippleCardShader::view()
            .u_pointer(self.pointer)
            .u_time(self.time_s)
            .u_dark(self.dark)
            .u_hover(self.hover)
            .u_press(self.press)
            .animate(self.animate)
            .paused(self.paused)
            .clip_to_bounds(true)
            .into_view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ripple_card_shader_emits_all_six_targets() {
        assert!(
            RippleCardShader::SKSL.is_some_and(|s| !s.is_empty()),
            "missing SkSL target"
        );
        assert!(
            RippleCardShader::GLSL_ES300.is_some_and(|s| !s.is_empty()),
            "missing GLSL ES 3.00 target"
        );
        assert!(
            RippleCardShader::WGSL.is_some_and(|s| !s.is_empty()),
            "missing WGSL target"
        );
        assert!(
            RippleCardShader::MSL.is_some_and(|s| !s.is_empty()),
            "missing MSL target"
        );
        assert!(
            RippleCardShader::HLSL.is_some_and(|s| !s.is_empty()),
            "missing HLSL target"
        );
        assert!(
            RippleCardShader::SPIRV.is_some_and(|w| !w.is_empty()),
            "missing SPIR-V target"
        );
        const { assert!(RippleCardShader::STD140_SIZE_BYTES >= 32); }
    }

    #[test]
    fn ripple_card_params_pack_uniforms_and_respect_reduced_motion_flags() {
        let params = RippleCardParams {
            time_s: 1.5,
            dark: 1.0,
            hover: 0.75,
            press: 0.25,
            pointer: [0.4, 0.6],
            animate: true,
            paused: false,
        };
        let uniforms = params.uniforms();
        assert_eq!(uniforms.len(), 5);
        let live_flags = params.reduced_motion(false).into_view().flags();
        assert!(live_flags.animate());
        assert!(!live_flags.paused());
        let reduced_flags = params.reduced_motion(true).into_view().flags();
        assert!(!reduced_flags.animate());
        assert!(reduced_flags.paused());
    }
}
