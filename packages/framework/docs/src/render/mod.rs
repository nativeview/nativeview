//! Documentation article renderer (`DocsArticle`), `DocsMarkdownHostProvider`, `LiveDemoView`,
//! and re-exports of the shared `nativeview-markdown` AST renderers.

pub mod host;
pub mod live_demo;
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
pub use live_demo::{LiveDemoView, ModuleBentoView, MODULE_BENTO_REGISTRY_PREFIX};
pub use markdown::{
    try_use_markdown_callbacks, MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn,
    MarkdownLinkCallback, MarkdownLinkContext, MarkdownLinkContextCallback, MarkdownView,
    StreamingMarkdownHandle, StreamingMarkdownView,
};
pub use nativeview_markdown::html::focusable_mod;
pub(crate) use nativeview_markdown::html::{
    html_data_attrs_reactive, html_data_attrs_static, html_data_attrs_with, html_hard_nav_mod,
    scroll_y,
};

use nativeview_markdown::{provide_markdown_host_context, try_use_markdown_host_context};
use nativeview_mdx::{Block, CompiledPage, DirectiveBlock};
use nativeview_style::TypedStyle;
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Separator};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use crate::primitives::module::part;
use crate::primitives::platform_showcase::{PlatformShowcase, PLATFORM_SHOWCASE_TAG};
use crate::primitives::{
    page_module, page_stage, DocsLinkExt, InteractiveStage, PageModule, SplitStageLayout, ZoomNodeExt,
};
use crate::shell::{icons, Breadcrumbs};
use crate::state::{use_docs_state, DocsState};
use crate::tokens::{icon, icon_group_hover, quiet_row, text, COMPACT_MAX_PX};

/// `copied_code_key` of the article's Copy .md action.
const COPY_MARKDOWN_KEY: &str = "docs-copy-markdown";

/// Copies the page's standalone Markdown ([`page_markdown::page_markdown`]) with `Copied`
/// feedback as a quiet icon+text action (no heavy button chrome).
fn copy_markdown_button(state: DocsState, page: CompiledPage) -> Node {
    let copied = move || state.signals.copied_code_key().with(|k| k.as_deref() == Some(COPY_MARKDOWN_KEY));
    Node::new()
        .test_id(COPY_MARKDOWN_KEY)
        .group()
        .aria(AriaProps::new().role(AriaRole::Button).label("Copy page as Markdown"))
        .with(focusable_mod())
        .style(move || {
            let theme = use_theme();
            let hover_fg = theme.text.primary;
            quiet_row(&theme)
                .flex_shrink(0.0)
                .gap(5.0)
                .padding_xy(8.0, 4.0)
                .color(theme.text.secondary)
                .on_hover_with(|p| p.color(hover_fg))
        })
        .on_press(move |_| {
            let markdown =
                state.with_untracked(|s| page_markdown::page_markdown(&page, &s.config, &s.playgrounds));
            state.copy_code(COPY_MARKDOWN_KEY, &markdown);
        })
        .child(Show::new(copied, || icon(icons::CHECK, 14.0, |t| t.status.success.text)))
        .child(Show::new(move || !copied(), || {
            icon_group_hover(icons::COPY, 14.0, |t| t.text.secondary, |t| t.text.primary)
        }))
        .child(
            Text(move || if copied() { "Copied" } else { "Copy .md" })
                .show_on(MediaQuery::min_width(COMPACT_MAX_PX + 1))
                .style(move || {
                    let theme = use_theme();
                    let hover_fg = theme.text.primary;
                    text(theme.typography.label.size, 500, theme.text.secondary)
                        .on_group_hover_with(|p| p.color(hover_fg))
                }),
        )
}

