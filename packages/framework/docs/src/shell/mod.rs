//! 3-column responsive Fumadocs × Linear application shell (`Navbar`, `Sidebar`, `Toc`,
//! `SearchModal`, `Footer`).

pub mod footer;
pub mod icons;
pub mod navbar;
pub mod search_modal;
pub mod sidebar;
mod stage_host;
pub mod toc;
pub mod workbench;

use crate::tokens::{surface, ARTICLE_MAX_WIDTH, DESKTOP_MIN_PX, WIDE_BLOCK_MAX_WIDTH};

pub use crate::config::DocsShellOptions;
pub use footer::{Breadcrumbs, PageFooter};
pub use navbar::DocsNavbar;
pub use search_modal::SearchModal;
pub use sidebar::{route_test_id_slug, DocsSidebar};
pub use toc::{DocsToc, DocsTocMobile};
pub use workbench::DocsWorkbench;

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, dump_scope_subtree,
    in_scope, on_activate_in_scope, untrack, with_scope_snapshot, ScopeId, Signal,
};
use nativeview_markdown::recipes::{MarkdownRecipeTheme, MarkdownThemeProvider};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, Scroll};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    use_is_apple_platform, use_safe_area_insets, use_shortcut, use_theme, FocusScopeProvider,
    ModFlags, PhysicalKeyCode, PresentationPolicy, PresentationPolicyProvider, SafeAreaEdges,
    SafeAreaInsets, Separator, ShortcutProvider, ShortcutSpec, ThemeProvider,
};
use nativeview_view::{
    component, table_effect, with_mount_cx, AnyView, AriaProps, KeepAliveSwitch, Modifier,
    MountCx, Node, RetainPolicy, Show, Text, TraitValueScope, View, DEFAULT_MAX_SNAPSHOTS,
};

use crate::primitives::stage::{
    page_has_stage, STAGE_GAP, STAGE_GAP_COMPACT, STAGE_SPLIT_MIN_PX, STAGE_WIDE_MIN_PX,
    STAGE_WIDTH, STAGE_WIDTH_COMPACT,
};
use crate::render::{html_data_attrs_reactive, scroll_y, DocsMarkdownHostProvider};
use crate::route::DocsRoute;
use crate::state::{provide_stage_context, use_docs_state, DocsState, StageContext};

/// The mounted page entry's live `(scroll y, viewport height)` signal, once it mounts.
type ActiveScrollMetrics = Rc<Cell<Option<Signal<(f32, f32)>>>>;
/// Non-reactive mirror of the active entry's `(scroll y, viewport height)` updated on every scroll
/// event without dirtying the reactive runtime; flushed into `ActiveScrollMetrics` right before
/// `dump_scope_subtree` dehydrates the entry.
type LiveScrollMetrics = Rc<Cell<(f32, f32)>>;

/// Modifier that maintains one child `ScopeId` per `history_entry_id` on a shared scroll
/// container (`docs-main-scroll` / `docs-custom-scroll`), dehydrating its `StateSlab` scroll
/// metrics via `dump_scope_subtree` on navigation and rehydrating via `with_scope_snapshot` on
/// Back / Forward without remounting persistent sibling stages.
struct EntryScopedScrollModifier {
    state: DocsState,
    active_metrics: ActiveScrollMetrics,
    live_metrics: LiveScrollMetrics,
}

impl Modifier for EntryScopedScrollModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: nativeview_store::NodeId) {
        let parent_scope = current_scope_id();
        let state = self.state;
        let active_metrics = self.active_metrics;
        let live_metrics = self.live_metrics;
        let mut mounted: Option<(u64, ScopeId)> = None;
        let mut snapshots: VecDeque<(u64, Vec<u8>)> = VecDeque::new();
        let mut local_seq: u32 = 0;
        let reactivate_tick = Signal::new_in_scope(parent_scope, 0u64);
        let mut last_reactivate_tick: u64 = 0;
        on_activate_in_scope(parent_scope, move || {
            reactivate_tick.update(|n| *n = n.wrapping_add(1));
        });

