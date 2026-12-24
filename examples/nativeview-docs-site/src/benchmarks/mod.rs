//! Live `/benchmarks` Dashboard & reusable interactive benchmark explorer powered 100% by
//! L4 `nativeview_ui::ChartView`, `nativeview_ui::Gauge`, `nativeview_ui::Progress`, and `nativeview_ui::Table` directly
//! from `benchmarks/baseline.json` and `benchmarks/history.jsonl`.

pub mod codec;
pub mod data;
mod explorer;
mod table;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    Badge, BadgeVariant, Gauge, GaugeStyle, Progress, link_href_modifier, with_pressable_states,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use crate::landing::SiteFooter;
use data::{
    BenchCategory, KITCHEN_SINK_BROTLI_BUDGET_KIB, STUDIO_BROTLI_BUDGET_KIB, benchmarks_data_rev,
    benchmarks_dataset, format_metric_value, format_ns, friendly_deterministic_label,
    latest_deterministic_metrics, lookup_baseline, wasm_budget_summary_for,
};
use table::BenchmarkMetricsTable;

pub use explorer::BenchmarkExplorerPanel;

/// Full-bleed `/benchmarks` Dashboard page rendered inside the unified `nativeview-docs` shell.
#[component]
pub fn BenchmarksPage() -> impl View {
    let rev = benchmarks_data_rev().subscribe();
    Match::new(move || rev.get(), |_: &u64| AnyView::new(BenchmarksPageInner::new()))
}

