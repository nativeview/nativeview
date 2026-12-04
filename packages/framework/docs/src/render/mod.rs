//! Complete `nativeview-mdx` AST → NV/Dioxus renderer (`DocsArticle`, blocks, inlines, code blocks, directives).

pub mod blocks;
pub mod code_block;
pub mod components;
pub mod directives;
pub mod inlines;
pub mod live_demo;

pub use blocks::BlocksView;
pub use code_block::{CodeBlockView, HighlightedCodeView};
pub use components::{ComponentBlockView, InlineComponentView};
pub use directives::DirectiveBlockView;
pub use inlines::InlinesView;
pub use live_demo::LiveDemoView;

use dioxus_core_macro::Props;
use nativeview_dioxus::prelude::*;
use nativeview_mdx::{Block, CompiledPage};
use nativeview_ui::Separator;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs, HtmlSemantics, SemanticElement};

use crate::shell::Breadcrumbs;
use crate::state::use_docs_state;

#[inline]
pub(crate) fn html_semantic(element: SemanticElement) -> TableAttr {
    table_attr_fn(move |tx, node| {
        tx.edit::<HtmlSemantics>(node).element(Some(element));
    })
}

#[inline]
pub(crate) fn html_data_attrs(pairs: Vec<(String, String)>) -> TableAttr {
    table_attr_fn(move |tx, node| {
        if !pairs.is_empty() {
            tx.edit::<HtmlDataAttrs>(node)
                .entries(Some(&DataAttrList::from_pairs(pairs.clone())));
        } else {
            tx.detach::<HtmlDataAttrs>(node);
        }
    })
}

/// Emits `data-nv-hard-nav="true"` when `hard_nav` is `true` so external/non-SPA links retain
/// native browser navigation without being swallowed by hydrated `Press` click interception.
#[inline]
pub(crate) fn html_hard_nav_attr(hard_nav: bool) -> TableAttr {
    if hard_nav {
        html_data_attrs(vec![("nv-hard-nav".to_owned(), "true".to_owned())])
    } else {
        html_data_attrs(Vec::new())
    }
}

/// Renders a compiled MDX page inside an `accessibility_role: "article"` semantic container.
#[component]
pub fn DocsArticle(page: CompiledPage) -> Element {
    let state = use_docs_state();
    let theme = nativeview_ui::use_theme();
    let snap = state.read();
    let public_route = snap.config.docs_route_for_content(&page.route);
    drop(snap);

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
    let h1_style = TypedStyle::new()
        .font_size(theme.typography.display_sm.size)
        .font_weight(700)
        .line_height_ratio(theme.typography.title.line_height)
        .color(theme.text.primary)
        .at(
            MediaQuery::max_width(639),
            RowPatch::new().font_size(theme.typography.heading.size),
        );
    let lead_style = TypedStyle::new()
        .font_size(theme.typography.docs_body.size)
        .line_height_ratio(theme.typography.docs_body.line_height)
        .color(theme.text.secondary);

    rsx! {
        view {
            test_id: "docs-article",
            accessibility_role: "article",
            accessibility_label: "{page.title}",
            nv_table: html_data_attrs(vec![("route".to_owned(), public_route.to_string())]),
            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(18.0),

            // Clean borderless article header: breadcrumb + badge + H1 + lead + Separator
            view {
                test_id: "docs-article-header",
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(10.0),

                Breadcrumbs {}

                if let Some(badge_txt) = page_badge {
                    view {
                        nv_style: TypedStyle::new().flex_row(),
                        view {
                            nv_style: TypedStyle::new()
                                .padding_xy(8.0, 2.0)
                                .radius(999.0)
                                .bg(theme.status.accent.subtle)
                                .border(1.0, theme.status.accent.border),
                            text {
                                nv_style: TypedStyle::new().font_size(theme.typography.caption.size).font_weight(600).color(theme.text.link),
                                "{badge_txt}"
                            }
                        }
                    }
                }

                view {
                    test_id: "docs-page-title",
                    accessibility_role: "heading",
                    "aria-level": "1",
                    text {
                        nv_style: h1_style,
                        "{page.title}"
                    }
                }

                if !page.description.is_empty() {
                    text {
                        test_id: "docs-page-description",
                        nv_style: lead_style,
                        "{page.description}"
                    }
                }

                if !page_tags.is_empty() {
                    view {
                        nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0).padding_y(2.0),
                        for tag in page_tags {
                            view {
                                key: "tag-{tag}",
                                nv_style: TypedStyle::new()
                                    .padding_xy(8.0, 2.0)
                                    .radius(999.0)
                                    .bg(theme.surface.subtle)
                                    .border(1.0, theme.border.default),
                                text {
                                    nv_style: TypedStyle::new().font_size(theme.typography.caption.size).color(theme.text.secondary),
                                    "#{tag}"
                                }
                            }
                        }
                    }
                }

                Separator {}
            }

            // Rendered MDX AST blocks
            BlocksView {
                blocks: body_blocks,
                scope_prefix: page.route.clone(),
            }
        }
    }
}
