//! Hierarchical Squarified Treemap section for `/progress` with interactive weighting toggle
//! (`Balanced √LOC | Equal Weight | Raw LOC`), area filters, clickable treemap tiles, and
//! selected-package detail drawer.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_charts::{ChartSelection, TreemapWeighting};
use nativeview_docs::use_docs_state;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, FlexWrap, ListStyleType, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{Badge, BadgeVariant, ChartView, accent_indicator, with_subtle_nav_states};
use nativeview_view::{
    component, AnyView, AriaProps, ListItem, Match, Node, Text, UnorderedList, View,
};

use super::data::{
    PROGRESS_AREAS, PackageEntry, ProgressDataset, area_label, build_treemap_spec,
    find_treemap_selection, format_loc, progress_dataset, resolve_treemap_selection,
};

fn level_badge_variant(level: &str) -> BadgeVariant {
    match level {
        "L2" | "L3" | "L4" => BadgeVariant::Success,
        "L1" => BadgeVariant::Warning,
        _ => BadgeVariant::Neutral,
    }
}

fn resolve_selected_entry<'a>(
    ds: &'a ProgressDataset,
    active_area: Option<&'static str>,
    sel: &(String, String),
) -> Option<&'a PackageEntry> {
    let mut visible = ds
        .packages
        .iter()
        .filter(|p| active_area.is_none_or(|a| p.area == a));
    let first = visible.next()?;
    if first.area == sel.0 && first.id == sel.1 {
        return Some(first);
    }
    visible
        .find(|p| p.area == sel.0 && p.id == sel.1)
        .or(Some(first))
}

