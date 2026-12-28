//! Strongly typed `#[repr(transparent)]` handles for `nativeview-text`.

use core::fmt;

/// Unique monotonic identifier of a [`crate::CosmicTextEngine`] instance for thread-local cache
/// isolation.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct TextEngineId(pub(crate) u64);

/// Font-specific 16-bit glyph index (`0` = `.notdef`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlyphId(pub u16);

impl GlyphId {
    /// The `.notdef` missing-glyph index (`0`).
    pub const NOTDEF: Self = Self(0);

    /// Returns the raw `u16` glyph index.
    #[inline(always)]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Returns the raw `u16` glyph index.
    #[inline(always)]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl From<u16> for GlyphId {
    #[inline(always)]
    fn from(v: u16) -> Self {
        Self(v)
    }
}

impl fmt::Display for GlyphId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
