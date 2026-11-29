//! 3-column responsive Fumadocs × Linear application shell (`Navbar`, `Sidebar`, `Toc`, `SearchModal`, `Footer`).

pub mod footer;
pub mod navbar;
pub mod search_modal;
pub mod sidebar;
pub mod toc;

pub use footer::{Breadcrumbs, PageFooter};
pub use navbar::DocsNavbar;
pub use search_modal::SearchModal;
pub use sidebar::{DocsSidebar, route_test_id_slug};
pub use toc::{DocsToc, DocsTocMobile};

use nve_abi::EdgeInsets;
use nve_dioxus::prelude::*;
use nve_ui::{
    use_shortcut, ModFlags, NamedShortcutKey, PhysicalKeyCode, Separator, ShortcutProvider,
    ShortcutSpec, ThemeProvider,
};

use crate::render::DocsArticle;
use crate::state::use_docs_state;

#[component]
fn DocsGlobalShortcuts() -> Element {
    let mut state = use_docs_state();
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            let currently_open = state.read().search_open;
            if currently_open {
                state.write().close_search();
            } else {
                state.write().open_search();
            }
        },
    );
    use_shortcut(
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape).allow_in_text_input(),
        move || {
            let mut s = state.write();
            if s.search_open {
                s.close_search();
            } else if s.mobile_drawer_open {
                s.set_mobile_drawer(false);
            }
        },
    );
    rsx! {}
}

/// Full 3-column responsive Fumadocs × Linear shell wrapping the active compiled page.
#[component]
pub fn DocsShell() -> Element {
    let state = use_docs_state();
    let snap = state.read();
    let ui_theme = snap.theme();
    let (trait_scale, is_scoped) =
        nve_dioxus::traits::use_trait_with_source::<nve_dioxus::traits::TextScale>();
    let theme = if is_scoped {
        ui_theme.apply_scoped_text_scale(trait_scale)
    } else {
        ui_theme.apply_trait_text_scale(trait_scale)
    };
    let viewport = snap.viewport;
    let viewport_mode = viewport.mode_label();
    let site_title = snap.config.site_title.clone();
    let active_route = snap.active_route.as_str().to_string();
    let active_anchor = snap.active_anchor.clone().unwrap_or_default();
    let anchor_nav_seq = snap.anchor_nav_seq.to_string();
    let copied_code_seq = snap.copied_code_seq.to_string();
    let search_source = snap.search_index_source().as_str();
    let custom_page = snap.custom_pages.get(&active_route).cloned();
    let page = if custom_page.is_none() {
        snap.current_page().cloned()
    } else {
        None
    };
    let page_toc_enabled = page.as_ref().is_none_or(|p| p.frontmatter.toc);
    let color_scheme_attr = if theme.is_dark() { "dark" } else { "light" };
    let theme_mode_attr = snap.theme_mode().as_str();
    drop(snap);

    let article_container_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(820.0)
        .flex_col()
        .padding_xy(40.0, 32.0)
        .gap(20.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().padding_insets(EdgeInsets::symmetric(20.0, 16.0)),
        );

    rsx! {
        ThemeProvider {
            theme: ui_theme,
            ShortcutProvider {
                DocsGlobalShortcuts {}
                view {
                    test_id: "docs-root",
                    accessibility_label: "{site_title}",
                    nve_table: crate::render::html_data_attrs(vec![
                        ("theme".to_owned(), color_scheme_attr.to_owned()),
                        ("theme-mode".to_owned(), theme_mode_attr.to_owned()),
                        ("route".to_owned(), active_route.clone()),
                        ("viewport-mode".to_owned(), viewport_mode.to_owned()),
                        ("anchor".to_owned(), active_anchor),
                        ("anchor-seq".to_owned(), anchor_nav_seq),
                        ("copied-seq".to_owned(), copied_code_seq),
                        ("search-index-source".to_owned(), search_source.to_owned()),
                    ]),
                    nve_style: TypedStyle::new()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .flex_col()
                        .bg(theme.surface.canvas)
                        .color(theme.text.primary),

                    // Sticky top navbar + single hairline separator (zero 4-sided border hacks)
                DocsNavbar {}
                Separator { nve_style: Some(TypedStyle::new().flex_shrink(0.0)) }

                // Body row: Full-bleed custom page OR 3-column Fumadocs layout
                view {
                    test_id: "docs-body",
                    nve_style: TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .width_pct(100.0)
                        .flex_row()
                        .bg(theme.surface.canvas),

                    if let Some(render_custom) = custom_page {
                        scrollview {
                            test_id: "docs-custom-scroll",
                            accessibility_role: "main",
                            nve_style: TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .flex_col()
                                .align_items(FlexAlign::Center)
                                .bg(theme.surface.canvas),
                            {render_custom()}
                        }
                    } else {
                        DocsSidebar { mobile_overlay: false }

                        // Center content scroll column
                        scrollview {
                            test_id: "docs-main-scroll",
                            accessibility_role: "main",
                            nve_style: TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                                .height_pct(100.0)
                                .flex_col()
                                .bg(theme.surface.canvas),
                            view {
                                test_id: "docs-article-container",
                                nve_style: article_container_style,

                                if page_toc_enabled {
                                    DocsTocMobile {}
                                }

                                if let Some(compiled_page) = page {
                                    DocsArticle { page: compiled_page }
                                } else {
                                    Breadcrumbs {}
                                    view {
                                        test_id: "docs-empty-page",
                                        nve_style: TypedStyle::new()
                                            .padding(24.0)
                                            .border(1.0, theme.border.default)
                                            .radius(10.0)
                                            .bg(theme.surface.base),
                                        text {
                                            nve_style: TypedStyle::new().font_size(theme.typography.docs_body.size).color(theme.text.secondary),
                                            "No documentation pages found for this route."
                                        }
                                    }
                                }

                                PageFooter {}
                            }
                        }

                        if page_toc_enabled {
                            DocsToc {}
                        }
                    }
                }

                // Mobile slide-over drawer backed by `nve_ui::Sheet` (top-layer `<dialog>`)
                DocsSidebar { mobile_overlay: true }

                // Global ⌘K search dialog
                SearchModal {}
                }
            }
        }
    }
}
