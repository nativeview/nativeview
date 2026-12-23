//! Persistent cross-route stage host mounted by [`crate::shell::DocsShell`].
//!
//! Keeps [`InteractiveStage`] outside the per-route `Match::new(active_route, ...)` and keys it
//! strictly on [`StageSlot`] so navigating across sibling guide pages swaps only the left reading
//! column while the live stage stays mounted uninterrupted.

use nativeview_reactive::{on_cleanup, provide_context};
use nativeview_view::{KeepAliveSwitch, RetainPolicy};
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Match, Node, Show, Text, View, component};

use crate::api_view::ApiPageView;
use crate::primitives::stage::{
    InteractiveStage, ShellStageHost, active_stage_slot, split_stage_frame,
};
use crate::render::DocsArticle;
use crate::route::DocsRoute;
use crate::shell::{Breadcrumbs, PageFooter};
use crate::state::{DocsState, StageSlot, try_use_stage_context, use_docs_state};
use crate::tokens::{card_radius, surface};

/// Swaps the active reading-column page (API page, compiled MDX article, or empty-route notice)
/// whenever `state.active_route()` changes, caching up to 6 recently viewed pages via
/// [`KeepAliveSwitch`] (`Display::None` + suspended scope) without touching any persistent stage.
fn reading_column_view(state: DocsState) -> AnyView {
    let article_view = KeepAliveSwitch::new(
        move || {
            (
                state.active_route(),
                state.signals.api_index_rev().get(),
                state.is_current_page_loaded(),
            )
        },
        move |(_, _, loaded): &(DocsRoute, u64, bool)| {
            if state.with_untracked(|s| s.is_api_route()) {
                AnyView::new(ApiPageView::new())
            } else if !*loaded {
                let heading = state
                    .with_untracked(|s| s.current_page().map(|p| p.title.clone()))
                    .unwrap_or_default();
                AnyView::new((
                    Breadcrumbs::new(),
                    Node::new()
                        .test_id("docs-page-loading")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .gap(12.0)
                                .padding(24.0)
                                .border(1.0, theme.border.default)
                                .radius(card_radius(&theme))
                                .bg(surface::elevated(&theme))
                        })
                        .child((!heading.is_empty()).then(|| {
                            Text(heading).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.heading.size)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            })
                        }))
                        .child(Text("Loading documentation page…").style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.docs_body.size)
                                .color(theme.text.secondary)
                        })),
                ))
            } else if let Some(compiled_page) = state.with_untracked(|s| s.current_page().cloned())
            {
                AnyView::new(DocsArticle::new(compiled_page))
            } else {
                AnyView::new((
                    Breadcrumbs::new(),
                    Node::new()
                        .test_id("docs-empty-page")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding(24.0)
                                .border(1.0, theme.border.default)
                                .radius(card_radius(&theme))
                                .bg(surface::elevated(&theme))
                        })
                        .child(
                            Text("No documentation pages found for this route.").style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.docs_body.size)
                                    .color(theme.text.secondary)
                            }),
                        ),
                ))
            }
        },
    )
    .retain(RetainPolicy::new(5));

    AnyView::new((
        article_view,
        Show::new(move || !state.is_api_route(), PageFooter::new),
    ))
}

/// Renders the active article plus, when the active route resolves to a [`StageSlot`], a
/// persistent [`InteractiveStage`] keyed solely on [`StageSlot`] outside the per-route `Match`.
#[component]
pub(crate) fn PersistentStageArticle() -> impl View {
    let state = use_docs_state();
    let stage_ctx = try_use_stage_context();
    // Inform `DocsArticle`'s `SplitStageLayout` that the shell owns the persistent stage slot.
    provide_context(ShellStageHost);

    Match::new(
        move || active_stage_slot(state),
        move |slot: &Option<StageSlot>| {
            if let Some(ctx) = stage_ctx {
                on_cleanup(move || ctx.reset_slot());
            }
            match slot {
                Some(slot) => AnyView::new(split_stage_frame(
                    reading_column_view(state),
                    AnyView::new(InteractiveStage::new(
                        slot.playground_id.clone(),
                        slot.zoom_key.clone(),
                    )),
                )),
                None => reading_column_view(state),
            }
        },
    )
}
