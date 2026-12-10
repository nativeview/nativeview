//! Documentation article renderer (`DocsArticle`), `DocsMarkdownHostProvider`, `LiveDemoView`,
//! and re-exports of the shared `nativeview-markdown` AST renderers.

pub mod host;
pub mod live_demo;

pub use nativeview_markdown::{
    blocks, code_block, components, directives, inlines, math, BlocksView, CodeBlockView,
    ComponentBlockView, DirectiveBlockView, HighlightedCodeView, InlineComponentView,
    InlineMathView, InlinesView, MathBlockView,
};

/// Re-export of standalone Markdown views and editor components from `nativeview-markdown`.
pub mod markdown {
    pub use nativeview_markdown::editor;
    pub use nativeview_markdown::editor::{
        active_mention_query, apply_markdown_format, apply_mention_completion,
        highlight_markdown_spans, MarkdownEditorHistory, MarkdownFormatAction,
        MarkdownHistorySnapshot, MarkdownInput, MarkdownInputMode, MarkdownMentionProvider,
        MarkdownSelection, DEFAULT_MAX_HISTORY,
    };
    pub use nativeview_markdown::view::{
        try_use_markdown_callbacks, MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn,
        MarkdownLinkCallback, MarkdownLinkContext, MarkdownLinkContextCallback, MarkdownView,
        StreamingMarkdownHandle, StreamingMarkdownView,
    };
}

pub use host::{DocsMarkdownHost, DocsMarkdownHostProvider};
pub use live_demo::LiveDemoView;
pub use markdown::{
    active_mention_query, apply_markdown_format, apply_mention_completion,
    try_use_markdown_callbacks, MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn,
    MarkdownEditorHistory, MarkdownFormatAction, MarkdownHistorySnapshot, MarkdownInput,
    MarkdownInputMode, MarkdownLinkCallback, MarkdownLinkContext, MarkdownLinkContextCallback,
    MarkdownMentionProvider, MarkdownSelection, MarkdownView, StreamingMarkdownHandle,
    StreamingMarkdownView,
};
pub(crate) use nativeview_markdown::html::{
    focusable_mod, html_data_attrs, html_data_attrs_reactive, html_hard_nav_mod, scroll_y,
};

use nativeview_markdown::{provide_markdown_host_context, try_use_markdown_host_context};
use nativeview_mdx::{Block, CompiledPage};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Separator};
use nativeview_view::{component, AriaProps, Node, Text, View};

use crate::shell::Breadcrumbs;
use crate::state::use_docs_state;

/// Renders a compiled MDX page inside an `AriaRole::Article` semantic container.
#[component]
pub fn DocsArticle(page: CompiledPage) -> impl View {
    let state = use_docs_state();
    if try_use_markdown_host_context().is_none() {
        provide_markdown_host_context(DocsMarkdownHost::context(state));
    }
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
