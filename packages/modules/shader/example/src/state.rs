//! Pure state, palettes, uniform construction, and custom multi-target shader source for the
//! Shader Showcase example.

use nativeview_shader::{
    ColorRgba, ShaderPreset, ShaderSource, ShaderUniformValue, ShaderUniforms, ShaderView,
};
use nativeview_shader_macros::include_shader;

include_shader! {
    /// Single-source multi-file WESL prism shader compiled at build time into all 6 GPU targets
    /// (SkSL, GLSL ES 3.00, WGSL, MSL, HLSL SM 5.0, SPIR-V) with typed uniform builder methods.
    pub struct WeslPrismShader;
    path = "shaders/prism.wesl";
    root = "shaders";
    features = [vivid = true];
}

/// Logical width of the showcase shader viewport.
pub const SHADER_WIDTH: f32 = 440.0;
/// Logical height of the showcase shader viewport.
pub const SHADER_HEIGHT: f32 = 260.0;

/// Selectable shader modes in the showcase (all 5 built-in presets + custom multi-target sources).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderMode {
    MeshGradient,
    AuroraGlow,
    RippleWave,
    NoiseGrain,
    ChromaticGlass,
    CustomPlasma,
    WeslPrism,
}

impl ShaderMode {
    /// All 7 showcase modes in display order.
    pub const ALL: [Self; 7] = [
        Self::MeshGradient,
        Self::AuroraGlow,
        Self::RippleWave,
        Self::NoiseGrain,
        Self::ChromaticGlass,
        Self::CustomPlasma,
        Self::WeslPrism,
    ];

    /// Short button label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::MeshGradient => "Mesh",
            Self::AuroraGlow => "Aurora",
            Self::RippleWave => "Ripple",
            Self::NoiseGrain => "Grain",
            Self::ChromaticGlass => "Glass",
            Self::CustomPlasma => "Custom",
            Self::WeslPrism => "WESL 6x",
        }
    }

    /// Stable `test_id` for the mode selector button.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::MeshGradient => "mode-mesh",
            Self::AuroraGlow => "mode-aurora",
            Self::RippleWave => "mode-ripple",
            Self::NoiseGrain => "mode-grain",
            Self::ChromaticGlass => "mode-glass",
            Self::CustomPlasma => "mode-custom",
            Self::WeslPrism => "mode-wesl",
        }
    }

    /// Corresponding [`ShaderPreset`] discriminant.
    #[must_use]
    pub const fn preset(self) -> ShaderPreset {
        match self {
            Self::MeshGradient => ShaderPreset::MeshGradient,
            Self::AuroraGlow => ShaderPreset::AuroraGlow,
            Self::RippleWave => ShaderPreset::RippleWave,
            Self::NoiseGrain => ShaderPreset::NoiseGrain,
            Self::ChromaticGlass => ShaderPreset::ChromaticGlass,
            Self::CustomPlasma | Self::WeslPrism => ShaderPreset::Custom,
        }
    }
}

/// Curated 4-color palettes bound to shader uniforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderPalette {
    Oceanic,
    Sunset,
    Emerald,
}

impl ShaderPalette {
    /// Advances cyclically to the next palette.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Oceanic => Self::Sunset,
            Self::Sunset => Self::Emerald,
            Self::Emerald => Self::Oceanic,
        }
    }

    /// Human-readable palette label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Oceanic => "Oceanic",
            Self::Sunset => "Sunset",
            Self::Emerald => "Emerald",
        }
    }

    /// Four-corner palette colors `(a, b, c, d)` + dark backdrop.
    #[must_use]
    pub const fn colors(self) -> (ColorRgba, ColorRgba, ColorRgba, ColorRgba, ColorRgba) {
        match self {
            Self::Oceanic => (
                ColorRgba::rgb(14, 165, 233),
                ColorRgba::rgb(99, 102, 241),
                ColorRgba::rgb(236, 72, 153),
                ColorRgba::rgb(15, 23, 42),
                ColorRgba::rgb(11, 17, 32),
            ),
            Self::Sunset => (
                ColorRgba::rgb(249, 115, 22),
                ColorRgba::rgb(239, 68, 68),
                ColorRgba::rgb(168, 85, 247),
                ColorRgba::rgb(30, 27, 75),
                ColorRgba::rgb(24, 15, 34),
            ),
            Self::Emerald => (
                ColorRgba::rgb(16, 185, 129),
                ColorRgba::rgb(6, 182, 212),
                ColorRgba::rgb(132, 204, 22),
                ColorRgba::rgb(6, 78, 59),
                ColorRgba::rgb(5, 26, 22),
            ),
        }
    }
}

