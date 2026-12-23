//! Full Per-Module Capability & Platform Matrix rendered via semantic `nativeview_ui::Table` listing
//! every single capability module individually with search, category, and level filters.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::use_docs_state;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, FlexWrap};
use nativeview_ui::{
    Badge, BadgeVariant, Input, Table, TableAlign, TableBody, TableCell, TableHead,
    TableHeaderCell, TableRow, accent_indicator, with_subtle_nav_states,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use super::data::{
    MATRIX_LEAF_COLUMNS, ModuleEntry, ProgressDataset, module_category_label, progress_dataset,
};
use crate::site::contains_ascii_ci;

const MODULE_CATEGORY_FILTERS: &[(&str, &str)] = &[
    ("os-service", "OS Services"),
    ("media", "Media"),
    ("graphics", "Graphics"),
    ("ui-primitive", "UI Primitives"),
    ("web-interop", "Web Interop"),
    ("system", "System & Layout"),
];

fn category_matches(cat: &str, filter: &str) -> bool {
    match filter {
        "system" => matches!(cat, "system" | "layout" | "input" | "devtools" | "storage"),
        other => cat == other,
    }
}

fn leaf_cell_status(entry: &ModuleEntry, keys: &[&str]) -> (&'static str, u8) {
    let mut best = 0u8;
    for (k, status) in &entry.leaves {
        if keys.contains(&k.as_str()) {
            let rank = match status.as_str() {
                "verified" => 3,
                "cross-verified" => 2,
                _ => 1,
            };
            if rank > best {
                best = rank;
            }
        }
    }
    match best {
        3 => ("✓", 3),
        2 => ("◐", 2),
        1 => ("○", 1),
        _ => ("—", 0),
    }
}

fn filtered_modules<'a>(
    ds: &'a ProgressDataset,
    q: &str,
    active_cat: Option<&'static str>,
    active_lvl: Option<&'static str>,
) -> Vec<&'a ModuleEntry> {
    ds.modules
        .iter()
        .filter(|m| active_cat.is_none_or(|c| category_matches(&m.category, c)))
        .filter(|m| active_lvl.is_none_or(|l| m.level == l))
        .filter(|m| {
            if q.is_empty() {
                return true;
            }
            contains_ascii_ci(&m.id, q)
                || contains_ascii_ci(&m.summary, q)
                || contains_ascii_ci(&m.category, q)
                || m.leaves.iter().any(|(leaf, _)| contains_ascii_ci(leaf, q))
                || m.gaps.iter().any(|g| contains_ascii_ci(g, q))
        })
        .collect()
}

