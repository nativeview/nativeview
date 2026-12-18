//! SDK language dimension for multi-language [`super::ApiIndex`] shards and views.

use nativeview_codec::NvCodec;

/// SDK language an [`super::ApiItem`] belongs to.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvCodec)]
pub enum ApiLanguage {
    /// Rust (`rustdoc` JSON).
    #[default]
    Rust = 0,
    /// Swift (generated caller client & types).
    Swift = 1,
    /// Kotlin (generated caller client & types).
    Kotlin = 2,
    /// Dart (generated caller client & types).
    Dart = 3,
    /// C++ (generated caller client & types).
    Cpp = 4,
    /// TypeScript (generated caller client & types).
    TypeScript = 5,
}

impl ApiLanguage {
    /// All supported SDK languages in canonical display order.
    pub const ALL: [Self; 6] = [
        Self::Rust,
        Self::Swift,
        Self::Kotlin,
        Self::Dart,
        Self::Cpp,
        Self::TypeScript,
    ];

    /// Single-source metadata `(slug, label, highlight_tag, path_sep)` indexed by discriminant.
    const META: [(&'static str, &'static str, &'static str, &'static str); 6] = [
        ("rust", "Rust", "rust", "::"),
        ("swift", "Swift", "swift", "."),
        ("kotlin", "Kotlin", "kotlin", "."),
        ("dart", "Dart", "dart", "."),
        ("cpp", "C++", "cpp", "::"),
        ("typescript", "TypeScript", "typescript", "."),
    ];

    /// Stable lowercase token used in shard paths (`api/<lang>/<crate>.nv-api`) and JSON payloads.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        Self::META[self as usize].0
    }

    /// Human-readable display label (`"Rust"`, `"Swift"`, `"C++"`, …).
    #[must_use]
    pub const fn label(self) -> &'static str {
        Self::META[self as usize].1
    }

    /// Syntax highlighter grammar tag passed to [`crate::highlight_code`].
    #[must_use]
    pub const fn highlight_tag(self) -> &'static str {
        Self::META[self as usize].2
    }

    /// Qualified path separator for this language (`"::"` for Rust/C++, `"."` elsewhere).
    #[must_use]
    pub const fn path_sep(self) -> &'static str {
        Self::META[self as usize].3
    }

    /// Parses a language token or common fence alias case-insensitively.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        const ALIASES: [(&str, ApiLanguage); 12] = [
            ("rs", ApiLanguage::Rust),
            ("kt", ApiLanguage::Kotlin),
            ("kts", ApiLanguage::Kotlin),
            ("c++", ApiLanguage::Cpp),
            ("cxx", ApiLanguage::Cpp),
            ("cc", ApiLanguage::Cpp),
            ("hpp", ApiLanguage::Cpp),
            ("ts", ApiLanguage::TypeScript),
            ("tsx", ApiLanguage::TypeScript),
            ("javascript", ApiLanguage::TypeScript),
            ("js", ApiLanguage::TypeScript),
            ("jsx", ApiLanguage::TypeScript),
        ];
        let trimmed = raw.trim();
        Self::ALL
            .into_iter()
            .find(|l| l.as_str().eq_ignore_ascii_case(trimmed))
            .or_else(|| {
                ALIASES
                    .into_iter()
                    .find(|(alias, _)| alias.eq_ignore_ascii_case(trimmed))
                    .map(|(_, lang)| lang)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_tokens_aliases_and_discriminants() {
        for (idx, lang) in ApiLanguage::ALL.into_iter().enumerate() {
            assert_eq!(lang as usize, idx);
            assert_eq!(ApiLanguage::parse(lang.as_str()), Some(lang));
            assert!(!lang.label().is_empty());
            assert!(!lang.highlight_tag().is_empty());
        }
        assert_eq!(ApiLanguage::parse("Kt"), Some(ApiLanguage::Kotlin));
        assert_eq!(ApiLanguage::parse("c++"), Some(ApiLanguage::Cpp));
        assert_eq!(ApiLanguage::parse("hpp"), Some(ApiLanguage::Cpp));
        assert_eq!(ApiLanguage::parse("ts"), Some(ApiLanguage::TypeScript));
        assert_eq!(ApiLanguage::parse("jsx"), Some(ApiLanguage::TypeScript));
        assert_eq!(ApiLanguage::parse("python"), None);
    }
}
