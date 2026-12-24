//! Interactive `/progress` Dashboard dogfooding L4 `nativeview-charts`, `nativeview-progress`, `nativeview-gauge`,
//! `nativeview_ui::Table`, and `nativeview_ui::Disclosure` directly from `docs/progress.json` and
//! `docs/progress-history.jsonl`.

pub mod codec;
pub mod data;
mod table;
mod treemap;
mod ui_tiers;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    Badge, BadgeVariant, ChartView, Gauge, GaugeStyle, Progress, link_href_modifier,
    with_pressable_states,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use crate::landing::SiteFooter;
use data::{
    build_growth_trend_spec, build_maturity_trend_spec, build_readiness_stacked_spec,
    format_loc_u64, progress_data_rev, progress_dataset, readiness_percentages_for,
};

/// Full-bleed `/progress` Dashboard page rendered inside the unified `nativeview-docs` shell.
#[component]
pub fn ProgressPage() -> impl View {
    let rev = progress_data_rev().subscribe();
    Match::new(move || rev.get(), |_: &u64| AnyView::new(ProgressPageInner::new()))
}

#[component]
fn ProgressPageInner() -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let ds = progress_dataset();

    let (l0_pct, l1_pct, l2_plus_pct) = readiness_percentages_for(&ds);
    let l2_count = ds.level_counts[2];
    let l1_count = ds.level_counts[1];
    let l0_count = ds.level_counts[0];
    let l3_l4_count = ds.level_counts[3] + ds.level_counts[4];
    let l2_plus_count = l2_count + l3_l4_count;
    let tracked_dirs = ds.tracked_dirs;
    let l3_l4_pct = (l3_l4_count as f64 / tracked_dirs.max(1) as f64) * 100.0;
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
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().padding_xy(16.0, 0.0),
        );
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
    let trend_chart_style = move || {
        Some(
            TypedStyle::new()
                .width_px(520.0)
                .max_width_pct(100.0)
                .height_px(240.0)
                .radius(10.0)
                .border(1.0, state.theme().border.default)
                .overflow_mode(Overflow::Hidden)
                .at(
                    MediaQuery::max_width(959),
                    RowPatch::new().height_px(195.0),
                ),
        )
    };

    Node::new()
        .test_id("progress-page")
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
                                                Badge::new(format!("Updated {}", ds.updated))
                                                    .variant(BadgeVariant::Accent),
                                            )
                                            .child(
                                                Badge::new("docs/progress.json SSoT")
                                                    .variant(BadgeVariant::Neutral),
                                            )
                                            .child(
                                                Badge::new(l0_summary_badge)
                                                    .variant(BadgeVariant::Success),
                                            ),
                                    )
                                    .child(
                                        Node::new()
                                            .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                                            .child(
                                                Text("Project Progress & Maturity Matrix").style(
                                                    move || {
                                                        TypedStyle::new()
                                                            .font_size(34.0)
                                                            .font_weight(800)
                                                            .color(state.theme().text.primary)
                                                    },
                                                ),
                                            ),
                                    )
                                    .child(
                                        Text("Honest L0–L4 quality tracking across every tracked package, capability module leaf, and clean-slate UI maturity tier — compiled directly from docs/progress.json.")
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
                                    .test_id("progress-to-benchmarks-link")
                                    .aria(AriaProps::new().role(AriaRole::Link))
                                    .with(link_href_modifier(bench_href))
                                    .style(move || {
                                        let theme = state.theme();
                                        with_pressable_states(
                                            TypedStyle::new()
                                                .padding_xy(14.0, 9.0)
                                                .radius(8.0)
                                                .bg(theme.surface.base)
                                                .border(1.0, theme.border.default),
                                            &theme,
                                            theme.surface.base,
                                            false,
                                        )
                                    })
                                    .on_press(move |_| {
                                        navigate_to(state, DocsRoute::new("/benchmarks"));
                                    })
                                    .child(Text("Live Benchmarks →").style(move || {
                                        TypedStyle::new()
                                            .font_size(13.0)
                                            .font_weight(600)
                                            .color(state.theme().text.link)
                                    })),
                            ),
                    )
                    .child(
                        Node::new()
                            .test_id("progress-overview-kpis")
                            .style(kpi_row_style)
                            .child(KpiCard::new(
                                "Tracked Packages",
                                format!("{tracked_dirs}"),
                                format!(
                                    "{} crates · {}",
                                    ds.cargo_crates,
                                    format_loc_u64(ds.total_loc)
                                ),
                            ))
                            .child(KpiCard::new(
                                "Capability Modules",
                                format!("{}", ds.module_count),
                                format!("{} Direct-FFI specs", ds.direct_spec_modules),
                            ))
                            .child(KpiCard::new(
                                "Platform Hosts",
                                format!("{}", ds.host_count),
                                format!(
                                    "{} verified / {} cross leaves",
                                    ds.verified_leaves, ds.cross_verified_leaves
                                ),
                            ))
                            .child(KpiCard::new(
                                "L2 Working Core",
                                format!("{l2_plus_pct:.0}%"),
                                format!(
                                    "{l2_count} L2 · {l1_count} L1 ({l1_pct:.0}%) · {l0_count} L0 ({l0_pct:.0}%)"
                                ),
                            )),
                    )
                    .child(
                        Node::new()
                            .test_id("progress-readiness-card")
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
                                            .gap(12.0),
                                    )
                                    .child(
                                        Node::new()
                                            .style(TypedStyle::new().flex_col().gap(3.0))
                                            .child(
                                                Text("Honest L0–L4 Readiness Breakdown").style(
                                                    move || {
                                                        TypedStyle::new()
                                                            .font_size(15.0)
                                                            .font_weight(700)
                                                            .color(state.theme().text.primary)
                                                    },
                                                ),
                                            )
                                            .child(
                                                Text(format!(
                                                    "L2 Working Core: {l2_count} ({l2_plus_pct:.1}% L2+) · L1 Prototype: {l1_count} ({l1_pct:.1}%) · L0 Stub: {l0_count} ({l0_pct:.1}%) · L3–L4 Production/Gold: {l3_l4_count} ({l3_l4_pct:.1}%)"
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
                                                    .gap(12.0),
                                            )
                                            .child(
                                                Gauge::new(l2_plus_pct as f32)
                                                    .test_id("progress-l2-gauge")
                                                    .min(0.0)
                                                    .max(100.0)
                                                    .style(GaugeStyle::CircularCapacity)
                                                    .label("L2+ Core")
                                                    .value_text(format!("{l2_plus_pct:.0}%"))
                                                    .tint(move || {
                                                        Some(state.theme().status.success.text)
                                                    }),
                                            )
                                            .child(
                                                Node::new()
                                                    .style(TypedStyle::new().flex_col().gap(2.0))
                                                    .child(
                                                        Text(format!(
                                                            "{l2_plus_count} / {tracked_dirs} at L2+"
                                                        ))
                                                        .style(move || {
                                                            TypedStyle::new()
                                                                .font_size(13.0)
                                                                .font_weight(700)
                                                                .color(
                                                                    state.theme().status.success.text,
                                                                )
                                                        }),
                                                    )
                                                    .child(
                                                        Text("L3–L4 requires live multi-OS QA")
                                                            .style(move || {
                                                                TypedStyle::new()
                                                                    .font_size(11.0)
                                                                    .color(
                                                                        state.theme().text.secondary,
                                                                    )
                                                            }),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                ChartView::new(readiness_spec)
                                    .test_id("progress-readiness-bar")
                                    .title("L0-L4 Maturity Distribution")
                                    .aria_label("Segmented horizontal bar showing L2 Working Core vs L1 Prototype vs L0 and L3-L4")
                                    .nv_style(
                                        TypedStyle::new()
                                            .width_px(1100.0)
                                            .max_width_pct(100.0)
                                            .height_px(96.0)
                                            .radius(8.0)
                                            .overflow_mode(Overflow::Hidden)
                                            .at(
                                                MediaQuery::max_width(959),
                                                RowPatch::new().height_px(84.0),
                                            ),
                                    ),
                            )
                            .child(
                                Progress::new()
                                    .value(l2_plus_count as f32)
                                    .total(tracked_dirs.max(1) as f32)
                                    .tint(move || Some(state.theme().status.success.text))
                                    .accessibility_label(format!(
                                        "{l2_plus_count} of {tracked_dirs} packages at L2+ Working Core"
                                    )),
                            ),
                    )
                    .child(
                        Node::new()
                            .test_id("progress-trends-row")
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
                                    .child(Text("L2+ Maturity Over Time (%)").style(move || {
                                        TypedStyle::new()
                                            .font_size(15.0)
                                            .font_weight(700)
                                            .color(state.theme().text.primary)
                                    }))
                                    .child(
                                        Text("Share of tracked packages at L2 Working Core & UI Tier-1 completion from docs/progress-history.jsonl.")
                                            .style(move || {
                                                TypedStyle::new()
                                                    .font_size(12.0)
                                                    .color(state.theme().text.secondary)
                                            }),
                                    )
                                    .child(
                                        ChartView::new(maturity_spec)
                                            .test_id("progress-maturity-trend-chart")
                                            .title("L2+ Maturity Over Time (%)")
                                            .aria_label("Area chart of L2+ maturity percentage and UI Tier-1 percentage over time")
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
                                    .child(Text("Codebase Growth (Source LOC)").style(move || {
                                        TypedStyle::new()
                                            .font_size(15.0)
                                            .font_weight(700)
                                            .color(state.theme().text.primary)
                                    }))
                                    .child(
                                        Text("Non-generated, non-blank source lines of code across packages/, hosts/, and examples/ over time.")
                                            .style(move || {
                                                TypedStyle::new()
                                                    .font_size(12.0)
                                                    .color(state.theme().text.secondary)
                                            }),
                                    )
                                    .child(
                                        ChartView::new(growth_spec)
                                            .test_id("progress-growth-trend-chart")
                                            .title("Codebase Growth (Source LOC)")
                                            .aria_label("Area chart of non-generated source lines of code over time")
                                            .nv_style(trend_chart_style),
                                    ),
                            ),
                    )
                    .child(treemap::TreemapSection::new())
                    .child(table::ModuleMatrixSection::new())
                    .child(ui_tiers::UiMaturitySection::new())
                    .child(SiteFooter::new()),
            ),
        )
}

#[component]
fn KpiCard(label: &'static str, value: String, sub: String) -> impl View {
    let state = use_docs_state();

    Node::new()
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .flex_1()
                .min_width_px(210.0)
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
                .font_size(26.0)
                .font_weight(800)
                .font_family(theme.typography.code.family.css())
                .color(theme.text.primary)
        }))
        .child(Text(sub).style(move || {
            TypedStyle::new()
                .font_size(11.0)
                .color(state.theme().text.secondary)
        }))
}
