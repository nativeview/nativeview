//! Built-in portable fragment presets, shared default uniform specs, and CSS fallback formatting.

use core::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_store::WordEnum;

use crate::source::{ShaderLanguage, ShaderSource, ShaderSourceView};
use crate::uniforms::{ShaderUniformValue, ShaderUniformsView, UniformNameHash};

/// Built-in portable fragment shader preset or [`ShaderPreset::Custom`] user shader.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ShaderPreset {
    /// Custom multi-target shader provided through [`crate::Shader::source`].
    Custom = 0,
    /// Animated 4-corner smooth bilinear mesh gradient (`uColorA..D`, `uSpeed`).
    #[default]
    MeshGradient = 1,
    /// Flowing northern-lights ribbon waves (`uPrimary`, `uSecondary`, `uBackground`, `uIntensity`, `uSpeed`).
    AuroraGlow = 2,
    /// Concentric damped harmonic ripple (`uColorA`, `uColorB`, `uCenter`, `uFrequency`, `uAmplitude`, `uSpeed`).
    RippleWave = 3,
    /// Deterministic film-grain dithering texture (`uTint`, `uBackground`, `uAmount`, `uScale`).
    NoiseGrain = 4,
    /// Iridescent chromatic dispersion sheen (`uTint`, `uDispersion`, `uIntensity`, `uSpeed`).
    ChromaticGlass = 5,
}

impl ShaderPreset {
    /// All built-in (non-custom) shader presets in discriminant order.
    pub const BUILTINS: [Self; 5] = [
        Self::MeshGradient,
        Self::AuroraGlow,
        Self::RippleWave,
        Self::NoiseGrain,
        Self::ChromaticGlass,
    ];

    /// Stable kebab-case token for DOM `data-nv-shader-preset` attributes and diagnostics.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::MeshGradient => "mesh-gradient",
            Self::AuroraGlow => "aurora-glow",
            Self::RippleWave => "ripple-wave",
            Self::NoiseGrain => "noise-grain",
            Self::ChromaticGlass => "chromatic-glass",
        }
    }

    /// Returns `true` when this preset evaluates a built-in portable shader program.
    #[inline]
    pub const fn is_builtin(self) -> bool {
        !matches!(self, Self::Custom)
    }

    /// Returns the default uniform declarations for a built-in preset so Skia, WebGL2, and the
    /// CPU reference evaluator bind identical fallback values when optional uniforms are omitted.
    pub const fn default_uniforms(self) -> &'static [PresetUniformDefault] {
        match self {
            Self::Custom => &[],
            Self::MeshGradient => &MESH_GRADIENT_DEFAULTS,
            Self::AuroraGlow => &AURORA_GLOW_DEFAULTS,
            Self::RippleWave => &RIPPLE_WAVE_DEFAULTS,
            Self::NoiseGrain => &NOISE_GRAIN_DEFAULTS,
            Self::ChromaticGlass => &CHROMATIC_GLASS_DEFAULTS,
        }
    }

    /// Writes a deterministic zero-JS CSS `background` gradient fallback for SSR into `out`.
    pub fn write_css_fallback(
        self,
        uniforms: Option<ShaderUniformsView<'_>>,
        out: &mut String,
    ) {
        match self {
            Self::MeshGradient => {
                let a = resolve_color(uniforms, U_COLOR_A, DEFAULT_MESH_A);
                let b = resolve_color(uniforms, U_COLOR_B, DEFAULT_MESH_B);
                let c = resolve_color(uniforms, U_COLOR_C, DEFAULT_MESH_C);
                let d = resolve_color(uniforms, U_COLOR_D, DEFAULT_MESH_D);
                let _ = write!(
                    out,
                    "linear-gradient(135deg,rgb({},{},{}),rgb({},{},{}) 38%,rgb({},{},{}) 72%,rgb({},{},{}))",
                    a.r, a.g, a.b, b.r, b.g, b.b, c.r, c.g, c.b, d.r, d.g, d.b
                );
            }
            Self::AuroraGlow => {
                let bg = resolve_color(uniforms, U_BACKGROUND, DEFAULT_AURORA_BG);
                let p = resolve_color(uniforms, U_PRIMARY, DEFAULT_AURORA_PRIMARY);
                let s = resolve_color(uniforms, U_SECONDARY, DEFAULT_AURORA_SECONDARY);
                let _ = write!(
                    out,
                    "linear-gradient(160deg,rgb({},{},{}),rgb({},{},{}) 52%,rgb({},{},{}))",
                    bg.r, bg.g, bg.b, p.r, p.g, p.b, s.r, s.g, s.b
                );
            }
            Self::RippleWave => {
                let a = resolve_color(uniforms, U_COLOR_A, DEFAULT_RIPPLE_A);
                let b = resolve_color(uniforms, U_COLOR_B, DEFAULT_RIPPLE_B);
                let _ = write!(
                    out,
                    "radial-gradient(circle at 50% 50%,rgb({},{},{}),rgb({},{},{}))",
                    b.r, b.g, b.b, a.r, a.g, a.b
                );
            }
            Self::NoiseGrain => {
                let bg = resolve_color(uniforms, U_BACKGROUND, DEFAULT_NOISE_BG);
                let tint = resolve_color(uniforms, U_TINT, DEFAULT_NOISE_TINT);
                let _ = write!(
                    out,
                    "linear-gradient(180deg,rgb({},{},{}),rgb({},{},{}))",
                    bg.r, bg.g, bg.b, tint.r, tint.g, tint.b
                );
            }
            Self::ChromaticGlass => {
                let tint = resolve_color(uniforms, U_TINT, DEFAULT_GLASS_TINT);
                let _ = write!(
                    out,
                    "linear-gradient(125deg,rgba({},{},{},0.88),rgba(168,85,247,0.55) 50%,rgba(56,189,248,0.65))",
                    tint.r, tint.g, tint.b
                );
            }
            Self::Custom => {
                out.push_str("linear-gradient(135deg,#0f172a,#1e293b)");
            }
        }
    }
}

