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
use nativeview_docs::tokens::{card_radius, control_radius, row_radius};
use nativeview_docs::{
    CustomPageRegistry, DocsRoute, DocsState, SpanGrid, focusable_mod, navigate_to, use_docs_state,
};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    Separator, Theme, external_link_modifier, link_href_modifier, with_subtle_nav_states,
};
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

define_split_view!(
    landing_page_split,
    "docs_landing",
    || LandingPage::new(),
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:landing", |reg| {
            nativeview_slider_web::register(reg);
            nativeview_progress_web::register(reg);
            reg.register(nativeview_charts_web::ChartWebSystem);
        });
        let _ = cx;
    }
);
define_split_view!(
    progress_page_split,
    "docs_progress",
    || ProgressPage::new(),
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:progress", |reg| {
            nativeview_progress_web::register(reg);
            reg.register(nativeview_charts_web::ChartWebSystem)
                .register(nativeview_gauge_web::GaugeWebSystem);
        });
        let _ = cx;
    }
);
define_split_view!(
    benchmarks_page_split,
    "docs_benchmarks",
    || BenchmarksPage::new(),
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:benchmarks", |reg| {
            nativeview_progress_web::register(reg);
            reg.register(nativeview_charts_web::ChartWebSystem)
                .register(nativeview_gauge_web::GaugeWebSystem);
        });
        let _ = cx;
    }
);
define_split_view!(examples_gallery_split, "docs_examples", || {
    ExamplesGalleryPage::new()
});
define_split_view!(download_page_split, "docs_download", || {
    download::DownloadPage::new()
});

/// Four-step typography scale shared across `/`, `/examples/`, `/download`, and benchmarks.
/// Every role scales with `theme.text_scale` and uses only weights `400`, `500`, and `600`.
pub(crate) mod typo {
    use nativeview_style::TypedStyle;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::{RowPatch, StylePatchExt};
    use nativeview_ui::Theme;

    pub(crate) fn h1(theme: &Theme) -> TypedStyle {
        TypedStyle::new()
            .font_size(36.0 * theme.text_scale)
            .font_weight(600)
            .letter_spacing(-0.6)
            .line_height_ratio(1.12)
            .color(theme.text.primary)
            .at(
                MediaQuery::max_width(959),
                RowPatch::new().font_size(28.0 * theme.text_scale),
            )
    }

    pub(crate) fn h2(theme: &Theme) -> TypedStyle {
        TypedStyle::new()
            .font_size(20.0 * theme.text_scale)
            .font_weight(600)
            .letter_spacing(-0.2)
            .line_height_ratio(1.25)
            .color(theme.text.primary)
    }

    pub(crate) fn body(theme: &Theme) -> TypedStyle {
        TypedStyle::new()
            .font_size(15.0 * theme.text_scale)
            .font_weight(400)
            .line_height_ratio(1.55)
            .color(theme.text.secondary)
    }

    pub(crate) fn small(theme: &Theme) -> TypedStyle {
        TypedStyle::new()
            .font_size(13.0 * theme.text_scale)
            .font_weight(400)
            .line_height_ratio(1.45)
            .color(theme.text.secondary)
    }
}

/// Outer frame style for hairline-divided multi-cell containers (`SpanGrid` or vertical rows).
pub(crate) fn hairline_frame_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_col()
        .radius(card_radius(theme))
        .border(1.0, theme.border.default)
        .bg(theme.border.subtle)
        .overflow_mode(Overflow::Hidden)
}

/// Hairline-divided `SpanGrid` container shared across landing pillars, showcase strips, and
/// examples applications.
pub(crate) fn hairline_grid_frame(
    state: DocsState,
    cols: u16,
    collapse_below: u16,
    cells: Vec<AnyView>,
) -> Node {
    Node::new()
        .style(move || hairline_frame_style(&state.theme()))
        .child(
            SpanGrid::new(cols)
                .gap(1.0)
                .collapse_below(collapse_below)
                .build(cells),
        )
}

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
                    reg.register(meta.route, || LazyView::from_split(landing_page_split()));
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
                            .gap(48.0)
                            .padding_bottom(64.0),
                    )
                    .child(bento::BentoArchitectureGrid::new())
                    .child(progression::DevAndBenchProgression::new())
                    .child(strip::LiveExamplesStrip::new())
                    .child(SiteFooter::new()),
            ),
        )
}

/// Clean multi-column footer shared by `/`, `/examples/`, and `/download`.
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
            "Getting started",
            &[
                ("Introduction", "/docs", false),
                ("Quickstart", "/docs/getting-started/quickstart", false),
                ("Why Native View", "/docs/getting-started/why-nativeview", false),
                ("Companion app", "/download", false),
                ("Examples", "/examples", false),
            ],
        ),
        (
            "Guides",
            &[
                ("UI components", "/docs/guides/ui-components", false),
                ("Styling and theming", "/docs/guides/styling", false),
                ("Native OS controls", "/docs/guides/native-controls", false),
                ("Routing", "/docs/guides/routing", false),
            ],
        ),
        (
            "Platforms",
            &[
                ("Platform overview", "/docs/hosts/overview", false),
                ("Apple AppKit & UIKit", "/docs/hosts/apple-ios-macos", false),
                ("Windows", "/docs/hosts/windows-rnw", false),
                ("Web & SSR", "/docs/hosts/web-wasm-ssr", false),
            ],
        ),
        (
            "Reference",
            &[
                ("Progress", "/progress", false),
                ("Benchmarks", "/benchmarks", false),
                ("Benchmark methodology", "/docs/reference/benchmarks", false),
                ("GitHub ↗", GITHUB_REPO_URL, true),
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
                    let mut mods = if is_hard {
                        hard_nav_link_mod(href)
                    } else {
                        let mut list = ModifierList::new();
                        list.push(link_href_modifier(href));
                        list
                    };
                    if is_ext {
                        mods.extend_list(external_link_modifier(raw_target));
                    }

                    AnyView::new(
                        Node::new()
                            .aria(AriaProps::new().role(AriaRole::Link))
                            .with(focusable_mod())
                            .with(mods)
                            .style(move || {
                                let theme = state.theme();
                                with_subtle_nav_states(
                                    TypedStyle::new()
                                        .padding_xy(4.0, 2.0)
                                        .radius(row_radius(&theme)),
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
                                typo::small(&theme)
                            })),
                    )
                })
                .collect();

            AnyView::new(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(10.0).min_width_px(136.0))
                    .child(Text(heading).style(move || {
                        let theme = state.theme();
                        typo::small(&theme)
                            .font_weight(600)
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
                .radius(card_radius(&theme))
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
                                                .radius(control_radius(&theme))
                                                .bg(theme.surface.subtle)
                                                .border(1.0, theme.border.default)
                                        })
                                        .child(Text("NV").style(move || {
                                            let theme = state.theme();
                                            typo::small(&theme)
                                                .font_weight(600)
                                                .color(theme.text.primary)
                                        })),
                                )
                                .child(Text("Native View Engine").style(move || {
                                    let theme = state.theme();
                                    typo::body(&theme)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                })),
                        )
                        .child(
                            Text("Build desktop, mobile, and web apps with platform-native controls, GPU canvas, and opt-in OS modules from one Rust codebase.")
                                .style(move || {
                                    let theme = state.theme();
                                    typo::small(&theme)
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
                            Text("Built with Native View Engine · Server-rendered HTML with client hydration")
                                .style(move || {
                                    let theme = state.theme();
                                    typo::small(&theme)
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
