//! 3-column responsive Fumadocs × Linear application shell (`Navbar`, `Sidebar`, `Toc`,
//! `SearchModal`, `Footer`).

pub mod footer;
pub mod icons;
pub mod navbar;
pub mod search_modal;
pub mod sidebar;
pub mod toc;
pub mod workbench;

use crate::tokens::{card_radius, surface, ARTICLE_MAX_WIDTH, DESKTOP_MIN_PX};

pub use footer::{Breadcrumbs, PageFooter};
pub use navbar::DocsNavbar;
pub use search_modal::SearchModal;
pub use sidebar::{route_test_id_slug, DocsSidebar};
pub use toc::{DocsToc, DocsTocMobile};
pub use workbench::DocsWorkbench;

use nativeview_abi::{EdgeInsets, FlexAlign};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, Scroll};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    use_is_apple_platform, use_safe_area_insets, use_shortcut, use_theme, ModFlags,
    PhysicalKeyCode, SafeAreaEdges, SafeAreaInsets, Separator, ShortcutProvider, ShortcutSpec,
    ThemeProvider,
};
use nativeview_view::{
    component, table_effect, AnyView, AriaProps, Match, Node, Show, Text, TraitValueScope, View,
};

use crate::api_view::ApiPageView;
use crate::primitives::stage::{page_has_stage, STAGE_GAP, STAGE_SPLIT_MIN_PX, STAGE_WIDTH};
use crate::render::{html_data_attrs_reactive, scroll_y, DocsArticle, DocsMarkdownHostProvider};
use crate::route::DocsRoute;
use crate::state::{use_docs_state, DocsState};

/// Wires a page scroll container to [`crate::DocsAppState`]: applies its scroll requests (new
/// entry → top, Back / Forward → restored offset, anchor jumps) and reports the offset for
/// scroll-spy and the per-history-entry scroll memory.
fn page_scroll(node: Node, state: DocsState) -> Node {
    node.with(scroll_y())
        .with(table_effect(
            move || state.requested_scroll(),
            |tx, node, &(target_y, seq)| {
                tx.edit::<Scroll>(node)
                    .requested_scroll_y(target_y)
                    .requested_scroll_seq(seq);
            },
        ))
        .on_scroll(move |cx| {
            let ev = cx.event();
            state.on_main_scroll(ev.y(), ev.height());
        })
}

#[component]
fn DocsGlobalShortcuts() -> impl View {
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
    let toggle_sidebar = move || state.toggle_sidebar();
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::Backslash),
        toggle_sidebar,
    );
    use_shortcut(
        ShortcutSpec::physical(alt_mod, PhysicalKeyCode::Backslash),
        toggle_sidebar,
    );
}

