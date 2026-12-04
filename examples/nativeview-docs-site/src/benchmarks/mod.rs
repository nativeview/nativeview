//! Live `/benchmarks` Dashboard & reusable interactive benchmark explorer powered 100% by
//! L4 `nativeview_ui::ChartView`, `nativeview_ui::Gauge`, `nativeview_ui::Progress`, and `nativeview_ui::Table` directly
//! from `benchmarks/baseline.json` and `benchmarks/history.jsonl`.

pub mod data;
mod table;

use nativeview_dioxus::prelude::*;
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_ui::{
    Badge, BadgeVariant, ChartView, Gauge, GaugeStyle, Progress, Switch, accent_indicator,
    with_pressable_states, with_subtle_nav_states,
};

use crate::landing::SiteFooter;
use data::{
    BASELINE_BENCHMARKS, BASELINE_COMMIT, BASELINE_GENERATED_AT, BASELINE_MACHINE,
    BASELINE_MACHINE_ID, BenchCategory, KITCHEN_SINK_BROTLI_BUDGET_KIB, STUDIO_BROTLI_BUDGET_KIB,
    build_deterministic_spec, build_hot_path_bar_spec, build_wall_clock_trend_spec,
    filtered_hot_bars, format_metric_value, format_ns, friendly_deterministic_label,
    latest_deterministic_metrics, lookup_baseline, wasm_budget_summary,
};
use table::BenchmarkMetricsTable;

