//! Compile-time 6-target WESL shader bindings and typed uniform builders for the 6 procedural
//! tactile hardware controls (`analog_clock`, `knurled_knob`, `mixer_fader`, `thermostat_dial`,
//! `mechanical_toggle`, and `pill_switch`).

use core::f32::consts::{FRAC_PI_2, FRAC_PI_4};

use nativeview_shader::{ColorRgba, ShaderUniformValue, ShaderUniforms, ShaderView};
use nativeview_shader_macros::include_shader;

/// Default warm vermilion-orange hardware indicator accent (`#F1411B`).
pub const TACTILE_ACCENT_DEFAULT: ColorRgba = ColorRgba::rgb(241, 65, 27);

/// Default key studio light direction in world XY (upper-left softbox).
pub const TACTILE_LIGHT_DIR_DEFAULT: [f32; 2] = [-0.48, 0.68];

/// Default rotary knob start angle (`3π/4` = 7:30 bottom-left, screen clockwise from 3 o'clock).
pub const TACTILE_KNOB_START_ANGLE_RAD: f32 = 3.0 * FRAC_PI_4;

/// Default rotary knob sweep angle (`3π/2` = 270° clockwise sweep to 4:30 bottom-right).
pub const TACTILE_KNOB_SWEEP_ANGLE_RAD: f32 = 3.0 * FRAC_PI_2;

include_shader! {
    /// Procedural brushed-steel analog hardware clock compiled across all 6 GPU targets.
    pub struct AnalogClockShader;
    path = "shaders/tactile/analog_clock.wesl";
    root = "shaders/tactile";
    targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
}

include_shader! {
    /// Procedural 3D knurled aluminum rotary knob compiled across all 6 GPU targets.
    pub struct KnurledKnobShader;
    path = "shaders/tactile/knurled_knob.wesl";
    root = "shaders/tactile";
    targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
}

include_shader! {
    /// Procedural studio mixer fader with concave aluminum saddle compiled across all 6 GPU targets.
    pub struct MixerFaderShader;
    path = "shaders/tactile/mixer_fader.wesl";
    root = "shaders/tactile";
    targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
}

include_shader! {
    /// Procedural knurled titanium OLED thermostat dial compiled across all 6 GPU targets.
    pub struct ThermostatDialShader;
    path = "shaders/tactile/thermostat_dial.wesl";
    root = "shaders/tactile";
    targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
}

include_shader! {
    /// Procedural 3D mechanical aerospace bat-handle toggle compiled across all 6 GPU targets.
    pub struct MechanicalToggleShader;
    path = "shaders/tactile/mechanical_toggle.wesl";
    root = "shaders/tactile";
    targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
}

include_shader! {
    /// Procedural matte ceramic pill switch with brushed metal puck compiled across all 6 GPU targets.
    pub struct PillSwitchShader;
    path = "shaders/tactile/pill_switch.wesl";
    root = "shaders/tactile";
    targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
}

/// Shared studio lighting, tilt, polarity, and interaction state passed to every tactile control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TactileStudioParams {
    /// Camera elevation tilt (`0.0` = top-down flat, `1.0` = ~34° angled 3D studio view).
    pub tilt: f32,
    /// Studio key light XY vector (default upper-left `[-0.48, 0.68]`).
    pub light_dir: [f32; 2],
    /// Studio polarity (`0.0` = light studio, `1.0` = dark studio).
    pub dark: f32,
    /// Accent color for glowing orange indicators, active bars, and LEDs.
    pub accent: ColorRgba,
    /// Tactile press depression (`0.0..=1.0`).
    pub press: f32,
    /// Hover highlight lift (`0.0..=1.0`).
    pub hover: f32,
}

impl Default for TactileStudioParams {
    #[inline]
    fn default() -> Self {
        Self {
            tilt: 0.0,
            light_dir: TACTILE_LIGHT_DIR_DEFAULT,
            dark: 0.0,
            accent: TACTILE_ACCENT_DEFAULT,
            press: 0.0,
            hover: 0.0,
        }
    }
}

impl TactileStudioParams {
    /// Writes shared studio uniforms into a [`ShaderUniforms`] container.
    pub fn apply_uniforms(self, u: &mut ShaderUniforms) {
        u.set("uAccent", ShaderUniformValue::Color(self.accent));
        u.set("uLightDir", ShaderUniformValue::Vec2(self.light_dir));
        u.set("uTilt", ShaderUniformValue::Float(self.tilt));
        u.set("uDark", ShaderUniformValue::Float(self.dark));
        u.set("uPress", ShaderUniformValue::Float(self.press));
        u.set("uHover", ShaderUniformValue::Float(self.hover));
    }
}