/// Precomputed `xxh64` hashes for built-in preset uniform names.
pub const U_COLOR_A: UniformNameHash = UniformNameHash::of("uColorA");
/// Precomputed `xxh64` hash for `"uColorB"`.
pub const U_COLOR_B: UniformNameHash = UniformNameHash::of("uColorB");
/// Precomputed `xxh64` hash for `"uColorC"`.
pub const U_COLOR_C: UniformNameHash = UniformNameHash::of("uColorC");
/// Precomputed `xxh64` hash for `"uColorD"`.
pub const U_COLOR_D: UniformNameHash = UniformNameHash::of("uColorD");
/// Precomputed `xxh64` hash for `"uPrimary"`.
pub const U_PRIMARY: UniformNameHash = UniformNameHash::of("uPrimary");
/// Precomputed `xxh64` hash for `"uSecondary"`.
pub const U_SECONDARY: UniformNameHash = UniformNameHash::of("uSecondary");
/// Precomputed `xxh64` hash for `"uBackground"`.
pub const U_BACKGROUND: UniformNameHash = UniformNameHash::of("uBackground");
/// Precomputed `xxh64` hash for `"uTint"`.
pub const U_TINT: UniformNameHash = UniformNameHash::of("uTint");
/// Precomputed `xxh64` hash for `"uCenter"`.
pub const U_CENTER: UniformNameHash = UniformNameHash::of("uCenter");
/// Precomputed `xxh64` hash for `"uSpeed"`.
pub const U_SPEED: UniformNameHash = UniformNameHash::of("uSpeed");
/// Precomputed `xxh64` hash for `"uIntensity"`.
pub const U_INTENSITY: UniformNameHash = UniformNameHash::of("uIntensity");
/// Precomputed `xxh64` hash for `"uFrequency"`.
pub const U_FREQUENCY: UniformNameHash = UniformNameHash::of("uFrequency");
/// Precomputed `xxh64` hash for `"uAmplitude"`.
pub const U_AMPLITUDE: UniformNameHash = UniformNameHash::of("uAmplitude");
/// Precomputed `xxh64` hash for `"uAmount"`.
pub const U_AMOUNT: UniformNameHash = UniformNameHash::of("uAmount");
/// Precomputed `xxh64` hash for `"uScale"`.
pub const U_SCALE: UniformNameHash = UniformNameHash::of("uScale");
/// Precomputed `xxh64` hash for `"uDispersion"`.
pub const U_DISPERSION: UniformNameHash = UniformNameHash::of("uDispersion");

