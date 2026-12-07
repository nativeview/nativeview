//! Standalone portable fragment shader capability (`packages/modules/shader`).
//!
//! Pure-spec, `wasm32`-clean capability crate with zero Skia, Web, or OS dependencies:
//! - [`Shader`] (`nv.shader`): compact sparse `NvTable` for built-in or custom fragment effects.
//! - [`ShaderUniforms`] (`nv.res.shader_uniforms`): canonical `xxh64`-sorted, finite-sanitized
//!   typed uniform buffer with zero-allocation [`ShaderUniformsView`] iteration.
//! - [`ShaderSource`] (`nv.res.shader_source`): validated multi-target custom shader bundle
//!   (`SkSL`, `GLSL ES 3.00`, `WGSL`, `MSL`).
//! - [`ShaderPreset`] & [`lower_preset`]: single-source multi-target lowering plus deterministic
//!   zero-allocation CPU reference evaluation ([`eval_preset_rgba`], [`render_preset_rgba_buffer`]).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

mod cpu;
mod lower;
mod presets;
mod source;
mod uniforms;
#[cfg(feature = "view")]
pub mod view_ext;

pub use cpu::{eval_preset_rgba, render_preset_rgba_buffer};
pub use lower::{
    MAX_WGSL_PRESET_UNIFORM_BYTES, WEBGL2_FULLSCREEN_VERT, lower_preset, pack_preset_wgsl_uniforms,
    preset_wgsl_uniform_size,
};
pub use nativeview_abi::ColorRgba;
pub use presets::{
    PortableShader, PresetUniformDefault, ShaderPreset, ShaderProgram, U_AMPLITUDE, U_AMOUNT,
    U_BACKGROUND, U_CENTER, U_COLOR_A, U_COLOR_B, U_COLOR_C, U_COLOR_D, U_DISPERSION, U_FREQUENCY,
    U_INTENSITY, U_PRIMARY, U_SCALE, U_SECONDARY, U_SPEED, U_TINT,
};
pub use source::{
    MAX_SHADER_SOURCE_BYTES, ShaderLanguage, ShaderSource, ShaderSourceView, ShaderValidationError,
    validate_shader_text,
};
pub use uniforms::{
    MAX_SHADER_UNIFORMS, MAX_UNIFORM_NAME_BYTES, ShaderUniformEntry, ShaderUniformRef,
    ShaderUniformValue, ShaderUniforms, ShaderUniformsIter, ShaderUniformsView, UniformNameHash,
    color_to_f32, is_valid_uniform_name, sanitize_f32,
};
#[cfg(feature = "view")]
pub use view_ext::{NodeShaderExt, ShaderModifier, shader_modifier};

use nativeview_store::{NodeId, NvTable, Res, Transaction};

/// Flag bit requesting continuous animation (`iTime` advances each frame when not paused).
pub const SHADER_FLAG_ANIMATE: u32 = 1 << 0;
/// Flag bit clipping shader output to the node's bounds and `Visual::border_radius`.
pub const SHADER_FLAG_CLIP_TO_BOUNDS: u32 = 1 << 1;
/// Flag bit freezing `iTime` animation while preserving the last rendered timestamp.
pub const SHADER_FLAG_PAUSED: u32 = 1 << 2;
/// Default [`Shader::flags`] value: clipped to node bounds, static (`animate = false`).
pub const SHADER_DEFAULT_FLAGS: u32 = SHADER_FLAG_CLIP_TO_BOUNDS;

/// Typed bitflag wrapper over [`Shader::flags`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShaderFlags(pub u32);

impl Default for ShaderFlags {
    #[inline]
    fn default() -> Self {
        Self(SHADER_DEFAULT_FLAGS)
    }
}

impl ShaderFlags {
    /// Raw bitmask value stored in [`Shader::flags`].
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns `true` when animation is enabled.
    #[inline]
    pub const fn animate(self) -> bool {
        (self.0 & SHADER_FLAG_ANIMATE) != 0
    }

    /// Returns `true` when output is clipped to node bounds and border radius.
    #[inline]
    pub const fn clip_to_bounds(self) -> bool {
        (self.0 & SHADER_FLAG_CLIP_TO_BOUNDS) != 0
    }

