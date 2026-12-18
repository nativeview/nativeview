//! [`DocsLanguage`]: the reader's SDK language, chosen once and applied to every language-aware
//! snippet (`<LangTabs>`) and to the `/sdks/<language>` pages.

use crate::state::DocsAppState;
use crate::theme::{BytePref, PrefCell};

/// The SDK language the reader writes their app in.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Rust)]
pub enum DocsLanguage {
    /// Rust (`view!`, the crates themselves).
    #[default]
    Rust = 0,
    /// Swift (SwiftPM, SwiftUI / AppKit / UIKit hosts).
    Swift = 1,
    /// Kotlin (Gradle, Jetpack Compose / Android Views hosts).
    Kotlin = 2,
    /// Dart (pub, Flutter host).
    Dart = 3,
    /// C++ (CMake, GTK4 / Qt 6 / Windows hosts).
    Cpp = 4,
    /// TypeScript (npm, Web and React Native hosts).
    TypeScript = 5,
}

/// A host-shared [`DocsLanguage`] preference.
pub type DocsLanguageCell = PrefCell<DocsLanguage>;

impl BytePref for DocsLanguage {
    fn to_byte(self) -> u8 {
        self.as_u8()
    }
    fn from_byte(byte: u8) -> Self {
        Self::from_u8(byte)
    }
}

impl DocsLanguage {
    /// Stable token for persistence, test ids, and `/sdks/<token>` routes.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Swift => "swift",
            Self::Kotlin => "kotlin",
            Self::Dart => "dart",
            Self::Cpp => "cpp",
            Self::TypeScript => "typescript",
        }
    }

    /// Visible label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Swift => "Swift",
            Self::Kotlin => "Kotlin",
            Self::Dart => "Dart",
            Self::Cpp => "C++",
            Self::TypeScript => "TypeScript",
        }
    }

    /// The language a code fence tag (`rust`, `kt`, `c++`, `tsx`, …) or an `sdk=<token>` value
    /// names, case-insensitively.
    pub fn parse(tag: &str) -> Option<Self> {
        const ALIASES: [(&str, DocsLanguage); 12] = [
            ("rs", DocsLanguage::Rust),
            ("kt", DocsLanguage::Kotlin),
            ("kts", DocsLanguage::Kotlin),
            ("c++", DocsLanguage::Cpp),
            ("cxx", DocsLanguage::Cpp),
            ("cc", DocsLanguage::Cpp),
            ("hpp", DocsLanguage::Cpp),
            ("ts", DocsLanguage::TypeScript),
            ("tsx", DocsLanguage::TypeScript),
            ("javascript", DocsLanguage::TypeScript),
            ("js", DocsLanguage::TypeScript),
            ("jsx", DocsLanguage::TypeScript),
        ];
        let trimmed = tag.trim();
        Self::ALL
            .into_iter()
            .find(|l| l.as_str().eq_ignore_ascii_case(trimmed))
            .or_else(|| nativeview_abi::lookup_ignore_ascii_case(&ALIASES, trimmed))
    }

    /// The language of the `/sdks/<token>` content route (`None` elsewhere, including `/sdks`).
    pub fn for_sdk_route(content_route: &str) -> Option<Self> {
        let token = content_route.trim_end_matches('/').strip_prefix(SDKS_ROUTE)?.strip_prefix('/')?;
        Self::ALL.into_iter().find(|l| l.as_str() == token)
    }

    /// Content route of this language's SDK page (`/sdks/swift`); Rust's is the `/sdks` overview.
    pub fn sdk_route(self) -> String {
        match self {
            Self::Rust => SDKS_ROUTE.to_owned(),
            other => format!("{SDKS_ROUTE}/{}", other.as_str()),
        }
    }
}

/// Content route of the language SDK section.
pub const SDKS_ROUTE: &str = "/sdks";

impl DocsAppState {
    /// The reader's SDK language.
    pub fn language(&self) -> DocsLanguage {
        self.language.get()
    }

    /// Sets the reader's SDK language.
    pub fn set_language(&mut self, language: DocsLanguage) {
        self.language.set(language);
    }

    /// Builder that attaches a host-shared [`DocsLanguageCell`] so surface rebuilds (and the
    /// host's persistence) share the reader's language.
    #[must_use]
    pub fn with_language(mut self, language: DocsLanguageCell) -> Self {
        self.language = language;
        self.adopt_sdk_route_language();
        self
    }

    /// An `/sdks/<language>` page is that language's documentation, so opening one selects it.
    pub(crate) fn adopt_sdk_route_language(&mut self) {
        let route_language = self
            .config
            .content_route_for(self.active_route.as_str())
            .and_then(|r| DocsLanguage::for_sdk_route(&r));
        if let Some(language) = route_language {
            self.language.set(language);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fence_tags_and_tokens() {
        assert_eq!(DocsLanguage::parse("Kt"), Some(DocsLanguage::Kotlin));
        assert_eq!(DocsLanguage::parse("c++"), Some(DocsLanguage::Cpp));
        assert_eq!(DocsLanguage::parse("tsx"), Some(DocsLanguage::TypeScript));
        assert_eq!(DocsLanguage::parse("yaml"), None);
        for language in DocsLanguage::ALL {
            assert_eq!(DocsLanguage::parse(language.as_str()), Some(language));
            assert_eq!(DocsLanguage::from_byte(language.to_byte()), language);
        }
        assert_eq!(DocsLanguage::from_byte(200), DocsLanguage::Rust);
    }

    #[test]
    fn sdk_routes_round_trip() {
        assert_eq!(DocsLanguage::for_sdk_route("/sdks/swift"), Some(DocsLanguage::Swift));
        assert_eq!(DocsLanguage::for_sdk_route("/sdks/cpp/"), Some(DocsLanguage::Cpp));
        assert_eq!(DocsLanguage::for_sdk_route("/sdks"), None);
        assert_eq!(DocsLanguage::for_sdk_route("/sdksx/swift"), None);
        assert_eq!(DocsLanguage::for_sdk_route("/guides/swift"), None);
        for language in DocsLanguage::ALL.into_iter().filter(|l| *l != DocsLanguage::Rust) {
            assert_eq!(DocsLanguage::for_sdk_route(&language.sdk_route()), Some(language));
        }
    }
}
