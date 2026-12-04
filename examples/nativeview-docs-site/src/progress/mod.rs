//! Interactive `/progress` Dashboard dogfooding L4 `nativeview-charts`, `nativeview-progress`, `nativeview-gauge`,
//! `nativeview_ui::Table`, and `nativeview_ui::Disclosure` directly from `docs/progress.json` and
//! `docs/progress-history.jsonl`.

pub mod data;
mod table;
mod treemap;
mod ui_tiers;

use nativeview_dioxus::prelude::*;
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_ui::{
    Badge, BadgeVariant, ChartView, Gauge, GaugeStyle, Progress, with_pressable_states,
};

use crate::landing::SiteFooter;
use data::{
    PROGRESS_CARGO_CRATES, PROGRESS_CROSS_VERIFIED_LEAVES, PROGRESS_DIRECT_SPEC_MODULES,
    PROGRESS_HOST_COUNT, PROGRESS_LEVEL_COUNTS, PROGRESS_MODULE_COUNT, PROGRESS_TOTAL_LOC,
    PROGRESS_TRACKED_DIRS, PROGRESS_UPDATED, PROGRESS_VERIFIED_LEAVES, build_growth_trend_spec,
    build_maturity_trend_spec, build_readiness_stacked_spec, format_loc_u64,
    readiness_percentages,
};