    /// Returns `true` when animation is paused.
    #[inline]
    pub const fn paused(self) -> bool {
        (self.0 & SHADER_FLAG_PAUSED) != 0
    }

    /// Returns `true` when the shader should actively advance time (`animate && !paused`).
    #[inline]
    pub const fn is_running(self) -> bool {
        self.animate() && !self.paused()
    }

    /// Sets or clears [`SHADER_FLAG_ANIMATE`].
    #[inline]
    pub const fn with_animate(self, enabled: bool) -> Self {
        if enabled {
            Self(self.0 | SHADER_FLAG_ANIMATE)
        } else {
            Self(self.0 & !SHADER_FLAG_ANIMATE)
        }
    }

    /// Sets or clears [`SHADER_FLAG_CLIP_TO_BOUNDS`].
    #[inline]
    pub const fn with_clip_to_bounds(self, enabled: bool) -> Self {
        if enabled {
            Self(self.0 | SHADER_FLAG_CLIP_TO_BOUNDS)
        } else {
            Self(self.0 & !SHADER_FLAG_CLIP_TO_BOUNDS)
        }
    }

    /// Sets or clears [`SHADER_FLAG_PAUSED`].
    #[inline]
    pub const fn with_paused(self, enabled: bool) -> Self {
        if enabled {
            Self(self.0 | SHADER_FLAG_PAUSED)
        } else {
            Self(self.0 & !SHADER_FLAG_PAUSED)
        }
    }
}

/// Portable fragment shader node table (`nv.shader`).
#[derive(NvTable)]
#[nv_table(name = "nv.shader", storage = "sparse", flags = "publish", priority = 112)]
pub struct Shader {
    /// Built-in portable preset or [`ShaderPreset::Custom`].
    #[effect(realize, paint)]
    #[default(ShaderPreset::MeshGradient)]
    pub preset: ShaderPreset,
    /// Optional custom multi-target shader source bundle (`ShaderPreset::Custom`).
    #[effect(realize, paint)]
    pub source: Res<ShaderSource>,
    /// Optional canonical typed uniform buffer (`nv.res.shader_uniforms`).
    #[effect(paint)]
    pub uniforms: Res<ShaderUniforms>,
    /// Shader elapsed time in seconds bound to `iTime`.
    #[effect(paint)]
    pub time_s: f32,
    /// Packed [`ShaderFlags`] (`animate`, `clip_to_bounds`, `paused`).
    #[effect(paint)]
    #[default(SHADER_DEFAULT_FLAGS)]
    pub shader_flags: u32,
}

/// Fluent builder for authoring a [`Shader`] node directly onto a `NodeStore` [`Transaction`]
/// (or declaratively via `NodeShaderExt::shader` when the `view` feature is enabled).
#[derive(Debug, Clone, PartialEq)]
pub struct ShaderView {
    program: PortableShader,
    uniform_buf: ShaderUniforms,
    elapsed_s: f32,
    behavior: ShaderFlags,
}

impl Default for ShaderView {
    #[inline]
    fn default() -> Self {
        Self::preset(ShaderPreset::MeshGradient)
    }
}

impl ShaderView {
    /// Creates a shader view backed by a built-in [`ShaderPreset`].
    #[inline]
    pub const fn preset(preset: ShaderPreset) -> Self {
        Self {
            program: PortableShader::Preset(preset),
            uniform_buf: ShaderUniforms::new(),
            elapsed_s: 0.0,
            behavior: ShaderFlags(SHADER_DEFAULT_FLAGS),
        }
    }

    /// Creates a shader view backed by a custom [`ShaderSource`] bundle.
    #[inline]
    pub const fn custom(source: ShaderSource) -> Self {
        Self {
            program: PortableShader::Custom(source),
            uniform_buf: ShaderUniforms::new(),
            elapsed_s: 0.0,
            behavior: ShaderFlags(SHADER_DEFAULT_FLAGS),
        }
    }

    /// Replaces the uniform buffer attached to this shader view.
    #[inline]
    pub fn uniforms(mut self, uniforms: ShaderUniforms) -> Self {
        self.uniform_buf = uniforms;
        self
    }

    /// Fallible builder method inserting or replacing one typed uniform entry, returning `None` if
    /// `name` is invalid or inserting would exceed [`MAX_SHADER_UNIFORMS`].
    #[inline]
    pub fn try_uniform(mut self, name: impl AsRef<str>, value: ShaderUniformValue) -> Option<Self> {
        self.uniform_buf.set(name, value).then_some(self)
    }