#[component]
fn DocsShellRoot() -> impl View {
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
            ARTICLE_MAX_WIDTH + 96.0
        };
        let style = TypedStyle::new()
            .width_pct(100.0)
            .max_width_px(max_w)
            .flex_col()
            .padding_insets(EdgeInsets { top: 32.0, right: 40.0, bottom: 0.0, left: 40.0 })
            .gap(20.0)
            .at(
                MediaQuery::max_width(DESKTOP_MIN_PX - 1),
                RowPatch::new().padding_insets(EdgeInsets { top: 20.0, right: 16.0, bottom: 0.0, left: 16.0 }),
            );
        if page_has_stage(state) {
            style.at(
                MediaQuery::min_width(STAGE_SPLIT_MIN_PX),
                RowPatch::new().max_width_px(ARTICLE_MAX_WIDTH + STAGE_WIDTH + STAGE_GAP + 96.0),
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
        let sidebar_collapsed = state.sidebar_collapsed();
        vec![
            ("language".to_owned(), language.to_owned()),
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

    let body_content = Match::new(
        move || state.current_custom_page().is_some(),
        move |is_custom: &bool| {
            if *is_custom {
                AnyView::new(Match::new(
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
                ))
            } else {
                let container_style = article_container_style;
                let toc_enabled_mobile = move || {
                    state
                        .current_page()
                        .is_none_or(|p| p.frontmatter.toc)
                };
                let toc_enabled_desktop = move || {
                    !page_has_stage(state)
                        && !is_wide_hub_page()
                        && state.current_page().is_none_or(|p| p.frontmatter.toc)
                };
                let article_view = Match::new(
                    move || state.active_route(),
                    move |_: &DocsRoute| {
                        if state.with_untracked(|s| s.is_api_route()) {
                            AnyView::new(ApiPageView::new())
                        } else if let Some(compiled_page) =
                            state.with_untracked(|s| s.current_page().cloned())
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
                                        Text("No documentation pages found for this route.").style(
                                            move || {
                                                let theme = use_theme();
                                                TypedStyle::new()
                                                    .font_size(theme.typography.docs_body.size)
                                                    .color(theme.text.secondary)
                                            },
                                        ),
                                    ),
                            ))
                        }
                    },
                );

                AnyView::new((
                    Show::new(move || !state.sidebar_collapsed(), || DocsSidebar::new(false)),
                    page_scroll(Node::new(), state)
                        .test_id("docs-main-scroll")
                        .aria(AriaProps::new().role(AriaRole::Main))
                        .on_layout(move |cx| {
                            let ev = cx.event();
                            state.record_main_scroll_layout(ev.y(), ev.height());
                        })
                        .style(move || {
                            let theme = use_theme();
                            let inset_border = theme.border.subtle;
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
                                    RowPatch::new()
                                        .bg(surface::elevated(&theme))
                                        .border(1.0, inset_border)
                                        .radius(12.0),
                                )
                        })
                        .child(
                            Node::new()
                                .test_id("docs-article-container")
                                .style(container_style)
                                .child(Show::new(toc_enabled_mobile, DocsTocMobile::new))
                                .child(article_view)
                                .child(Show::new(
                                    move || !state.is_api_route(),
                                    PageFooter::new,
                                )),
                        ),
                    Show::new(toc_enabled_desktop, DocsToc::new),
                ))
            }
        },
    );

    Node::new()
        .test_id("docs-root")
        .aria(AriaProps::new().label(site_title))
        .with(root_data_attrs)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .flex_col()
                .bg(theme.surface.canvas)
                .color(theme.text.primary)
        })
        // Sticky top navbar + single hairline separator
        .child(DocsNavbar::new())
        .child(Separator::new().nv_style(TypedStyle::new().flex_shrink(0.0)))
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
        .child(DocsSidebar::new(true))
        // Global ⌘K search dialog
        .child(SearchModal::new())
}

