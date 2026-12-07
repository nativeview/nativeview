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
pub use lower::{WEBGL2_FULLSCREEN_VERT, lower_preset};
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
    pub flags: u32,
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

    /// Inserts or replaces one typed uniform entry.
    #[inline]
    pub fn uniform(mut self, name: impl AsRef<str>, value: ShaderUniformValue) -> Self {
        let _ = self.uniform_buf.set(name, value);
        self
    }

    /// Sets a scalar float uniform.
    #[inline]
    pub fn uniform_float(mut self, name: impl AsRef<str>, value: f32) -> Self {
        let _ = self
            .uniform_buf
            .set(name, ShaderUniformValue::Float(value));
        self
    }

    /// Sets a `Vec2` uniform.
    #[inline]
    pub fn uniform_vec2(mut self, name: impl AsRef<str>, value: [f32; 2]) -> Self {
        let _ = self.uniform_buf.set(name, ShaderUniformValue::Vec2(value));
        self
    }

    /// Sets a `Vec3` uniform.
    #[inline]
    pub fn uniform_vec3(mut self, name: impl AsRef<str>, value: [f32; 3]) -> Self {
        let _ = self.uniform_buf.set(name, ShaderUniformValue::Vec3(value));
        self
    }

    /// Sets a `Vec4` uniform.
    #[inline]
    pub fn uniform_vec4(mut self, name: impl AsRef<str>, value: [f32; 4]) -> Self {
        let _ = self.uniform_buf.set(name, ShaderUniformValue::Vec4(value));
        self
    }

    /// Sets a `ColorRgba` uniform.
    #[inline]
    pub fn uniform_color(mut self, name: impl AsRef<str>, value: ColorRgba) -> Self {
        let _ = self
            .uniform_buf
            .set(name, ShaderUniformValue::Color(value));
        self
    }

    /// Sets a signed integer uniform.
    #[inline]
    pub fn uniform_int(mut self, name: impl AsRef<str>, value: i32) -> Self {
        let _ = self.uniform_buf.set(name, ShaderUniformValue::Int(value));
        self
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
            .flags(self.behavior.bits());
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
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, FlatResource, NodeStore, ValidatedWords};

    #[test]
    fn shader_uniforms_canonical_sort_sanitize_and_roundtrip() {
        let uniforms = ShaderUniforms::new()
            .with_float("uZeta", f32::NAN)
            .with_vec2("uCenter", [0.25, f32::INFINITY])
            .with_vec3("uDir", [1.0, -0.0, 0.5])
            .with_vec4("uRect", [0.0, 1.0, 2.0, f32::NEG_INFINITY])
            .with_color("uTint", ColorRgba::rgba(12, 34, 56, 200))
            .with_int("uMode", -7)
            .with_float("uAlpha", 0.75);

        assert_eq!(uniforms.len(), 7);
        assert_eq!(uniforms.get("uZeta"), Some(ShaderUniformValue::Float(0.0)));
        assert_eq!(
            uniforms.get("uCenter"),
            Some(ShaderUniformValue::Vec2([0.25, 0.0]))
        );
        assert_eq!(
            uniforms.get("uDir"),
            Some(ShaderUniformValue::Vec3([1.0, 0.0, 0.5]))
        );
        assert_eq!(
            uniforms.get("uRect"),
            Some(ShaderUniformValue::Vec4([0.0, 1.0, 2.0, 0.0]))
        );
        assert_eq!(
            uniforms.get("uTint"),
            Some(ShaderUniformValue::Color(ColorRgba::rgba(12, 34, 56, 200)))
        );
        assert_eq!(uniforms.get("uMode"), Some(ShaderUniformValue::Int(-7)));

        // Order independence: inserting in reverse yields identical flat words & hash.
        let reversed = ShaderUniforms::new()
            .with_float("uAlpha", 0.75)
            .with_int("uMode", -7)
            .with_color("uTint", ColorRgba::rgba(12, 34, 56, 200))
            .with_vec4("uRect", [0.0, 1.0, 2.0, 0.0])
            .with_vec3("uDir", [1.0, 0.0, 0.5])
            .with_vec2("uCenter", [0.25, 0.0])
            .with_float("uZeta", 0.0);

        let (mut w1, mut w2) = (Vec::new(), Vec::new());
        assert!(uniforms.write_words(&mut w1));
        assert!(reversed.write_words(&mut w2));
        assert_eq!(w1, w2);

        let vw = ValidatedWords::<ShaderUniforms>::try_new(&w1).expect("valid uniforms");
        let view = ShaderUniforms::view(vw);
        assert_eq!(view.len(), 7);
        assert_eq!(view.to_owned(), uniforms);
        assert_eq!(view.get("uMode"), Some(ShaderUniformValue::Int(-7)));
        assert_eq!(
            view.get_by_hash(UniformNameHash::of("uAlpha")),
            Some(ShaderUniformValue::Float(0.75))
        );
        assert_eq!(view.get("uMissing"), None);
    }

    #[test]
    fn shader_uniforms_validation_rejects_malformed_and_spoofed_inputs() {
        // Max count enforced.
        let mut full = ShaderUniforms::new();
        for i in 0..MAX_SHADER_UNIFORMS {
            assert!(full.set(format!("uVar{i}"), ShaderUniformValue::Int(i as i32)));
        }
        assert!(!full.set("uOverflow", ShaderUniformValue::Float(1.0)));
        assert!(!full.set("", ShaderUniformValue::Float(1.0)));
        assert!(!full.set("1bad", ShaderUniformValue::Float(1.0)));
        assert!(!full.set("bad-name", ShaderUniformValue::Float(1.0)));

        let mut words = Vec::new();
        assert!(full.write_words(&mut words));
        assert!(ShaderUniforms::validate(&words));

        // Spoofed hash rejected.
        let mut spoofed = words.clone();
        spoofed[0] ^= 1;
        assert!(!ShaderUniforms::validate(&spoofed));

        // Truncated rejected.
        for cut in 0..words.len() {
            assert!(!ShaderUniforms::validate(&words[..cut]), "cut={cut}");
        }

        // Trailing word rejected.
        let mut trailing = words.clone();
        trailing.push(0);
        assert!(!ShaderUniforms::validate(&trailing));

        // Non-finite float injected on wire rejected even with matching hash.
        let u = ShaderUniforms::new().with_float("uSpeed", 1.0);
        let mut bad_f = Vec::new();
        assert!(u.write_words(&mut bad_f));
        bad_f[6] = f32::NAN.to_bits();
        let recomputed = nativeview_hash::xxh64_words(&bad_f[2..], ShaderUniforms::KIND.0);
        bad_f[0] = recomputed as u32;
        bad_f[1] = (recomputed >> 32) as u32;
        assert!(!ShaderUniforms::validate(&bad_f));
    }

    #[test]
    fn shader_source_validation_and_roundtrip() {
        let src = ShaderSource::sksl("half4 main(float2 p) { return half4(1.0); }")
            .with_glsl_es300("#version 300 es\nvoid main() {}")
            .with_wgsl("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
            .with_msl("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }");

        let mut words = Vec::new();
        assert!(src.write_words(&mut words));
        let vw = ValidatedWords::<ShaderSource>::try_new(&words).expect("valid source");
        let view = ShaderSource::view(vw);
        assert_eq!(view.to_owned(), src);
        assert!(view.sksl().is_some());
        assert!(view.glsl_es300().is_some());
        assert!(view.wgsl().is_some());
        assert!(view.msl().is_some());

        // Malformed sources rejected.
        let mut scratch = Vec::new();
        assert!(!ShaderSource::new().write_words(&mut scratch));
        assert!(!ShaderSource::sksl("   ").write_words(&mut scratch));
        assert!(!ShaderSource::sksl("half4 main(float2 p) { return half4(1.0);").write_words(&mut scratch));
        assert!(!ShaderSource::sksl("half4 main(float2 p) { return half4(1.0);\0 }").write_words(&mut scratch));
        assert!(!ShaderSource::sksl("half4 helper() { return half4(1.0); }").write_words(&mut scratch));
    }

    #[test]
    fn all_builtin_presets_lower_to_all_four_targets_and_pass_validation() {
        for preset in ShaderPreset::BUILTINS {
            for lang in [
                ShaderLanguage::Sksl,
                ShaderLanguage::GlslEs300,
                ShaderLanguage::Wgsl,
                ShaderLanguage::Msl,
            ] {
                let lowered = lower_preset(preset, lang).expect("built-in lowers");
                validate_shader_text(lang, lowered).expect("lowered source must pass validation");
            }
            let px_a = eval_preset_rgba(preset, 0.15, 0.25, 0.4, None);
            let px_b = eval_preset_rgba(preset, 0.85, 0.75, 0.4, None);
            assert_eq!(px_a[3], 255);
            assert_eq!(px_b[3], 255);
        }
        assert!(lower_preset(ShaderPreset::Custom, ShaderLanguage::Sksl).is_none());
    }

    #[test]
    fn shader_table_and_view_builder_roundtrip_in_node_store() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = ShaderView::preset(ShaderPreset::AuroraGlow)
            .uniform_float("uIntensity", 1.1)
            .uniform_color("uPrimary", ColorRgba::rgb(0, 255, 180))
            .time_s(1.25)
            .animate(true)
            .clip_to_bounds(true)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());

        let row = store.try_row::<Shader>(node).expect("shader row");
        assert_eq!(row.preset(), ShaderPreset::AuroraGlow);
        assert_eq!(row.time_s(), 1.25);
        let flags = ShaderFlags(row.flags());
        assert!(flags.animate());
        assert!(flags.clip_to_bounds());
        assert!(!flags.paused());
        assert!(flags.is_running());

        let uview = store
            .resource::<ShaderUniforms>(row.uniforms())
            .expect("uniforms resource");
        assert_eq!(uview.len(), 2);
        assert_eq!(uview.get("uIntensity"), Some(ShaderUniformValue::Float(1.1)));
    }
}