pub(crate) const DEFAULT_MESH_A: ColorRgba = ColorRgba::rgb(37, 99, 235);
pub(crate) const DEFAULT_MESH_B: ColorRgba = ColorRgba::rgb(124, 58, 237);
pub(crate) const DEFAULT_MESH_C: ColorRgba = ColorRgba::rgb(14, 165, 233);
pub(crate) const DEFAULT_MESH_D: ColorRgba = ColorRgba::rgb(236, 72, 153);

pub(crate) const DEFAULT_AURORA_PRIMARY: ColorRgba = ColorRgba::rgb(34, 211, 238);
pub(crate) const DEFAULT_AURORA_SECONDARY: ColorRgba = ColorRgba::rgb(168, 85, 247);
pub(crate) const DEFAULT_AURORA_BG: ColorRgba = ColorRgba::rgb(9, 13, 28);

pub(crate) const DEFAULT_RIPPLE_A: ColorRgba = ColorRgba::rgb(15, 23, 42);
pub(crate) const DEFAULT_RIPPLE_B: ColorRgba = ColorRgba::rgb(56, 189, 248);

pub(crate) const DEFAULT_NOISE_TINT: ColorRgba = ColorRgba::rgb(226, 232, 240);
pub(crate) const DEFAULT_NOISE_BG: ColorRgba = ColorRgba::rgb(24, 24, 32);

pub(crate) const DEFAULT_GLASS_TINT: ColorRgba = ColorRgba::rgb(30, 41, 59);

/// Default uniform declaration shared by Skia, WebGL2, and the CPU reference evaluator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresetUniformDefault {
    /// Uniform identifier name.
    pub name: &'static str,
    /// Precomputed `xxh64(name, 0)` digest.
    pub hash: UniformNameHash,
    /// Default value bound when the caller omits this uniform.
    pub value: ShaderUniformValue,
}

const MESH_GRADIENT_DEFAULTS: [PresetUniformDefault; 5] = [
    PresetUniformDefault {
        name: "uColorA",
        hash: U_COLOR_A,
        value: ShaderUniformValue::Color(DEFAULT_MESH_A),
    },
    PresetUniformDefault {
        name: "uColorB",
        hash: U_COLOR_B,
        value: ShaderUniformValue::Color(DEFAULT_MESH_B),
    },
    PresetUniformDefault {
        name: "uColorC",
        hash: U_COLOR_C,
        value: ShaderUniformValue::Color(DEFAULT_MESH_C),
    },
    PresetUniformDefault {
        name: "uColorD",
        hash: U_COLOR_D,
        value: ShaderUniformValue::Color(DEFAULT_MESH_D),
    },
    PresetUniformDefault {
        name: "uSpeed",
        hash: U_SPEED,
        value: ShaderUniformValue::Float(1.0),
    },
];

const AURORA_GLOW_DEFAULTS: [PresetUniformDefault; 5] = [
    PresetUniformDefault {
        name: "uPrimary",
        hash: U_PRIMARY,
        value: ShaderUniformValue::Color(DEFAULT_AURORA_PRIMARY),
    },
    PresetUniformDefault {
        name: "uSecondary",
        hash: U_SECONDARY,
        value: ShaderUniformValue::Color(DEFAULT_AURORA_SECONDARY),
    },
    PresetUniformDefault {
        name: "uBackground",
        hash: U_BACKGROUND,
        value: ShaderUniformValue::Color(DEFAULT_AURORA_BG),
    },
    PresetUniformDefault {
        name: "uIntensity",
        hash: U_INTENSITY,
        value: ShaderUniformValue::Float(0.85),
    },
    PresetUniformDefault {
        name: "uSpeed",
        hash: U_SPEED,
        value: ShaderUniformValue::Float(1.0),
    },
];

const RIPPLE_WAVE_DEFAULTS: [PresetUniformDefault; 6] = [
    PresetUniformDefault {
        name: "uColorA",
        hash: U_COLOR_A,
        value: ShaderUniformValue::Color(DEFAULT_RIPPLE_A),
    },
    PresetUniformDefault {
        name: "uColorB",
        hash: U_COLOR_B,
        value: ShaderUniformValue::Color(DEFAULT_RIPPLE_B),
    },
    PresetUniformDefault {
        name: "uCenter",
        hash: U_CENTER,
        value: ShaderUniformValue::Vec2([0.5, 0.5]),
    },
    PresetUniformDefault {
        name: "uFrequency",
        hash: U_FREQUENCY,
        value: ShaderUniformValue::Float(18.0),
    },
    PresetUniformDefault {
        name: "uAmplitude",
        hash: U_AMPLITUDE,
        value: ShaderUniformValue::Float(0.65),
    },
    PresetUniformDefault {
        name: "uSpeed",
        hash: U_SPEED,
        value: ShaderUniformValue::Float(2.5),
    },
];

