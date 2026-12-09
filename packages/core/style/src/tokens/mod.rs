//! Open typed design-token contract: deterministic [`TokenId`]s, built-in semantic enums,
//! zero-alloc [`ColorRef`] / [`ColorExpr`] / [`LengthExpr`], [`ThemeValues`] / [`ThemeOverride`],
//! and runtime [`PlatformKind`] / [`StyleEnv`].

mod env;
mod expr;
mod pack;
mod semantic;
mod theme;

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, Key64};
use nativeview_tables::tables::BoxShadow;

pub use env::{PlatformKind, StyleEnv};
pub use expr::{ColorExpr, ColorRef, LengthExpr};
pub use pack::{CssThemePack, IntoTokenValue};
pub use semantic::{
    SafeAreaEdge, SemanticColor, SemanticRadius, SemanticShadow, SemanticTextSize,
};
pub use theme::{radii_from_base, ThemeOverride, ThemeValues, DEFAULT_TEXT_SIZES};

/// Stable 64-bit compile-time design-token identifier backed by `const fn xxh64` ([`Key64`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TokenId(pub Key64);

impl TokenId {
    /// Computes the deterministic compile-time [`TokenId`] for a token name (e.g.
    /// `TokenId::of("studio.sidebar")`).
    #[inline]
    pub const fn of(name: &'static str) -> Self {
        Self(Key64::of(name))
    }

    /// Computes a deterministic [`TokenId`] from a runtime string slice.
    #[inline]
    pub const fn from_str(name: &str) -> Self {
        Self(Key64::of(name))
    }

    /// Wraps a raw 64-bit hash value.
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        Self(Key64(raw))
    }

    /// Returns the underlying raw 64-bit hash value.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0.0
    }
}

/// Heterogeneous value stored for custom tokens in [`ThemeValues::custom`].
#[derive(Debug, Clone, PartialEq)]
pub enum TokenValue {
    /// sRGB color token value.
    Color(ColorRgba),
    /// Logical pixel length token value.
    Length(f32),
    /// Font-family name or stack token value.
    FontFamily(Cow<'static, str>),
    /// Box-shadow list token value.
    Shadow(Arc<[BoxShadow]>),
}