        let bump_seq = move |seq: &mut u32, tx: &mut nativeview_store::Transaction<'_>| -> u32 {
            let cur = tx
                .store()
                .try_row::<Scroll>(node)
                .map_or(0, |s| s.requested_scroll_seq());
            let next = cur.max(*seq).wrapping_add(1).max(1);
            *seq = next;
            next
        };

        let _ = cx;
        create_effect_with_payload_in_scope(parent_scope, move |payload| {
            let entry_id = state.history_entry_id();
            let tick = reactivate_tick.get();
            if mounted.is_some_and(|(id, _)| id == entry_id) {
                if tick == last_reactivate_tick {
                    return;
                }
                last_reactivate_tick = tick;
                if active_metrics.get().is_some() {
                    let (ry, rh) = live_metrics.get();
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            state.seed_restored_scroll_metrics(ry, rh);
                            let seq = bump_seq(&mut local_seq, &mut cx.tx);
                            cx.tx
                                .edit::<Scroll>(node)
                                .requested_scroll_y(Some(ry.max(0.0)))
                                .requested_scroll_seq(seq);
                        });
                    });
                }
                return;
            }
            last_reactivate_tick = tick;
            let is_initial = mounted.is_none();
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    if let Some((old_id, old_scope)) = mounted.take() {
                        if let Some(sig) = active_metrics.get() {
                            let cur = live_metrics.get();
                            if sig.peek() != cur {
                                sig.set(cur);
                            }
                        }
                        let bytes = dump_scope_subtree(old_scope);
                        if let Some(pos) = snapshots.iter().position(|(id, _)| *id == old_id) {
                            snapshots.remove(pos);
                        }
                        if snapshots.len() >= DEFAULT_MAX_SNAPSHOTS {
                            snapshots.pop_front();
                        }
                        snapshots.push_back((old_id, bytes));
                        cx.dispose_scope(old_scope);
                    }
                    let Some(child_scope) = create_child_scope(parent_scope) else {
                        return;
                    };
                    let restored_snap = snapshots
                        .iter()
                        .position(|(id, _)| *id == entry_id)
                        .and_then(|pos| snapshots.remove(pos))
                        .map(|(_, bytes)| bytes);
                    let alloc_metrics = || Signal::new((0.0f32, 0.0f32));
                    let sig = if let Some(bytes) = restored_snap.as_deref() {
                        with_scope_snapshot(child_scope, bytes, alloc_metrics)
                            .unwrap_or_else(|_| in_scope(child_scope, alloc_metrics))
                    } else {
                        in_scope(child_scope, alloc_metrics)
                    };
                    active_metrics.set(Some(sig));
                    live_metrics.set(sig.peek());
                    mounted = Some((entry_id, child_scope));

                    if is_initial {
                        return;
                    }
                    let (ry, rh) = sig.peek();
                    if restored_snap.is_some() {
                        state.seed_restored_scroll_metrics(ry, rh);
                        let seq = bump_seq(&mut local_seq, &mut cx.tx);
                        cx.tx
                            .edit::<Scroll>(node)
                            .requested_scroll_y(Some(ry.max(0.0)))
                            .requested_scroll_seq(seq);
                    } else if state.requested_scroll().0.is_none_or(|y| y == 0.0) {
                        let seq = bump_seq(&mut local_seq, &mut cx.tx);
                        cx.tx
                            .edit::<Scroll>(node)
                            .requested_scroll_y(Some(0.0))
                            .requested_scroll_seq(seq);
                    }
                });
            });
        });
    }
}

