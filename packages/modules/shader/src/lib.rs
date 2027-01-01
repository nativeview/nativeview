//! Portable fragment shader surfaces (`nv.shader`) for Native View Engine apps.
//!
//! `nativeview-shader` is a `wasm32`-clean specification crate with zero Skia, Web, or OS
//! dependencies. It provides the [`Shader`] node table, [`ShaderView`] builder, bounded typed
//! [`ShaderUniforms`], validated multi-target [`ShaderSource`] bundles (`SkSL`, `GLSL ES 3.00`,
//! `WGSL`, `MSL`, `HLSL`, and binary `SPIR-V`), 5 built-in WESL-lowered [`ShaderPreset`] effects,
//! and a zero-allocation CPU reference evaluator ([`eval_preset_rgba`]).
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_abi::ColorRgba;
//! use nativeview_shader::{
//!     Shader, ShaderPreset, ShaderUniforms, ShaderView, eval_preset_rgba,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! fn main() {
//!     let uniforms = ShaderUniforms::new()
//!         .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
//!         .with_float("uSpeed", 1.25);
//!
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = ShaderView::preset(ShaderPreset::MeshGradient)
//!         .uniforms(uniforms)
//!         .time_s(0.5)
//!         .animate(true)
//!         .create(&mut tx);
//!     tx.set_children(NodeId::ROOT, &[node]);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<Shader>(node).expect("shader row");
//!     let uview = store.resource::<ShaderUniforms>(row.uniforms());
//!     let rgba = eval_preset_rgba(row.preset(), 0.5, 0.5, row.time_s(), uview);
//!     assert_eq!(rgba[3], 255);
//! }
//! ```
//!
//! # Platforms & Guides
//!
//! Pair with `nativeview-shader-skia` (`SkRuntimeEffect`), `nativeview-shader-web` (shared
//! offscreen WebGL2, Canvas2D fallback, SSR CSS fallback), or the native Apple Metal, Android
//! AGSL, Windows Direct2D/HLSL, GTK4, Qt 6, and Flutter leaves. For compile-time WESL shaders,
//! see `nativeview-shader-macros` and the topic guides in `packages/modules/shader/docs/`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

mod cpu;
#[cfg(feature = "devtools")]
pub mod devtools;
mod lower;
pub mod param_overrides;
pub mod policy;
mod presets;
mod source;
mod uniforms;
#[cfg(feature = "view")]
pub mod view_ext;

pub use cpu::{
    eval_preset_rgba, eval_preset_rgba_with_overrides, render_preset_rgba_buffer,
    render_preset_rgba_buffer_with_overrides,
};
pub use lower::{
    MAX_WGSL_PRESET_UNIFORM_BYTES, WEBGL2_FULLSCREEN_VERT, lower_preset, lower_preset_spirv,
    pack_preset_wgsl_uniforms, pack_preset_wgsl_uniforms_with_overrides, preset_wgsl_uniform_size,
};
pub use nativeview_abi::ColorRgba;
pub use param_overrides::{
    ShaderUniformKind, combine_uniforms_hash, find_param_override, hash_param_overrides,
    param_override_as_value, resolve_f32, resolve_i32, resolve_uniform_for_kind, resolve_vec2,
    resolve_vec3, resolve_vec4,
};
pub use policy::{
    MAX_SHADER_RASTER_DIM, SHADER_FLAG_ANIMATE, SHADER_FLAG_CLIP_TO_BOUNDS, SHADER_FLAG_PAUSED,
};
pub use presets::{
    PortableShader, PresetUniformDefault, ShaderPreset, ShaderProgram, U_AMPLITUDE, U_AMOUNT,
    U_BACKGROUND, U_CENTER, U_COLOR_A, U_COLOR_B, U_COLOR_C, U_COLOR_D, U_DISPERSION, U_FREQUENCY,
    U_INTENSITY, U_PRIMARY, U_SCALE, U_SECONDARY, U_SPEED, U_TINT,
};
pub use source::{
    MAX_SHADER_SOURCE_BYTES, MAX_SHADER_SPIRV_BYTES, SHADER_SPIRV_MAGIC, SHADER_SPIRV_MIN_WORDS,
    ShaderLanguage, ShaderSource, ShaderSourceView, ShaderValidationError, validate_shader_text,
    validate_spirv_bytes, validate_spirv_words,
};
pub use uniforms::{
    MAX_SHADER_UNIFORMS, MAX_UNIFORM_NAME_BYTES, ShaderUniformEntry, ShaderUniformRef,
    ShaderUniformValue, ShaderUniforms, ShaderUniformsIter, ShaderUniformsView, UniformNameHash,
    color_to_f32, is_valid_uniform_name, sanitize_f32,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    shader_devtools_plugin, ShaderDevToolsController, ShaderDevToolsPlugin, ShaderDiagnostic,
    ShaderDiagnosticSeverity, ShaderNodeInfo, ShaderUniformInfo, SHADER_DIAGNOSTIC_CAPACITY,
    SHADER_PLUGIN_ID,
};
#[cfg(feature = "view")]
pub use view_ext::{NodeShaderExt, ShaderModifier, shader_modifier};

