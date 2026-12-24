//! Progress and benchmarks teaser section on `/` driven from `docs/progress.json`,
//! `docs/progress-history.jsonl`, and `benchmarks/baseline.json` via `nativeview-charts`.

use nativeview_abi::FlexAlign;
use nativeview_docs::tokens::{card_radius, control_radius};
use nativeview_docs::{DocsRoute, focusable_mod, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{ChartView, Progress, accent_indicator, link_href_modifier, with_pressable_states};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component};

use crate::benchmarks::BenchmarkExplorerPanel;
use crate::landing::typo;
use crate::progress::data::{
    build_maturity_trend_spec, progress_data_rev, progress_dataset, readiness_percentages_for,
};

/// Progress and benchmarks teaser rendered on `/`.
#[component]
pub fn DevAndBenchProgression() -> impl View {
    let rev = progress_data_rev().subscribe();
    Match::new(move || rev.get(), |_: &u64| AnyView::new(DevAndBenchProgressionInner::new()))
}

#[component]
fn DevAndBenchProgressionInner() -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let ds = progress_dataset();

    let (_, _, l2_plus_pct) = readiness_percentages_for(&ds);
    let l0_count = ds.level_counts[0];
    let l1_count = ds.level_counts[1];
    let l2_count = ds.level_counts[2];
    let l3_l4_count = ds.level_counts[3] + ds.level_counts[4];
    let l2_plus_count = l2_count + l3_l4_count;
    let tracked_dirs = ds.tracked_dirs;
    let proto_word = if l1_count == 1 { "prototype" } else { "prototypes" };
    let stub_word = if l0_count == 1 { "stub" } else { "stubs" };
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
                        .child(
                            Text("Progress and benchmarks")
                                .style(move || typo::h2(&state.theme())),
                        ),
                )
                .child(
                    Text("Compiled from the repository package audit and benchmark baseline and rendered with nativeview-charts.")
                        .style(move || typo::body(&state.theme())),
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
                                        .gap(16.0),
                                )
                                .child(
                                    Node::new()
                                        .style(TypedStyle::new().flex_col().gap(8.0))
                                        .child(Text("Package readiness").style(move || {
                                            let theme = state.theme();
                                            typo::body(&theme)
                                                .font_weight(600)
                                                .color(theme.text.primary)
                                        }))
                                        .child(
                                            Text(format!(
                                                "{l2_plus_count} of {tracked_dirs} packages have a working core ({l2_plus_pct:.0}%), alongside {l1_count} {proto_word} and {l0_count} {stub_word}."
                                            ))
                                            .style(move || typo::small(&state.theme())),
                                        )
                                        .child(
                                            Progress::new()
                                                .value(l2_plus_count as f32)
                                                .total(tracked_dirs.max(1) as f32)
                                                .tint(move || Some(accent_indicator(&state.theme())))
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
                                                    let theme = state.theme();
                                                    typo::small(&theme)
                                                        .font_weight(500)
                                                        .color(theme.text.link)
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
                                                    let theme = state.theme();
                                                    typo::small(&theme)
                                                        .font_weight(500)
                                                        .color(theme.text.primary)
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
                                    typo::small(&state.theme()).font_weight(500)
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
                                                    .radius(control_radius(&theme))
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
