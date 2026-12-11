//! Native docs.rs-style Rust API reference views (`/api`, `/api/<crate>`, `/api/<crate>/<kind>.<Item>`),
//! API sidebar navigation, and inline-code quick-doc hover popovers.

pub(crate) mod code_links;
pub mod crate_page;
pub(crate) mod internals;
pub mod item;
pub(crate) mod popover;
pub mod sidebar;
pub mod signature;

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_mdx::{ApiIndex, ApiItemKind, ApiRouteMatch};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{Separator, Theme, link_href_modifier, use_theme, with_pressable_states};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component};

use crate::render::{focusable_mod, html_data_attrs};
use crate::shell::Breadcrumbs;
use crate::tokens::control_radius;
use crate::state::{navigate_to, use_docs_state};

pub use crate_page::ApiCrateView;
pub use item::ApiItemView;
pub(crate) use code_links::{repo_file_link, repo_file_url};
pub use sidebar::ApiSidebarView;
pub(crate) use signature::ApiSignatureView;

/// Semantic `(background, border, foreground)` theme colors for an [`ApiItemKind`] badge.
pub(crate) fn api_kind_tone(kind: ApiItemKind, theme: &Theme) -> (ColorRgba, ColorRgba, ColorRgba) {
    match kind {
        ApiItemKind::Struct => (
            theme.status.accent.subtle,
            theme.status.accent.border,
            theme.status.accent.text,
        ),
        ApiItemKind::Enum => (
            theme.status.warning.subtle,
            theme.status.warning.border,
            theme.status.warning.text,
        ),
        ApiItemKind::Trait => (
            theme.status.info.subtle,
            theme.status.info.border,
            theme.status.info.text,
        ),
        ApiItemKind::Function => (
            theme.status.success.subtle,
            theme.status.success.border,
            theme.status.success.text,
        ),
        ApiItemKind::Macro => (
            theme.status.danger.subtle,
            theme.status.danger.border,
            theme.status.danger.text,
        ),
        ApiItemKind::TypeAlias | ApiItemKind::Constant | ApiItemKind::Module => (
            theme.surface.subtle,
            theme.border.default,
            theme.text.secondary,
        ),
    }
}

/// Compact docs.rs-style monospace kind pill (`struct`, `enum`, `trait`, `fn`, `macro`, ...).
#[component]
pub(crate) fn ApiKindBadge(
    kind: ApiItemKind,
    /// Text instead of the kind's slug (member kinds keep their owner's tone).
    #[prop(default)]
    label: Option<&'static str>,
) -> impl View {
    Node::new()
        .style(move || {
            let theme = use_theme();
            let (bg, border, _) = api_kind_tone(kind, &theme);
            TypedStyle::new()
                .flex_shrink(0.0)
                .padding_xy(7.0, 2.0)
                .radius(5.0)
                .bg(bg)
                .border(1.0, border)
        })
        .child(Text(label.unwrap_or(kind.slug())).style(move || {
            let theme = use_theme();
            let (_, _, fg) = api_kind_tone(kind, &theme);
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .font_weight(700)
                .font_family(theme.typography.code.family.css())
                .color(fg)
        }))
}