    /// Inserts or replaces one typed uniform entry.
    ///
    /// Asserts in debug builds if the uniform name is invalid or exceeds [`MAX_SHADER_UNIFORMS`];
    /// use [`Self::try_uniform`] for fallible handling.
    #[inline]
    pub fn uniform(mut self, name: impl AsRef<str>, value: ShaderUniformValue) -> Self {
        let name = name.as_ref();
        let inserted = self.uniform_buf.set(name, value);
        debug_assert!(
            inserted,
            "dropped shader uniform `{name}` (invalid name or exceeds MAX_SHADER_UNIFORMS={MAX_SHADER_UNIFORMS})"
        );
        self
    }

    /// Sets a scalar float uniform.
    #[inline]
    pub fn uniform_float(self, name: impl AsRef<str>, value: f32) -> Self {
        self.uniform(name, ShaderUniformValue::Float(value))
    }

    /// Sets a `Vec2` uniform.
    #[inline]
    pub fn uniform_vec2(self, name: impl AsRef<str>, value: [f32; 2]) -> Self {
        self.uniform(name, ShaderUniformValue::Vec2(value))
    }

    /// Sets a `Vec3` uniform.
    #[inline]
    pub fn uniform_vec3(self, name: impl AsRef<str>, value: [f32; 3]) -> Self {
        self.uniform(name, ShaderUniformValue::Vec3(value))
    }

    /// Sets a `Vec4` uniform.
    #[inline]
    pub fn uniform_vec4(self, name: impl AsRef<str>, value: [f32; 4]) -> Self {
        self.uniform(name, ShaderUniformValue::Vec4(value))
    }

    /// Sets a `ColorRgba` uniform.
    #[inline]
    pub fn uniform_color(self, name: impl AsRef<str>, value: ColorRgba) -> Self {
        self.uniform(name, ShaderUniformValue::Color(value))
    }

    /// Sets a signed integer uniform.
    #[inline]
    pub fn uniform_int(self, name: impl AsRef<str>, value: i32) -> Self {
        self.uniform(name, ShaderUniformValue::Int(value))
    }

    /// Sets `iTime` in seconds (non-finite values sanitize to `0.0`).
    #[inline]
    pub const fn time_s(mut self, time_s: f32) -> Self {
        self.elapsed_s = sanitize_f32(time_s);
        self
    }

    /// Enables or disables continuous animation.
    #[inline]
    pub const fn animate(mut self, enabled: bool) -> Self {
        self.behavior = self.behavior.with_animate(enabled);
        self
    }

    /// Enables or disables bounds and border-radius clipping.
    #[inline]
    pub const fn clip_to_bounds(mut self, enabled: bool) -> Self {
        self.behavior = self.behavior.with_clip_to_bounds(enabled);
        self
    }

    /// Pauses or resumes animation.
    #[inline]
    pub const fn paused(mut self, enabled: bool) -> Self {
        self.behavior = self.behavior.with_paused(enabled);
        self
    }

    /// Returns the configured [`ShaderFlags`].
    #[inline]
    pub const fn flags(&self) -> ShaderFlags {
        self.behavior
    }

    /// Writes this shader view onto an existing `node` in `tx`.
    pub fn write(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let edit = tx.edit::<Shader>(node);
        let edit = match &self.program {
            PortableShader::Preset(preset) => edit.preset(*preset).source(None),
            PortableShader::Custom(src) => edit.preset(ShaderPreset::Custom).source(Some(src)),
        };
        let uniforms = (!self.uniform_buf.is_empty()).then_some(&self.uniform_buf);
        edit.uniforms(uniforms)
            .time_s(sanitize_f32(self.elapsed_s))
            .shader_flags(self.behavior.bits());
    }

    /// Allocates a new node in `tx` and writes this shader view onto it.
    #[inline]
    pub fn create(&self, tx: &mut Transaction<'_>) -> NodeId {
        let node = tx.create();
        self.write(tx, node);
        node
    }
}

/// Alias for [`ShaderView`] when constructing `NodeStore` shader nodes directly.
pub type ShaderNode = ShaderView;

#[cfg(test)]
mod tests;
