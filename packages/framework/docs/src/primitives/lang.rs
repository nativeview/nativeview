//! Language-aware docs: [`LangTabs`] (`<LangTabs>`: one code block per SDK language, all synced
//! to [`DocsState::language`]) and [`LanguageMenu`] (the navbar's site-wide language choice).
//!
//! `<LangTabs>` renders through the shared `nativeview-markdown` tabs view; its group key
//! ([`lang_group_key`]) carries the languages it offers, so [`crate::DocsMarkdownHost`] can map
//! the group's selection onto the one site-wide language ([`lang_group_selection`]).

use std::borrow::Cow;

use nativeview_markdown::directives::TabsDirectiveView;
use nativeview_markdown::BlocksView;
use nativeview_mdx::{Block, CodeBlock, ComponentNode, PropValue, TabItem};
use nativeview_reactive::Callback;
use nativeview_style::{tw, TypedStyle};
use nativeview_ui::{ListOption, Select, SelectSlots};
use nativeview_view::{component, Show, View};

use crate::state::{navigate_to, use_docs_state, DocsLanguage, DocsState};

/// MDX tag of [`LangTabs`].
pub const LANG_TABS_TAG: &str = nativeview_mdx::LANG_TABS_COMPONENT;

/// MDX tag of [`LangOnly`]: renders its markdown children only when the active [`DocsLanguage`]
/// matches one of the comma-separated tokens in its `lang` prop (e.g. `lang="rust"`).
pub const LANG_ONLY_TAG: &str = nativeview_mdx::LANG_ONLY_COMPONENT;

/// Parses the comma-separated `lang` attribute of `<LangOnly lang="rust,cpp">`.
pub fn parse_lang_only_list(raw: &str) -> Result<Vec<DocsLanguage>, String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        let Some(lang) = DocsLanguage::parse(token) else {
            return Err(format!(
                "unknown SDK language `{token}` in <{LANG_ONLY_TAG} lang=...> (expected rust, swift, kotlin, dart, cpp, or typescript)"
            ));
        };
        if !out.contains(&lang) {
            out.push(lang);
        }
    }
    if out.is_empty() {
        return Err(format!("<{LANG_ONLY_TAG}> requires a non-empty `lang` attribute"));
    }
    Ok(out)
}

/// Returns `true` when `comp` (`<LangOnly>`) is visible for `active`.
#[must_use]
pub fn lang_only_matches(comp: &ComponentNode, active: DocsLanguage) -> bool {
    let Some(PropValue::String(raw)) = comp.prop("lang") else {
        return false;
    };
    parse_lang_only_list(raw).is_ok_and(|langs| langs.contains(&active))
}

/// Renders its markdown `children` only when the site's [`DocsLanguage`] is in `languages`.
#[component]
pub fn LangOnly(
    /// SDK languages for which `children` should be shown.
    languages: Vec<DocsLanguage>,
    /// Markdown blocks inside `<LangOnly>`.
    children: Vec<Block>,
    /// Scope key for nested code blocks and headings.
    scope_key: String,
) -> impl View {
    let state = use_docs_state();
    Show::new(
        move || languages.contains(&state.language()),
        move || BlocksView::new(children.clone(), scope_key.clone()),
    )
}

/// Group-key prefix of `<LangTabs>` groups.
const LANG_GROUP_PREFIX: &str = "nv-lang:";

/// The SDK language of a fenced block: its `sdk=<language>` meta token when present (an unknown
/// value names none, so typos surface in `nativeview-docs-site check`), else its fence tag.
#[must_use]
pub fn code_block_language(block: &CodeBlock) -> Option<DocsLanguage> {
    nativeview_mdx::code_block_sdk_language(block).map(DocsLanguage::from_api)
}

/// Tabs-group key of a `<LangTabs>` offering `languages`, unique per `scope_key`.
#[must_use]
pub fn lang_group_key(languages: &[DocsLanguage], scope_key: &str) -> String {
    let tokens: Vec<&str> = languages.iter().map(|l| l.as_str()).collect();
    format!("{LANG_GROUP_PREFIX}{}:{scope_key}", tokens.join("."))
}

/// For a `<LangTabs>` group key: the tab label to show for `selected` (the first offered
/// language when the group lacks it). `None` for any other tabs group.
#[must_use]
pub fn lang_group_selection(group_key: &str, selected: DocsLanguage) -> Option<&'static str> {
    let (tokens, _scope) = group_key.strip_prefix(LANG_GROUP_PREFIX)?.split_once(':')?;
    let mut offered = tokens.split('.').filter_map(DocsLanguage::parse);
    let first = offered.clone().next()?;
    Some(if offered.any(|l| l == selected) { selected.label() } else { first.label() })
}

