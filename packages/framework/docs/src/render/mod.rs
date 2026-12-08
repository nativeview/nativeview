//! Complete `nativeview-mdx` AST → `nativeview-view` renderer (`DocsArticle`, blocks, inlines,
//! code blocks, directives, and declarative MDX components).

pub mod blocks;
pub mod code_block;
pub mod components;
pub mod directives;
pub mod inlines;
pub mod live_demo;
pub mod markdown;
pub mod math;

pub use blocks::BlocksView;
pub use code_block::{CodeBlockView, HighlightedCodeView};
pub use components::{ComponentBlockView, InlineComponentView};
pub use directives::DirectiveBlockView;
pub use inlines::InlinesView;
pub use live_demo::LiveDemoView;
pub use math::{InlineMathView, MathBlockView};
pub use markdown::{
    active_mention_query, apply_markdown_format, apply_mention_completion,
    try_use_markdown_callbacks, MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn,
    MarkdownEditorHistory, MarkdownFormatAction, MarkdownHistorySnapshot, MarkdownInput,
    MarkdownInputMode, MarkdownLinkCallback, MarkdownLinkContext, MarkdownLinkContextCallback,
    MarkdownMentionProvider, MarkdownSelection, MarkdownView, StreamingMarkdownHandle,
    StreamingMarkdownView,
};

use nativeview_mdx::{Block, CompiledPage};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap, Interaction, ScrollAxes};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Separator};
use nativeview_view::{
    component, table_effect, table_fn, AnyModifier, AriaProps, IntoProp, Node, ScrollProps, Text,
    View,
};
use nativeview_web_html::{DataAttrList, HtmlDataAttrs, HtmlSemantics, SemanticElement};

use crate::shell::Breadcrumbs;
use crate::state::use_docs_state;

#[inline]
pub(crate) fn html_semantic(element: SemanticElement) -> AnyModifier {
    AnyModifier::new(table_fn(move |tx, node| {
        tx.edit::<HtmlSemantics>(node).element(Some(element));
    }))
}

#[inline]
pub(crate) fn html_data_attrs(pairs: Vec<(String, String)>) -> AnyModifier {
    AnyModifier::new(table_fn(move |tx, node| {
        if !pairs.is_empty() {
            tx.edit::<HtmlDataAttrs>(node)
                .entries(Some(&DataAttrList::from_pairs(pairs)));
        } else if tx.store().has::<HtmlDataAttrs>(node) {
            tx.detach::<HtmlDataAttrs>(node);
        }
    }))
}

#[inline]
pub(crate) fn html_data_attrs_reactive<M>(
    prop: impl IntoProp<Vec<(String, String)>, M>,
) -> AnyModifier {
    AnyModifier::new(table_effect(prop, |tx, node, pairs| {
        if !pairs.is_empty() {
            tx.edit::<HtmlDataAttrs>(node)
                .entries(Some(&DataAttrList::from_pairs(pairs.clone())));
        } else if tx.store().has::<HtmlDataAttrs>(node) {
            tx.detach::<HtmlDataAttrs>(node);
        }
    }))
}

/// Emits `data-nv-hard-nav="true"` when `hard_nav` is `true` so external/non-SPA links retain
/// native browser navigation without being swallowed by hydrated `Press` click interception.
#[inline]
pub(crate) fn html_hard_nav_mod(hard_nav: bool) -> AnyModifier {
    if hard_nav {
        html_data_attrs(vec![("nv-hard-nav".to_owned(), "true".to_owned())])
    } else {
        AnyModifier::new(())
    }
}

/// Marks a pressable node as keyboard-focusable (`Interaction::focusable = true`).
#[inline]
pub(crate) fn focusable_mod() -> AnyModifier {
    AnyModifier::new(table_fn(|tx, node| {
        tx.edit::<Interaction>(node).focusable(true);
    }))
}

/// Standard vertical scroll container modifier.
#[inline]
pub(crate) fn scroll_y() -> ScrollProps {
    ScrollProps::new().axes(ScrollAxes::Vertical)
}

/// Renders a compiled MDX page inside an `AriaRole::Article` semantic container.
#[component]
pub fn DocsArticle(page: CompiledPage) -> impl View {
    let state = use_docs_state();
    let public_route = state.with_untracked(|s| s.config.docs_route_for_content(&page.route));

    // Avoid duplicating an H1 when the page's first block already repeats `page.title`.
    let body_blocks: Vec<Block> = match page.blocks.first() {
        Some(Block::Heading { level: 1, text, .. })
            if text.trim().eq_ignore_ascii_case(page.title.trim()) =>
        {
            page.blocks[1..].to_vec()
        }
        _ => page.blocks.clone(),
    };

    let page_badge = page.frontmatter.badge.clone();
    let page_tags = page.frontmatter.tags.clone();
    let page_title = page.title.clone();
    let page_description = page.description.clone();
    let scope_prefix = page.route.clone();

    let badge_view = page_badge.map(|badge_txt| {
        Node::new()
            .style(TypedStyle::new().flex_row())
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .padding_xy(8.0, 2.0)
                            .radius(999.0)
                            .bg(theme.status.accent.subtle)
                            .border(1.0, theme.status.accent.border)
                    })
                    .child(Text(badge_txt).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .font_weight(600)
                            .color(theme.text.link)
                    })),
            )
    });

    let description_view = (!page_description.is_empty()).then(|| {
        Text(page_description)
            .test_id("docs-page-description")
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.docs_body.size)
                    .line_height_ratio(theme.typography.docs_body.line_height)
                    .color(theme.text.secondary)
            })
    });

    let tags_view = (!page_tags.is_empty()).then(|| {
        let tag_views: Vec<_> = page_tags
            .into_iter()
            .map(|tag| {
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .padding_xy(8.0, 2.0)
                            .radius(999.0)
                            .bg(theme.surface.subtle)
                            .border(1.0, theme.border.default)
                    })
                    .child(Text(format!("#{tag}")).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .color(theme.text.secondary)
                    }))
            })
            .collect();
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(6.0)
                    .padding_y(2.0),
            )
            .children(tag_views)
    });

    Node::new()
        .test_id("docs-article")
        .aria(AriaProps::new().role(AriaRole::Article).label(page_title.clone()))
        .with(html_data_attrs(vec![(
            "route".to_owned(),
            public_route.to_string(),
        )]))
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(18.0))
        .child(
            Node::new()
                .test_id("docs-article-header")
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0))
                .child(Breadcrumbs::new())
                .child(badge_view)
                .child(
                    Node::new()
                        .test_id("docs-page-title")
                        .aria(AriaProps::new().role(AriaRole::Heading).level(1u8))
                        .child(Text(page_title).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.display_sm.size)
                                .font_weight(700)
                                .line_height_ratio(theme.typography.title.line_height)
                                .color(theme.text.primary)
                                .at(
                                    MediaQuery::max_width(639),
                                    RowPatch::new().font_size(theme.typography.heading.size),
                                )
                        })),
                )
                .child(description_view)
                .child(tags_view)
                .child(Separator::new()),
        )
        .child(BlocksView::new(body_blocks, scope_prefix))
}