/// Uniform state for [`AnalogClockShader`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalogClockParams {
    /// Shared studio parameters.
    pub studio: TactileStudioParams,
    /// Continuous hours (`0.0..12.0`).
    pub hours: f32,
    /// Continuous minutes (`0.0..60.0`).
    pub minutes: f32,
    /// Continuous seconds (`0.0..60.0`).
    pub seconds: f32,
}

impl AnalogClockParams {
    /// Packs typed uniforms for direct rendering or testing.
    #[must_use]
    pub fn uniforms(self) -> ShaderUniforms {
        let mut u = ShaderUniforms::new();
        self.studio.apply_uniforms(&mut u);
        u.set("uHours", ShaderUniformValue::Float(self.hours));
        u.set("uMinutes", ShaderUniformValue::Float(self.minutes));
        u.set("uSeconds", ShaderUniformValue::Float(self.seconds));
        u
    }

    /// Builds a [`ShaderView`] configured with these parameters.
    #[must_use]
    pub fn into_view(self) -> ShaderView {
        AnalogClockShader::view()
            .u_accent_color(self.studio.accent)
            .u_light_dir(self.studio.light_dir)
            .u_tilt(self.studio.tilt)
            .u_dark(self.studio.dark)
            .u_press(self.studio.press)
            .u_hover(self.studio.hover)
            .u_hours(self.hours)
            .u_minutes(self.minutes)
            .u_seconds(self.seconds)
            .clip_to_bounds(false)
            .into_view()
    }
}

/// Uniform state for [`KnurledKnobShader`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KnurledKnobParams {
    /// Shared studio parameters.
    pub studio: TactileStudioParams,
    /// Indicator angle in screen radians (`0` = 3 o'clock, increasing clockwise).
    pub angle_rad: f32,
    /// Normalized active sweep (`0.0..=1.0`).
    pub value: f32,
    /// Sweep start angle in radians.
    pub start_angle_rad: f32,
    /// Total clockwise sweep in radians.
    pub sweep_angle_rad: f32,
    /// Number of outer radial scale ticks.
    pub ticks: f32,
}

impl KnurledKnobParams {
    /// Constructs parameters from a normalized value `0.0..=1.0` using the default 270° arc.
    #[must_use]
    pub fn from_ratio(studio: TactileStudioParams, value: f32) -> Self {
        let v = value.clamp(0.0, 1.0);
        Self {
            studio,
            angle_rad: TACTILE_KNOB_START_ANGLE_RAD + v * TACTILE_KNOB_SWEEP_ANGLE_RAD,
            value: v,
            start_angle_rad: TACTILE_KNOB_START_ANGLE_RAD,
            sweep_angle_rad: TACTILE_KNOB_SWEEP_ANGLE_RAD,
            ticks: 31.0,
        }
    }

    /// Packs typed uniforms for direct rendering or testing.
    #[must_use]
    pub fn uniforms(self) -> ShaderUniforms {
        let mut u = ShaderUniforms::new();
        self.studio.apply_uniforms(&mut u);
        u.set("uAngle", ShaderUniformValue::Float(self.angle_rad));
        u.set("uValue", ShaderUniformValue::Float(self.value));
        u.set("uStartAngle", ShaderUniformValue::Float(self.start_angle_rad));
        u.set("uSweepAngle", ShaderUniformValue::Float(self.sweep_angle_rad));
        u.set("uTicks", ShaderUniformValue::Float(self.ticks));
        u
    }

    /// Builds a [`ShaderView`] configured with these parameters.
    #[must_use]
    pub fn into_view(self) -> ShaderView {
        KnurledKnobShader::view()
            .u_accent_color(self.studio.accent)
            .u_light_dir(self.studio.light_dir)
            .u_tilt(self.studio.tilt)
            .u_dark(self.studio.dark)
            .u_press(self.studio.press)
            .u_hover(self.studio.hover)
            .u_angle(self.angle_rad)
            .u_value(self.value)
            .u_start_angle(self.start_angle_rad)
            .u_sweep_angle(self.sweep_angle_rad)
            .u_ticks(self.ticks)
            .clip_to_bounds(false)
            .into_view()
    }
}

/// Uniform state for [`MixerFaderShader`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MixerFaderParams {
    /// Shared studio parameters.
    pub studio: TactileStudioParams,
    /// Normalized bottom-to-top level (`0.0..=1.0`).
    pub value: f32,
}

impl MixerFaderParams {
    /// Packs typed uniforms for direct rendering or testing.
    #[must_use]
    pub fn uniforms(self) -> ShaderUniforms {
        let mut u = ShaderUniforms::new();
        self.studio.apply_uniforms(&mut u);
        u.set("uValue", ShaderUniformValue::Float(self.value));
        u
    }