/// The language a `<LangTabs>` tab label names.
#[must_use]
pub fn language_for_label(label: &str) -> Option<DocsLanguage> {
    DocsLanguage::ALL.into_iter().find(|l| l.label() == label)
}

/// Code blocks in several SDK languages, one tab each, showing the reader's language
/// ([`DocsState::language`]); choosing a tab changes it site-wide. Children that are not fenced
/// code in a recognised language, and repeats of a language, are dropped (`nativeview-docs-site
/// check` reports both).
#[component]
pub fn LangTabs(
    /// The `<LangTabs>` children.
    children: Vec<Block>,
    /// Scope key naming the group and its test ids.
    scope_key: String,
) -> impl View {
    let mut languages = Vec::new();
    let mut items = Vec::new();
    for block in children {
        let Block::CodeBlock(cb) = block else { continue };
        let Some(language) = code_block_language(&cb).filter(|l| !languages.contains(l)) else { continue };
        languages.push(language);
        let line = cb.line;
        items.push(TabItem { label: language.label().to_owned(), blocks: vec![Block::CodeBlock(cb)], line });
    }
    TabsDirectiveView::new(items, lang_group_key(&languages, &scope_key), None)
}

/// Selects `language` site-wide; on an `/sdks/<language>` page it also opens the chosen
/// language's SDK page.
pub fn select_language(state: DocsState, language: DocsLanguage) {
    let target = state.with_untracked(|s| {
        let content_route = s.config.content_route_for(s.active_route.as_str())?;
        DocsLanguage::for_sdk_route(&content_route)?;
        let sdk_route = language.sdk_route();
        s.site
            .page(&sdk_route)
            .map(|_| s.config.docs_route_for_content(&sdk_route))
            .filter(|route| *route != s.active_route)
    });
    state.set_language(language);
    if let Some(route) = target {
        navigate_to(state, route);
    }
}

/// Navbar control choosing the SDK language of every language-aware snippet via
/// `nativeview_ui::Select` (native OS picker under `PresentationPolicy::ADAPTIVE`).
#[component]
pub fn LanguageMenu() -> impl View {
    let state = use_docs_state();
    let options: Vec<ListOption> = DocsLanguage::ALL
        .into_iter()
        .map(|l| ListOption::new(l.as_str(), l.label()))
        .collect();
    Select::builder()
        .test_id("docs-language")
        .accessibility_label("SDK language")
        .options(options)
        .value(move || Some(Cow::Borrowed(state.language().as_str())))
        .on_change(Callback::new(move |val: String| {
            if let Some(language) = DocsLanguage::parse(&val) {
                select_language(state, language);
            }
        }))
        // Navbar density: the 28px row of the search trigger and icon buttons, not the 180x36
        // default form-field box (which overflowed the 44px bar and squeezed its neighbours).
        .nv_style(TypedStyle::new().width_px(112.0).height_px(28.0).flex_shrink(0.0))
        .slots(SelectSlots {
            trigger: tw!("min-h-0 h-7 py-0 px-2"),
            value: tw!("text-sm"),
            ..SelectSlots::default()
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_selection_falls_back_to_the_first_offered_language() {
        let key = lang_group_key(&[DocsLanguage::Swift, DocsLanguage::Kotlin], "page-3");
        assert_eq!(lang_group_selection(&key, DocsLanguage::Kotlin), Some("Kotlin"));
        assert_eq!(lang_group_selection(&key, DocsLanguage::Rust), Some("Swift"));
        assert_eq!(lang_group_selection("page-3-codegroup", DocsLanguage::Rust), None);
        assert_eq!(language_for_label("C++"), Some(DocsLanguage::Cpp));
    }

    #[test]
    fn sdk_meta_overrides_the_fence_tag() {
        let block = |lang: &str, meta: &str| CodeBlock {
            lang: Some(lang.to_owned()),
            title: None,
            highlight_lines: Vec::new(),
            show_line_numbers: false,
            live: false,
            meta: meta.to_owned(),
            code: String::new(),
            highlighted: Vec::new(),
            line: 1,
        };
        assert_eq!(code_block_language(&block("yaml", "title=\"pubspec.yaml\" sdk=dart")), Some(DocsLanguage::Dart));
        assert_eq!(code_block_language(&block("kotlin", "")), Some(DocsLanguage::Kotlin));
        assert_eq!(code_block_language(&block("toml", "")), None);
        assert_eq!(code_block_language(&block("swift", "sdk='kotlin'")), Some(DocsLanguage::Kotlin));
        assert_eq!(code_block_language(&block("rust", "sdk=swfit")), None, "a typo is not masked by the fence tag");
    }
}