#[component]
pub fn TreemapSection() -> impl View {
    let state = use_docs_state();
    let ds = progress_dataset();

    let weighting = LocalSignal::new(TreemapWeighting::Sqrt);
    let area_filter = LocalSignal::new(Option::<&'static str>::None);
    let selected_pkg = LocalSignal::new(
        ds.packages
            .first()
            .map(|p| (p.area.clone(), p.id.clone()))
            .unwrap_or_else(|| ("core".to_owned(), "abi".to_owned())),
    );

    let weight_options: [(&'static str, &'static str, TreemapWeighting); 3] = [
        ("sqrt", "Balanced √LOC", TreemapWeighting::Sqrt),
        ("equal", "Equal Weight", TreemapWeighting::Equal),
        ("raw", "Raw LOC", TreemapWeighting::Raw),
    ];

    let weight_pills: Vec<AnyView> = weight_options
        .into_iter()
        .map(|(wid, wlabel, mode)| {
            AnyView::new(
                Node::new()
                    .test_id(format!("treemap-weight-{wid}"))
                    .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                        Some(if weighting.get() == mode {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .style(move || {
                        let theme = state.theme();
                        let sel = weighting.get() == mode;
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
                    .on_press(move |_| weighting.set(mode))
                    .child(Text(wlabel).style(move || {
                        let theme = state.theme();
                        let sel = weighting.get() == mode;
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(600)
                            .color(if sel {
                                theme.text.link
                            } else {
                                theme.text.secondary
                            })
                    })),
            )
        })
        .collect();

    let mut area_pills: Vec<AnyView> = Vec::with_capacity(PROGRESS_AREAS.len() + 1);
    area_pills.push(AnyView::new(
        Node::new()
            .test_id("treemap-area-all")
            .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                Some(if area_filter.get().is_none() {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            }))
            .style(move || {
                let theme = state.theme();
                let sel = area_filter.get().is_none();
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
            .on_press(move |_| area_filter.set(None))
            .child(
                Text(format!("All ({})", ds.packages.len())).style(move || {
                    let theme = state.theme();
                    let sel = area_filter.get().is_none();
                    TypedStyle::new()
                        .font_size(12.0)
                        .font_weight(600)
                        .color(if sel {
                            theme.text.link
                        } else {
                            theme.text.secondary
                        })
                }),
            ),
    ));
    for &(area_key, area_title) in PROGRESS_AREAS {
        let count = ds
            .packages
            .iter()
            .filter(|p| p.area == area_key)
            .count();
        area_pills.push(AnyView::new(
            Node::new()
                .test_id(format!("treemap-area-{area_key}"))
                .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                    Some(if area_filter.get() == Some(area_key) {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }))
                .style(move || {
                    let theme = state.theme();
                    let sel = area_filter.get() == Some(area_key);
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
                .on_press(move |_| area_filter.set(Some(area_key)))
                .child(Text(format!("{area_title} ({count})")).style(move || {
                    let theme = state.theme();
                    let sel = area_filter.get() == Some(area_key);
                    TypedStyle::new()
                        .font_size(12.0)
                        .font_weight(600)
                        .color(if sel {
                            theme.text.link
                        } else {
                            theme.text.secondary
                        })
                })),
        ));
    }

    let detail_drawer = Match::new(
        move || (area_filter.get(), selected_pkg.get()),
        move |(active_area, sel): &(Option<&'static str>, (String, String))| {
            let ds = progress_dataset();
            let Some(pkg) = resolve_selected_entry(&ds, *active_area, sel) else {
                return AnyView::new(());
            };
            let gaps_section = (!pkg.gaps.is_empty()).then(|| {
                let gap_rows: Vec<AnyView> = pkg
                    .gaps
                    .iter()
                    .map(|gap| AnyView::new(ListItem().child(Text(gap.to_string()))))
                    .collect();
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(4.0))
                    .child(Text("Known Gaps:").style(move || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(700)
                            .color(state.theme().status.warning.text)
                    }))
                    .child(UnorderedList().children(gap_rows).style(move || {
                        TypedStyle::new()
                            .flex_col()
                            .gap(4.0)
                            .padding_left(16.0)
                            .list_style_type(ListStyleType::Disc)
                            .font_size(12.0)
                            .color(state.theme().text.secondary)
                            .line_height_ratio(1.45)
                    }))
            });

            AnyView::new(
                Node::new()
                    .test_id("treemap-detail-drawer")
                    .style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(10.0)
                            .padding(16.0)
                            .radius(10.0)
                            .bg(theme.surface.subtle)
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
                                    .style(
                                        TypedStyle::new()
                                            .flex_row()
                                            .align_items(FlexAlign::Center)
                                            .flex_wrap(FlexWrap::Wrap)
                                            .gap(8.0),
                                    )
                                    .child(Text(format!("{}/{}", pkg.area, pkg.id)).style(
                                        move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(14.0)
                                                .font_weight(700)
                                                .font_family(theme.typography.code.family.css())
                                                .color(theme.text.primary)
                                        },
                                    ))
                                    .child(
                                        Badge::new(pkg.level.clone())
                                            .variant(level_badge_variant(&pkg.level)),
                                    )
                                    .child(
                                        Badge::new(format_loc(pkg.loc))
                                            .variant(BadgeVariant::Neutral),
                                    )
                                    .child(
                                        Badge::new(pkg.disposition.clone())
                                            .variant(BadgeVariant::Accent),
                                    ),
                            )
                            .child(
                                Text(format!("Area: {}", area_label(&pkg.area))).style(move || {
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .color(state.theme().text.secondary)
                                }),
                            ),
                    )
                    .child(Text(pkg.summary.clone()).style(move || {
                        TypedStyle::new()
                            .font_size(13.0)
                            .color(state.theme().text.primary)
                            .line_height_ratio(1.5)
                    }))
                    .child(gaps_section),
            )
        },
    );

    Node::new()
        .test_id("progress-treemap-section")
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
                            Text(move || {
                                let ds = progress_dataset();
                                let active_area = area_filter.get();
                                let count = ds
                                    .packages
                                    .iter()
                                    .filter(|p| active_area.is_none_or(|a| p.area == a))
                                    .count();
                                format!(
                                    "Workspace Architecture Treemap ({count} Tracked Packages)"
                                )
                            })
                            .style(move || {
                                TypedStyle::new()
                                    .font_size(16.0)
                                    .font_weight(700)
                                    .color(state.theme().text.primary)
                            }),
                        )
                        .child(
                            Text("Real non-generated source LOC per directory. Click any tile to inspect package details. Amber hatched tiles uniquely mark L1 Prototype packages.")
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .color(state.theme().text.secondary)
                                }),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("treemap-weighting-toggle")
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        )
                        .children(weight_pills),
                ),
        )
        .child(
            Node::new()
                .test_id("treemap-area-filters")
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0),
                )
                .children(area_pills),
        )
        .child(
            ChartView::new(move || build_treemap_spec(weighting.get(), area_filter.get()))
                .test_id("progress-treemap-chart")
                .title("Workspace Package Maturity Treemap")
                .aria_label("Hierarchical squarified treemap of all tracked packages sized by source LOC. Select any tile to inspect package details.")
                .selected(move || {
                    let ds = progress_dataset();
                    let active_area = area_filter.get();
                    let sel = selected_pkg.get();
                    resolve_selected_entry(&ds, active_area, &sel)
                        .and_then(|pkg| find_treemap_selection(&ds, active_area, &pkg.area, &pkg.id))
                })
                .on_select(move |sel: ChartSelection| {
                    let ds = progress_dataset();
                    if let Some(pair) = resolve_treemap_selection(&ds, area_filter.get(), sel) {
                        selected_pkg.set(pair);
                    }
                })
                .nv_style(move || {
                    Some(
                        TypedStyle::new()
                            .width_px(1138.0)
                            .max_width_pct(100.0)
                            .height_px(440.0)
                            .radius(10.0)
                            .border(1.0, state.theme().border.default)
                            .overflow_mode(Overflow::Hidden)
                            .at(
                                MediaQuery::max_width(959),
                                RowPatch::new().height_px(300.0),
                            ),
                    )
                }),
        )
        .child(detail_drawer)
}