/// Full-bleed `/progress` Dashboard page rendered inside the unified `nativeview-docs` shell.
#[component]
pub fn ProgressPage() -> Element {
    let state = use_docs_state();
    let snap = state.read();
    let theme = snap.theme();
    let config = snap.config.clone();
    drop(snap);

    let (l0_pct, l1_pct, l2_plus_pct) = readiness_percentages();
    let l2_count = PROGRESS_LEVEL_COUNTS[2];
    let l1_count = PROGRESS_LEVEL_COUNTS[1];
    let l0_count = PROGRESS_LEVEL_COUNTS[0];
    let l3_l4_count = PROGRESS_LEVEL_COUNTS[3] + PROGRESS_LEVEL_COUNTS[4];
    let l2_plus_count = l2_count + l3_l4_count;
    let l3_l4_pct = (l3_l4_count as f64 / PROGRESS_TRACKED_DIRS.max(1) as f64) * 100.0;
    let l0_summary_badge = format!("{l0_count} L0 Stubs · L3–L4: {l3_l4_pct:.0}%");

    let bench_href = config.resolve_href("/benchmarks");
    let readiness_spec = build_readiness_stacked_spec();
    let maturity_spec = build_maturity_trend_spec();
    let growth_spec = build_growth_trend_spec();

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
    let kpi_row_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .gap(12.0);
    let trend_chart_style = TypedStyle::new()
        .width_px(520.0)
        .max_width_pct(100.0)
        .height_px(240.0)
        .radius(10.0)
        .border(1.0, theme.border.default)
        .overflow_mode(Overflow::Hidden)
        .at(MediaQuery::max_width(959), RowPatch::new().height_px(195.0));

    rsx! {
        view {
            test_id: "progress-page",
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
                                Badge { label: format!("Updated {PROGRESS_UPDATED}"), variant: BadgeVariant::Accent }
                                Badge { label: "docs/progress.json SSoT".to_string(), variant: BadgeVariant::Neutral }
                                Badge { label: l0_summary_badge, variant: BadgeVariant::Success }
                            }
                            view {
                                accessibility_role: "heading",
                                "aria-level": "1",
                                text {
                                    nv_style: TypedStyle::new().font_size(34.0).font_weight(800).color(theme.text.primary),
                                    "Project Progress & Maturity Matrix"
                                }
                            }
                            text {
                                nv_style: TypedStyle::new().font_size(14.0).color(theme.text.secondary).line_height_ratio(1.55),
                                "Honest L0–L4 quality tracking across every tracked package, capability module leaf, and clean-slate UI maturity tier — compiled directly from docs/progress.json."
                            }
                        }
                        pressable {
                            test_id: "progress-to-benchmarks-link",
                            accessibility_role: "link",
                            nv_table: nativeview_ui::link_href_attr(bench_href),
                            nv_style: with_pressable_states(
                                TypedStyle::new().padding_xy(14.0, 9.0).radius(8.0).bg(theme.surface.base).border(1.0, theme.border.default),
                                &theme,
                                theme.surface.base,
                                false,
                            ),
                            onpress: move |_| navigate_to(state, DocsRoute::new("/benchmarks")),
                            text {
                                nv_style: TypedStyle::new().font_size(13.0).font_weight(600).color(theme.text.link),
                                "Live Benchmarks →"
                            }
                        }
                    }

                    // 1. Overview KPI Strip + Honest L0–L4 Segmented Readiness Bar
                    view {
                        test_id: "progress-overview-kpis",
                        nv_style: kpi_row_style,
                        KpiCard {
                            label: "Tracked Packages",
                            value: format!("{PROGRESS_TRACKED_DIRS}"),
                            sub: format!("{PROGRESS_CARGO_CRATES} crates · {}", format_loc_u64(PROGRESS_TOTAL_LOC)),
                        }
                        KpiCard {
                            label: "Capability Modules",
                            value: format!("{PROGRESS_MODULE_COUNT}"),
                            sub: format!("{PROGRESS_DIRECT_SPEC_MODULES} Direct-FFI specs"),
                        }
                        KpiCard {
                            label: "Platform Hosts",
                            value: format!("{PROGRESS_HOST_COUNT}"),
                            sub: format!("{PROGRESS_VERIFIED_LEAVES} verified / {PROGRESS_CROSS_VERIFIED_LEAVES} cross leaves"),
                        }
                        KpiCard {
                            label: "L2 Working Core",
                            value: format!("{l2_plus_pct:.0}%"),
                            sub: format!("{l2_count} L2 · {l1_count} L1 ({l1_pct:.0}%) · {l0_count} L0 ({l0_pct:.0}%)"),
                        }
                    }

                    // Segmented L0-L4 Readiness Bar Card (nativeview-charts StackedBar + nativeview-gauge + nativeview-progress)
                    view {
                        test_id: "progress-readiness-card",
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
                                .gap(12.0),
                            view {
                                nv_style: TypedStyle::new().flex_col().gap(3.0),
                                text {
                                    nv_style: TypedStyle::new().font_size(15.0).font_weight(700).color(theme.text.primary),
                                    "Honest L0–L4 Readiness Breakdown"
                                }
                                text {
                                    nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                                    "L2 Working Core: {l2_count} ({l2_plus_pct:.1}% L2+) · L1 Prototype: {l1_count} ({l1_pct:.1}%) · L0 Stub: {l0_count} ({l0_pct:.1}%) · L3–L4 Production/Gold: {l3_l4_count} ({l3_l4_pct:.1}%)"
                                }
                            }
                            view {
                                nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(12.0),
                                Gauge {
                                    test_id: Some("progress-l2-gauge".to_string()),
                                    value: l2_plus_pct as f32,
                                    min: 0.0,
                                    max: 100.0,
                                    style: GaugeStyle::CircularCapacity,
                                    label: Some("L2+ Core".to_string()),
                                    value_text: Some(format!("{l2_plus_pct:.0}%")),
                                    tint: Some(theme.status.success.text),
                                }
                                view {
                                    nv_style: TypedStyle::new().flex_col().gap(2.0),
                                    text {
                                        nv_style: TypedStyle::new().font_size(13.0).font_weight(700).color(theme.status.success.text),
                                        "{l2_plus_count} / {PROGRESS_TRACKED_DIRS} at L2+"
                                    }
                                    text {
                                        nv_style: TypedStyle::new().font_size(11.0).color(theme.text.secondary),
                                        "L3–L4 requires live multi-OS QA"
                                    }
                                }
                            }
                        }
                        ChartView {
                            test_id: Some("progress-readiness-bar".to_string()),
                            spec: readiness_spec,
                            title: Some("L0-L4 Maturity Distribution".to_string()),
                            aria_label: Some("Segmented horizontal bar showing L2 Working Core vs L1 Prototype vs L0 and L3-L4".to_string()),
                            nv_style: Some(
                                TypedStyle::new()
                                    .width_px(1100.0)
                                    .max_width_pct(100.0)
                                    .height_px(96.0)
                                    .radius(8.0)
                                    .overflow_mode(Overflow::Hidden)
                                    .at(MediaQuery::max_width(959), RowPatch::new().height_px(84.0)),
                            ),
                        }
                        Progress {
                            value: l2_plus_count as f32,
                            total: PROGRESS_TRACKED_DIRS.max(1) as f32,
                            tint: Some(theme.status.success.text),
                            accessibility_label: Some(format!("{l2_plus_count} of {PROGRESS_TRACKED_DIRS} packages at L2+ Working Core")),
                        }
                    }

                    // 2. Progress Over Time (2 side-by-side nativeview_ui::ChartView charts)
                    view {
                        test_id: "progress-trends-row",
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
                            text {
                                nv_style: TypedStyle::new().font_size(15.0).font_weight(700).color(theme.text.primary),
                                "L2+ Maturity Over Time (%)"
                            }
                            text {
                                nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                                "Share of tracked packages at L2 Working Core & UI Tier-1 completion from docs/progress-history.jsonl."
                            }
                            ChartView {
                                test_id: Some("progress-maturity-trend-chart".to_string()),
                                spec: maturity_spec,
                                title: Some("L2+ Maturity Over Time (%)".to_string()),
                                aria_label: Some("Area chart of L2+ maturity percentage and UI Tier-1 percentage over time".to_string()),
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
                            text {
                                nv_style: TypedStyle::new().font_size(15.0).font_weight(700).color(theme.text.primary),
                                "Codebase Growth (Source LOC)"
                            }
                            text {
                                nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                                "Non-generated, non-blank source lines of code across packages/, hosts/, and examples/ over time."
                            }
                            ChartView {
                                test_id: Some("progress-growth-trend-chart".to_string()),
                                spec: growth_spec,
                                title: Some("Codebase Growth (Source LOC)".to_string()),
                                aria_label: Some("Area chart of non-generated source lines of code over time".to_string()),
                                nv_style: Some(trend_chart_style),
                            }
                        }
                    }

                    // 3. Hierarchical Squarified Treemap
                    treemap::TreemapSection {}

                    // 4. Full Per-Module Capability & Platform Matrix (ALL 30 modules)
                    table::ModuleMatrixSection {}

                    // 5. UI Maturity Tiers 1–3 & 5 Architectural Traps
                    ui_tiers::UiMaturitySection {}

                    SiteFooter {}
                }
            }
        }
    }
}

#[component]
fn KpiCard(label: &'static str, value: String, sub: String) -> Element {
    let state = use_docs_state();
    let theme = state.read().theme();

    rsx! {
        view {
            nv_style: TypedStyle::new()
                .flex_1()
                .min_width_px(210.0)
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
                nv_style: TypedStyle::new().font_size(26.0).font_weight(800).font_family(theme.typography.code.family.css()).color(theme.text.primary),
                "{value}"
            }
            text {
                nv_style: TypedStyle::new().font_size(11.0).color(theme.text.secondary),
                "{sub}"
            }
        }
    }
}