/// Body of `source()` in a shader of `shader!` or `include_shader!`. The macros emit both forms of
/// the targets, and only the one this crate was built for reaches the program.
#[cfg(feature = "packed")]
#[doc(hidden)]
#[macro_export]
macro_rules! __static_shader_source {
    ($packed:expr, $word_count:expr, $targets:block) => {{
        static SOURCE: ::std::sync::OnceLock<$crate::ShaderSource> = ::std::sync::OnceLock::new();
        ::core::clone::Clone::clone(SOURCE.get_or_init(|| {
            $crate::ShaderSource::unpack($packed, $word_count)
                .expect("the shader macro packs valid sources")
        }))
    }};
}

/// Body of `source()` in a shader of `shader!` or `include_shader!`. The macros emit both forms of
/// the targets, and only the one this crate was built for reaches the program.
#[cfg(not(feature = "packed"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __static_shader_source {
    ($packed:expr, $word_count:expr, $targets:block) => {
        $targets
    };
}

use nativeview_store::{NodeId, NvTable, Res, Transaction};

/// Default [`Shader::shader_flags`] value: clipped to node bounds, static (`animate = false`).
pub const SHADER_DEFAULT_FLAGS: u32 = SHADER_FLAG_CLIP_TO_BOUNDS;

/// Typed bitflag wrapper over [`Shader::shader_flags`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShaderFlags(pub u32);

nativeview_store::__word_newtype_impl!(ShaderFlags, u32);

impl Default for ShaderFlags {
    #[inline]
    fn default() -> Self {
        Self(SHADER_DEFAULT_FLAGS)
    }
}

impl ShaderFlags {
    /// Raw bitmask value stored in [`Shader::shader_flags`].
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Encodes the bitmask into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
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

    /// Effective flags for this frame. The authored pause survives preference changes.
    pub const fn with_reduced_motion(self, reduced: bool) -> Self {
        self.with_paused(self.paused() || (self.animate() && reduced))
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
    #[default(ShaderFlags(SHADER_DEFAULT_FLAGS))]
    pub shader_flags: ShaderFlags,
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
            .shader_flags(self.behavior);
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

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/presets-and-uniforms.mdx")]
    mod presets_and_uniforms {}
    #[doc = include_str!("../docs/wesl-and-custom.mdx")]
    mod wesl_and_custom {}
    #[doc = include_str!("../docs/validation-and-limits.mdx")]
    mod validation_and_limits {}
    #[doc = include_str!("../docs/animation-clipping-and-views.mdx")]
    mod animation_clipping_and_views {}
    #[doc = include_str!("../docs/testing-and-lowering.mdx")]
    mod testing_and_lowering {}
}