/// Full 3-column responsive Fumadocs × Linear shell wrapping the active compiled page.
#[component]
pub fn DocsShell() -> impl View {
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

    ThemeProvider::new()
        .theme(move || state.theme())
        .children(
            DocsMarkdownHostProvider::new(state).children(ShortcutProvider::new().children((
                DocsGlobalShortcuts::new(),
                DocsShellRoot::new(),
            ))),
        )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_mdx::{
        compile_site, highlight_lines_from_tokens, CodeHighlighter, CompileOptions, HighlightLine,
        HighlightTokenRef, MdxTokenKind, SiteSource,
    };
    use nativeview_reactive::provide_context;
    use nativeview_tables::tables::TextContent;
    use nativeview_view::ReactiveSurface;

    use super::DocsShell;
    use crate::{
        DocsAppState, DocsHostServices, DocsRoute, DocsSiteConfig, DocsState, DocsViewport,
        PlaygroundRegistry,
    };

    struct TestCounterHighlighter(Arc<AtomicUsize>);

    impl CodeHighlighter for TestCounterHighlighter {
        fn highlight(
            &self,
            lang_tag: Option<&str>,
            code: &str,
            highlight_lines: &[usize],
        ) -> Option<Vec<HighlightLine>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            if lang_tag != Some("rust") {
                return None;
            }
            Some(highlight_lines_from_tokens(code, highlight_lines, |emit| {
                emit(HighlightTokenRef {
                    kind: MdxTokenKind::DiffAdd,
                    text: code,
                    start: 0,
                    end: code.len(),
                });
            }))
        }
    }

    #[test]
    fn docs_shell_direct_mount_provides_ambient_highlighter_cache() {
        let calls = Arc::new(AtomicUsize::new(0));
        let hl: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&calls)));

        let mut src = SiteSource::new();
        src.insert(
            "index.mdx",
            "---\ntitle: Shell\n---\n\n<CodeGroup>\n```rust title=\"One\"\nlet a = 1;\n```\n```rust title=\"Two\"\nlet b = 2;\n```\n</CodeGroup>\n",
        );
        let site = Arc::new(compile_site(&src, &CompileOptions::default()));
        let config = DocsSiteConfig::new("Shell")
            .with_docs_prefix("/docs")
            .with_shared_code_highlighter(hl);
        let initial = DocsAppState::new(
            config,
            site,
            Arc::new(PlaygroundRegistry::new()),
            DocsHostServices::new(),
            DocsRoute::new("/docs"),
            DocsViewport::desktop_default(),
        );

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let (docs_state, _sig) = DocsState::mount_from(initial);
            provide_context(docs_state);
            DocsShell::new()
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

        let find_trigger = |surface: &ReactiveSurface, label: &str| {
            let id = surface
                .store()
                .live_nodes()
                .find(|&id| {
                    surface
                        .store()
                        .try_row::<TextContent>(id)
                        .is_some_and(|t| t.text() == label)
                })
                .expect("tab text");
            surface.store().parent(id).unwrap_or(id)
        };
        let press = |surface: &mut ReactiveSurface, id| {
            let mut batch = EventBatchBuf::with_capacity(1, 0);
            batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
            surface.dispatch_events(batch.as_validated());
        };

        let two = find_trigger(&surface, "Two");
        let one = find_trigger(&surface, "One");
        press(&mut surface, two);
        surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
        let after_both = calls.load(Ordering::Relaxed);
        assert!(after_both >= 2);

        press(&mut surface, one);
        surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
        press(&mut surface, two);
        surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
        assert_eq!(
            calls.load(Ordering::Relaxed),
            after_both,
            "DocsShell direct mount must cache highlight results via AmbientCodeHighlighter"
        );
    }

    #[test]
    fn ambient_highlighter_cache_hits_and_evicts_at_cap() {
        let calls = Arc::new(AtomicUsize::new(0));
        let hl: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&calls)));
        let ambient = crate::render::code_block::AmbientCodeHighlighter::new(Some(hl), false, false);

        // Repeated calls with same input hit cache without invoking highlighter again.
        let _ = ambient.highlight_cached(Some("rust"), "let cached = 1;", &[1]);
        let _ = ambient.highlight_cached(Some("rust"), "let cached = 1;", &[1]);
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        // Filling beyond 256 distinct entries evicts cleanly and stays bounded <= 256.
        for i in 0..300usize {
            let code = format!("let item_{i} = {i};");
            let _ = ambient.highlight_cached(Some("rust"), &code, &[]);
        }
        assert!(ambient.cache_len() <= 256);
    }

    #[test]
    fn docs_shell_does_not_reuse_mutable_ambient_highlighter_even_when_prehighlighted_matches() {
        let h1_calls = Arc::new(AtomicUsize::new(0));
        let h2_calls = Arc::new(AtomicUsize::new(0));
        let h1: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&h1_calls)));
        let h2: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&h2_calls)));

        let mut src = SiteSource::new();
        src.insert(
            "index.mdx",
            "---\ntitle: MutableIso\n---\n\n<CodeGroup>\n```rust title=\"One\"\nlet one = 1;\n```\n```rust title=\"Two\"\nlet two = 2;\n```\n</CodeGroup>\n",
        );
        let site = Arc::new(compile_site(&src, &CompileOptions::default()));
        let config = DocsSiteConfig::new("MutableIso")
            .with_docs_prefix("/docs")
            .with_shared_code_highlighter(Arc::clone(&h1));
        let initial = DocsAppState::new(
            config,
            site,
            Arc::new(PlaygroundRegistry::new()),
            DocsHostServices::new(),
            DocsRoute::new("/docs"),
            DocsViewport::desktop_default(),
        );

        let outer_ambient_slot: std::rc::Rc<
            std::cell::RefCell<Option<crate::render::code_block::AmbientCodeHighlighter>>,
        > = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_for_mount = std::rc::Rc::clone(&outer_ambient_slot);
        let h1_for_outer = Arc::clone(&h1);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            // Same Arc + same `prehighlighted_at_parse = false`, differing ONLY in `mutable = true`.
            let outer = crate::render::code_block::provide_mutable_ambient_code_highlighter(
                Some(Arc::clone(&h1_for_outer)),
                false,
            );
            *slot_for_mount.borrow_mut() = Some(outer);
            let (docs_state, _sig) = DocsState::mount_from(initial);
            provide_context(docs_state);
            DocsShell::new()
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
        assert_eq!(h1_calls.load(Ordering::Relaxed), 1);
        assert_eq!(h2_calls.load(Ordering::Relaxed), 0);

        // Mutate the outer ambient in place to H2 while DocsShell stays mounted.
        outer_ambient_slot
            .borrow()
            .as_ref()
            .expect("outer ambient")
            .sync_highlighter(Some(Arc::clone(&h2)));

        let two = surface
            .store()
            .live_nodes()
            .find(|&id| {
                surface
                    .store()
                    .try_row::<TextContent>(id)
                    .is_some_and(|t| t.text() == "Two")
            })
            .map(|id| surface.store().parent(id).unwrap_or(id))
            .expect("Two tab trigger");
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_press(SurfaceId::ROOT, two, TimestampUs::ZERO, 2.0, 2.0);
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

        assert_eq!(
            h1_calls.load(Ordering::Relaxed),
            2,
            "DocsShell must keep using its own immutable H1 ambient after outer mutable ambient swaps"
        );
        assert_eq!(
            h2_calls.load(Ordering::Relaxed),
            0,
            "mutating outer mutable ambient to H2 must not affect nested DocsShell"
        );
    }

    #[test]
    fn markdown_view_none_highlighter_isolated_from_outer_mutable_ambient_swap() {
        let h2_calls = Arc::new(AtomicUsize::new(0));
        let h2: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&h2_calls)));

        let outer_ambient_slot: std::rc::Rc<
            std::cell::RefCell<Option<crate::render::code_block::AmbientCodeHighlighter>>,
        > = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_for_mount = std::rc::Rc::clone(&outer_ambient_slot);
        let source_sig = nativeview_reactive::SharedSignal::new("Initial\n".to_owned());
        let source_for_view = source_sig.clone();

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let outer = crate::render::code_block::provide_mutable_ambient_code_highlighter(None, true);
            *slot_for_mount.borrow_mut() = Some(outer);
            let theme = nativeview_ui::ThemeConfig::new(nativeview_ui::AppBrand::Default)
                .resolve(nativeview_ui::Appearance::DARK);
            let src_sub = source_for_view.subscribe();
            let callbacks = crate::MarkdownCallbacks::new().with_custom_block(|block| {
                if matches!(
                    block,
                    nativeview_mdx::Block::Paragraph { content, .. }
                        if matches!(content.as_slice(), [nativeview_mdx::Inline::Text(t)] if t == "PROBE_CODE")
                ) {
                    Some(nativeview_view::AnyView::new(
                        crate::render::code_block::CodeBlockView::new(
                            nativeview_mdx::CodeBlock {
                                lang: Some("rust".to_owned()),
                                title: None,
                                code: "let isolated_md = 1;".to_owned(),
                                highlight_lines: Vec::new(),
                                show_line_numbers: false,
                                live: false,
                                meta: String::new(),
                                highlighted: Vec::new(),
                                line: 1,
                            },
                            "md-none-iso-cb".to_owned(),
                        ),
                    ))
                } else {
                    None
                }
            });
            nativeview_ui::ThemeProvider::new().theme(theme).children(
                crate::MarkdownView::new(move || src_sub.get())
                    .callbacks(Some(callbacks))
                    .scope_prefix("md-none-iso".to_owned()),
            )
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
        assert_eq!(h2_calls.load(Ordering::Relaxed), 0);

        // Mutate the outer mutable ambient from None -> Some(H2) while MarkdownView stays mounted.
        outer_ambient_slot
            .borrow()
            .as_ref()
            .expect("outer ambient")
            .sync_highlighter(Some(Arc::clone(&h2)));

        // Re-render a descendant CodeBlockView inside the still-mounted MarkdownView.
        source_sig.set("PROBE_CODE\n".to_owned());
        surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

        assert_eq!(
            h2_calls.load(Ordering::Relaxed),
            0,
            "mutating outer mutable ambient to H2 must not leak into mounted MarkdownView with active_highlighter=None"
        );
    }
}