/// Quiet icon+text link to the module crate's API reference, shown once the API index has the crate.
fn api_reference_link(state: DocsState, module: &PageModule) -> impl View + use<> {
    let (krate, route) = (module.crate_name(), state.config().docs_route_for_content(&module.api_route()));
    let indexed = move || {
        let _ = state.signals.api_index_rev().get();
        state.with_untracked(|s| s.api_index.crate_by_name(&krate).is_some())
    };
    Show::new(indexed, move || {
        Node::new()
            .test_id("docs-api-reference-link")
            .group()
            .style(move || {
                let theme = use_theme();
                let hover_fg = theme.text.primary;
                quiet_row(&theme)
                    .flex_shrink(0.0)
                    .gap(5.0)
                    .padding_xy(8.0, 4.0)
                    .color(theme.text.secondary)
                    .on_hover_with(|p| p.color(hover_fg))
            })
            .child(icon_group_hover(icons::BOOK_OPEN, 14.0, |t| t.text.secondary, |t| t.text.primary))
            .child(Text("API →").show_on(MediaQuery::min_width(COMPACT_MAX_PX + 1)).style(move || {
                let theme = use_theme();
                let hover_fg = theme.text.primary;
                text(theme.typography.label.size, 500, theme.text.secondary)
                    .on_group_hover_with(|p| p.color(hover_fg))
            }))
            .docs_link(route.clone(), "API reference")
    })
}

/// Quiet icon+text link to the full API reference (`/docs/api`) on the Modules Hub index.
fn all_crates_api_link(state: DocsState) -> impl View + use<> {
    let route = state.config().docs_route_for_content("/api");
    Node::new()
        .test_id("docs-all-crates-api-link")
        .group()
        .style(move || {
            let theme = use_theme();
            let hover_fg = theme.text.primary;
            quiet_row(&theme)
                .flex_shrink(0.0)
                .gap(5.0)
                .padding_xy(8.0, 4.0)
                .color(theme.text.secondary)
                .on_hover_with(|p| p.color(hover_fg))
        })
        .child(icon_group_hover(icons::BOOK_OPEN, 14.0, |t| t.text.secondary, |t| t.text.primary))
        .child(
            Text("All Crates API →")
                .show_on(MediaQuery::min_width(COMPACT_MAX_PX + 1))
                .style(move || {
                    let theme = use_theme();
                    let hover_fg = theme.text.primary;
                    text(theme.typography.label.size, 500, theme.text.secondary)
                        .on_group_hover_with(|p| p.color(hover_fg))
                }),
        )
        .docs_link(route, "All Crates API")
}

/// The module crate's name as a quiet mono pill (the `crate` part of the module's zoom).
fn crate_pill(module: &PageModule) -> Node {
    Node::new()
        .test_id("docs-module-crate")
        .style(TypedStyle::new().flex_row())
        .child(Text(module.crate_name()).style(move || {
            let theme = use_theme();
            text(theme.typography.label.size, 500, theme.text.secondary)
                .font_family(theme.typography.code.family.css())
                .padding_xy(8.0, 2.0)
                .radius(999.0)
                .bg(theme.state.hover)
        }))
        .zoom_destination(&module.zoom_key(), part::CRATE)
}

