//! Source spans, 1-based line/column positions, and deterministic `XXH64` hashing helpers.

use core::fmt;

/// Half-open UTF-8 byte range `[start, end)` within a source string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ByteSpan {
    /// Inclusive start byte offset.
    pub start: usize,
    /// Exclusive end byte offset.
    pub end: usize,
}

impl ByteSpan {
    /// Creates a new [`ByteSpan`] covering `[start, end)`.
    #[inline]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Length of the span in bytes.
    #[inline]
    pub const fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Returns `true` when the span has zero length.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.start >= self.end
    }

    /// Returns the substring covered by this span, or `""` if out of bounds or not on a UTF-8
    /// character boundary.
    #[inline]
    pub fn slice(self, src: &str) -> &str {
        src.get(self.start..self.end).unwrap_or("")
    }

    /// Returns a span shifted forward by `base` bytes.
    #[inline]
    pub const fn offset(self, base: usize) -> Self {
        Self {
            start: self.start.saturating_add(base),
            end: self.end.saturating_add(base),
        }
    }
}

impl fmt::Display for ByteSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// 1-based line and column location inside a UTF-8 source string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LineCol {
    /// 1-based line number.
    pub line: usize,
    /// 1-based character column within `line`.
    pub col: usize,
}

impl LineCol {
    /// Creates a new 1-based [`LineCol`].
    #[inline]
    pub const fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

impl Default for LineCol {
    #[inline]
    fn default() -> Self {
        Self { line: 1, col: 1 }
    }
}

impl fmt::Display for LineCol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

/// Computes the 1-based [`LineCol`] corresponding to byte `offset` in `src`.
///
/// Out-of-bounds or mid-character offsets clamp safely to the nearest valid prefix.
pub fn line_col_at(src: &str, offset: usize) -> LineCol {
    let mut clamped = offset.min(src.len());
    while clamped > 0 && !src.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let mut line = 1usize;
    let mut col = 1usize;
    for ch in src[..clamped].chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    LineCol { line, col }
}

/// Computes a deterministic 64-bit `XXH64` hash for a style class token or class list.
///
/// Uses `nativeview_hash::xxh64` with zero heap allocations.
#[inline]
pub const fn hash_style_key(input: &str) -> u64 {
    nativeview_hash::xxh64(input.as_bytes(), 0)
}

/// Converts a `snake_case` or `kebab-case` identifier to `PascalCase` (defaulting to `"Variant"`
/// when empty).
pub fn snake_to_pascal_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for part in s.split(['_', '-']).filter(|p| !p.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        "Variant".to_owned()
    } else {
        out
    }
}

/// Computes the generated enum name for a `recipe!` axis, dropping a trailing `"Recipe"` suffix
/// from `recipe_name` when non-empty (e.g. `("KpiCardRecipe", "variant") -> "KpiCardVariant"`).
pub fn recipe_variant_enum_name(recipe_name: &str, axis_name: &str) -> String {
    let stem = recipe_name
        .strip_suffix("Recipe")
        .filter(|s| !s.is_empty())
        .unwrap_or(recipe_name);
    format!("{stem}{}", snake_to_pascal_case(axis_name))
}