    /// Builds a [`ShaderView`] configured with these parameters.
    #[must_use]
    pub fn into_view(self) -> ShaderView {
        MixerFaderShader::view()
            .u_accent_color(self.studio.accent)
            .u_light_dir(self.studio.light_dir)
            .u_tilt(self.studio.tilt)
            .u_dark(self.studio.dark)
            .u_press(self.studio.press)
            .u_hover(self.studio.hover)
            .u_value(self.value)
            .clip_to_bounds(false)
            .into_view()
    }
}

/// Uniform state for [`ThermostatDialShader`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermostatDialParams {
    /// Shared studio parameters.
    pub studio: TactileStudioParams,
    /// Outer barrel & bezel notch angle in screen radians.
    pub angle_rad: f32,
    /// Normalized active OLED arc (`0.0..=1.0`).
    pub value: f32,
}

impl ThermostatDialParams {
    /// Constructs parameters from a normalized value `0.0..=1.0` along the 270° OLED arc.
    #[must_use]
    pub fn from_ratio(studio: TactileStudioParams, value: f32) -> Self {
        let v = value.clamp(0.0, 1.0);
        Self {
            studio,
            angle_rad: TACTILE_KNOB_START_ANGLE_RAD + v * TACTILE_KNOB_SWEEP_ANGLE_RAD,
            value: v,
        }
    }

    /// Packs typed uniforms for direct rendering or testing.
    #[must_use]
    pub fn uniforms(self) -> ShaderUniforms {
        let mut u = ShaderUniforms::new();
        self.studio.apply_uniforms(&mut u);
        u.set("uAngle", ShaderUniformValue::Float(self.angle_rad));
        u.set("uValue", ShaderUniformValue::Float(self.value));
        u
    }

    /// Builds a [`ShaderView`] configured with these parameters.
    #[must_use]
    pub fn into_view(self) -> ShaderView {
        ThermostatDialShader::view()
            .u_accent_color(self.studio.accent)
            .u_light_dir(self.studio.light_dir)
            .u_tilt(self.studio.tilt)
            .u_dark(self.studio.dark)
            .u_press(self.studio.press)
            .u_hover(self.studio.hover)
            .u_angle(self.angle_rad)
            .u_value(self.value)
            .clip_to_bounds(false)
            .into_view()
    }
}

/// Uniform state for [`MechanicalToggleShader`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MechanicalToggleParams {
    /// Shared studio parameters.
    pub studio: TactileStudioParams,
    /// Lever progress (`0.0` = OFF left .. `1.0` = ON right, supports subtle spring overshoot).
    pub progress: f32,
}

impl MechanicalToggleParams {
    /// Packs typed uniforms for direct rendering or testing.
    #[must_use]
    pub fn uniforms(self) -> ShaderUniforms {
        let mut u = ShaderUniforms::new();
        self.studio.apply_uniforms(&mut u);
        u.set("uProgress", ShaderUniformValue::Float(self.progress));
        u
    }

    /// Builds a [`ShaderView`] configured with these parameters.
    #[must_use]
    pub fn into_view(self) -> ShaderView {
        MechanicalToggleShader::view()
            .u_accent_color(self.studio.accent)
            .u_light_dir(self.studio.light_dir)
            .u_tilt(self.studio.tilt)
            .u_dark(self.studio.dark)
            .u_press(self.studio.press)
            .u_hover(self.studio.hover)
            .u_progress(self.progress)
            .clip_to_bounds(false)
            .into_view()
    }
}

/// Uniform state for [`PillSwitchShader`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillSwitchParams {
    /// Shared studio parameters.
    pub studio: TactileStudioParams,
    /// Puck slide progress (`0.0` = OFF left .. `1.0` = ON right, supports subtle spring overshoot).
    pub progress: f32,
}

impl PillSwitchParams {
    /// Packs typed uniforms for direct rendering or testing.
    #[must_use]
    pub fn uniforms(self) -> ShaderUniforms {
        let mut u = ShaderUniforms::new();
        self.studio.apply_uniforms(&mut u);
        u.set("uProgress", ShaderUniformValue::Float(self.progress));
        u
    }

    /// Builds a [`ShaderView`] configured with these parameters.
    #[must_use]
    pub fn into_view(self) -> ShaderView {
        PillSwitchShader::view()
            .u_accent_color(self.studio.accent)
            .u_light_dir(self.studio.light_dir)
            .u_tilt(self.studio.tilt)
            .u_dark(self.studio.dark)
            .u_press(self.studio.press)
            .u_hover(self.studio.hover)
            .u_progress(self.progress)
            .clip_to_bounds(false)
            .into_view()
    }
}
