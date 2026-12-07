//! Canonical typed shader uniform buffer (`FlatResource`: `"nv.res.shader_uniforms"`).
//!
//! Uniforms are stored sorted by `(UniformNameHash, name)` using `const fn xxh64`, with all
//! floating-point lanes finite-sanitized (`NaN` / `±Inf` / `-0.0` -> `0.0`). Reading through
//! [`ShaderUniformsView`] performs zero heap allocations.

mod flat;

pub use flat::{ShaderUniformRef, ShaderUniformsIter, ShaderUniformsView};

use nativeview_abi::ColorRgba;
use nativeview_hash::xxh64;

/// Maximum number of typed uniform entries permitted in one [`ShaderUniforms`] buffer.
pub const MAX_SHADER_UNIFORMS: usize = 32;

/// Maximum UTF-8 byte length of one shader uniform identifier.
pub const MAX_UNIFORM_NAME_BYTES: usize = 64;

pub(crate) const TAG_FLOAT: u32 = 1;
pub(crate) const TAG_VEC2: u32 = 2;
pub(crate) const TAG_VEC3: u32 = 3;
pub(crate) const TAG_VEC4: u32 = 4;
pub(crate) const TAG_COLOR: u32 = 5;
pub(crate) const TAG_INT: u32 = 6;

/// `const fn xxh64` digest of a shader uniform identifier.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct UniformNameHash(pub u64);

impl UniformNameHash {
    /// Computes the canonical `xxh64(name, 0)` hash of a uniform name at compile time or runtime.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(xxh64(name.as_bytes(), 0))
    }

    /// Lower 32 bits of the hash.
    #[inline]
    pub const fn lo(self) -> u32 {
        self.0 as u32
    }

    /// Upper 32 bits of the hash.
    #[inline]
    pub const fn hi(self) -> u32 {
        (self.0 >> 32) as u32
    }

    /// Reconstructs from little-endian low and high 32-bit halves.
    #[inline]
    pub const fn from_halves(lo: u32, hi: u32) -> Self {
        Self((hi as u64) << 32 | (lo as u64))
    }
}

/// Canonicalizes a float for uniform storage: non-finite values and `-0.0` become `+0.0`.
#[inline]
pub const fn sanitize_f32(v: f32) -> f32 {
    if !v.is_finite() || v == 0.0 {
        0.0
    } else {
        v
    }
}

/// Returns `true` when `name` is a non-empty ASCII shader identifier within
/// [`MAX_UNIFORM_NAME_BYTES`] (`[A-Za-z_][A-Za-z0-9_]*`).
#[inline]
pub fn is_valid_uniform_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_UNIFORM_NAME_BYTES {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Typed value carried by one shader uniform entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShaderUniformValue {
    /// Scalar 32-bit float (`float`).
    Float(f32),
    /// 2-component float vector (`vec2` / `float2`).
    Vec2([f32; 2]),
    /// 3-component float vector (`vec3` / `float3`).
    Vec3([f32; 3]),
    /// 4-component float vector (`vec4` / `float4`).
    Vec4([f32; 4]),
    /// 8-bit sRGB RGBA color bound as normalized `vec4(r, g, b, a)` in `[0.0, 1.0]`.
    Color(ColorRgba),
    /// Signed 32-bit integer (`int`).
    Int(i32),
}

impl ShaderUniformValue {
    /// Returns a finite-sanitized copy of this value (`NaN` / `±Inf` / `-0.0` -> `0.0`).
    #[inline]
    pub const fn sanitized(self) -> Self {
        match self {
            Self::Float(v) => Self::Float(sanitize_f32(v)),
            Self::Vec2([x, y]) => Self::Vec2([sanitize_f32(x), sanitize_f32(y)]),
            Self::Vec3([x, y, z]) => {
                Self::Vec3([sanitize_f32(x), sanitize_f32(y), sanitize_f32(z)])
            }
            Self::Vec4([x, y, z, w]) => Self::Vec4([
                sanitize_f32(x),
                sanitize_f32(y),
                sanitize_f32(z),
                sanitize_f32(w),
            ]),
            Self::Color(c) => Self::Color(c),
            Self::Int(i) => Self::Int(i),
        }
    }

    /// Converts a [`ColorRgba`] or [`Vec4`](Self::Vec4) uniform to normalized `[r, g, b, a]` floats.
    #[inline]
    pub fn as_rgba_f32(self) -> Option<[f32; 4]> {
        match self {
            Self::Color(c) => Some(color_to_f32(c)),
            Self::Vec4(v) => Some(v),
            _ => None,
        }
    }

    /// Extracts a scalar `f32` if this value is [`Self::Float`].
    #[inline]
    pub const fn as_float(self) -> Option<f32> {
        match self {
            Self::Float(v) => Some(v),
            _ => None,
        }
    }

    /// Extracts `[f32; 2]` if this value is [`Self::Vec2`].
    #[inline]
    pub const fn as_vec2(self) -> Option<[f32; 2]> {
        match self {
            Self::Vec2(v) => Some(v),
            _ => None,
        }
    }

    /// Extracts `[f32; 3]` if this value is [`Self::Vec3`].
    #[inline]
    pub const fn as_vec3(self) -> Option<[f32; 3]> {
        match self {
            Self::Vec3(v) => Some(v),
            _ => None,
        }
    }

    /// Extracts `[f32; 4]` if this value is [`Self::Vec4`].
    #[inline]
    pub const fn as_vec4(self) -> Option<[f32; 4]> {
        match self {
            Self::Vec4(v) => Some(v),
            _ => None,
        }
    }

    /// Extracts [`ColorRgba`] if this value is [`Self::Color`].
    #[inline]
    pub const fn as_color(self) -> Option<ColorRgba> {
        match self {
            Self::Color(c) => Some(c),
            _ => None,
        }
    }

    /// Extracts `i32` if this value is [`Self::Int`].
    #[inline]
    pub const fn as_int(self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(v),
            _ => None,
        }
    }

    #[inline]
    pub(crate) const fn tag(self) -> u32 {
        match self {
            Self::Float(_) => TAG_FLOAT,
            Self::Vec2(_) => TAG_VEC2,
            Self::Vec3(_) => TAG_VEC3,
            Self::Vec4(_) => TAG_VEC4,
            Self::Color(_) => TAG_COLOR,
            Self::Int(_) => TAG_INT,
        }
    }
}

