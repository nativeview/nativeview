//! Lightweight runtime helpers shared between compile-time validation and `nativeview-docs`
//! rendering (compiled even when the `compile` feature is disabled).

use crate::api::ApiLanguage;
use crate::ast::CodeBlock;

/// MDX tag name of `<LangTabs>`.
pub const LANG_TABS_COMPONENT: &str = "LangTabs";

/// MDX tag name of `<LangOnly>`.
pub const LANG_ONLY_COMPONENT: &str = "LangOnly";

/// Returns `true` when `badge` is `beta` (case-insensitive) or a version number (`v0.1`, `0.2.0`).
#[must_use]
pub fn is_allowed_badge(badge: &str) -> bool {
    let b = badge.trim();
    if b.eq_ignore_ascii_case("beta") {
        return true;
    }
    let rest = b
        .strip_prefix('v')
        .or_else(|| b.strip_prefix('V'))
        .unwrap_or(b);
    let mut parts = rest.split('.');
    let Some(major) = parts.next() else {
        return false;
    };
    let Some(minor) = parts.next() else {
        return false;
    };
    if major.is_empty() || !major.bytes().all(|c| c.is_ascii_digit()) {
        return false;
    }
    // Allow optional prerelease suffix on the last segment (e.g. `0.1.0-alpha.1`).
    let rest_parts: Vec<&str> = std::iter::once(minor).chain(parts).collect();
    for (idx, part) in rest_parts.iter().enumerate() {
        let numeric = if idx + 1 == rest_parts.len() {
            part.split_once('-').map_or(*part, |(n, _)| n)
        } else {
            *part
        };
        if numeric.is_empty() || !numeric.bytes().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    true
}

/// Parses the comma-separated `lang` attribute of `<LangOnly lang="rust,cpp">`.
///
/// Returns deduplicated [`ApiLanguage`] values in source order, or an actionable error message
/// when the attribute is empty or names an unknown SDK language token.
pub fn parse_lang_only_languages(raw: &str) -> Result<Vec<ApiLanguage>, String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        let Some(lang) = ApiLanguage::parse(token) else {
            return Err(format!(
                "unknown SDK language `{token}` in <{LANG_ONLY_COMPONENT} lang=...> (expected rust, swift, kotlin, dart, cpp, or typescript)"
            ));
        };
        if !out.contains(&lang) {
            out.push(lang);
        }
    }
    if out.is_empty() {
        return Err(format!(
            "<{LANG_ONLY_COMPONENT}> requires a non-empty `lang` attribute"
        ));
    }
    Ok(out)
}

/// Resolves the SDK language of a fenced [`CodeBlock`]: its `sdk=<language>` meta token when
/// present (an unrecognized `sdk=` value returns `None` so typos surface in checks), else its
/// fence tag.
#[must_use]
pub fn code_block_sdk_language(block: &CodeBlock) -> Option<ApiLanguage> {
    match block
        .meta
        .split_whitespace()
        .find_map(|token| token.strip_prefix("sdk="))
    {
        Some(value) => ApiLanguage::parse(value.trim_matches(['"', '\''])),
        None => block.lang.as_deref().and_then(ApiLanguage::parse),
    }
}
