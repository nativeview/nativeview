//! [`DocsLanguage`]: the reader's SDK language, chosen once and applied to every language-aware
//! snippet (`<LangTabs>`) and to the `/sdks/<language>` pages.

use crate::state::DocsAppState;
use crate::theme::{BytePref, PrefCell};

/// The SDK language the reader writes their app in, unified directly onto
/// [`nativeview_mdx::ApiLanguage`].
pub type DocsLanguage = nativeview_mdx::ApiLanguage;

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

/// The language of the `/sdks/<token>` content route (`None` elsewhere, including `/sdks`).
pub fn docs_language_for_sdk_route(content_route: &str) -> Option<DocsLanguage> {
    let token = content_route
        .trim_end_matches('/')
        .strip_prefix(SDKS_ROUTE)?
        .strip_prefix('/')?;
    DocsLanguage::ALL.into_iter().find(|l| l.as_str() == token)
}

/// Content route of `language`'s SDK page (`/sdks/swift`); Rust's is the `/sdks` overview.
pub fn docs_language_sdk_route(language: DocsLanguage) -> String {
    match language {
        DocsLanguage::Rust => SDKS_ROUTE.to_owned(),
        other => format!("{SDKS_ROUTE}/{}", other.as_str()),
    }
}

/// Content route of the language SDK section.
pub const SDKS_ROUTE: &str = "/sdks";

impl DocsAppState {
    /// The reader's SDK language.
    pub fn language(&self) -> DocsLanguage {
        self.language.get()
    }

    /// Sets the reader's SDK language and invalidates any in-flight async entity search results.
    pub fn set_language(&mut self, language: DocsLanguage) {
        if self.language.get() != language {
            self.language.set(language);
            self.invalidate_async_entity_search();
        }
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
            .unlocalized_content_route(self.active_route.as_str())
            .and_then(|r| docs_language_for_sdk_route(&r));
        if let Some(language) = route_language {
            self.set_language(language);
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
        assert_eq!(docs_language_for_sdk_route("/sdks/swift"), Some(DocsLanguage::Swift));
        assert_eq!(docs_language_for_sdk_route("/sdks/cpp/"), Some(DocsLanguage::Cpp));
        assert_eq!(docs_language_for_sdk_route("/sdks"), None);
        assert_eq!(docs_language_for_sdk_route("/sdksx/swift"), None);
        assert_eq!(docs_language_for_sdk_route("/guides/swift"), None);
        for language in DocsLanguage::ALL.into_iter().filter(|l| *l != DocsLanguage::Rust) {
            assert_eq!(docs_language_for_sdk_route(&docs_language_sdk_route(language)), Some(language));
        }
    }
}