/// Converts an 8-bit [`ColorRgba`] into normalized `[r, g, b, a]` in `0.0..=1.0`.
#[inline]
pub fn color_to_f32(c: ColorRgba) -> [f32; 4] {
    [
        f32::from(c.r) * (1.0 / 255.0),
        f32::from(c.g) * (1.0 / 255.0),
        f32::from(c.b) * (1.0 / 255.0),
        f32::from(c.a) * (1.0 / 255.0),
    ]
}

/// Owned entry inside [`ShaderUniforms`].
#[derive(Debug, Clone, PartialEq)]
pub struct ShaderUniformEntry {
    /// Canonical `xxh64(name, 0)` digest.
    pub name_hash: UniformNameHash,
    /// Uniform identifier matching the shader source declaration.
    pub name: String,
    /// Finite-sanitized uniform value.
    pub value: ShaderUniformValue,
}

/// Canonical, bounded, `xxh64`-sorted collection of typed shader uniforms
/// (`FlatResource`: `"nv.res.shader_uniforms"`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShaderUniforms {
    pub(crate) entries: Vec<ShaderUniformEntry>,
}

impl ShaderUniforms {
    /// Creates an empty uniform buffer.
    #[inline]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Number of stored uniform entries (`<= MAX_SHADER_UNIFORMS`).
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no uniforms are stored.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the canonically sorted uniform entries slice.
    #[inline]
    pub fn entries(&self) -> &[ShaderUniformEntry] {
        &self.entries
    }

    /// Inserts or replaces a uniform entry by name, keeping entries sorted by `(name_hash, name)`.
    ///
    /// Returns `false` if `name` is not a valid shader identifier or if inserting a new uniform
    /// would exceed [`MAX_SHADER_UNIFORMS`].
    pub fn set(&mut self, name: impl AsRef<str>, value: ShaderUniformValue) -> bool {
        let name = name.as_ref();
        if !is_valid_uniform_name(name) {
            return false;
        }
        let hash = UniformNameHash::of(name);
        let value = value.sanitized();
        match self
            .entries
            .binary_search_by(|e| e.name_hash.cmp(&hash).then_with(|| e.name.as_str().cmp(name)))
        {
            Ok(idx) => {
                self.entries[idx].value = value;
                true
            }
            Err(idx) => {
                if self.entries.len() >= MAX_SHADER_UNIFORMS {
                    return false;
                }
                self.entries.insert(
                    idx,
                    ShaderUniformEntry {
                        name_hash: hash,
                        name: name.to_owned(),
                        value,
                    },
                );
                true
            }
        }
    }

    /// Fallible builder method adding or updating a typed uniform, returning `None` if `name` is
    /// invalid or inserting would exceed [`MAX_SHADER_UNIFORMS`].
    #[inline]
    pub fn try_with(mut self, name: impl AsRef<str>, value: ShaderUniformValue) -> Option<Self> {
        self.set(name, value).then_some(self)
    }

    /// Fallible builder method adding or updating a scalar `Float` uniform.
    #[inline]
    pub fn try_with_float(self, name: impl AsRef<str>, value: f32) -> Option<Self> {
        self.try_with(name, ShaderUniformValue::Float(value))
    }

