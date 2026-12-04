//! Live Progress & Benchmark Teaser Section on `/` driven directly from `docs/progress.json`,
//! `docs/progress-history.jsonl`, and `benchmarks/baseline.json` via L4 `nativeview-charts` & `nativeview-ui`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{ChartView, Progress, link_href_modifier, with_pressable_states};
use nativeview_view::{component, AriaProps, Node, Text, View};

use crate::benchmarks::BenchmarkExplorerPanel;
use crate::landing::PillBadge;
use crate::progress::data::{
    PROGRESS_CARGO_CRATES, PROGRESS_HOST_COUNT, PROGRESS_LEVEL_COUNTS, PROGRESS_MODULE_COUNT,
    PROGRESS_TRACKED_DIRS, PROGRESS_UPDATED, build_maturity_trend_spec, readiness_percentages,
};

/// Live Progress & Verified Benchmarks Teaser rendered on `/`.
#[component]
pub fn DevAndBenchProgression() -> impl View {
    let state = use_docs_state();
    let config = state.config();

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

    Node::new()
        .test_id("landing-progression-section")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(24.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::FlexEnd)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(14.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(6.0).max_width_px(720.0))
                        .child(Text("LIVE PROGRESS & VERIFIED BENCHMARKS").style(move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(700)
                                .color(state.theme().text.link)
                        }))
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                                .child(
                                    Text("Honestly audited & continuously benchmarked.").style(
                                        move || {
                                            TypedStyle::new()
                                                .font_size(28.0)
                                                .font_weight(800)
                                                .color(state.theme().text.primary)
                                        },
                                    ),
                                ),
                        )
                        .child(
                            Text("Every maturity badge and latency chart below is compiled directly from docs/progress.json and benchmarks/baseline.json and rendered natively with nativeview-charts.")
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .color(state.theme().text.secondary)
                                        .line_height_ratio(1.5)
                                }),
                        ),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(8.0)
                                .align_items(FlexAlign::Center),
                        )
                        .child(
                            PillBadge::new(format!("{PROGRESS_TRACKED_DIRS} Tracked Packages"))
                                .accent(true),
                        )
                        .child(
                            PillBadge::new(format!(
                                "{PROGRESS_MODULE_COUNT} Modules · {PROGRESS_HOST_COUNT} Hosts"
                            ))
                            .secondary(true),
                        )
                        .child(PillBadge::new(format!(
                            "L2 Core: {l2_plus_pct:.0}% ({PROGRESS_UPDATED})"
                        ))),
                ),
        )
        .child(
            Node::new()
                .test_id("landing-progress-teaser")
                .style(move || {
                    let theme = state.theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(16.0)
                        .padding(20.0)
                        .radius(14.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                })
                .child(
                    Node::new()
                        .style(mobile_col_row)
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_1()
                                        .min_width_px(0.0)
                                        .flex_col()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .gap(14.0),
                                )
                                .child(
                                    Node::new()
                                        .style(TypedStyle::new().flex_col().gap(8.0))
                                        .child(
                                            Text(format!(
                                                "{l2_plus_count} / {PROGRESS_TRACKED_DIRS} Packages at L2+ Working Core ({PROGRESS_CARGO_CRATES} Crates)"
                                            ))
                                            .style(move || {
                                                TypedStyle::new()
                                                    .font_size(16.0)
                                                    .font_weight(700)
                                                    .color(state.theme().text.primary)
                                            }),
                                        )
                                        .child(
                                            Text(format!(
                                                "Honest L0–L4 rubric: {l2_count} L2 Working Core ({l2_plus_pct:.0}% L2+), {l1_count} L1 Prototype ({l1_pct:.0}%), {l0_count} L0 stubs, and {l3_l4_count} ({l3_l4_pct:.0}%) at L3–L4 until full multi-OS hardware QA lands."
                                            ))
                                            .style(move || {
                                                TypedStyle::new()
                                                    .font_size(13.0)
                                                    .color(state.theme().text.secondary)
                                                    .line_height_ratio(1.5)
                                            }),
                                        )
                                        .child(
                                            Progress::new()
                                                .value(l2_plus_count as f32)
                                                .total(PROGRESS_TRACKED_DIRS.max(1) as f32)
                                                .tint(move || Some(state.theme().status.success.text))
                                                .accessibility_label("L2+ Working Core readiness"),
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
                                                .test_id("landing-progress-cta")
                                                .aria(AriaProps::new().role(AriaRole::Link))
                                                .with(link_href_modifier(progress_href))
                                                .style(move || {
                                                    let theme = state.theme();
                                                    with_pressable_states(
                                                        TypedStyle::new()
                                                            .padding_xy(13.0, 8.0)
                                                            .radius(8.0)
                                                            .bg(theme.surface.subtle)
                                                            .border(1.0, theme.border.default),
                                                        &theme,
                                                        theme.surface.subtle,
                                                        false,
                                                    )
                                                })
                                                .on_press(move |_| {
                                                    navigate_to(state, DocsRoute::new("/progress"));
                                                })
                                                .child(
                                                    Text(format!(
                                                        "Explore Progress & {PROGRESS_TRACKED_DIRS}-Package Treemap →"
                                                    ))
                                                    .style(move || {
                                                        TypedStyle::new()
                                                            .font_size(13.0)
                                                            .font_weight(600)
                                                            .color(state.theme().text.link)
                                                    }),
                                                ),
                                        )
                                        .child(
                                            Node::new()
                                                .test_id("landing-benchmarks-cta")
                                                .aria(AriaProps::new().role(AriaRole::Link))
                                                .with(link_href_modifier(benchmarks_href))
                                                .style(move || {
                                                    let theme = state.theme();
                                                    with_pressable_states(
                                                        TypedStyle::new()
                                                            .padding_xy(13.0, 8.0)
                                                            .radius(8.0)
                                                            .bg(theme.surface.subtle)
                                                            .border(1.0, theme.border.default),
                                                        &theme,
                                                        theme.surface.subtle,
                                                        false,
                                                    )
                                                })
                                                .on_press(move |_| {
                                                    navigate_to(
                                                        state,
                                                        DocsRoute::new("/benchmarks"),
                                                    );
                                                })
                                                .child(Text("Open Full Benchmarks →").style(
                                                    move || {
                                                        TypedStyle::new()
                                                            .font_size(13.0)
                                                            .font_weight(600)
                                                            .color(state.theme().text.primary)
                                                    },
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_1()
                                        .min_width_px(0.0)
                                        .flex_col()
                                        .gap(6.0),
                                )
                                .child(Text("L2+ Maturity Over Time (%)").style(move || {
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_weight(700)
                                        .color(state.theme().text.secondary)
                                }))
                                .child(
                                    ChartView::new(maturity_spec)
                                        .test_id("landing-maturity-chart")
                                        .title("L2+ Maturity Over Time (%)")
                                        .aria_label("Area chart of L2+ maturity percentage over time")
                                        .nv_style(move || {
                                            Some(
                                                TypedStyle::new()
                                                    .width_px(520.0)
                                                    .max_width_pct(100.0)
                                                    .height_px(190.0)
                                                    .radius(10.0)
                                                    .border(1.0, state.theme().border.default)
                                                    .overflow_mode(Overflow::Hidden)
                                                    .at(
                                                        MediaQuery::max_width(959),
                                                        RowPatch::new().height_px(165.0),
                                                    ),
                                            )
                                        }),
                                ),
                        ),
                ),
        )
        .child(BenchmarkExplorerPanel::new().show_trends(false))
}
