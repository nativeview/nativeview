//! Linear × Vercel × Zed dark-first Landing Page (`/`), Examples Gallery (`/examples/`),
//! and shared custom-page registry (`CUSTOM_ROUTES`).

pub mod bento;
pub mod download;
pub mod examples;
mod strip;
pub mod hero;
mod hero_card;
pub mod island_page;
pub mod progression;

use std::sync::{Arc, OnceLock};

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{CustomPageRegistry, DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{Separator, link_href_modifier, with_subtle_nav_states};
#[cfg(feature = "web")]
use nativeview_view::modifier::table_fn;
use nativeview_view::{
    component, define_split_view, AnyView, AriaProps, LazyView, ModifierList, Node, Text, View,
};
#[cfg(feature = "web")]
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

use crate::benchmarks::BenchmarksPage;
use crate::progress::ProgressPage;
use crate::site::{CUSTOM_ROUTES, GITHUB_REPO_URL};

pub use examples::ExamplesGalleryPage;

define_split_view!(progress_page_split, "docs_progress", || ProgressPage::new());
define_split_view!(benchmarks_page_split, "docs_benchmarks", || {
    BenchmarksPage::new()
});
define_split_view!(examples_gallery_split, "docs_examples", || {
    ExamplesGalleryPage::new()
});
define_split_view!(download_page_split, "docs_download", || {
    download::DownloadPage::new()
});

/// Modifier list setting `<a href>` plus `data-nv-hard-nav="true"` for external / standalone WASM links.
pub(crate) fn hard_nav_link_mod(href: String) -> ModifierList {
    let mut mods = ModifierList::new();
    mods.push(link_href_modifier(href));
    #[cfg(feature = "web")]
    mods.push(table_fn(|tx, node| {
        tx.edit::<HtmlDataAttrs>(node)
            .entries(Some(&DataAttrList::from_pairs(vec![(
                "data-nv-hard-nav".to_owned(),
                "true".to_owned(),
            )])));
    }));
    mods
}

/// Build and cache the custom full-bleed page registry driven by [`CUSTOM_ROUTES`].
pub fn nv_site_custom_pages() -> Arc<CustomPageRegistry> {
    static PAGES: OnceLock<Arc<CustomPageRegistry>> = OnceLock::new();
    Arc::clone(PAGES.get_or_init(|| {
        let mut reg = CustomPageRegistry::new();
        for meta in CUSTOM_ROUTES {
            match meta.route {
                "/" => {
                    reg.register(meta.route, LandingPage::new);
                }
                "/progress" => {
                    reg.register(meta.route, || LazyView::from_split(progress_page_split()));
                }
                "/benchmarks" => {
                    reg.register(meta.route, || LazyView::from_split(benchmarks_page_split()));
                }
                "/examples" => {
                    reg.register(meta.route, || LazyView::from_split(examples_gallery_split()));
                }
                "/examples/studio" => {
                    reg.register(meta.route, || {
                        island_page::ExampleIslandPage::new("studio")
                    });
                }
                "/examples/kitchen-sink" => {
                    reg.register(meta.route, || {
                        island_page::ExampleIslandPage::new("kitchen-sink")
                    });
                }
                "/download" => {
                    reg.register(meta.route, || LazyView::from_split(download_page_split()));
                }
                _ => {}
            }
        }
        Arc::new(reg)
    }))
}

/// Public Landing Page rendered at `/` inside the unified `nativeview-docs` shell.
#[component]
pub fn LandingPage() -> impl View {
    let state = use_docs_state();

    let band_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_col()
        .align_items(FlexAlign::Center)
        .padding_x(32.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().padding_xy(16.0, 0.0),
        );

    Node::new()
        .test_id("landing-page")
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .align_items(FlexAlign::Center)
                .bg(theme.surface.canvas)
                .color(theme.text.primary)
        })
        .child(
            Node::new()
                .test_id("landing-hero-glow")
                .style(band_style.clone())
                .child(hero::LandingHero::new()),
        )
        .child(
            Node::new().style(band_style).child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .max_width_px(1180.0)
                            .flex_col()
                            .gap(56.0)
                            .padding_bottom(64.0),
                    )
                    .child(bento::BentoArchitectureGrid::new())
                    .child(progression::DevAndBenchProgression::new())
                    .child(strip::LiveExamplesStrip::new())
                    .child(SiteFooter::new()),
            ),
        )
}

/// Compact pill badge used across Landing and Examples sections.
#[component]
pub(crate) fn PillBadge(
    label: String,
    #[prop(default = false)] accent: bool,
    #[prop(default = false)] secondary: bool,
) -> impl View {
    let state = use_docs_state();

    Node::new()
        .style(move || {
            let theme = state.theme();
            let (bg, border) = if accent {
                (theme.status.accent.subtle, theme.status.accent.border)
            } else {
                (theme.surface.subtle, theme.border.default)
            };
            TypedStyle::new()
                .flex_shrink(0.0)
                .padding_xy(9.0, 3.0)
                .radius(999.0)
                .bg(bg)
                .border(1.0, border)
        })
        .child(Text(label).style(move || {
            let theme = state.theme();
            let fg = if accent {
                theme.status.accent.text
            } else if secondary {
                theme.status.info.text
            } else {
                theme.text.secondary
            };
            TypedStyle::new()
                .font_size(11.0)
                .font_weight(600)
                .color(fg)
        }))
}

