//! Reusable interactive cross-layer benchmark explorer panel shared by `/` and `/benchmarks`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::use_docs_state;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    Badge, BadgeVariant, ChartView, Switch, accent_indicator, with_pressable_states,
    with_subtle_nav_states,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use super::data::{
    BASELINE_BENCHMARKS, BASELINE_COMMIT, BASELINE_GENERATED_AT, BASELINE_MACHINE,
    BASELINE_MACHINE_ID, BenchCategory, build_deterministic_spec, build_hot_path_bar_spec,
    build_wall_clock_trend_spec, filtered_hot_bars, format_ns,
};
use super::table::BenchmarkMetricsTable;

/// Interactive cross-layer benchmark panel shared by `/` (teaser) and `/benchmarks` (full page).
#[component]
pub fn BenchmarkExplorerPanel(#[prop(default = false)] show_trends: bool) -> impl View {
    let state = use_docs_state();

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
                    .style(move || {
                        let theme = state.theme();
                        let sel = category.get() == cat;
                        let bg = if sel {
                            theme.status.accent.subtle
                        } else {
                            theme.surface.subtle
                        };
                        let bc = if sel {
                            accent_indicator(&theme)
                        } else {
                            theme.border.default
                        };
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .padding_xy(10.0, 5.0)
                                .radius(7.0)
                                .bg(bg)
                                .border(1.0, bc),
                            &theme,
                            sel,
                        )
                    })
                    .on_press(move |_| category.set(cat))
                    .child(Text(cat.label()).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(600)
                            .color(if category.get() == cat {
                                theme.text.link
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
                let bars = filtered_hot_bars(active_cat);
                let legend_views: Vec<AnyView> = bars
                    .into_iter()
                    .map(|(short, entry)| {
                        AnyView::new(
                            Node::new()
                                .style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .flex_shrink(0.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(6.0)
                                        .padding_xy(8.0, 4.0)
                                        .radius(6.0)
                                        .bg(theme.surface.subtle)
                                        .border(1.0, theme.border.default)
                                })
                                .child(Text(short).style(move || {
                                    TypedStyle::new()
                                        .font_size(11.0)
                                        .color(state.theme().text.secondary)
                                }))
                                .child(Text(format_ns(entry.median_ns)).style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(11.0)
                                        .font_family(theme.typography.code.family.css())
                                        .font_weight(700)
                                        .color(theme.text.primary)
                                })),
                        )
                    })
                    .collect();

                AnyView::new(
                    Node::new()
                        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0))
                        .child(
                            ChartView::new(move || {
                                build_hot_path_bar_spec(active_cat, log_scale.get())
                            })
                            .test_id("bench-latest-chart")
                            .title("Cross-Layer Hot-Path Latency")
                            .aria_label(
                                "Bar chart of live Rust and C++ SceneReader hot-path latencies",
                            )
                            .nv_style(move || {
                                Some(
                                    TypedStyle::new()
                                        .width_px(1080.0)
                                        .max_width_pct(100.0)
                                        .height_px(260.0)
                                        .radius(10.0)
                                        .border(1.0, state.theme().border.default)
                                        .overflow_mode(Overflow::Hidden)
                                        .at(
                                            MediaQuery::max_width(959),
                                            RowPatch::new().height_px(200.0),
                                        ),
                                )
                            }),
                        )
                        .child(
                            Node::new()
                                .test_id("bench-bar-legend")
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(6.0),
                                )
                                .children(legend_views),
                        ),
                )
            }
        },
    );

    let trend_chart_style = move || {
        Some(
            TypedStyle::new()
                .width_px(520.0)
                .max_width_pct(100.0)
                .height_px(230.0)
                .radius(10.0)
                .border(1.0, state.theme().border.default)
                .overflow_mode(Overflow::Hidden)
                .at(
                    MediaQuery::max_width(959),
                    RowPatch::new().height_px(190.0),
                ),
        )
    };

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
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(6.0),
                            )
                            .child(Text("Machine-Scoped Wall-Clock Trend").style(move || {
                                TypedStyle::new()
                                    .font_size(15.0)
                                    .font_weight(700)
                                    .color(state.theme().text.primary)
                            }))
                            .child(
                                Badge::new(BASELINE_MACHINE_ID).variant(BadgeVariant::Neutral),
                            ),
                    )
                    .child(
                        Text(format!(
                            "Strictly scoped to machine_id={BASELINE_MACHINE_ID} (kind=wall_clock) — never mixes machines."
                        ))
                        .style(move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .color(state.theme().text.secondary)
                        }),
                    )
                    .child(
                        ChartView::new(move || build_wall_clock_trend_spec(log_scale.get()))
                            .test_id("bench-wall-trend-chart")
                            .title("Wall-Clock Benchmark Trend")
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
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(6.0),
                            )
                            .child(Text("Deterministic NV02 Wire Size").style(move || {
                                TypedStyle::new()
                                    .font_size(15.0)
                                    .font_weight(700)
                                    .color(state.theme().text.primary)
                            }))
                            .child(
                                Badge::new("kind=deterministic").variant(BadgeVariant::Success),
                            ),
                    )
                    .child(
                        Text("Machine-independent NV02 wire payload sizes from benchmarks/history.jsonl.")
                            .style(move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(state.theme().text.secondary)
                            }),
                    )
                    .child(
                        ChartView::new(build_deterministic_spec())
                            .test_id("bench-det-trend-chart")
                            .title("Deterministic NV02 Wire Sizes")
                            .aria_label("Deterministic NV02 wire byte size chart")
                            .nv_style(trend_chart_style),
                    ),
            )
    });

    Node::new()
        .test_id("bench-dashboard")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(18.0))
        .child(
            Node::new()
                .test_id("bench-controls-bar")
                .style(move || {
                    let theme = state.theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0)
                        .padding_xy(16.0, 14.0)
                        .radius(12.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                })
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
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
                                .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                                    Some(if table_view.get() {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    })
                                }))
                                .style(move || {
                                    let theme = state.theme();
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .padding_xy(12.0, 6.0)
                                            .radius(7.0)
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
                                        TypedStyle::new()
                                            .font_size(12.0)
                                            .font_weight(600)
                                            .color(state.theme().text.primary)
                                    }),
                                ),
                        ),
                ),
        )
        .child(
            Node::new()
                .test_id("bench-latest-panel")
                .style(move || {
                    let theme = state.theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(14.0)
                        .padding(20.0)
                        .radius(14.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                })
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
                                .child(
                                    Text("Cross-Layer Hot-Path Latency (benchmarks/baseline.json)")
                                        .style(move || {
                                            TypedStyle::new()
                                                .font_size(15.0)
                                                .font_weight(700)
                                                .color(state.theme().text.primary)
                                        }),
                                )
                                .child(
                                    Text(format!(
                                        "{BASELINE_MACHINE} · {BASELINE_GENERATED_AT} ({BASELINE_COMMIT}) · {} tracked rust:: & cxx:: metrics",
                                        BASELINE_BENCHMARKS.len()
                                    ))
                                    .style(move || {
                                        TypedStyle::new()
                                            .font_size(12.0)
                                            .color(state.theme().text.secondary)
                                    }),
                                ),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(6.0)
                                        .flex_wrap(FlexWrap::Wrap),
                                )
                                .child(
                                    Badge::new(move || {
                                        if log_scale.get() {
                                            "Log10 Y-Axis"
                                        } else {
                                            "Linear Y-Axis"
                                        }
                                    })
                                    .test_id("bench-scale-badge")
                                    .variant(BadgeVariant::Accent),
                                )
                                .child(
                                    Badge::new("nativeview-charts SVG")
                                        .variant(BadgeVariant::Neutral),
                                ),
                        ),
                )
                .child(main_body),
        )
        .child(trends_section)
}