#[component]
fn BenchmarksPageInner() -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let ds = benchmarks_dataset();

    let meth_href = config.resolve_href("/docs/reference/benchmarks");
    let prog_href = config.resolve_href("/progress");
    let get_iface = lookup_baseline(&ds, "rust::abi/nv_get_interface/lookup_interface")
        .map_or_else(|| "—".to_owned(), |e| format_ns(e.median_ns));
    let cxx_dirty = lookup_baseline(&ds, "cxx::scene_read_dirty_10_of_1000")
        .map_or_else(|| "—".to_owned(), |e| format_ns(e.median_ns));
    let ssr_100 = lookup_baseline(&ds, "rust::backend_web/render_html_100_rows")
        .map_or_else(|| "—".to_owned(), |e| format_ns(e.median_ns));
    let taffy_1k = lookup_baseline(&ds, "rust::backend_headless/taffy_layout/initial_rows/1000")
        .map_or_else(|| "—".to_owned(), |e| format_ns(e.median_ns));
    let det_metrics = latest_deterministic_metrics(&ds);
    let wasm_budget = wasm_budget_summary_for(&ds);
    let within_budget = wasm_budget.is_within_budget();
    let wasm_tint = move || {
        let theme = state.theme();
        if within_budget {
            theme.status.success.text
        } else {
            theme.status.danger.text
        }
    };

    let det_badges: Vec<AnyView> = det_metrics
        .iter()
        .map(|m| {
            let label = friendly_deterministic_label(&m.key);
            let formatted = format_metric_value(m.value, &m.unit);
            AnyView::new(Badge::new(format!("{label}: {formatted}")).variant(BadgeVariant::Neutral))
        })
        .collect();
    let det_section = (!det_badges.is_empty()).then(|| {
        Node::new()
            .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0))
            .children(det_badges)
    });

    let band_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_col()
        .align_items(FlexAlign::Center)
        .padding_x(32.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().padding_xy(16.0, 0.0),
        );
    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(16.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());

    Node::new()
        .test_id("benchmarks-page")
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
            Node::new().style(band_style).child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .max_width_px(1180.0)
                            .flex_col()
                            .gap(28.0)
                            .padding_top(36.0)
                            .padding_bottom(64.0),
                    )
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::FlexEnd)
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(16.0),
                            )
                            .child(
                                Node::new()
                                    .style(TypedStyle::new().flex_col().gap(8.0).max_width_px(760.0))
                                    .child(
                                        Node::new()
                                            .style(
                                                TypedStyle::new()
                                                    .flex_row()
                                                    .align_items(FlexAlign::Center)
                                                    .flex_wrap(FlexWrap::Wrap)
                                                    .gap(8.0),
                                            )
                                            .child(
                                                Badge::new(format!(
                                                    "Snapshot {}",
                                                    ds.generated_at
                                                ))
                                                .variant(BadgeVariant::Accent),
                                            )
                                            .child(
                                                Badge::new(ds.machine.clone())
                                                    .variant(BadgeVariant::Neutral),
                                            )
                                            .child(
                                                Badge::new(format!(
                                                    "{} Live Metrics",
                                                    ds.baseline.len()
                                                ))
                                                .variant(BadgeVariant::Success),
                                            ),
                                    )
                                    .child(
                                        Node::new()
                                            .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                                            .child(Text("Live Benchmarks & Performance").style(
                                                move || {
                                                    TypedStyle::new()
                                                        .font_size(34.0)
                                                        .font_weight(800)
                                                        .color(state.theme().text.primary)
                                                },
                                            )),
                                    )
                                    .child(
                                        Text("Real measured medians across Rust Criterion, C++20 SceneReader, deterministic NV02 wire codecs, and WASM Brotli release budgets — compiled directly from benchmarks/baseline.json and benchmarks/history.jsonl.")
                                            .style(move || {
                                                TypedStyle::new()
                                                    .font_size(14.0)
                                                    .color(state.theme().text.secondary)
                                                    .line_height_ratio(1.55)
                                            }),
                                    ),
                            )
                            .child(
                                Node::new()
                                    .style(
                                        TypedStyle::new()
                                            .flex_row()
                                            .flex_wrap(FlexWrap::Wrap)
                                            .gap(8.0),
                                    )
                                    .child(
                                        Node::new()
                                            .test_id("bench-to-methodology-link")
                                            .aria(AriaProps::new().role(AriaRole::Link))
                                            .with(link_href_modifier(meth_href))
                                            .style(move || {
                                                let theme = state.theme();
                                                with_pressable_states(
                                                    TypedStyle::new()
                                                        .padding_xy(13.0, 8.0)
                                                        .radius(8.0)
                                                        .bg(theme.surface.base)
                                                        .border(1.0, theme.border.default),
                                                    &theme,
                                                    theme.surface.base,
                                                    false,
                                                )
                                            })
                                            .on_press(move |_| {
                                                navigate_to(
                                                    state,
                                                    DocsRoute::new("/docs/reference/benchmarks"),
                                                );
                                            })
                                            .child(Text("Methodology Docs").style(move || {
                                                TypedStyle::new()
                                                    .font_size(13.0)
                                                    .font_weight(600)
                                                    .color(state.theme().text.primary)
                                            })),
                                    )
                                    .child(
                                        Node::new()
                                            .test_id("bench-to-progress-link")
                                            .aria(AriaProps::new().role(AriaRole::Link))
                                            .with(link_href_modifier(prog_href))
                                            .style(move || {
                                                let theme = state.theme();
                                                with_pressable_states(
                                                    TypedStyle::new()
                                                        .padding_xy(13.0, 8.0)
                                                        .radius(8.0)
                                                        .bg(theme.surface.base)
                                                        .border(1.0, theme.border.default),
                                                    &theme,
                                                    theme.surface.base,
                                                    false,
                                                )
                                            })
                                            .on_press(move |_| {
                                                navigate_to(state, DocsRoute::new("/progress"));
                                            })
                                            .child(Text("Project Progress →").style(move || {
                                                TypedStyle::new()
                                                    .font_size(13.0)
                                                    .font_weight(600)
                                                    .color(state.theme().text.link)
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        Node::new()
                            .style(mobile_col_row)
                            .child(
                                Node::new()
                                    .style(
                                        TypedStyle::new()
                                            .flex_grow(2.0)
                                            .flex_basis_pct(0.0)
                                            .min_width_px(0.0)
                                            .flex_row()
                                            .flex_wrap(FlexWrap::Wrap)
                                            .gap(12.0),
                                    )
                                    .child(BenchKpi::new(
                                        "C ABI vtable lookup",
                                        get_iface,
                                        "rust::abi/nv_get_interface",
                                    ))
                                    .child(BenchKpi::new(
                                        "C++ SceneReader dirty 10/1k",
                                        cxx_dirty,
                                        "cxx::scene_read_dirty_10_of_1000",
                                    ))
                                    .child(BenchKpi::new(
                                        "Web HTML5 SSR (100 rows)",
                                        ssr_100,
                                        "rust::backend_web/render_html_100",
                                    ))
                                    .child(BenchKpi::new(
                                        "Taffy Flexbox (1,000 rows)",
                                        taffy_1k,
                                        "rust::backend_headless/taffy_layout",
                                    )),
                            )
                            .child(
                                Node::new()
                                    .test_id("bench-wasm-budget-card")
                                    .style(move || {
                                        let theme = state.theme();
                                        TypedStyle::new()
                                            .flex_1()
                                            .min_width_px(260.0)
                                            .flex_col()
                                            .justify_content(FlexJustify::SpaceBetween)
                                            .gap(12.0)
                                            .padding(18.0)
                                            .radius(14.0)
                                            .bg(theme.surface.base)
                                            .border(1.0, theme.border.default)
                                    })
                                    .child(
                                        Node::new()
                                            .style(
                                                TypedStyle::new()
                                                    .flex_row()
                                                    .justify_content(FlexJustify::SpaceBetween)
                                                    .align_items(FlexAlign::Center)
                                                    .gap(12.0),
                                            )
                                            .child(
                                                Node::new()
                                                    .style(TypedStyle::new().flex_col().gap(3.0))
                                                    .child(Text("WASM Release Budget").style(
                                                        move || {
                                                            TypedStyle::new()
                                                                .font_size(14.0)
                                                                .font_weight(700)
                                                                .color(state.theme().text.primary)
                                                        },
                                                    ))
                                                    .child(
                                                        Text(format!(
                                                            "Studio {:.1} KiB {} / {:.0} KiB target",
                                                            wasm_budget.measured_kib,
                                                            wasm_budget.compression,
                                                            wasm_budget.budget_kib
                                                        ))
                                                        .style(move || {
                                                            TypedStyle::new()
                                                                .font_size(12.0)
                                                                .color(state.theme().text.secondary)
                                                        }),
                                                    )
                                                    .child(
                                                        Text(wasm_budget.status_label()).style(
                                                            move || {
                                                                TypedStyle::new()
                                                                    .font_size(11.0)
                                                                    .font_weight(600)
                                                                    .color(wasm_tint())
                                                            },
                                                        ),
                                                    ),
                                            )
                                            .child(
                                                Gauge::new(wasm_budget.measured_kib)
                                                    .test_id("bench-wasm-gauge")
                                                    .min(0.0)
                                                    .max(wasm_budget.budget_kib)
                                                    .style(GaugeStyle::CircularCapacity)
                                                    .label("WASM Size")
                                                    .value_text(format!("{:.0}%", wasm_budget.pct()))
                                                    .tint(move || Some(wasm_tint())),
                                            ),
                                    )
                                    .child(
                                        Node::new()
                                            .style(TypedStyle::new().flex_col().gap(6.0))
                                            .child(
                                                Text(format!(
                                                    "Brotli caps: Studio {STUDIO_BROTLI_BUDGET_KIB:.1} KiB · Kitchen Sink {KITCHEN_SINK_BROTLI_BUDGET_KIB:.1} KiB"
                                                ))
                                                .style(move || {
                                                    TypedStyle::new()
                                                        .font_size(11.0)
                                                        .color(state.theme().text.secondary)
                                                }),
                                            )
                                            .child(
                                                Progress::new()
                                                    .value(wasm_budget.measured_kib)
                                                    .total(wasm_budget.budget_kib.max(1.0))
                                                    .tint(move || Some(wasm_tint()))
                                                    .accessibility_label(format!(
                                                        "Studio WASM bundle size ({:.1} KiB {}) against {:.0} KiB budget",
                                                        wasm_budget.measured_kib,
                                                        wasm_budget.compression,
                                                        wasm_budget.budget_kib
                                                    )),
                                            ),
                                    )
                                    .child(det_section),
                            ),
                    )
                    .child(BenchmarkExplorerPanel::new().show_trends(true))
                    .child(
                        Node::new()
                            .test_id("bench-full-table-section")
                            .style(move || {
                                let theme = state.theme();
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_col()
                                    .gap(12.0)
                                    .padding(20.0)
                                    .radius(14.0)
                                    .bg(theme.surface.base)
                                    .border(1.0, theme.border.default)
                            })
                            .child(
                                Text(format!(
                                    "Complete Baseline Table (All {} Live Metrics)",
                                    ds.baseline.len()
                                ))
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(16.0)
                                        .font_weight(700)
                                        .color(state.theme().text.primary)
                                }),
                            )
                            .child(
                                BenchmarkMetricsTable::new(BenchCategory::All)
                                    .show_search(true)
                                    .test_id("bench-all-metrics-table"),
                            ),
                    )
                    .child(SiteFooter::new()),
            ),
        )
}

#[component]
fn BenchKpi(label: &'static str, value: String, sub: &'static str) -> impl View {
    let state = use_docs_state();

    Node::new()
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .flex_1()
                .min_width_px(180.0)
                .flex_col()
                .gap(4.0)
                .padding(16.0)
                .radius(12.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default)
        })
        .child(Text(label).style(move || {
            TypedStyle::new()
                .font_size(11.0)
                .font_weight(700)
                .color(state.theme().text.secondary)
        }))
        .child(Text(value).style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .font_size(24.0)
                .font_weight(800)
                .font_family(theme.typography.code.family.css())
                .color(theme.text.primary)
        }))
        .child(Text(sub).style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .font_size(11.0)
                .font_family(theme.typography.code.family.css())
                .color(theme.text.secondary)
        }))
}
