//! Portable WGSL/WESL fragment shader compiler (`wesl 0.6` + `naga 31`) targeting all 6
//! [`ShaderSource`] backend languages (`SkSL`/AGSL, `GLSL ES 3.00`, `WGSL`, `MSL`, `HLSL`, and
//! aligned `SPIR-V`) with full uniform reflection and zero-allocation std140 packing.
//!
//! Virtual in-memory WESL module resolution and single-file WGSL compilation work on both native
//! targets and `wasm32-unknown-unknown`. Filesystem-backed WESL compilation with exact dependency
//! tracking ([`compile_wesl_file`]) is available on non-`wasm32` targets.

#![warn(missing_docs)]

mod emit;
mod frontend;
#[cfg(not(target_arch = "wasm32"))]
mod presets_gen;
mod reflect;

use core::fmt;
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use nativeview_shader::{ShaderLanguage, ShaderSource, ShaderValidationError};

#[cfg(not(target_arch = "wasm32"))]
pub use frontend::compile_wesl_file;
pub use frontend::{compile_wesl_virtual, compile_wgsl};
#[cfg(not(target_arch = "wasm32"))]
pub use presets_gen::{
    BUILTIN_PRESET_SHADERS, GeneratedPresetFiles, compile_builtin_presets,
    generate_builtin_presets_rs,
};
pub use reflect::{ShaderReflection, UniformField, UniformFieldKind};

/// Strips a Windows `\\?\` verbatim drive prefix (`\\?\C:\...`) when present, returning `raw`
/// unchanged for UNC verbatim paths (`\\?\UNC\...`) and non-verbatim paths.
#[must_use]
#[inline]
pub fn strip_windows_verbatim_drive(raw: &str) -> &str {
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            return rest;
        }
    }
    raw
}

/// Bitmask selecting which [`ShaderSource`] backend targets to emit.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TargetMask(u8);

impl TargetMask {
    /// Skia Shading Language (`SkRuntimeEffect`) / Android AGSL (`RuntimeShader`).
    pub const SKSL: Self = Self(1 << 0);
    /// OpenGL ES 3.00 / WebGL2 fragment shader (`#version 300 es`).
    pub const GLSL_ES300: Self = Self(1 << 1);
    /// Canonical WebGPU Shading Language (`WGSL`).
    pub const WGSL: Self = Self(1 << 2);
    /// Apple Metal Shading Language (`MSL 2.3`).
    pub const MSL: Self = Self(1 << 3);
    /// Direct3D High-Level Shading Language (`HLSL SM 5.0`).
    pub const HLSL: Self = Self(1 << 4);
    /// Aligned 32-bit binary `SPIR-V 1.3` word stream.
    pub const SPIRV: Self = Self(1 << 5);
    /// All 6 supported [`ShaderSource`] targets.
    pub const ALL: Self = Self(
        Self::SKSL.0
            | Self::GLSL_ES300.0
            | Self::WGSL.0
            | Self::MSL.0
            | Self::HLSL.0
            | Self::SPIRV.0,
    );

    /// Empty target mask.
    #[inline]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Raw bitmask representation.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns `true` when no targets are selected.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when all bits in `other` are set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the bitwise union of `self` and `other`.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `self` with all bits in `other` cleared.
    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl core::ops::BitOr for TargetMask {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl core::ops::BitOrAssign for TargetMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl core::ops::BitAnd for TargetMask {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl Default for TargetMask {
    #[inline]
    fn default() -> Self {
        Self::ALL
    }
}

/// Options controlling WESL conditional compilation and target code generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileOptions {
    /// Backend targets to emit into the resulting [`ShaderSource`].
    pub targets: TargetMask,
    /// WESL `@if(...)` conditional compilation feature flags.
    pub features: BTreeMap<String, bool>,
}

impl Default for CompileOptions {
    #[inline]
    fn default() -> Self {
        Self {
            targets: TargetMask::ALL,
            features: BTreeMap::new(),
        }
    }
}

impl CompileOptions {
    /// Creates default options targeting all 6 backends with no feature flags enabled.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Restricts compilation to the specified [`TargetMask`].
    #[inline]
    pub fn with_targets(mut self, targets: TargetMask) -> Self {
        self.targets = targets;
        self
    }

    /// Sets one WESL `@if(...)` conditional compilation feature flag.
    #[inline]
    pub fn with_feature(mut self, name: impl Into<String>, enabled: bool) -> Self {
        self.features.insert(name.into(), enabled);
        self
    }
}

/// Result of compiling a single-source WGSL or WESL fragment shader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledShader {
    /// Validated multi-target [`ShaderSource`] ready for `NodeStore` interning.
    pub source: ShaderSource,
    /// Reflected entry point, built-in uniform usage, and std140 uniform field layout.
    pub reflection: ShaderReflection,
    /// Resolved WGSL source text produced after WESL linking (or the input WGSL).
    pub wgsl_resolved: String,
}

/// Result of compiling a filesystem-backed WESL shader, including every resolved dependency file.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledShaderWithDeps {
    /// Compiled multi-target shader and reflection metadata.
    pub compiled: CompiledShader,
    /// Deterministic sorted list of resolved `.wesl`/`.wgsl` file paths read during compilation.
    pub dependencies: Vec<PathBuf>,
}

/// Diagnostic error produced during WESL linking, WGSL parsing, Naga validation, contract
/// checking, or target backend emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileError {
    /// No targets were requested in [`CompileOptions::targets`].
    EmptyTargetMask,
    /// Filesystem I/O or path-resolution error when loading WESL modules.
    Io(String),
    /// WESL module resolution, conditional compilation, or linking error.
    Wesl(String),
    /// WGSL syntax or frontend parse error with source spans.
    WgslParse(String),
    /// Naga IR semantic validation error with source spans.
    Validation(String),
    /// Shader violates the Native View Engine portable fragment shader contract.
    UnsupportedContract(String),
    /// Target backend failed to lower a construct into the requested shading language.
    Emit {
        /// Target language that failed to emit.
        language: ShaderLanguage,
        /// Human-readable backend diagnostic.
        message: String,
    },
    /// Assembled [`ShaderSource`] failed `nativeview-shader` validation.
    SourceValidation(ShaderValidationError),
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTargetMask => f.write_str("CompileOptions::targets must select at least one target"),
            Self::Io(msg) => write!(f, "shader I/O error: {msg}"),
            Self::Wesl(msg) => write!(f, "WESL link error:\n{msg}"),
            Self::WgslParse(msg) => write!(f, "WGSL parse error:\n{msg}"),
            Self::Validation(msg) => write!(f, "WGSL validation error:\n{msg}"),
            Self::UnsupportedContract(msg) => write!(f, "unsupported shader contract: {msg}"),
            Self::Emit { language, message } => {
                write!(f, "failed to emit {}: {message}", language.as_str())
            }
            Self::SourceValidation(err) => write!(f, "emitted ShaderSource failed validation: {err}"),
        }
    }
}

impl core::error::Error for CompileError {}