/// Renders a compiled MDX page inside an `AriaRole::Article` semantic container: header
/// (breadcrumbs, title, description, module crate and tags, and the page actions — Copy .md, and
/// API reference on module pages), then the body, beside its live stage when the page declares
/// one ([`page_stage`]).
#[component]
pub fn DocsArticle(page: CompiledPage) -> impl View {
    let state = use_docs_state();
    if try_use_markdown_host_context().is_none() {
        provide_markdown_host_context(DocsMarkdownHost::context(state));
    }
    let public_route = state.with_untracked(|s| s.config.docs_route_for_content(&page.route));
    let module = page_module(&page.route);
    let stage = page_stage(&page).map(str::to_owned);

    // The header renders the page title; a leading `# …` in the source is that title (often with
    // the crate appended, `# Haptics (`nativeview-haptics`)`), like the Markdown twin drops it.
    let body_blocks: Vec<Block> = match page.blocks.first() {
        Some(Block::Heading { level: 1, .. }) => page.blocks[1..].to_vec(),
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
    let chips: Vec<AnyView> = module
        .as_ref()
        .map(|m| AnyView::new(crate_pill(m)))
        .into_iter()
        .chain(page_badge.map(|b| AnyView::new(chip(b, true))))
        .chain(page_tags.into_iter().map(|t| AnyView::new(chip(format!("#{t}"), false))))
        .collect();
    let chips_view = (!chips.is_empty()).then(|| {
        Node::new()
            .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(6.0))
            .children(chips)
    });

    let is_hub_index = state.with_untracked(|s| s.config.sidebar_collapsed_by_default(public_route.as_str()));
    let show_description = !is_hub_index
        && !page_description.is_empty()
        && !description_repeats_opening_paragraph(&page_description, &body_blocks);
    let description_view = show_description.then(|| {
        Text(page_description)
            .test_id("docs-page-description")
            .style(move || {
                let theme = use_theme();
                text(theme.typography.docs_body.size, 400, theme.text.secondary)
                    .line_height_ratio(1.6)
            })
    });

    let title = Node::new()
        .test_id("docs-page-title")
        .aria(AriaProps::new().role(AriaRole::Heading).level(1u8))
        .style(TypedStyle::new().min_width_px(0.0).flex_shrink(1.0))
        .child(Text(page_title.clone()).style(move || {
            let theme = use_theme();
            text(theme.typography.display_sm.size + 4.0, 700, theme.text.primary)
                .line_height_ratio(1.15)
                .letter_spacing(-0.6)
                .at(
                    MediaQuery::max_width(COMPACT_MAX_PX),
                    RowPatch::new().font_size(theme.typography.display_sm.size),
                )
        }));
    let title = match &module {
        Some(m) => title.zoom_destination(&m.zoom_key(), part::TITLE),
        None => title,
    };
    let is_modules_index = page.route == "/modules";
    let actions = Node::new()
        .test_id("docs-page-actions")
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0).flex_shrink(0.0))
        .child(module.as_ref().map(|m| api_reference_link(state, m)))
        .child(is_modules_index.then(|| all_crates_api_link(state)))
        .child(copy_markdown_button(state, page));

    let auto_showcase_demo = module
        .as_ref()
        .filter(|m| {
            stage.is_none()
                && scope_prefix.trim_end_matches('/') == format!("/modules/{}", m.slug)
                && !blocks_contain_platform_showcase(&body_blocks)
                && state.demo_manifest().has_captures(&m.slug)
        })
        .map(|m| m.slug.clone());

    let anchor_reader: std::rc::Rc<dyn Fn() -> Option<String>> =
        std::rc::Rc::new(move || state.active_anchor());
    let body = if let Some(demo_id) = auto_showcase_demo {
        let split_idx = body_blocks
            .iter()
            .position(|b| matches!(b, Block::Heading { level: 2, .. }))
            .unwrap_or(body_blocks.len());
        let mut lead_blocks = body_blocks;
        let rest_blocks = lead_blocks.split_off(split_idx);
        let showcase = PlatformShowcase::new(demo_id)
            .title(Some(format!("{page_title} across platforms")));
        let lead_anchor = std::rc::Rc::clone(&anchor_reader);
        AnyView::new(
            Node::new()
                .style(move || {
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .gap(use_theme().scaled_control_px(14.0))
                })
                .child((!lead_blocks.is_empty()).then(|| {
                    BlocksView::new(lead_blocks, format!("{scope_prefix}-lead"))
                        .ensure_anchor(Some(lead_anchor))
                }))
                .child(showcase)
                .child((!rest_blocks.is_empty()).then(|| {
                    BlocksView::new(rest_blocks, scope_prefix).ensure_anchor(Some(anchor_reader))
                })),
        )
    } else {
        AnyView::new(
            BlocksView::new(body_blocks, scope_prefix).ensure_anchor(Some(anchor_reader)),
        )
    };
    let body = match stage {
        Some(stage_id) => {
            let demo_id = state.playground(&stage_id).and_then(|e| e.meta.demo_id);
            AnyView::new(SplitStageLayout::new(
                body,
                AnyView::new(
                    InteractiveStage::new(stage_id, module.as_ref().map(PageModule::zoom_key))
                        .demo_id(demo_id),
                ),
            ))
        }
        None => body,
    };

    Node::new()
        .test_id("docs-article")
        .aria(AriaProps::new().role(AriaRole::Article).label(page_title))
        .with(html_data_attrs_with(move || {
            vec![("route".to_owned(), public_route.to_string())]
        }))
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
                                .flex_wrap(FlexWrap::Wrap)
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center)
                                .gap(16.0),
                        )
                        .child(title)
                        .child(actions),
                )
                .child(description_view)
                .child(chips_view)
                .child(Separator::new().nv_style(TypedStyle::new().margin_top(12.0))),
        )
        .child(body)
}

