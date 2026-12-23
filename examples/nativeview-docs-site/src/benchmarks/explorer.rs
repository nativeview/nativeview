//! Reusable interactive benchmark explorer panel shared by `/` and `/benchmarks`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::tokens::{active_fill, card_radius, control_radius, quiet_row};
use nativeview_docs::{focusable_mod, use_docs_state};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{ChartView, Separator, Switch, with_pressable_states};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component};

use crate::landing::typo;

use super::data::{
    BenchCategory, benchmarks_data_rev, benchmarks_dataset, build_deterministic_spec,
    build_hot_path_bar_spec, build_wall_clock_trend_spec, filtered_hot_bars, format_ns,
};
use super::table::BenchmarkMetricsTable;

/// Interactive benchmark explorer panel shared by `/` (teaser) and `/benchmarks` (full page).
#[component]
pub fn BenchmarkExplorerPanel(#[prop(default = false)] show_trends: bool) -> impl View {
    let rev = benchmarks_data_rev().subscribe();
    Match::new(move || rev.get(), move |_: &u64| {
        AnyView::new(BenchmarkExplorerPanelInner::new().show_trends(show_trends))
    })
}

#[component]
fn BenchmarkExplorerPanelInner(#[prop(default = false)] show_trends: bool) -> impl View {
    let state = use_docs_state();
    let ds = benchmarks_dataset();

    let category = LocalSignal::new(BenchCategory::All);
    let log_scale = Signal::new(true);
    let table_view = Signal::new(false);

    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(16.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());

    let cat_buttons: Vec<AnyView> = BenchCategory::ALL
        .into_iter()
        .map(|cat| {
            let tid = format!("bench-filter-{}", cat.id());
            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                        Some(if category.get() == cat {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .with(focusable_mod())
                    .style(move || {
                        let theme = state.theme();
                        let sel = category.get() == cat;
                        quiet_row(&theme)
                            .flex_shrink(0.0)
                            .padding_xy(10.0, 5.0)
                            .radius(control_radius(&theme))
                            .bg(if sel {
                                active_fill(&theme)
                            } else {
                                ColorRgba::TRANSPARENT
                            })
                    })
                    .on_press(move |_| category.set(cat))
                    .child(Text(cat.label()).style(move || {
                        let theme = state.theme();
                        let sel = category.get() == cat;
                        typo::small(&theme)
                            .font_weight(if sel { 600 } else { 500 })
                            .color(if sel {
                                theme.text.primary
                            } else {
                                theme.text.secondary
                            })
                    })),
            )
        })
        .collect();

    let main_body = Match::new(
        move || (table_view.get(), category.get()),
        move |&(is_table, active_cat): &(bool, BenchCategory)| {
            if is_table {
                AnyView::new(
                    BenchmarkMetricsTable::new(active_cat)
                        .show_search(false)
                        .test_id("bench-latest-table"),
                )
            } else {
                let ds = benchmarks_dataset();
                let bars = filtered_hot_bars(&ds, active_cat);
                let legend_views: Vec<AnyView> = bars
                    .into_iter()
                    .map(|(short, entry)| {
                        AnyView::new(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_shrink(0.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(6.0),
                                )
                                .child(Text(short).style(move || {
                                    let theme = state.theme();
                                    typo::small(&theme)
                                        .font_family(theme.typography.code.family.css())
                                }))
                                .child(Text(format_ns(entry.median_ns)).style(move || {
                                    let theme = state.theme();
                                    typo::small(&theme)
                                        .font_family(theme.typography.code.family.css())
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                })),
                        )
                    })
                    .collect();

                AnyView::new(
                    Node::new()
                        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(12.0))
                        .child(
                            ChartView::new(move || {
                                build_hot_path_bar_spec(active_cat, log_scale.get())
                            })
                            .test_id("bench-latest-chart")
                            .title("Hot-path latency")
                            .aria_label("Bar chart of measured Rust and C++ benchmark latencies")
                            .nv_style(move || {
                                let theme = state.theme();
                                Some(
                                    TypedStyle::new()
                                        .width_px(1080.0)
                                        .max_width_pct(100.0)
                                        .height_px(260.0)
                                        .radius(control_radius(&theme))
                                        .overflow_mode(Overflow::Hidden)
                                        .at(
                                            MediaQuery::max_width(959),
                                            RowPatch::new().height_px(200.0),
                                        ),
                                )
                            }),
                        )
                        .child(Separator::new())
                        .child(
                            Node::new()
                                .test_id("bench-bar-legend")
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(12.0),
                                )
                                .children(legend_views),
                        ),
                )
            }
        },
    );

    let trend_chart_style = move || {
        let theme = state.theme();
        Some(
            TypedStyle::new()
                .width_px(520.0)
                .max_width_pct(100.0)
                .height_px(230.0)
                .radius(control_radius(&theme))
                .overflow_mode(Overflow::Hidden)
                .at(
                    MediaQuery::max_width(959),
                    RowPatch::new().height_px(190.0),
                ),
        )
    };

    let machine_id_trend = ds.machine_id.clone();
    let machine_id_desc = ds.machine_id.clone();
    let trends_section = show_trends.then(move || {
        Node::new()
            .test_id("bench-trends-row")
            .style(mobile_col_row)
            .child(
                Node::new()
                    .style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .flex_1()
                            .min_width_px(0.0)
                            .flex_col()
                            .gap(10.0)
                            .padding(20.0)
                            .radius(card_radius(&theme))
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
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(8.0),
                            )
                            .child(Text("Machine-scoped wall-clock trend").style(move || {
                                let theme = state.theme();
                                typo::body(&theme)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            }))
                            .child(Text(machine_id_trend.clone()).style(move || {
                                let theme = state.theme();
                                typo::small(&theme)
                                    .font_family(theme.typography.code.family.css())
                            })),
                    )
                    .child(
                        Text(format!(
                            "Scoped to {machine_id_desc} wall-clock runs so different machines are never mixed."
                        ))
                        .style(move || typo::small(&state.theme())),
                    )
                    .child(
                        ChartView::new(move || build_wall_clock_trend_spec(log_scale.get()))
                            .test_id("bench-wall-trend-chart")
                            .title("Wall-clock benchmark trend")
                            .aria_label("Machine-scoped wall-clock benchmark latency chart")
                            .nv_style(trend_chart_style),
                    ),
            )
            .child(
                Node::new()
                    .style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .flex_1()
                            .min_width_px(0.0)
                            .flex_col()
                            .gap(10.0)
                            .padding(20.0)
                            .radius(card_radius(&theme))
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
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(8.0),
                            )
                            .child(Text("Deterministic wire size").style(move || {
                                let theme = state.theme();
                                typo::body(&theme)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            }))
                            .child(Text("deterministic").style(move || {
                                let theme = state.theme();
                                typo::small(&theme)
                                    .font_family(theme.typography.code.family.css())
                            })),
                    )
                    .child(
                        Text("Machine-independent wire payload sizes recorded across commits.")
                            .style(move || typo::small(&state.theme())),
                    )
                    .child(
                        ChartView::new(build_deterministic_spec())
                            .test_id("bench-det-trend-chart")
                            .title("Deterministic wire sizes")
                            .aria_label("Deterministic wire byte size chart")
                            .nv_style(trend_chart_style),
                    ),
            )
    });

    Node::new()
        .test_id("bench-dashboard")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(18.0))
        .child(
            Node::new()
                .test_id("bench-latest-panel")
                .style(move || {
                    let theme = state.theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .radius(card_radius(&theme))
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                        .overflow_mode(Overflow::Hidden)
                })
                .child(
                    Node::new()
                        .test_id("bench-controls-bar")
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(12.0)
                                .padding_xy(20.0, 12.0),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(4.0),
                                )
                                .children(cat_buttons),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(14.0),
                                )
                                .child(
                                    Switch::new()
                                        .test_id("bench-log-scale")
                                        .checked(move || log_scale.get())
                                        .label("Log10 scale")
                                        .on_change(move |v: bool| log_scale.set(v)),
                                )
                                .child(
                                    Node::new()
                                        .test_id("bench-table-toggle")
                                        .aria(AriaProps::new().role(AriaRole::Button).pressed(
                                            move || {
                                                Some(if table_view.get() {
                                                    AriaTriState::True
                                                } else {
                                                    AriaTriState::False
                                                })
                                            },
                                        ))
                                        .with(focusable_mod())
                                        .style(move || {
                                            let theme = state.theme();
                                            with_pressable_states(
                                                TypedStyle::new()
                                                    .flex_shrink(0.0)
                                                    .padding_xy(12.0, 6.0)
                                                    .radius(control_radius(&theme))
                                                    .bg(theme.surface.subtle)
                                                    .border(1.0, theme.border.default),
                                                &theme,
                                                theme.surface.subtle,
                                                false,
                                            )
                                        })
                                        .on_press(move |_| table_view.update(|v| *v = !*v))
                                        .child(
                                            Text(move || {
                                                if table_view.get() {
                                                    "Chart view"
                                                } else {
                                                    "Table view"
                                                }
                                            })
                                            .style(move || {
                                                let theme = state.theme();
                                                typo::small(&theme)
                                                    .font_weight(500)
                                                    .color(theme.text.primary)
                                            }),
                                        ),
                                ),
                        ),
                )
                .child(Separator::new())
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .gap(14.0)
                                .padding(20.0),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .align_items(FlexAlign::Center)
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(8.0),
                                )
                                .child(
                                    Node::new()
                                        .style(TypedStyle::new().flex_col().gap(2.0))
                                        .child(Text("Hot-path latency").style(move || {
                                            let theme = state.theme();
                                            typo::body(&theme)
                                                .font_weight(600)
                                                .color(theme.text.primary)
                                        }))
                                        .child(
                                            Text(format!(
                                                "{} · {} ({}) · {} metrics",
                                                ds.machine,
                                                ds.generated_at,
                                                ds.commit,
                                                ds.baseline.len()
                                            ))
                                            .style(move || typo::small(&state.theme())),
                                        ),
                                )
                                .child(
                                    Node::new()
                                        .style(
                                            TypedStyle::new()
                                                .flex_row()
                                                .align_items(FlexAlign::Center)
                                                .gap(10.0)
                                                .flex_wrap(FlexWrap::Wrap),
                                        )
                                        .child(
                                            Text(move || {
                                                if log_scale.get() {
                                                    "Log10 Y-axis"
                                                } else {
                                                    "Linear Y-axis"
                                                }
                                            })
                                            .test_id("bench-scale-badge")
                                            .style(move || {
                                                let theme = state.theme();
                                                typo::small(&theme)
                                                    .font_family(theme.typography.code.family.css())
                                            }),
                                        )
                                        .child(Text("nativeview-charts").style(move || {
                                            let theme = state.theme();
                                            typo::small(&theme)
                                                .font_family(theme.typography.code.family.css())
                                        })),
                                ),
                        )
                        .child(main_body),
                ),
        )
        .child(trends_section)
}