    /// Fallible builder method adding or updating a `Vec2` uniform.
    #[inline]
    pub fn try_with_vec2(self, name: impl AsRef<str>, value: [f32; 2]) -> Option<Self> {
        self.try_with(name, ShaderUniformValue::Vec2(value))
    }

    /// Fallible builder method adding or updating a `Vec3` uniform.
    #[inline]
    pub fn try_with_vec3(self, name: impl AsRef<str>, value: [f32; 3]) -> Option<Self> {
        self.try_with(name, ShaderUniformValue::Vec3(value))
    }

    /// Fallible builder method adding or updating a `Vec4` uniform.
    #[inline]
    pub fn try_with_vec4(self, name: impl AsRef<str>, value: [f32; 4]) -> Option<Self> {
        self.try_with(name, ShaderUniformValue::Vec4(value))
    }

    /// Fallible builder method adding or updating a `Color` uniform.
    #[inline]
    pub fn try_with_color(self, name: impl AsRef<str>, value: ColorRgba) -> Option<Self> {
        self.try_with(name, ShaderUniformValue::Color(value))
    }

    /// Fallible builder method adding or updating an `Int` uniform.
    #[inline]
    pub fn try_with_int(self, name: impl AsRef<str>, value: i32) -> Option<Self> {
        self.try_with(name, ShaderUniformValue::Int(value))
    }

    /// Builder method adding or updating a scalar `Float` uniform.
    ///
    /// Asserts in debug builds if the uniform name is invalid or exceeds [`MAX_SHADER_UNIFORMS`];
    /// use [`Self::try_with_float`] or [`Self::set`] for fallible handling.
    #[inline]
    pub fn with_float(mut self, name: impl AsRef<str>, value: f32) -> Self {
        let name = name.as_ref();
        let inserted = self.set(name, ShaderUniformValue::Float(value));
        debug_assert!(
            inserted,
            "dropped shader uniform `{name}` (invalid name or exceeds MAX_SHADER_UNIFORMS={MAX_SHADER_UNIFORMS})"
        );
        self
    }

    /// Builder method adding or updating a `Vec2` uniform.
    #[inline]
    pub fn with_vec2(mut self, name: impl AsRef<str>, value: [f32; 2]) -> Self {
        let name = name.as_ref();
        let inserted = self.set(name, ShaderUniformValue::Vec2(value));
        debug_assert!(
            inserted,
            "dropped shader uniform `{name}` (invalid name or exceeds MAX_SHADER_UNIFORMS={MAX_SHADER_UNIFORMS})"
        );
        self
    }

    /// Builder method adding or updating a `Vec3` uniform.
    #[inline]
    pub fn with_vec3(mut self, name: impl AsRef<str>, value: [f32; 3]) -> Self {
        let name = name.as_ref();
        let inserted = self.set(name, ShaderUniformValue::Vec3(value));
        debug_assert!(
            inserted,
            "dropped shader uniform `{name}` (invalid name or exceeds MAX_SHADER_UNIFORMS={MAX_SHADER_UNIFORMS})"
        );
        self
    }

    /// Builder method adding or updating a `Vec4` uniform.
    #[inline]
    pub fn with_vec4(mut self, name: impl AsRef<str>, value: [f32; 4]) -> Self {
        let name = name.as_ref();
        let inserted = self.set(name, ShaderUniformValue::Vec4(value));
        debug_assert!(
            inserted,
            "dropped shader uniform `{name}` (invalid name or exceeds MAX_SHADER_UNIFORMS={MAX_SHADER_UNIFORMS})"
        );
        self
    }

    /// Builder method adding or updating a `Color` uniform.
    #[inline]
    pub fn with_color(mut self, name: impl AsRef<str>, value: ColorRgba) -> Self {
        let name = name.as_ref();
        let inserted = self.set(name, ShaderUniformValue::Color(value));
        debug_assert!(
            inserted,
            "dropped shader uniform `{name}` (invalid name or exceeds MAX_SHADER_UNIFORMS={MAX_SHADER_UNIFORMS})"
        );
        self
    }

    /// Builder method adding or updating an `Int` uniform.
    #[inline]
    pub fn with_int(mut self, name: impl AsRef<str>, value: i32) -> Self {
        let name = name.as_ref();
        let inserted = self.set(name, ShaderUniformValue::Int(value));
        debug_assert!(
            inserted,
            "dropped shader uniform `{name}` (invalid name or exceeds MAX_SHADER_UNIFORMS={MAX_SHADER_UNIFORMS})"
        );
        self
    }

    /// Looks up a uniform value by name.
    #[inline]
    pub fn get(&self, name: &str) -> Option<ShaderUniformValue> {
        let hash = UniformNameHash::of(name);
        self.entries
            .binary_search_by(|e| e.name_hash.cmp(&hash).then_with(|| e.name.as_str().cmp(name)))
            .ok()
            .map(|idx| self.entries[idx].value)
    }
}
