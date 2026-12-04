//! Live Progress & Benchmark Teaser Section on `/` driven directly from `docs/progress.json`,
//! `docs/progress-history.jsonl`, and `benchmarks/baseline.json` via L4 `nativeview-charts` & `nativeview-ui`.

use nativeview_dioxus::prelude::*;
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_ui::{ChartView, Progress, with_pressable_states};

use crate::benchmarks::BenchmarkExplorerPanel;
use crate::landing::PillBadge;
use crate::progress::data::{
    PROGRESS_CARGO_CRATES, PROGRESS_HOST_COUNT, PROGRESS_LEVEL_COUNTS, PROGRESS_MODULE_COUNT,
    PROGRESS_TRACKED_DIRS, PROGRESS_UPDATED, build_maturity_trend_spec, readiness_percentages,
};

/// Live Progress & Verified Benchmarks Teaser rendered on `/`.
#[component]
pub fn DevAndBenchProgression() -> Element {
    let state = use_docs_state();
    let snap = state.read();
    let theme = snap.theme();
    let config = snap.config.clone();
    drop(snap);

    let (_, l1_pct, l2_plus_pct) = readiness_percentages();
    let l0_count = PROGRESS_LEVEL_COUNTS[0];
    let l1_count = PROGRESS_LEVEL_COUNTS[1];
    let l2_count = PROGRESS_LEVEL_COUNTS[2];
    let l3_l4_count = PROGRESS_LEVEL_COUNTS[3] + PROGRESS_LEVEL_COUNTS[4];
    let l2_plus_count = l2_count + l3_l4_count;
    let l3_l4_pct = (l3_l4_count as f64 / PROGRESS_TRACKED_DIRS.max(1) as f64) * 100.0;
    let progress_href = config.resolve_href("/progress");
    let benchmarks_href = config.resolve_href("/benchmarks");
    let maturity_spec = build_maturity_trend_spec();

    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(16.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());

    rsx! {
        view {
            test_id: "landing-progression-section",
            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(24.0),

            // Section Header + Live Telemetry Pills
            view {
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::FlexEnd)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(14.0),
                view {
                    nv_style: TypedStyle::new().flex_col().gap(6.0).max_width_px(720.0),
                    text {
                        nv_style: TypedStyle::new().font_size(12.0).font_weight(700).color(theme.text.link),
                        "LIVE PROGRESS & VERIFIED BENCHMARKS"
                    }
                    view {
                        accessibility_role: "heading",
                        "aria-level": "2",
                        text {
                            nv_style: TypedStyle::new().font_size(28.0).font_weight(800).color(theme.text.primary),
                            "Honestly audited & continuously benchmarked."
                        }
                    }
                    text {
                        nv_style: TypedStyle::new().font_size(14.0).color(theme.text.secondary).line_height_ratio(1.5),
                        "Every maturity badge and latency chart below is compiled directly from docs/progress.json and benchmarks/baseline.json and rendered natively with nativeview-charts."
                    }
                }

                view {
                    nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0).align_items(FlexAlign::Center),
                    PillBadge { label: format!("{PROGRESS_TRACKED_DIRS} Tracked Packages"), accent: true }
                    PillBadge { label: format!("{PROGRESS_MODULE_COUNT} Modules · {PROGRESS_HOST_COUNT} Hosts"), secondary: true }
                    PillBadge { label: format!("L2 Core: {l2_plus_pct:.0}% ({PROGRESS_UPDATED})") }
                }
            }

            // 1. Live Progress Teaser Card (Honest L0–L4 Summary + Maturity Trend + CTA to /progress)
            view {
                test_id: "landing-progress-teaser",
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(16.0)
                    .padding(20.0)
                    .radius(14.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.default),

                view {
                    nv_style: mobile_col_row,
                    view {
                        nv_style: TypedStyle::new().flex_1().min_width_px(0.0).flex_col().justify_content(FlexJustify::SpaceBetween).gap(14.0),
                        view {
                            nv_style: TypedStyle::new().flex_col().gap(8.0),
                            text {
                                nv_style: TypedStyle::new().font_size(16.0).font_weight(700).color(theme.text.primary),
                                "{l2_plus_count} / {PROGRESS_TRACKED_DIRS} Packages at L2+ Working Core ({PROGRESS_CARGO_CRATES} Crates)"
                            }
                            text {
                                nv_style: TypedStyle::new().font_size(13.0).color(theme.text.secondary).line_height_ratio(1.5),
                                "Honest L0–L4 rubric: {l2_count} L2 Working Core ({l2_plus_pct:.0}% L2+), {l1_count} L1 Prototype ({l1_pct:.0}%), {l0_count} L0 stubs, and {l3_l4_count} ({l3_l4_pct:.0}%) at L3–L4 until full multi-OS hardware QA lands."
                            }
                            Progress {
                                value: l2_plus_count as f32,
                                total: PROGRESS_TRACKED_DIRS.max(1) as f32,
                                tint: Some(theme.status.success.text),
                                accessibility_label: Some("L2+ Working Core readiness".to_string()),
                            }
                        }
                        view {
                            nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                            pressable {
                                test_id: "landing-progress-cta",
                                accessibility_role: "link",
                                nv_table: nativeview_ui::link_href_attr(progress_href),
                                nv_style: with_pressable_states(
                                    TypedStyle::new().padding_xy(13.0, 8.0).radius(8.0).bg(theme.surface.subtle).border(1.0, theme.border.default),
                                    &theme,
                                    theme.surface.subtle,
                                    false,
                                ),
                                onpress: move |_| navigate_to(state, DocsRoute::new("/progress")),
                                text {
                                    nv_style: TypedStyle::new().font_size(13.0).font_weight(600).color(theme.text.link),
                                    "Explore Progress & {PROGRESS_TRACKED_DIRS}-Package Treemap →"
                                }
                            }
                            pressable {
                                test_id: "landing-benchmarks-cta",
                                accessibility_role: "link",
                                nv_table: nativeview_ui::link_href_attr(benchmarks_href),
                                nv_style: with_pressable_states(
                                    TypedStyle::new().padding_xy(13.0, 8.0).radius(8.0).bg(theme.surface.subtle).border(1.0, theme.border.default),
                                    &theme,
                                    theme.surface.subtle,
                                    false,
                                ),
                                onpress: move |_| navigate_to(state, DocsRoute::new("/benchmarks")),
                                text {
                                    nv_style: TypedStyle::new().font_size(13.0).font_weight(600).color(theme.text.primary),
                                    "Open Full Benchmarks →"
                                }
                            }
                        }
                    }

                    view {
                        nv_style: TypedStyle::new().flex_1().min_width_px(0.0).flex_col().gap(6.0),
                        text {
                            nv_style: TypedStyle::new().font_size(12.0).font_weight(700).color(theme.text.secondary),
                            "L2+ Maturity Over Time (%)"
                        }
                        ChartView {
                            test_id: Some("landing-maturity-chart".to_string()),
                            spec: maturity_spec,
                            title: Some("L2+ Maturity Over Time (%)".to_string()),
                            aria_label: Some("Area chart of L2+ maturity percentage over time".to_string()),
                            nv_style: Some(
                                TypedStyle::new()
                                    .width_px(520.0)
                                    .max_width_pct(100.0)
                                    .height_px(190.0)
                                    .radius(10.0)
                                    .border(1.0, theme.border.default)
                                    .overflow_mode(Overflow::Hidden)
                                    .at(MediaQuery::max_width(959), RowPatch::new().height_px(165.0)),
                            ),
                        }
                    }
                }
            }

            // 2. Live Interactive Benchmark Comparison Panel (L4 nativeview-charts + nativeview_ui::Table)
            BenchmarkExplorerPanel { show_trends: false }
        }
    }
}
