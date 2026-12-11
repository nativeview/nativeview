//! Documentation article renderer (`DocsArticle`), `DocsMarkdownHostProvider`, `LiveDemoView`,
//! and re-exports of the shared `nativeview-markdown` AST renderers.

pub mod host;
pub mod live_demo;
pub mod module_app;
pub mod page_markdown;

pub use nativeview_markdown::{
    blocks, code_block, components, directives, inlines, math, BlocksView, CodeBlockView,
    ComponentBlockView, DirectiveBlockView, HighlightedCodeView, InlineComponentView,
    InlineMathView, InlinesView, MathBlockView,
};

/// Re-export of the standalone Markdown views from `nativeview-markdown`.
pub mod markdown {
    pub use nativeview_markdown::view::{
        try_use_markdown_callbacks, MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn,
        MarkdownLinkCallback, MarkdownLinkContext, MarkdownLinkContextCallback, MarkdownView,
        StreamingMarkdownHandle, StreamingMarkdownView,
    };
}

pub use host::{DocsMarkdownHost, DocsMarkdownHostProvider};
pub use module_app::{
    module_guides, module_zoom_key, ModuleDocApp, ModuleGuide, ModuleTab, MODULE_DOC_APP_TAG,
};
pub use live_demo::{
    try_use_module_guide_hero_context, LiveDemoView, ModuleBentoView, ModuleGuideHeroContext,
    ModuleGuideHeroView, MODULE_BENTO_REGISTRY_PREFIX, MODULE_GUIDE_HERO_REGISTRY_PREFIX,
};
pub use markdown::{
    try_use_markdown_callbacks, MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn,
    MarkdownLinkCallback, MarkdownLinkContext, MarkdownLinkContextCallback, MarkdownView,
    StreamingMarkdownHandle, StreamingMarkdownView,
};
pub(crate) use nativeview_markdown::html::{
    focusable_mod, html_data_attrs, html_data_attrs_reactive, html_hard_nav_mod, scroll_y,
};

use nativeview_markdown::{provide_markdown_host_context, try_use_markdown_host_context};
use nativeview_mdx::{Block, CompiledPage};
use nativeview_style::TypedStyle;
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Separator};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use crate::shell::{icons, Breadcrumbs};
use crate::state::{use_docs_state, DocsState};
use crate::tokens::{control, icon, surface, text, COMPACT_MAX_PX};

/// `copied_code_key` of the article's Copy .md action.
const COPY_MARKDOWN_KEY: &str = "docs-copy-markdown";

/// Copies the page's standalone Markdown ([`page_markdown::page_markdown`]) with `Copied`
/// feedback.
/// Copies `page` as Markdown, serialized only when pressed.
fn copy_markdown_button(state: DocsState, page: CompiledPage) -> Node {
    let copied = move || state.signals.copied_code_key().with(|k| k.as_deref() == Some(COPY_MARKDOWN_KEY));
    Node::new()
        .test_id(COPY_MARKDOWN_KEY)
        .aria(AriaProps::new().role(AriaRole::Button).label("Copy page as Markdown"))
        .with(focusable_mod())
        .style(move || {
            let theme = use_theme();
            control(&theme, surface::elevated(&theme)).flex_shrink(0.0).gap(6.0).padding_xy(10.0, 5.0)
        })
        .on_press(move |_| {
            let markdown =
                state.with_untracked(|s| page_markdown::page_markdown(&page, &s.config, &s.playgrounds));
            state.copy_code(COPY_MARKDOWN_KEY, &markdown);
        })
        .child(Show::new(copied, || icon(icons::CHECK, 14.0, |t| t.status.success.text)))
        .child(Show::new(move || !copied(), || icon(icons::COPY, 14.0, |t| t.text.secondary)))
        .child(
            Text(move || if copied() { "Copied" } else { "Copy .md" })
                .show_on(MediaQuery::min_width(COMPACT_MAX_PX + 1))
                .style(move || {
                    let theme = use_theme();
                    text(theme.typography.label.size, 500, theme.text.secondary)
                }),
        )
}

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

    let chip = |label: String, accent: bool| {
        Text(label).style(move || {
            let theme = use_theme();
            let (fg, bg) = if accent {
                (theme.status.accent.text, theme.status.accent.subtle)
            } else {
                (theme.text.secondary, theme.state.hover)
            };
            text(theme.typography.caption.size, 500, fg)
                .padding_xy(8.0, 2.0)
                .radius(999.0)
                .bg(bg)
        })
    };
    let chips: Vec<AnyView> = page_badge
        .map(|b| AnyView::new(chip(b, true)))
        .into_iter()
        .chain(page_tags.into_iter().map(|t| AnyView::new(chip(format!("#{t}"), false))))
        .collect();
    let chips_view = (!chips.is_empty()).then(|| {
        Node::new()
            .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0))
            .children(chips)
    });

    let description_view = (!page_description.is_empty()).then(|| {
        Text(page_description)
            .test_id("docs-page-description")
            .style(move || {
                let theme = use_theme();
                text(theme.typography.docs_body.size, 400, theme.text.secondary)
                    .line_height_ratio(1.6)
            })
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
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(12.0).padding_bottom(8.0))
                .child(Breadcrumbs::new())
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::FlexStart)
                                .gap(16.0),
                        )
                        .child(
                            Node::new()
                                .test_id("docs-page-title")
                                .aria(AriaProps::new().role(AriaRole::Heading).level(1u8))
                                .style(TypedStyle::new().min_width_px(0.0).flex_shrink(1.0))
                                .child(Text(page_title).style(move || {
                                    let theme = use_theme();
                                    text(theme.typography.display_sm.size + 4.0, 700, theme.text.primary)
                                        .line_height_ratio(1.15)
                                        .letter_spacing(-0.6)
                                        .at(
                                            MediaQuery::max_width(COMPACT_MAX_PX),
                                            RowPatch::new().font_size(theme.typography.display_sm.size),
                                        )
                                })),
                        )
                        .child(copy_markdown_button(state, page)),
                )
                .child(description_view)
                .child(chips_view)
                .child(Separator::new().nv_style(TypedStyle::new().margin_top(12.0))),
        )
        .child(BlocksView::new(body_blocks, scope_prefix))
}
