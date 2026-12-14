//! Language-aware docs: [`LangTabs`] (`<LangTabs>`: one code block per SDK language, all synced
//! to [`DocsState::language`]) and [`LanguageMenu`] (the navbar's site-wide language choice).
//!
//! `<LangTabs>` renders through the shared `nativeview-markdown` tabs view; its group key
//! ([`lang_group_key`]) carries the languages it offers, so [`crate::DocsMarkdownHost`] can map
//! the group's selection onto the one site-wide language ([`lang_group_selection`]).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_markdown::directives::TabsDirectiveView;
use nativeview_mdx::{Block, CodeBlock, TabItem};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_ui::use_theme;
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use crate::primitives::{Popover, PopoverPlacement};
use crate::render::focusable_mod;
use crate::shell::icons;
use crate::state::{navigate_to, use_docs_state, DocsLanguage, DocsState};
use crate::tokens::{control, icon, quiet_row, row_radius, surface, text, active_fill, DESKTOP_MIN_PX};

/// MDX tag of [`LangTabs`].
pub const LANG_TABS_TAG: &str = "LangTabs";

/// Group-key prefix of `<LangTabs>` groups.
const LANG_GROUP_PREFIX: &str = "nv-lang:";

/// The SDK language of a fenced block: its `sdk=<language>` meta token when present (an unknown
/// value names none, so typos surface in `nativeview-docs-site check`), else its fence tag.
#[must_use]
pub fn code_block_language(block: &CodeBlock) -> Option<DocsLanguage> {
    match block.meta.split_whitespace().find_map(|token| token.strip_prefix("sdk=")) {
        Some(value) => DocsLanguage::parse(value.trim_matches(['"', '\''])),
        None => block.lang.as_deref().and_then(DocsLanguage::parse),
    }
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

fn language_option(state: DocsState, language: DocsLanguage, close: impl Fn() + 'static) -> AnyView {
    let selected = move || state.language() == language;
    AnyView::new(
        Node::new()
            .test_id(format!("docs-language-{}", language.as_str()))
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .label(language.label())
                    .pressed(move || Some(if selected() { AriaTriState::True } else { AriaTriState::False })),
            )
            .with(focusable_mod())
            .style(move || {
                let theme = use_theme();
                let st = quiet_row(&theme).justify_content(FlexJustify::SpaceBetween).padding_xy(10.0, 7.0);
                if selected() { st.bg(active_fill(&theme)) } else { st }
            })
            .on_press(move |_| {
                select_language(state, language);
                close();
            })
            .child(Text(language.label()).style(move || {
                let theme = use_theme();
                let color = if selected() { theme.text.primary } else { theme.text.secondary };
                text(theme.typography.ui.size, if selected() { 600 } else { 500 }, color)
            }))
            .child(Show::new(selected, || icon(icons::CHECK, 14.0, |t| t.text.primary))),
    )
}

/// Navbar control choosing the SDK language of every language-aware snippet.
#[component]
pub fn LanguageMenu() -> impl View {
    let state = use_docs_state();
    let popover = Popover::new("docs-language", "SDK language")
        .trigger_label(move || Some(format!("{} — SDK language", state.language().label())))
        .width(|| 208.0)
        .placement(PopoverPlacement::BelowEnd);
    let open = popover.open_signal();
    let trigger = Node::new()
        .style(move || {
            let theme = use_theme();
            control(&theme, surface::sidebar(&theme))
                .height_px(28.0)
                .padding_xy(8.0, 0.0)
                .gap(5.0)
                .cursor(CursorKind::Pointer)
                .radius(row_radius(&theme))
        })
        .child(
            Node::new()
                .show_on(MediaQuery::max_width(DESKTOP_MIN_PX - 1))
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center))
                .child(icon(icons::CODE, 14.0, |t| t.text.secondary)),
        )
        .child(Text(move || state.language().label()).show_on(MediaQuery::min_width(DESKTOP_MIN_PX)).style(move || {
            let theme = use_theme();
            text(theme.typography.label.size, 500, theme.text.primary)
        }))
        .child(icon(icons::CHEVRON_DOWN, 12.0, |t| t.text.secondary));
    popover.build(trigger, move || {
        let options: Vec<AnyView> = DocsLanguage::ALL
            .into_iter()
            .map(|language| language_option(state, language, move || open.set(false)))
            .collect();
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0))
            .child(Text("SDK language").style(move || {
                let theme = use_theme();
                text(theme.typography.caption.size, 600, theme.text.secondary).padding_xy(10.0, 4.0)
            }))
            .children(options)
    })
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