/// Clean multi-column footer shared by `/` and `/examples/`.
#[component]
pub(crate) fn SiteFooter() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let footer_top_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .justify_content(FlexJustify::SpaceBetween)
        .gap(28.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());
    let footer_cols_row = TypedStyle::new()
        .flex_grow(1.0)
        .flex_row()
        .justify_content(FlexJustify::SpaceBetween)
        .gap(20.0)
        .flex_wrap(FlexWrap::Wrap)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());

    type FooterLink = (&'static str, &'static str, bool);
    let columns: [(&'static str, &[FooterLink]); 4] = [
        (
            "Getting Started",
            &[
                ("Introduction", "/docs", false),
                ("Quickstart", "/docs/getting-started/quickstart", false),
                ("Why NV?", "/docs/getting-started/why-nativeview", false),
                ("Download Companion", "/download", false),
                ("Live Examples", "/examples", false),
            ],
        ),
        (
            "Architecture",
            &[
                ("Modular C ABI", "/docs/architecture/modular-c-abi", false),
                (
                    "CommandBuffer & Events",
                    "/docs/architecture/command-buffer-and-events",
                    false,
                ),
                ("Scene ABI", "/docs/architecture/scene-abi", false),
                ("Hot Reload & Pairing", "/docs/architecture/hot-reload", false),
            ],
        ),
        (
            "Hosts (All 12)",
            &[
                ("Platform Matrix", "/docs/hosts/overview", false),
                ("Apple AppKit & UIKit", "/docs/hosts/apple-ios-macos", false),
                ("Windows RNW & D2D", "/docs/hosts/windows-rnw", false),
                ("Web & SSR", "/docs/hosts/web-wasm-ssr", false),
            ],
        ),
        (
            "Reference",
            &[
                ("Live Progress", "/progress", false),
                ("Live Benchmarks", "/benchmarks", false),
                ("Benchmark Methodology", "/docs/reference/benchmarks", false),
                ("GitHub Repository ↗", GITHUB_REPO_URL, true),
            ],
        ),
    ];

    let col_views: Vec<AnyView> = columns
        .into_iter()
        .map(|(heading, links)| {
            let link_views: Vec<AnyView> = links
                .iter()
                .map(|(label, raw_target, hard_nav)| {
                    let is_ext = raw_target.starts_with("https://");
                    let href = if is_ext {
                        (*raw_target).to_string()
                    } else if *hard_nav {
                        resolve_example_app_href(&config.base_path, raw_target)
                    } else {
                        config.resolve_href(raw_target)
                    };
                    let spa_target = (!is_ext && !*hard_nav).then(|| DocsRoute::new(raw_target));
                    let is_hard = *hard_nav || is_ext;
                    let mods = if is_hard {
                        hard_nav_link_mod(href)
                    } else {
                        let mut list = ModifierList::new();
                        list.push(link_href_modifier(href));
                        list
                    };

                    AnyView::new(
                        Node::new()
                            .aria(AriaProps::new().role(AriaRole::Link))
                            .with(mods)
                            .style(move || {
                                let theme = state.theme();
                                with_subtle_nav_states(
                                    TypedStyle::new().padding_xy(4.0, 2.0).radius(4.0),
                                    &theme,
                                    false,
                                )
                            })
                            .on_press(move |_| {
                                if let Some(ref rt) = spa_target {
                                    navigate_to(state, rt.clone());
                                }
                            })
                            .child(Text(*label).style(move || {
                                let theme = state.theme();
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .color(theme.text.secondary)
                            })),
                    )
                })
                .collect();

            AnyView::new(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(10.0).min_width_px(136.0))
                    .child(Text(heading).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(700)
                            .color(theme.text.primary)
                    }))
                    .child(
                        Node::new()
                            .style(TypedStyle::new().flex_col().gap(7.0))
                            .children(link_views),
                    ),
            )
        })
        .collect();

    Node::new()
        .test_id("landing-footer")
        .aria(AriaProps::new().role(AriaRole::ContentInfo))
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(28.0)
                .border(1.0, theme.border.default)
                .radius(14.0)
                .padding(28.0)
                .bg(theme.surface.base)
        })
        .child(
            Node::new()
                .style(footer_top_row)
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(10.0).max_width_px(280.0))
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0),
                                )
                                .child(
                                    Node::new()
                                        .style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .padding_xy(7.0, 3.0)
                                                .radius(6.0)
                                                .bg(theme.status.accent.subtle)
                                                .border(1.0, theme.status.accent.border)
                                        })
                                        .child(Text("NV").style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(11.0)
                                                .font_weight(700)
                                                .color(theme.text.link)
                                        })),
                                )
                                .child(Text("Native View Engine").style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(15.0)
                                        .font_weight(700)
                                        .color(theme.text.primary)
                                })),
                        )
                        .child(
                            Text("Binary Rust + C++20 multi-backend UI runtime driving real native views, GPU Skia canvases, and interactive Web & server-rendered output from one codebase.")
                                .style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(13.0)
                                        .color(theme.text.secondary)
                                        .line_height_ratio(1.5)
                                }),
                        ),
                )
                .child(Node::new().style(footer_cols_row).children(col_views)),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
                .child(Separator::new())
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::Center)
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(8.0),
                        )
                        .child(
                            Text("Rendered 100% with Native View Engine · Semantic HTML5 SSR + Instant Server-Rendered Hydration")
                                .style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .color(theme.text.secondary)
                                }),
                        ),
                ),
        )
}

/// Build a trailing-slash href for standalone lazy-loaded example apps (`/examples/studio/`, `/examples/kitchen-sink/`).
pub(crate) fn resolve_example_app_href(base_path: &str, app_path: &str) -> String {
    let clean_base = base_path.trim().trim_matches('/');
    let clean_app = app_path.trim().trim_matches('/');
    if clean_base.is_empty() {
        format!("/{clean_app}/")
    } else {
        format!("/{clean_base}/{clean_app}/")
    }
}
