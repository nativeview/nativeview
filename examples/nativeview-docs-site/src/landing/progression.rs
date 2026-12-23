//! Progress and benchmarks teaser section on `/` driven from `docs/progress.json`,
//! `docs/progress-history.jsonl`, and `benchmarks/baseline.json` via `nativeview-charts`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::tokens::{card_radius, control_radius};
use nativeview_docs::{DocsRoute, focusable_mod, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{ChartView, Progress, link_href_modifier, with_pressable_states};
use nativeview_view::{AriaProps, Node, Text, View, component};

use crate::benchmarks::BenchmarkExplorerPanel;
use crate::progress::data::{
    PROGRESS_LEVEL_COUNTS, PROGRESS_TRACKED_DIRS, build_maturity_trend_spec, readiness_percentages,
};

/// Progress and benchmarks teaser rendered on `/`.
#[component]
pub fn DevAndBenchProgression() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let (_, _, l2_plus_pct) = readiness_percentages();
    let l0_count = PROGRESS_LEVEL_COUNTS[0];
    let l1_count = PROGRESS_LEVEL_COUNTS[1];
    let l2_count = PROGRESS_LEVEL_COUNTS[2];
    let l3_l4_count = PROGRESS_LEVEL_COUNTS[3] + PROGRESS_LEVEL_COUNTS[4];
    let l2_plus_count = l2_count + l3_l4_count;
    let progress_href = config.resolve_href("/progress");
    let benchmarks_href = config.resolve_href("/benchmarks");
    let maturity_spec = build_maturity_trend_spec();

    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(20.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());

    Node::new()
        .test_id("landing-progression-section")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(20.0))
        .child(
            Node::new()
                .style(TypedStyle::new().flex_col().gap(6.0).max_width_px(740.0))
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                        .child(Text("Progress and benchmarks").style(move || {
                            TypedStyle::new()
                                .font_size(24.0)
                                .font_weight(600)
                                .color(state.theme().text.primary)
                        })),
                )
                .child(
                    Text("Compiled from the repository package audit and benchmark baseline and rendered with nativeview-charts.")
                        .style(move || {
                            TypedStyle::new()
                                .font_size(14.5)
                                .color(state.theme().text.secondary)
                                .line_height_ratio(1.55)
                        }),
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
                        .padding(24.0)
                        .radius(card_radius(&theme))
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
                                        .gap(16.0),
                                )
                                .child(
                                    Node::new()
                                        .style(TypedStyle::new().flex_col().gap(8.0))
                                        .child(Text("Package readiness").style(move || {
                                            TypedStyle::new()
                                                .font_size(16.0)
                                                .font_weight(600)
                                                .color(state.theme().text.primary)
                                        }))
                                        .child(
                                            Text(format!(
                                                "{l2_plus_count} of {PROGRESS_TRACKED_DIRS} packages have a working core ({l2_plus_pct:.0}%), alongside {l1_count} prototypes and {l0_count} stubs."
                                            ))
                                            .style(move || {
                                                TypedStyle::new()
                                                    .font_size(13.5)
                                                    .color(state.theme().text.secondary)
                                                    .line_height_ratio(1.55)
                                            }),
                                        )
                                        .child(
                                            Progress::new()
                                                .value(l2_plus_count as f32)
                                                .total(PROGRESS_TRACKED_DIRS.max(1) as f32)
                                                .tint(move || Some(state.theme().status.accent.solid))
                                                .accessibility_label("Working core package readiness"),
                                        ),
                                )
                                .child(
                                    Node::new()
                                        .style(
                                            TypedStyle::new()
                                                .flex_row()
                                                .flex_wrap(FlexWrap::Wrap)
                                                .align_items(FlexAlign::Center)
                                                .gap(8.0),
                                        )
                                        .child(
                                            Node::new()
                                                .test_id("landing-progress-cta")
                                                .aria(AriaProps::new().role(AriaRole::Link))
                                                .with(focusable_mod())
                                                .with(link_href_modifier(progress_href))
                                                .style(move || {
                                                    let theme = state.theme();
                                                    with_pressable_states(
                                                        TypedStyle::new()
                                                            .padding_xy(12.0, 8.0)
                                                            .radius(control_radius(&theme))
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
                                                .child(Text("Explore progress →").style(move || {
                                                    TypedStyle::new()
                                                        .font_size(13.0)
                                                        .font_weight(500)
                                                        .color(state.theme().text.link)
                                                })),
                                        )
                                        .child(
                                            Node::new()
                                                .test_id("landing-benchmarks-cta")
                                                .aria(AriaProps::new().role(AriaRole::Link))
                                                .with(focusable_mod())
                                                .with(link_href_modifier(benchmarks_href))
                                                .style(move || {
                                                    let theme = state.theme();
                                                    with_pressable_states(
                                                        TypedStyle::new()
                                                            .padding_xy(12.0, 8.0)
                                                            .radius(control_radius(&theme))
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
                                                .child(Text("Open benchmarks →").style(move || {
                                                    TypedStyle::new()
                                                        .font_size(13.0)
                                                        .font_weight(500)
                                                        .color(state.theme().text.primary)
                                                })),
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
                                .child(Text("Readiness over time (%)").style(move || {
                                    TypedStyle::new()
                                        .font_size(12.5)
                                        .font_weight(500)
                                        .color(state.theme().text.secondary)
                                }))
                                .child(
                                    ChartView::new(maturity_spec)
                                        .test_id("landing-maturity-chart")
                                        .title("Readiness over time (%)")
                                        .aria_label("Area chart of package readiness percentage over time")
                                        .nv_style(move || {
                                            let theme = state.theme();
                                            Some(
                                                TypedStyle::new()
                                                    .width_px(520.0)
                                                    .max_width_pct(100.0)
                                                    .height_px(190.0)
                                                    .radius(card_radius(&theme))
                                                    .border(1.0, theme.border.default)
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