/// Wires a page scroll container to [`crate::DocsAppState`]: delegates per-entry scroll memory to
/// scoped `StateSlab` dehydration/rehydration (`EntryScopedScrollModifier`), applies explicit ToC
/// / `#anchor` scroll jumps, and reports live scroll offsets to `DocsScrollSpyState`.
fn page_scroll(node: Node, state: DocsState) -> Node {
    let active_metrics: ActiveScrollMetrics = Rc::new(Cell::new(None));
    let live_metrics: LiveScrollMetrics = Rc::new(Cell::new((0.0f32, 0.0f32)));
    let live_for_req = Rc::clone(&live_metrics);
    let live_for_scroll = Rc::clone(&live_metrics);
    let mut last_req_seq: u32 = 0;

    node.with(scroll_y().restore_scroll(false))
        .with(EntryScopedScrollModifier {
            state,
            active_metrics,
            live_metrics,
        })
        .with(table_effect(
            move || state.requested_scroll(),
            move |tx, node, &(target_y, seq)| {
                if seq != 0 && seq != last_req_seq {
                    last_req_seq = seq;
                    if let Some(y) = target_y
                        && y.is_finite()
                    {
                        let cur_h = live_for_req.get().1;
                        live_for_req.set((y.max(0.0), cur_h));
                    }
                    let next_seq = tx
                        .store()
                        .try_row::<Scroll>(node)
                        .map_or(seq, |s| s.requested_scroll_seq().max(seq).wrapping_add(1).max(1));
                    tx.edit::<Scroll>(node)
                        .requested_scroll_y(target_y)
                        .requested_scroll_seq(next_seq);
                }
            },
        ))
        .on_scroll(move |cx| {
            let ev = cx.event();
            live_for_scroll.set((ev.y().max(0.0), ev.height().max(0.0)));
            state.on_main_scroll(ev.y(), ev.height());
        })
}

#[component]
fn DocsGlobalShortcuts(#[prop(default = true)] show_sidebar: bool) -> impl View {
    let state = use_docs_state();
    let alt_mod = if use_is_apple_platform() {
        ModFlags::CTRL
    } else {
        ModFlags::META
    };
    let toggle = move || {
        let currently_open = state.with_untracked(|s| s.search_open);
        if currently_open {
            state.close_search();
        } else {
            state.open_search();
        }
    };
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        toggle,
    );
    use_shortcut(
        ShortcutSpec::physical(alt_mod, PhysicalKeyCode::KeyK).allow_in_text_input(),
        toggle,
    );
    if show_sidebar {
        let toggle_sidebar = move || {
            if state.current_custom_page().is_none() {
                state.toggle_sidebar();
            }
        };
        use_shortcut(
            ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::Backslash),
            toggle_sidebar,
        );
        use_shortcut(
            ShortcutSpec::physical(alt_mod, PhysicalKeyCode::Backslash),
            toggle_sidebar,
        );
    }
}