/// Returns `true` when any block (or nested directive/component/blockquote) already renders a
/// `<PlatformShowcase>` tag so module overview pages never emit a duplicate auto-showcase.
fn blocks_contain_platform_showcase(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Component(comp) => {
            comp.name == PLATFORM_SHOWCASE_TAG || blocks_contain_platform_showcase(&comp.children)
        }
        Block::Blockquote { blocks, .. } => blocks_contain_platform_showcase(blocks),
        Block::Directive(dir) => match dir {
            DirectiveBlock::Callout { blocks, .. }
            | DirectiveBlock::Demo { blocks, .. }
            | DirectiveBlock::Custom { blocks, .. } => blocks_contain_platform_showcase(blocks),
            DirectiveBlock::Tabs { items, .. } => {
                items.iter().any(|it| blocks_contain_platform_showcase(&it.blocks))
            }
            DirectiveBlock::Steps { items, .. } => {
                items.iter().any(|it| blocks_contain_platform_showcase(&it.blocks))
            }
            DirectiveBlock::Cards { items, .. } => {
                items.iter().any(|it| blocks_contain_platform_showcase(&it.blocks))
            }
        },
        _ => false,
    })
}

/// Returns `true` when `description` substantially duplicates the opening paragraph of `body_blocks`.
fn description_repeats_opening_paragraph(description: &str, body_blocks: &[Block]) -> bool {
    let Some(Block::Paragraph { content, .. }) = body_blocks.first() else {
        return false;
    };
    let mut lead = String::new();
    collect_inline_plain_text(content, &mut lead);
    let desc_words = significant_words(description);
    if desc_words.is_empty() {
        return false;
    }
    let lead_words = significant_words(&lead);
    if lead_words.is_empty() {
        return false;
    }
    let overlap = desc_words.iter().filter(|w| lead_words.contains(*w)).count();
    overlap * 100 >= desc_words.len() * 60
}

fn collect_inline_plain_text(inlines: &[nativeview_mdx::Inline], out: &mut String) {
    use nativeview_mdx::Inline;
    for inline in inlines {
        match inline {
            Inline::Text(s) | Inline::Code(s) | Inline::Math(s) => {
                out.push_str(s);
                out.push(' ');
            }
            Inline::Strong(xs)
            | Inline::Emphasis(xs)
            | Inline::Strikethrough(xs)
            | Inline::Link { text: xs, .. } => collect_inline_plain_text(xs, out),
            _ => {}
        }
    }
}

fn significant_words(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "into", "your", "each", "over",
        "across", "under", "when", "only", "uses", "using", "their", "about", "native", "view",
        "engine", "nativeview",
    ];
    let mut words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 4 && !STOP.iter().any(|stop| w.eq_ignore_ascii_case(stop)))
        .map(|w| {
            let mut word = w.to_owned();
            word.make_ascii_lowercase();
            word
        })
        .collect();
    words.sort();
    words.dedup();
    words
}