const NOISE_GRAIN_DEFAULTS: [PresetUniformDefault; 4] = [
    PresetUniformDefault {
        name: "uTint",
        hash: U_TINT,
        value: ShaderUniformValue::Color(DEFAULT_NOISE_TINT),
    },
    PresetUniformDefault {
        name: "uBackground",
        hash: U_BACKGROUND,
        value: ShaderUniformValue::Color(DEFAULT_NOISE_BG),
    },
    PresetUniformDefault {
        name: "uAmount",
        hash: U_AMOUNT,
        value: ShaderUniformValue::Float(0.28),
    },
    PresetUniformDefault {
        name: "uScale",
        hash: U_SCALE,
        value: ShaderUniformValue::Float(64.0),
    },
];

const CHROMATIC_GLASS_DEFAULTS: [PresetUniformDefault; 4] = [
    PresetUniformDefault {
        name: "uTint",
        hash: U_TINT,
        value: ShaderUniformValue::Color(DEFAULT_GLASS_TINT),
    },
    PresetUniformDefault {
        name: "uDispersion",
        hash: U_DISPERSION,
        value: ShaderUniformValue::Float(0.25),
    },
    PresetUniformDefault {
        name: "uIntensity",
        hash: U_INTENSITY,
        value: ShaderUniformValue::Float(0.75),
    },
    PresetUniformDefault {
        name: "uSpeed",
        hash: U_SPEED,
        value: ShaderUniformValue::Float(1.0),
    },
];

#[inline]
fn resolve_color(
    uniforms: Option<ShaderUniformsView<'_>>,
    hash: UniformNameHash,
    default: ColorRgba,
) -> ColorRgba {
    let Some(u) = uniforms else {
        return default;
    };
    match u.get_by_hash(hash) {
        Some(ShaderUniformValue::Color(c)) => c,
        Some(ShaderUniformValue::Vec4([r, g, b, a])) => ColorRgba::rgba(
            (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ),
        _ => default,
    }
}

/// High-level portable fragment shader program: either a built-in [`ShaderPreset`] lowered to
/// every target language or a custom [`ShaderSource`] bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortableShader {
    /// Built-in cross-platform preset compiled from single-source WESL to SkSL, GLSL ES 3.00,
    /// WGSL, MSL, HLSL, aligned SPIR-V, and the CPU reference evaluator.
    Preset(ShaderPreset),
    /// Custom multi-target shader source bundle.
    Custom(ShaderSource),
}

/// Alias for [`PortableShader`] representing a resolvable fragment shader program.
pub type ShaderProgram = PortableShader;

impl PortableShader {
    /// Constructs a portable shader from a built-in preset.
    #[inline]
    pub const fn preset(preset: ShaderPreset) -> Self {
        Self::Preset(preset)
    }

    /// Constructs a portable shader from custom target sources.
    #[inline]
    pub const fn custom(source: ShaderSource) -> Self {
        Self::Custom(source)
    }

    /// Resolves source code for `lang` from either a built-in preset or an attached custom
    /// [`ShaderSourceView`].
    #[inline]
    pub fn resolve_source<'a>(
        preset: ShaderPreset,
        custom: Option<ShaderSourceView<'a>>,
        lang: ShaderLanguage,
    ) -> Option<&'a str> {
        if preset.is_builtin() {
            crate::lower::lower_preset(preset, lang)
        } else {
            custom.and_then(|s| s.for_language(lang))
        }
    }

    /// Resolves aligned 32-bit `SPIR-V` words from either a built-in preset or an attached custom
    /// [`ShaderSourceView`].
    #[inline]
    pub fn resolve_spirv<'a>(
        preset: ShaderPreset,
        custom: Option<ShaderSourceView<'a>>,
    ) -> Option<&'a [u32]> {
        if preset.is_builtin() {
            crate::lower::lower_preset_spirv(preset)
        } else {
            custom.and_then(|s| s.spirv_words())
        }
    }
}