/// Convert rustdoc shortcut intra-doc links (``[`Item::method`]``) into plain inline code spans
/// (`` `Item::method` ``) so `nativeview-mdx` renders them without literal `[` / `]` brackets and
/// our inline auto-linker links them directly to embedded `/docs/api/...` pages.
pub(crate) fn normalize_rustdoc_markdown(docs: &str) -> String {
    let mut out = String::with_capacity(docs.len());
    let mut in_fence = false;
    for (idx, line) in docs.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'['
                && i + 1 < bytes.len()
                && bytes[i + 1] == b'`'
                && let Some(close_rel) = line[i + 2..].find("`]")
            {
                let after = i + 2 + close_rel + 2;
                let followed_by_target =
                    after < bytes.len() && (bytes[after] == b'(' || bytes[after] == b'[');
                if !followed_by_target {
                    let inner = &line[i + 2..i + 2 + close_rel];
                    out.push('`');
                    out.push_str(inner);
                    out.push('`');
                    i = after;
                    continue;
                }
            }
            let ch = line[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Top-level API reference route renderer dispatched by `DocsShellRoot` on `/api` and `/api/*`.
#[component]
pub fn ApiPageView() -> impl View {
    let state = use_docs_state();

    Match::new(
        move || {
            let route = state.active_content_route().unwrap_or_default();
            let rev = state.signals.api_index_rev().get();
            (route, rev)
        },
        move |(content_route, _): &(String, u64)| {
            let index = state.with_untracked(|s| Arc::clone(&s.api_index));
            match index.lookup_route(content_route) {
                Some(ApiRouteMatch::Index) => AnyView::new(ApiIndexView::new(index)),
                Some(ApiRouteMatch::Crate { crate_idx, .. }) => {
                    AnyView::new(ApiCrateView::new(index, crate_idx))
                }
                Some(ApiRouteMatch::Item {
                    crate_idx, item, ..
                }) => {
                    let owned_item = item.clone();
                    AnyView::new(ApiItemView::new(index, crate_idx, owned_item))
                }
                None => AnyView::new(ApiNotFoundView::new(content_route.clone(), index.is_empty())),
            }
        },
    )
}

#[component]
fn ApiIndexView(index: Arc<ApiIndex>) -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let body: AnyView = if index.is_empty() {
        AnyView::new(
            Node::new()
                .test_id("docs-api-empty")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(8.0)
                        .padding(20.0)
                        .radius(control_radius(&theme))
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                })
                .child(Text("API index not generated yet.").style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.body.size)
                        .font_weight(600)
                        .color(theme.text.primary)
                }))
                .child(
                    Text("Run `cargo nv docs api` to extract public Rust API metadata into the cached api.nv-api index.")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .color(theme.text.secondary)
                        }),
                ),
        )
    } else {
        let cards: Vec<AnyView> = index
            .crates
            .iter()
            .enumerate()
            .map(|(crate_idx, krate)| {
                let item_count = index.items_for_crate(crate_idx).count();
                let target = config.docs_route_for_content(&krate.route());
                let href = config.resolve_href(target.as_str());
                let tid = format!("docs-api-crate-{}", krate.name);
                let anchor_id = format!("crate-{}", krate.name);
                let name = krate.name.clone();
                let version = format!("v{}", krate.version);
                let summary = krate.summary.clone();

                AnyView::new(
                    Node::new()
                        .test_id(tid)
                        .debug_id(anchor_id.clone())
                        .with(html_data_attrs(vec![(
                            "docs-heading-id".to_owned(),
                            anchor_id,
                        )]))
                        .aria(AriaProps::new().role(AriaRole::Link).label(name.clone()))
                        .with(focusable_mod())
                        .with(link_href_modifier(href))
                        .style(move || {
                            let theme = use_theme();
                            with_pressable_states(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_col()
                                    .gap(6.0)
                                    .padding(16.0)
                                    .radius(control_radius(&theme))
                                    .bg(theme.surface.base)
                                    .border(1.0, theme.border.default),
                                &theme,
                                theme.surface.base,
                                false,
                            )
                        })
                        .on_press(move |_| {
                            navigate_to(state, target.clone());
                        })
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .align_items(FlexAlign::Center)
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(8.0),
                                )
                                .child(Text(name).style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.docs_body.size)
                                        .font_weight(700)
                                        .font_family(theme.typography.code.family.css())
                                        .color(theme.text.link)
                                }))
                                .child(
                                    Node::new()
                                        .style(
                                            TypedStyle::new()
                                                .flex_row()
                                                .align_items(FlexAlign::Center)
                                                .gap(8.0),
                                        )
                                        .child(Text(format!("{item_count} items")).style(move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(theme.typography.caption.size)
                                                .color(theme.text.secondary)
                                        }))
                                        .child(
                                            Node::new()
                                                .style(move || {
                                                    let theme = use_theme();
                                                    TypedStyle::new()
                                                        .padding_xy(6.0, 2.0)
                                                        .radius(4.0)
                                                        .bg(theme.surface.subtle)
                                                        .border(1.0, theme.border.default)
                                                })
                                                .child(Text(version).style(move || {
                                                    let theme = use_theme();
                                                    TypedStyle::new()
                                                        .font_size(theme.typography.caption.size)
                                                        .font_family(
                                                            theme.typography.code.family.css(),
                                                        )
                                                        .color(theme.text.secondary)
                                                })),
                                        ),
                                ),
                        )
                        .child((!summary.is_empty()).then(|| {
                            Text(summary).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .color(theme.text.secondary)
                                    .line_height_ratio(1.5)
                            })
                        })),
                )
            })
            .collect();
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0))
                .children(cards),
        )
    };

    Node::new()
        .test_id("docs-api-index")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(18.0))
        .child(Breadcrumbs::new())
        .child(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(6.0))
                .child(
                    Text("API Reference")
                        .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.display_sm.size)
                                .font_weight(700)
                                .color(theme.text.primary)
                        }),
                )
                .child(
                    Text(format!("{} crates · {} items", index.crates.len(), index.items.len()))
                        .test_id("docs-api-index-counts")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .color(theme.text.secondary)
                        }),
                ),
        )
        .child(Separator::new())
        .child(body)
}

#[component]
fn ApiNotFoundView(route: String, index_empty: bool) -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let api_root = config.docs_route_for_content("/api");
    let href = config.resolve_href(api_root.as_str());
    let msg = if index_empty {
        "Loading API reference index…".to_owned()
    } else {
        format!("No API item found for `{route}`.")
    };

    Node::new()
        .test_id("docs-api-not-found")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(14.0))
        .child(Breadcrumbs::new())
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(10.0)
                        .padding(20.0)
                        .radius(control_radius(&theme))
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                })
                .child(Text(msg).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.body.size)
                        .color(theme.text.secondary)
                }))
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Link))
                        .with(focusable_mod())
                        .with(link_href_modifier(href))
                        .on_press(move |_| navigate_to(state, api_root.clone()))
                        .child(Text("← Back to API Reference").style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .font_weight(600)
                                .color(theme.text.link)
                        })),
                ),
        )
}