#[component]
pub fn ModuleMatrixSection() -> impl View {
    let state = use_docs_state();

    let search = Signal::new(String::new());
    let category_filter = LocalSignal::new(Option::<&'static str>::None);
    let level_filter = LocalSignal::new(Option::<&'static str>::None);

    let level_pills: Vec<AnyView> = [
        ("all", "All Levels", None),
        ("l2", "L2", Some("L2")),
        ("l1", "L1", Some("L1")),
    ]
    .into_iter()
    .map(|(lid, llabel, lval)| {
        AnyView::new(
            Node::new()
                .test_id(format!("module-level-{lid}"))
                .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                    Some(if level_filter.get() == lval {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }))
                .style(move || {
                    let theme = state.theme();
                    let sel = level_filter.get() == lval;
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
                            .padding_xy(9.0, 5.0)
                            .radius(7.0)
                            .bg(bg)
                            .border(1.0, bc),
                        &theme,
                        sel,
                    )
                })
                .on_press(move |_| level_filter.set(lval))
                .child(Text(llabel).style(move || {
                    let theme = state.theme();
                    let sel = level_filter.get() == lval;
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

    let mut cat_pills: Vec<AnyView> = Vec::with_capacity(MODULE_CATEGORY_FILTERS.len() + 1);
    cat_pills.push(AnyView::new(
        Node::new()
            .test_id("module-cat-all")
            .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                Some(if category_filter.get().is_none() {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            }))
            .style(move || {
                let theme = state.theme();
                let sel = category_filter.get().is_none();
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
                        .padding_xy(9.0, 5.0)
                        .radius(7.0)
                        .bg(bg)
                        .border(1.0, bc),
                    &theme,
                    sel,
                )
            })
            .on_press(move |_| category_filter.set(None))
            .child(Text("All").style(move || {
                let theme = state.theme();
                let sel = category_filter.get().is_none();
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
    for &(cid, clabel) in MODULE_CATEGORY_FILTERS {
        cat_pills.push(AnyView::new(
            Node::new()
                .test_id(format!("module-cat-{cid}"))
                .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                    Some(if category_filter.get() == Some(cid) {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }))
                .style(move || {
                    let theme = state.theme();
                    let sel = category_filter.get() == Some(cid);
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
                            .padding_xy(9.0, 5.0)
                            .radius(7.0)
                            .bg(bg)
                            .border(1.0, bc),
                        &theme,
                        sel,
                    )
                })
                .on_press(move |_| category_filter.set(Some(cid)))
                .child(Text(clabel).style(move || {
                    let theme = state.theme();
                    let sel = category_filter.get() == Some(cid);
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

    let mut header_cells: Vec<AnyView> = Vec::with_capacity(MATRIX_LEAF_COLUMNS.len() + 5);
    header_cells.push(AnyView::new(
        TableHeaderCell::new().children(Text("Module")),
    ));
    header_cells.push(AnyView::new(
        TableHeaderCell::new()
            .align(TableAlign::Center)
            .children(Text("Level")),
    ));
    header_cells.push(AnyView::new(
        TableHeaderCell::new()
            .align(TableAlign::Center)
            .children(Text("Direct-FFI")),
    ));
    for &(col_label, _) in MATRIX_LEAF_COLUMNS {
        header_cells.push(AnyView::new(
            TableHeaderCell::new()
                .align(TableAlign::Center)
                .children(Text(col_label)),
        ));
    }
    header_cells.push(AnyView::new(
        TableHeaderCell::new().children(Text("Example")),
    ));
    header_cells.push(AnyView::new(
        TableHeaderCell::new().children(Text("Known Gaps")),
    ));

    let body_rows = Match::new(
        move || (search.get(), category_filter.get(), level_filter.get()),
        move |(q, active_cat, active_lvl): &(String, Option<&'static str>, Option<&'static str>)| {
            let ds = progress_dataset();
            let rows = filtered_modules(&ds, q.trim(), *active_cat, *active_lvl);
            let row_views: Vec<AnyView> = rows
                .into_iter()
                .map(|m| {
                    let level_var = if m.level == "L2" || m.level == "L3" || m.level == "L4" {
                        BadgeVariant::Success
                    } else if m.level == "L1" {
                        BadgeVariant::Warning
                    } else {
                        BadgeVariant::Neutral
                    };
                    let ffi_label = if m.direct_spec {
                        "Direct".to_string()
                    } else {
                        "Table".to_string()
                    };
                    let direct_spec = m.direct_spec;
                    let ex_label = if m.example_platforms.is_empty() {
                        "—".to_string()
                    } else {
                        m.example_platforms.join(", ")
                    };
                    let gap_label = match m.gaps.as_slice() {
                        [] => "None".to_string(),
                        [only] => only.clone(),
                        [first, rest @ ..] => format!("{first} (+{})", rest.len()),
                    };

                    let mut cells: Vec<AnyView> = Vec::with_capacity(MATRIX_LEAF_COLUMNS.len() + 5);
                    cells.push(AnyView::new(
                        TableCell::new().children(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(2.0))
                                .child(Text(m.id.clone()).style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_weight(700)
                                        .font_family(theme.typography.code.family.css())
                                        .color(theme.text.primary)
                                }))
                                .child(Text(module_category_label(&m.category)).style(move || {
                                    TypedStyle::new()
                                        .font_size(11.0)
                                        .color(state.theme().text.secondary)
                                })),
                        ),
                    ));
                    cells.push(AnyView::new(
                        TableCell::new()
                            .align(TableAlign::Center)
                            .children(Badge::new(m.level.clone()).variant(level_var)),
                    ));
                    cells.push(AnyView::new(
                        TableCell::new().align(TableAlign::Center).children(
                            Text(ffi_label).style(move || {
                                let theme = state.theme();
                                TypedStyle::new()
                                    .font_size(11.0)
                                    .font_family(theme.typography.code.family.css())
                                    .color(if direct_spec {
                                        theme.text.link
                                    } else {
                                        theme.text.secondary
                                    })
                            }),
                        ),
                    ));
                    for &(_, keys) in MATRIX_LEAF_COLUMNS {
                        let (glyph, rank) = leaf_cell_status(m, keys);
                        cells.push(AnyView::new(
                            TableCell::new().align(TableAlign::Center).children(
                                Text(glyph).style(move || {
                                    let theme = state.theme();
                                    let color = match rank {
                                        3 => theme.status.success.text,
                                        2 => theme.status.info.text,
                                        1 => theme.status.warning.text,
                                        _ => theme.text.secondary,
                                    };
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_weight(700)
                                        .color(color)
                                }),
                            ),
                        ));
                    }
                    cells.push(AnyView::new(
                        TableCell::new().children(Text(ex_label).style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_family(theme.typography.code.family.css())
                                .color(theme.text.secondary)
                        })),
                    ));
                    cells.push(AnyView::new(
                        TableCell::new().children(Text(gap_label).style(move || {
                            TypedStyle::new()
                                .font_size(11.0)
                                .color(state.theme().text.secondary)
                                .line_height_ratio(1.4)
                        })),
                    ));

                    AnyView::new(
                        TableRow::new()
                            .test_id(format!("module-row-{}", m.id))
                            .children(cells),
                    )
                })
                .collect();
            row_views
        },
    );

    Node::new()
        .test_id("progress-module-matrix-section")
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
                        .align_items(FlexAlign::FlexEnd)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(10.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(3.0))
                        .child(
                            Text(move || {
                                let ds = progress_dataset();
                                let count = search.with_view(|qv| {
                                    filtered_modules(
                                        &ds,
                                        qv.trim(),
                                        category_filter.get(),
                                        level_filter.get(),
                                    )
                                    .len()
                                });
                                format!(
                                    "Per-Module Capability & Platform Matrix ({count} / {} Modules)",
                                    ds.modules.len()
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
                            Text("Every capability module under packages/modules/* listed individually. ✓ Verified live · ◐ Cross-verified · ○ Stub · — N/A or planned.")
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
                                .gap(6.0),
                        )
                        .children(level_pills),
                ),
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
                        .gap(10.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .min_width_px(220.0)
                                .max_width_px(320.0)
                                .flex_grow(1.0),
                        )
                        .child(
                            Input::new()
                                .test_id("module-matrix-search")
                                .value(move || search.get())
                                .placeholder("Filter modules, leaves, or gaps...")
                                .on_change(move |v: String| {
                                    let _ = search.set_str(&v);
                                }),
                        ),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        )
                        .children(cat_pills),
                ),
        )
        .child(
            Table::new()
                .test_id("progress-modules-table")
                .dense(true)
                .striped(true)
                .aria_label("All 30 capability modules and platform leaf verification status")
                .children((
                    TableHead::new().children(TableRow::new().children(header_cells)),
                    TableBody::new().children(body_rows),
                )),
        )
}