#[cfg(test)]
mod tests {
    use nativeview_mdx::{Block, Inline};

    use super::description_repeats_opening_paragraph;

    fn para(text: &str) -> Vec<Block> {
        vec![Block::Paragraph {
            content: vec![Inline::Text(text.into())],
            line: 1,
        }]
    }

    #[test]
    fn suppresses_redundant_frontmatter_description_repeating_opening_paragraph() {
        let blocks = vec![Block::Paragraph {
            content: vec![
                Inline::Code("nativeview-desktop-menu".into()),
                Inline::Text(
                    " manages native OS menu bars, per-window menus, context menus, system tray icons, and accelerator shortcuts across macOS, Windows, and Linux."
                        .into(),
                ),
            ],
            line: 1,
        }];
        assert!(description_repeats_opening_paragraph(
            "Native OS menu bars, per-window menus, context menus, system tray icons, and keyboard accelerators.",
            &blocks
        ));
    }

    #[test]
    fn preserves_meaningful_non_duplicate_descriptions_below_60_percent() {
        // multi-window.mdx
        assert!(!description_repeats_opening_paragraph(
            "WindowManager state machine, SurfacePresentation modes, modal parent blocking, cancelable close veto, direct typed WindowCommand APIs, and native host managers across 7 platforms.",
            &para("Desktop, tablet, and browser applications frequently open inspectors, detached editors, modal sheets, and popovers alongside a primary window. packages/core/interop/src/window/ implements a deterministic multi-window state machine (WindowManager) with direct typed WindowCommand / WindowLifecycleEvent APIs shared across every host platform."),
        ));
        // shapes.mdx
        assert!(!description_repeats_opening_paragraph(
            "Give any node a custom outline with BoxShape: per-corner radii and corner styles, corner cutouts, edge notches, callouts, rounded polygons, and content clipping with clip_path.",
            &para("A node's outline is more than a corner radius. TypedStyle::border_shape takes a BoxShape that defines the node's fill, inner border, outer and inset shadows, focus outline, child clip, and hit-test area in one value. TypedStyle::clip_path clips the node's content to a second, independent shape."),
        ));
        // web-wasm-ssr.mdx
        assert!(!description_repeats_opening_paragraph(
            "nativeview-backend-web and hosts/web-shell: Option 5 structural CSS cache, semantic HTML5 SSR, zero-flicker progressive island hydration, and per-app production bundles (studio and kitchen-sink).",
            &para("packages/backends/web compiles the exact same NodeStore / NV02 pipeline to wasm32-unknown-unknown (browser DOM + CSS Flexbox/Grid + HTML5 canvas) and native Rust (static HTML5 SSR). hosts/web-shell packages it into one production bundle per app (Cargo features app-studio / app-kitchen-sink) plus a dev bundle with hot reload."),
        ));
        // media-picker embedded.mdx
        assert!(!description_repeats_opening_paragraph(
            "Mount a live zero-permission photo grid inside a view! layout using open_embedded and the nv.media_picker table.",
            &para("Tier 2 embeds the OS photo picker directly inside your own sheet, drawer, or popover rather than presenting a full-screen modal. Your app retains control over chrome, detents, tabs, and shared-element transitions while the OS renders the photo grid out-of-process with zero photo-library permissions."),
        ));
    }

    #[test]
    fn excludes_brand_tokens_and_never_suppresses_empty_significant_words() {
        let blocks = para("Welcome to Native View Engine for building nativeview desktop and mobile apps.");
        assert!(!description_repeats_opening_paragraph(
            "Native View Engine",
            &blocks
        ));
        assert!(!description_repeats_opening_paragraph(
            "Native View Engine quickstart guide for shipping apps.",
            &blocks
        ));
        assert!(!description_repeats_opening_paragraph(
            "UI API",
            &blocks
        ));
    }
}