/// Complete reactive parameter snapshot for the shader showcase.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShaderShowcaseParams {
    pub mode: ShaderMode,
    pub palette: ShaderPalette,
    pub time_s: f32,
    pub animate: bool,
    pub paused: bool,
    pub clip_to_bounds: bool,
    pub continuous_squircle: bool,
    pub intensity: f32,
}

impl Default for ShaderShowcaseParams {
    fn default() -> Self {
        Self {
            mode: ShaderMode::MeshGradient,
            palette: ShaderPalette::Oceanic,
            time_s: 0.75,
            animate: false,
            paused: false,
            clip_to_bounds: true,
            continuous_squircle: true,
            intensity: 1.0,
        }
    }
}

const CUSTOM_PLASMA_SKSL: &str = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float4 uColorA;
uniform float4 uColorB;
uniform float uIntensity;
half4 main(float2 fragCoord) {
    float2 uv = fragCoord / max(iResolution, float2(1.0));
    float wave = 0.5 + 0.5 * sin(uv.x * 8.0 + iTime * 2.0) * cos(uv.y * 6.0 - iTime * 1.5);
    float mixFactor = clamp(wave * uIntensity, 0.0, 1.0);
    float3 rgb = mix(uColorA.rgb, uColorB.rgb, mixFactor);
    return half4(half3(rgb), 1.0);
}
"#;

const CUSTOM_PLASMA_GLSL: &str = r#"#version 300 es
precision highp float;
uniform vec2 iResolution;
uniform float iTime;
uniform vec4 uColorA;
uniform vec4 uColorB;
uniform float uIntensity;
out vec4 fragColor;
void main() {
    vec2 uv = gl_FragCoord.xy / max(iResolution, vec2(1.0));
    float wave = 0.5 + 0.5 * sin(uv.x * 8.0 + iTime * 2.0) * cos(uv.y * 6.0 - iTime * 1.5);
    float mixFactor = clamp(wave * uIntensity, 0.0, 1.0);
    vec3 rgb = mix(uColorA.rgb, uColorB.rgb, mixFactor);
    fragColor = vec4(rgb, 1.0);
}
"#;

const CUSTOM_PLASMA_WGSL: &str = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uIntensity: f32,
    uColorA: vec4<f32>,
    uColorB: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
@fragment
fn main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let wave = 0.5 + 0.5 * sin(uv.x * 8.0 + u.iTime * 2.0) * cos(uv.y * 6.0 - u.iTime * 1.5);
    let mixFactor = clamp(wave * u.uIntensity, 0.0, 1.0);
    let rgb = mix(u.uColorA.rgb, u.uColorB.rgb, mixFactor);
    return vec4<f32>(rgb, 1.0);
}
"#;

const CUSTOM_PLASMA_MSL: &str = r#"
#include <metal_stdlib>
using namespace metal;
struct Uniforms {
    float2 iResolution;
    float iTime;
    float uIntensity;
    float4 uColorA;
    float4 uColorB;
};
fragment float4 nv_fragment(float4 pos [[position]], constant Uniforms& u [[buffer(0)]]) {
    float2 uv = pos.xy / max(u.iResolution, float2(1.0));
    float wave = 0.5 + 0.5 * sin(uv.x * 8.0 + u.iTime * 2.0) * cos(uv.y * 6.0 - u.iTime * 1.5);
    float mixFactor = clamp(wave * u.uIntensity, 0.0, 1.0);
    float3 rgb = mix(u.uColorA.rgb, u.uColorB.rgb, mixFactor);
    return float4(rgb, 1.0);
}
"#;

/// Builds the validated custom multi-target [`ShaderSource`] (SkSL + GLSL ES 3.00 + WGSL + MSL).
#[must_use]
pub fn build_custom_shader_source() -> ShaderSource {
    ShaderSource::new()
        .with_sksl(CUSTOM_PLASMA_SKSL)
        .with_glsl_es300(CUSTOM_PLASMA_GLSL)
        .with_wgsl(CUSTOM_PLASMA_WGSL)
        .with_msl(CUSTOM_PLASMA_MSL)
}