#[component]
fn DocsShellRoot(#[prop(default)] options: DocsShellOptions) -> impl View {
    let state = use_docs_state();
    let site_title = state.with_untracked(|s| s.config.site_title.clone());

    let is_wide_hub_page = move || {
        let route = state.active_route();
        state.with_untracked(|s| s.config.sidebar_collapsed_by_default(route.as_str()))
    };

    // Stage pages widen by the stage column where it sits beside the text; hub index pages
    // (such as `/docs/modules`) expand across the full canvas while their sidebar is collapsed.
    let article_container_style = move || {
        let max_w = if is_wide_hub_page() {
            1180.0
        } else {
            WIDE_BLOCK_MAX_WIDTH + 80.0
        };
        let style = TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .max_width_px(max_w)
            .flex_col()
            .padding_top(32.0)
            .padding_x(40.0)
            .gap(20.0)
            .at(
                MediaQuery::max_width(DESKTOP_MIN_PX - 1),
                RowPatch::new().padding_top(24.0).padding_x(20.0),
            );
        if page_has_stage(state) {
            style
                .at(
                    MediaQuery::min_width(STAGE_SPLIT_MIN_PX),
                    RowPatch::new()
                        .padding_top(32.0)
                        .padding_x(24.0)
                        .max_width_px(ARTICLE_MAX_WIDTH + STAGE_WIDTH_COMPACT + STAGE_GAP_COMPACT + 48.0),
                )
                .at(
                    MediaQuery::min_width(STAGE_WIDE_MIN_PX),
                    RowPatch::new()
                        .padding_top(40.0)
                        .padding_x(48.0)
                        .max_width_px(ARTICLE_MAX_WIDTH + STAGE_WIDTH + STAGE_GAP + 96.0),
                )
        } else {
            style
        }
    };

    let root_data_attrs = html_data_attrs_reactive(move || {
        let theme = use_theme();
        let color_scheme_attr = if theme.is_dark() { "dark" } else { "light" };
        let theme_mode_attr = state.theme_mode().as_str();
        let active_route = state.active_route().as_str().to_owned();
        let viewport_mode = state.viewport().mode_label();
        let active_anchor = state.active_anchor().unwrap_or_default();
        let anchor_nav_seq = state.anchor_nav_seq().to_string();
        let copied_code_seq = state.copied_code_seq().to_string();
        let search_source = state.search_index_source().as_str();
        let inspector = state.inspector_open();
        let look = state.platform_look().as_str();
        let reduced_motion = state.reduced_motion();
        let text_scale = format!("{:.2}", state.text_scale());
        let language = state.language().as_str();
        let locale = state.locale();
        let dir = if state.with_untracked(|s| s.config.is_locale_rtl(&locale)) {
            "rtl"
        } else {
            "ltr"
        };
        let sidebar_collapsed = state.sidebar_collapsed();
        vec![
            ("language".to_owned(), language.to_owned()),
            ("locale".to_owned(), locale),
            ("dir".to_owned(), dir.to_owned()),
            ("sidebar-collapsed".to_owned(), sidebar_collapsed.to_string()),
            ("text-scale".to_owned(), text_scale),
            ("nv-inspector".to_owned(), inspector.to_string()),
            ("platform-look".to_owned(), look.to_owned()),
            ("reduced-motion".to_owned(), reduced_motion.to_string()),
            ("theme".to_owned(), color_scheme_attr.to_owned()),
            ("theme-mode".to_owned(), theme_mode_attr.to_owned()),
            ("route".to_owned(), active_route),
            ("viewport-mode".to_owned(), viewport_mode.to_owned()),
            ("anchor".to_owned(), active_anchor),
            ("anchor-seq".to_owned(), anchor_nav_seq),
            ("copied-seq".to_owned(), copied_code_seq),
            ("search-index-source".to_owned(), search_source.to_owned()),
        ]
    });

    let body_content = KeepAliveSwitch::new(
        move || state.current_custom_page().is_some(),
        move |is_custom: &bool| {
            if *is_custom {
                AnyView::new(
                    KeepAliveSwitch::new(
                        move || state.active_route(),
                        move |route: &DocsRoute| {
                            let rendered = state
                                .with_untracked(|s| s.custom_pages.get(route.as_str()).cloned())
                                .map_or_else(AnyView::empty, |render_fn| render_fn());
                            page_scroll(Node::new(), state)
                                .test_id("docs-custom-scroll")
                                .aria(AriaProps::new().role(AriaRole::Main))
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .flex_grow(1.0)
                                        .flex_shrink(1.0)
                                        .min_height_px(0.0)
                                        .width_pct(100.0)
                                        .height_pct(100.0)
                                        .flex_col()
                                        .align_items(FlexAlign::Center)
                                        .bg(theme.surface.canvas)
                                })
                                .child(rendered)
                        },
                    )
                    .retain(RetainPolicy::new(5)),
                )
            } else {
                let container_style = article_container_style;
                let toc_enabled_desktop = move || {
                    options.show_toc
                        && !page_has_stage(state)
                        && !is_wide_hub_page()
                        && state.current_page().is_none_or(|p| p.frontmatter.toc)
                };

                AnyView::new(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                                .min_height_px(0.0)
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .flex_row(),
                        )
                        // Keep the desktop sidebar mounted and toggle `Display::None` so navigating
                        // into/out of collapsed-sidebar hub pages (e.g. `/docs/modules`) never
                        // tears down and rebuilds 50+ sidebar rows.
                        .child(options.show_sidebar.then(|| DocsSidebar::new(false)))
                        .child(
                            Node::new()
                                .test_id("docs-main-inset")
                                .style(move || {
                                    TypedStyle::new()
                                        .flex_grow(1.0)
                                        .flex_shrink(1.0)
                                        .min_width_px(0.0)
                                        .min_height_px(0.0)
                                        .height_pct(100.0)
                                        .flex_col()
                                })
                                .child(
                                    page_scroll(Node::new(), state)
                                        .test_id("docs-main-scroll")
                                        .aria(AriaProps::new().role(AriaRole::Main))
                                        .on_layout(move |cx| {
                                            let ev = cx.event();
                                            state.record_main_scroll_layout(ev.y(), ev.height());
                                        })
                                        .style(move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .flex_grow(1.0)
                                                .flex_shrink(1.0)
                                                .min_width_px(0.0)
                                                .min_height_px(0.0)
                                                .height_pct(100.0)
                                                .flex_col()
                                                .align_items(FlexAlign::Center)
                                                .bg(surface::reading(&theme))
                                                .at(
                                                    MediaQuery::min_width(DESKTOP_MIN_PX),
                                                    RowPatch::new().bg(surface::elevated(&theme)),
                                                )
                                        })
                                        .child(
                                            Node::new()
                                                .test_id("docs-article-container")
                                                .style(container_style)
                                                .child(Show::new(
                                                    move || state.is_current_page_locale_fallback(),
                                                    move || {
                                                        Node::new()
                                                            .test_id("docs-locale-fallback-notice")
                                                            .style(move || {
                                                                let theme = use_theme();
                                                                TypedStyle::new()
                                                                    .width_pct(100.0)
                                                                    .padding_xy(12.0, 8.0)
                                                                    .radius(theme.radius.md)
                                                                    .bg(theme.status.accent.subtle)
                                                                    .border(1.0, theme.status.accent.border)
                                                            })
                                                            .child(Text(move || state.ui_strings().fallback_notice).style(move || {
                                                                let theme = use_theme();
                                                                TypedStyle::new()
                                                                    .font_size(theme.typography.label.size)
                                                                    .color(theme.text.primary)
                                                            }))
                                                    },
                                                ))
                                                .child(stage_host::PersistentStageArticle::new()),
                                        ),
                                ),
                        )
                        .child(Show::new(toc_enabled_desktop, DocsToc::new)),
                )
            }
        },
    )
    .retain(RetainPolicy::new(1));

    Node::new()
        .test_id("docs-root")
        .aria(AriaProps::new().label(site_title))
        .with(root_data_attrs)
        .style(move || {
            let theme = use_theme();
            let locale = state.locale();
            let dir = if state.with_untracked(|s| s.config.is_locale_rtl(&locale)) {
                LayoutDirection::Rtl
            } else {
                LayoutDirection::Ltr
            };
            TypedStyle::new()
                .direction(dir)
                .width_pct(100.0)
                .height_pct(100.0)
                .flex_col()
                .bg(theme.surface.canvas)
                .color(theme.text.primary)
        })
        // Sticky top navbar + single hairline separator (omitted when embedded without navbar)
        .child(options.show_navbar.then(|| {
            DocsNavbar::new()
                .show_workbench(options.show_workbench)
                .inherit_theme(options.inherit_theme)
                .show_sidebar(options.show_sidebar)
        }))
        .child(options.show_navbar.then(|| Separator::new().nv_style(TypedStyle::new().flex_shrink(0.0))))
        // Body row: Full-bleed custom page OR 3-column Fumadocs layout.
        // `DocsNavbar` owns the top safe edge; consume `TOP` for body descendants and pad the
        // body container for remaining bottom + horizontal safe-area edges (home indicator / notch).
        .child(
            Node::new()
                .test_id("docs-body")
                .style(move || {
                    let theme = use_theme();
                    let safe = use_safe_area_insets()
                        .masked(SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL);
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_height_px(0.0)
                        .width_pct(100.0)
                        .flex_row()
                        .padding_insets(safe.to_edge_insets())
                        .bg(surface::sidebar(&theme))
                })
                .child(TraitValueScope::<SafeAreaInsets, _>::new(
                    move || use_safe_area_insets().consuming(SafeAreaEdges::ALL),
                    body_content,
                )),
        )
        // Mobile slide-over drawer backed by `nativeview_ui::Sheet` (top-layer `<dialog>`)
        .child(options.show_sidebar.then(|| DocsSidebar::new(true)))
        // Global ⌘K search dialog
        .child(SearchModal::new())
}