/// Interactive cross-layer benchmark panel shared by `/` (teaser) and `/benchmarks` (full page).
#[component]
pub fn BenchmarkExplorerPanel(
    #[props(default = false)] show_trends: bool,
) -> Element {
    let state = use_docs_state();
    let theme = state.read().theme();

    let mut category = use_signal(|| BenchCategory::All);
    let mut log_scale = use_signal(|| true);
    let mut table_view = use_signal(|| false);

    let active_cat = category();
    let is_log = log_scale();
    let is_table = table_view();

    let bar_spec = build_hot_path_bar_spec(active_cat, is_log);
    let bars = filtered_hot_bars(active_cat);
    let scale_label = if is_log { "Log10 Y-Axis" } else { "Linear Y-Axis" };
    let view_toggle_label = if is_table { "Chart view" } else { "Table view" };

    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(16.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());
    let bar_chart_style = TypedStyle::new()
        .width_px(1080.0)
        .max_width_pct(100.0)
        .height_px(260.0)
        .radius(10.0)
        .border(1.0, theme.border.default)
        .overflow_mode(Overflow::Hidden)
        .at(MediaQuery::max_width(959), RowPatch::new().height_px(200.0));
    let trend_chart_style = TypedStyle::new()
        .width_px(520.0)
        .max_width_pct(100.0)
        .height_px(230.0)
        .radius(10.0)
        .border(1.0, theme.border.default)
        .overflow_mode(Overflow::Hidden)
        .at(MediaQuery::max_width(959), RowPatch::new().height_px(190.0));

    rsx! {
        view {
            test_id: "bench-dashboard",
            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(18.0),

            // Controls bar: category tabs | Linear<->Log10 switch | Table view toggle
            view {
                test_id: "bench-controls-bar",
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(12.0)
                    .padding_xy(16.0, 14.0)
                    .radius(12.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.default),

                view {
                    nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0),
                    for cat in BenchCategory::ALL {
                        {
                            let sel = active_cat == cat;
                            let bg = if sel { theme.status.accent.subtle } else { theme.surface.subtle };
                            let fg = if sel { theme.text.link } else { theme.text.secondary };
                            let bc = if sel { accent_indicator(&theme) } else { theme.border.default };
                            let tid = format!("bench-filter-{}", cat.id());
                            rsx! {
                                pressable {
                                    key: "cat-{cat.id()}",
                                    test_id: "{tid}",
                                    accessibility_role: "button",
                                    "aria-pressed": if sel { "true" } else { "false" },
                                    nv_style: with_subtle_nav_states(
                                        TypedStyle::new().flex_shrink(0.0).padding_xy(10.0, 5.0).radius(7.0).bg(bg).border(1.0, bc),
                                        &theme,
                                        sel,
                                    ),
                                    onpress: move |_| category.set(cat),
                                    text {
                                        nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
                                        "{cat.label()}"
                                    }
                                }
                            }
                        }
                    }
                }

                view {
                    nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(14.0),
                    Switch {
                        test_id: Some("bench-log-scale".to_string()),
                        checked: is_log,
                        label: Some("Log10 scale".to_string()),
                        on_change: move |v| log_scale.set(v),
                    }
                    pressable {
                        test_id: "bench-table-toggle",
                        accessibility_role: "button",
                        "aria-pressed": if is_table { "true" } else { "false" },
                        nv_style: with_pressable_states(
                            TypedStyle::new().flex_shrink(0.0).padding_xy(12.0, 6.0).radius(7.0).bg(theme.surface.subtle).border(1.0, theme.border.default),
                            &theme,
                            theme.surface.subtle,
                            false,
                        ),
                        onpress: move |_| table_view.set(!is_table),
                        text {
                            nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(theme.text.primary),
                            "{view_toggle_label}"
                        }
                    }
                }
            }

            // Cross-Layer Hot-Path Comparison Panel
            view {
                test_id: "bench-latest-panel",
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(14.0)
                    .padding(20.0)
                    .radius(14.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.default),

                view {
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                    view {
                        nv_style: TypedStyle::new().flex_col().gap(2.0),
                        text {
                            nv_style: TypedStyle::new().font_size(15.0).font_weight(700).color(theme.text.primary),
                            "Cross-Layer Hot-Path Latency (benchmarks/baseline.json)"
                        }
                        text {
                            nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                            "{BASELINE_MACHINE} · {BASELINE_GENERATED_AT} ({BASELINE_COMMIT}) · {BASELINE_BENCHMARKS.len()} tracked rust:: & cxx:: metrics"
                        }
                    }
                    view {
                        nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0).flex_wrap(FlexWrap::Wrap),
                        Badge {
                            test_id: Some("bench-scale-badge".to_string()),
                            label: scale_label.to_string(),
                            variant: BadgeVariant::Accent,
                        }
                        Badge { label: "nativeview-charts SVG".to_string(), variant: BadgeVariant::Neutral }
                    }
                }

                if is_table {
                    BenchmarkMetricsTable {
                        category: active_cat,
                        show_search: false,
                        test_id: "bench-latest-table",
                    }
                } else {
                    view {
                        nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(10.0),
                        ChartView {
                            test_id: Some("bench-latest-chart".to_string()),
                            spec: bar_spec,
                            title: Some("Cross-Layer Hot-Path Latency".to_string()),
                            aria_label: Some("Bar chart of live Rust and C++ SceneReader hot-path latencies".to_string()),
                            nv_style: Some(bar_chart_style),
                        }
                        view {
                            test_id: "bench-bar-legend",
                            nv_style: TypedStyle::new().width_pct(100.0).flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                            for (short, entry) in &bars {
                                view {
                                    key: "bar-lbl-{entry.key}",
                                    nv_style: TypedStyle::new()
                                        .flex_shrink(0.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(6.0)
                                        .padding_xy(8.0, 4.0)
                                        .radius(6.0)
                                        .bg(theme.surface.subtle)
                                        .border(1.0, theme.border.default),
                                    text {
                                        nv_style: TypedStyle::new().font_size(11.0).color(theme.text.secondary),
                                        "{short}"
                                    }
                                    text {
                                        nv_style: TypedStyle::new().font_size(11.0).font_family(theme.typography.code.family.css()).font_weight(700).color(theme.text.primary),
                                        "{format_ns(entry.median_ns)}"
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if show_trends {
                // Strictly separated by machine_id and kind (wall_clock vs deterministic)
                view {
                    test_id: "bench-trends-row",
                    nv_style: mobile_col_row,
                    view {
                        nv_style: TypedStyle::new()
                            .flex_1()
                            .min_width_px(0.0)
                            .flex_col()
                            .gap(10.0)
                            .padding(18.0)
                            .radius(14.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.default),
                        view {
                            nv_style: TypedStyle::new().flex_row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0),
                            text {
                                nv_style: TypedStyle::new().font_size(15.0).font_weight(700).color(theme.text.primary),
                                "Machine-Scoped Wall-Clock Trend"
                            }
                            Badge { label: BASELINE_MACHINE_ID.to_string(), variant: BadgeVariant::Neutral }
                        }
                        text {
                            nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                            "Strictly scoped to machine_id={BASELINE_MACHINE_ID} (kind=wall_clock) — never mixes machines."
                        }
                        ChartView {
                            test_id: Some("bench-wall-trend-chart".to_string()),
                            spec: build_wall_clock_trend_spec(is_log),
                            title: Some("Wall-Clock Benchmark Trend".to_string()),
                            aria_label: Some("Machine-scoped wall-clock benchmark latency chart".to_string()),
                            nv_style: Some(trend_chart_style.clone()),
                        }
                    }

                    view {
                        nv_style: TypedStyle::new()
                            .flex_1()
                            .min_width_px(0.0)
                            .flex_col()
                            .gap(10.0)
                            .padding(18.0)
                            .radius(14.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.default),
                        view {
                            nv_style: TypedStyle::new().flex_row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0),
                            text {
                                nv_style: TypedStyle::new().font_size(15.0).font_weight(700).color(theme.text.primary),
                                "Deterministic NV02 Wire Size"
                            }
                            Badge { label: "kind=deterministic".to_string(), variant: BadgeVariant::Success }
                        }
                        text {
                            nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                            "Machine-independent NV02 wire payload sizes from benchmarks/history.jsonl."
                        }
                        ChartView {
                            test_id: Some("bench-det-trend-chart".to_string()),
                            spec: build_deterministic_spec(),
                            title: Some("Deterministic NV02 Wire Sizes".to_string()),
                            aria_label: Some("Deterministic NV02 wire byte size chart".to_string()),
                            nv_style: Some(trend_chart_style),
                        }
                    }
                }
            }
        }
    }
}

/// Full-bleed `/benchmarks` Dashboard page rendered inside the unified `nativeview-docs` shell.
#[component]
pub fn BenchmarksPage() -> Element {
    let state = use_docs_state();
    let snap = state.read();
    let theme = snap.theme();
    let config = snap.config.clone();
    drop(snap);

    let meth_href = config.resolve_href("/docs/reference/benchmarks");
    let prog_href = config.resolve_href("/progress");
    let get_iface = lookup_baseline("rust::abi/nv_get_interface/lookup_interface")
        .map_or_else(|| "—".to_owned(), |e| format_ns(e.median_ns));
    let cxx_dirty = lookup_baseline("cxx::scene_read_dirty_10_of_1000")
        .map_or_else(|| "—".to_owned(), |e| format_ns(e.median_ns));
    let ssr_100 = lookup_baseline("rust::backend_web/render_html_100_rows")
        .map_or_else(|| "—".to_owned(), |e| format_ns(e.median_ns));
    let taffy_1k = lookup_baseline("rust::backend_headless/taffy_layout/initial_rows/1000")
        .map_or_else(|| "—".to_owned(), |e| format_ns(e.median_ns));
    let det_metrics = latest_deterministic_metrics();
    let wasm_budget = wasm_budget_summary();
    let wasm_tint = if wasm_budget.is_within_budget() {
        theme.status.success.text
    } else {
        theme.status.danger.text
    };

    let band_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_col()
        .align_items(FlexAlign::Center)
        .padding_x(32.0)
        .at(MediaQuery::max_width(959), RowPatch::new().padding_xy(16.0, 0.0));
    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(16.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());

    rsx! {
        view {
            test_id: "benchmarks-page",
            nv_style: TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .align_items(FlexAlign::Center)
                .bg(theme.surface.canvas)
                .color(theme.text.primary),

            view {
                nv_style: band_style,
                view {
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .max_width_px(1180.0)
                        .flex_col()
                        .gap(28.0)
                        .padding_top(36.0)
                        .padding_bottom(64.0),

                    // Hero Header
                    view {
                        nv_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::FlexEnd)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(16.0),
                        view {
                            nv_style: TypedStyle::new().flex_col().gap(8.0).max_width_px(760.0),
                            view {
                                nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0),
                                Badge { label: format!("Snapshot {BASELINE_GENERATED_AT}"), variant: BadgeVariant::Accent }
                                Badge { label: BASELINE_MACHINE.to_string(), variant: BadgeVariant::Neutral }
                                Badge { label: format!("{} Live Metrics", BASELINE_BENCHMARKS.len()), variant: BadgeVariant::Success }
                            }
                            view {
                                accessibility_role: "heading",
                                "aria-level": "1",
                                text {
                                    nv_style: TypedStyle::new().font_size(34.0).font_weight(800).color(theme.text.primary),
                                    "Live Benchmarks & Performance"
                                }
                            }
                            text {
                                nv_style: TypedStyle::new().font_size(14.0).color(theme.text.secondary).line_height_ratio(1.55),
                                "Real measured medians across Rust Criterion, C++20 SceneReader, deterministic NV02 wire codecs, and WASM Brotli release budgets — compiled directly from benchmarks/baseline.json and benchmarks/history.jsonl."
                            }
                        }
                        view {
                            nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                            pressable {
                                test_id: "bench-to-methodology-link",
                                accessibility_role: "link",
                                nv_table: nativeview_ui::link_href_attr(meth_href),
                                nv_style: with_pressable_states(
                                    TypedStyle::new().padding_xy(13.0, 8.0).radius(8.0).bg(theme.surface.base).border(1.0, theme.border.default),
                                    &theme,
                                    theme.surface.base,
                                    false,
                                ),
                                onpress: move |_| navigate_to(state, DocsRoute::new("/docs/reference/benchmarks")),
                                text {
                                    nv_style: TypedStyle::new().font_size(13.0).font_weight(600).color(theme.text.primary),
                                    "Methodology Docs"
                                }
                            }
                            pressable {
                                test_id: "bench-to-progress-link",
                                accessibility_role: "link",
                                nv_table: nativeview_ui::link_href_attr(prog_href),
                                nv_style: with_pressable_states(
                                    TypedStyle::new().padding_xy(13.0, 8.0).radius(8.0).bg(theme.surface.base).border(1.0, theme.border.default),
                                    &theme,
                                    theme.surface.base,
                                    false,
                                ),
                                onpress: move |_| navigate_to(state, DocsRoute::new("/progress")),
                                text {
                                    nv_style: TypedStyle::new().font_size(13.0).font_weight(600).color(theme.text.link),
                                    "Project Progress →"
                                }
                            }
                        }
                    }

                    // Top KPI Cards + WASM Brotli Budget Gauge
                    view {
                        nv_style: mobile_col_row,
                        view {
                            nv_style: TypedStyle::new().flex_grow(2.0).flex_basis_pct(0.0).min_width_px(0.0).flex_row().flex_wrap(FlexWrap::Wrap).gap(12.0),
                            BenchKpi { label: "C ABI vtable lookup", value: get_iface, sub: "rust::abi/nv_get_interface" }
                            BenchKpi { label: "C++ SceneReader dirty 10/1k", value: cxx_dirty, sub: "cxx::scene_read_dirty_10_of_1000" }
                            BenchKpi { label: "Web HTML5 SSR (100 rows)", value: ssr_100, sub: "rust::backend_web/render_html_100" }
                            BenchKpi { label: "Taffy Flexbox (1,000 rows)", value: taffy_1k, sub: "rust::backend_headless/taffy_layout" }
                        }

                        // WASM Release Budget Gauge Card (nativeview_ui::Gauge + nativeview_ui::Progress)
                        view {
                            test_id: "bench-wasm-budget-card",
                            nv_style: TypedStyle::new()
                                .flex_1()
                                .min_width_px(260.0)
                                .flex_col()
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(12.0)
                                .padding(18.0)
                                .radius(14.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default),
                            view {
                                nv_style: TypedStyle::new().flex_row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center).gap(12.0),
                                view {
                                    nv_style: TypedStyle::new().flex_col().gap(3.0),
                                    text {
                                        nv_style: TypedStyle::new().font_size(14.0).font_weight(700).color(theme.text.primary),
                                        "WASM Release Budget"
                                    }
                                    text {
                                        nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                                        "Studio {wasm_budget.measured_kib:.1} KiB {wasm_budget.compression} / {wasm_budget.budget_kib:.0} KiB target"
                                    }
                                    text {
                                        nv_style: TypedStyle::new().font_size(11.0).font_weight(600).color(wasm_tint),
                                        "{wasm_budget.status_label()}"
                                    }
                                }
                                Gauge {
                                    test_id: Some("bench-wasm-gauge".to_string()),
                                    value: wasm_budget.measured_kib,
                                    min: 0.0,
                                    max: wasm_budget.budget_kib,
                                    style: GaugeStyle::CircularCapacity,
                                    label: Some("WASM Size".to_string()),
                                    value_text: Some(format!("{:.0}%", wasm_budget.pct())),
                                    tint: Some(wasm_tint),
                                }
                            }
                            view {
                                nv_style: TypedStyle::new().flex_col().gap(6.0),
                                text {
                                    nv_style: TypedStyle::new().font_size(11.0).color(theme.text.secondary),
                                    "Brotli caps: Studio {STUDIO_BROTLI_BUDGET_KIB:.1} KiB · Kitchen Sink {KITCHEN_SINK_BROTLI_BUDGET_KIB:.1} KiB"
                                }
                                Progress {
                                    value: wasm_budget.measured_kib,
                                    total: wasm_budget.budget_kib.max(1.0),
                                    tint: Some(wasm_tint),
                                    accessibility_label: Some(format!(
                                        "Studio WASM bundle size ({:.1} KiB {}) against {:.0} KiB budget",
                                        wasm_budget.measured_kib, wasm_budget.compression, wasm_budget.budget_kib
                                    )),
                                }
                            }
                            if !det_metrics.is_empty() {
                                view {
                                    nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                                    for m in det_metrics {
                                        {
                                            let label = friendly_deterministic_label(m.key);
                                            let formatted = format_metric_value(m.value, m.unit);
                                            rsx! {
                                                Badge {
                                                    key: "det-{m.key}",
                                                    label: format!("{label}: {formatted}"),
                                                    variant: BadgeVariant::Neutral,
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Cross-Layer Hot-Path Chart + Machine-Scoped & Deterministic Trend Charts
                    BenchmarkExplorerPanel { show_trends: true }

                    // Full Semantic Sortable/Filterable Table of All Live Metrics
                    view {
                        test_id: "bench-full-table-section",
                        nv_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(12.0)
                            .padding(20.0)
                            .radius(14.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.default),
                        text {
                            nv_style: TypedStyle::new().font_size(16.0).font_weight(700).color(theme.text.primary),
                            "Complete Baseline Table (All {BASELINE_BENCHMARKS.len()} Live Metrics)"
                        }
                        BenchmarkMetricsTable {
                            category: BenchCategory::All,
                            show_search: true,
                            test_id: "bench-all-metrics-table",
                        }
                    }

                    SiteFooter {}
                }
            }
        }
    }
}

#[component]
fn BenchKpi(label: &'static str, value: String, sub: &'static str) -> Element {
    let state = use_docs_state();
    let theme = state.read().theme();

    rsx! {
        view {
            nv_style: TypedStyle::new()
                .flex_1()
                .min_width_px(180.0)
                .flex_col()
                .gap(4.0)
                .padding(16.0)
                .radius(12.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default),
            text {
                nv_style: TypedStyle::new().font_size(11.0).font_weight(700).color(theme.text.secondary),
                "{label}"
            }
            text {
                nv_style: TypedStyle::new().font_size(24.0).font_weight(800).font_family(theme.typography.code.family.css()).color(theme.text.primary),
                "{value}"
            }
            text {
                nv_style: TypedStyle::new().font_size(11.0).font_family(theme.typography.code.family.css()).color(theme.text.secondary),
                "{sub}"
            }
        }
    }
}