/// Builds the typed [`ShaderUniforms`] for `params`.
#[must_use]
pub fn build_uniforms(params: ShaderShowcaseParams) -> ShaderUniforms {
    let (a, b, c, d, bg) = params.palette.colors();
    let mut u = ShaderUniforms::new();
    match params.mode {
        ShaderMode::MeshGradient => {
            u.set("uColorA", ShaderUniformValue::Color(a));
            u.set("uColorB", ShaderUniformValue::Color(b));
            u.set("uColorC", ShaderUniformValue::Color(c));
            u.set("uColorD", ShaderUniformValue::Color(d));
            u.set("uSpeed", ShaderUniformValue::Float(1.0));
        }
        ShaderMode::AuroraGlow => {
            u.set("uPrimary", ShaderUniformValue::Color(a));
            u.set("uSecondary", ShaderUniformValue::Color(c));
            u.set("uBackground", ShaderUniformValue::Color(bg));
            u.set("uIntensity", ShaderUniformValue::Float(params.intensity));
            u.set("uSpeed", ShaderUniformValue::Float(1.1));
        }
        ShaderMode::RippleWave => {
            u.set("uColorA", ShaderUniformValue::Color(a));
            u.set("uColorB", ShaderUniformValue::Color(d));
            u.set("uAmplitude", ShaderUniformValue::Float(0.28 * params.intensity));
            u.set("uFrequency", ShaderUniformValue::Float(18.0));
            u.set("uSpeed", ShaderUniformValue::Float(2.4));
        }
        ShaderMode::NoiseGrain => {
            u.set("uTint", ShaderUniformValue::Color(b));
            u.set("uBackground", ShaderUniformValue::Color(bg));
            u.set("uAmount", ShaderUniformValue::Float(0.26 * params.intensity));
            u.set("uScale", ShaderUniformValue::Float(4.0));
        }
        ShaderMode::ChromaticGlass => {
            u.set("uTint", ShaderUniformValue::Color(a));
            u.set("uDispersion", ShaderUniformValue::Float(0.03 * params.intensity));
            u.set("uIntensity", ShaderUniformValue::Float(params.intensity));
            u.set("uSpeed", ShaderUniformValue::Float(1.0));
        }
        ShaderMode::CustomPlasma => {
            u.set("uColorA", ShaderUniformValue::Color(a));
            u.set("uColorB", ShaderUniformValue::Color(c));
            u.set("uIntensity", ShaderUniformValue::Float(params.intensity));
        }
        ShaderMode::WeslPrism => {
            u.set("uColorA", ShaderUniformValue::Color(a));
            u.set("uColorB", ShaderUniformValue::Color(b));
            u.set("uAccent", ShaderUniformValue::Color(c));
            u.set("uIntensity", ShaderUniformValue::Float(params.intensity));
        }
    }
    u
}

/// Builds the complete [`ShaderView`] for `params`.
#[must_use]
pub fn build_shader_view(params: ShaderShowcaseParams) -> ShaderView {
    if params.mode == ShaderMode::WeslPrism {
        let (a, b, c, _, _) = params.palette.colors();
        return WeslPrismShader::view()
            .u_color_a_color(a)
            .u_color_b_color(b)
            .u_accent_color(c)
            .u_intensity(params.intensity)
            .time_s(params.time_s)
            .animate(params.animate)
            .paused(params.paused)
            .clip_to_bounds(params.clip_to_bounds)
            .into_view();
    }
    let base = match params.mode {
        ShaderMode::CustomPlasma => ShaderView::custom(build_custom_shader_source()),
        other => ShaderView::preset(other.preset()),
    };
    base.uniforms(build_uniforms(params))
        .time_s(params.time_s)
        .animate(params.animate)
        .paused(params.paused)
        .clip_to_bounds(params.clip_to_bounds)
}

/// Opt-in live runtime WGSL -> 6-target [`ShaderSource`] compiler helper (enabled via the
/// `runtime-compiler` Cargo feature for playground / live-editing demos).
#[cfg(feature = "runtime-compiler")]
pub fn compile_live_wgsl_source(wgsl: &str) -> Result<ShaderSource, String> {
    let compiled = nativeview_shader_compiler::compile_wgsl(
        wgsl,
        &nativeview_shader_compiler::CompileOptions::default(),
    )
    .map_err(|err| err.to_string())?;
    Ok(compiled.source)
}