/// Docs-specific Markdown slot recipe overrides: single unified content width with 48px
/// section rhythm, tight borderless inline code, and 8px rounded code/callout frames.
fn docs_markdown_recipe_theme() -> MarkdownRecipeTheme {
    MarkdownRecipeTheme::default()
        .extend_prose(|props, slots| {
            let heading_pad = if props.major_heading {
                tw!("pt-8 pb-0")
            } else {
                tw!("pt-4 pb-0")
            };
            slots.heading = core::mem::take(&mut slots.heading).merge(heading_pad);
            slots.inline_code =
                core::mem::take(&mut slots.inline_code).merge(tw!("px-[4px] py-[1.5px] border-0 rounded-[4px]"));
        })
        .extend_code_block(|_, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-lg"));
        })
        .extend_callout(|_, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-lg"));
        })
}

/// Full 3-column responsive Fumadocs × Linear shell wrapping the active compiled page.
///
/// Pass `.options(DocsShellOptions::embedded())` when embedding inside a host application that
/// already provides root `ThemeProvider`, `FocusScopeProvider`, `PresentationPolicyProvider`, or
/// `ShortcutProvider`.
#[component]
pub fn DocsShell(#[prop(default)] options: DocsShellOptions) -> impl View {
    let state = use_docs_state();
    crate::render::code_block::provide_defer_code_highlighting(false);
    match state.with_untracked(|s| s.config.code_highlighter.clone()) {
        Some(highlighter) => {
            if !crate::render::code_block::has_matching_ambient_code_highlighter(
                Some(&highlighter),
                false,
            ) {
                crate::render::code_block::provide_ambient_code_highlighter(
                    Some(highlighter),
                    false,
                );
            }
        }
        None => {
            if crate::render::code_block::has_ambient_code_highlighter()
                && !crate::render::code_block::has_matching_ambient_code_highlighter(None, false)
            {
                crate::render::code_block::provide_ambient_code_highlighter(None, false);
            }
        }
    }

    provide_stage_context(StageContext::new(state));

    let inner = AnyView::new(
        MarkdownThemeProvider::new()
            .theme(docs_markdown_recipe_theme())
            .children(DocsMarkdownHostProvider::new(state).children(
                if options.provide_root_providers {
                    AnyView::new(ShortcutProvider::new().children((
                        DocsGlobalShortcuts::new().show_sidebar(options.show_sidebar),
                        DocsShellRoot::new().options(options),
                    )))
                } else {
                    AnyView::new((
                        DocsGlobalShortcuts::new().show_sidebar(options.show_sidebar),
                        DocsShellRoot::new().options(options),
                    ))
                },
            )),
    );

    let themed = if options.inherit_theme {
        inner
    } else {
        AnyView::new(ThemeProvider::new().theme(move || state.theme()).children(inner))
    };

    if options.provide_root_providers {
        AnyView::new(
            FocusScopeProvider::new().children(
                PresentationPolicyProvider::builder()
                    .policy(PresentationPolicy::ADAPTIVE)
                    .children(themed)
                    .build(),
            ),
        )
    } else {
        themed
    }
}

#[cfg(test)]
mod tests;
