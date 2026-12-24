//! Interactive 10,000 × 50 spreadsheet [`DataGrid`] showcase demo inside `VirtualizationShowcase`.

use nativeview_abi::FlexAlign;
use nativeview_reactive::{create_effect, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_data_grid, use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, CellCoord,
    DataGrid, DataGridColumn, DataGridState, RowContent, ScrollEdge, TableSortDirection,
};
use nativeview_view::{component, use_node_rect, use_node_ref, view, AnyView, Match, View};

use crate::sections::{caption_muted_style, ui_bold_style};

const REGIONS: [&str; 4] = ["NA-East", "EU-West", "AP-South", "LATAM"];

fn build_columns() -> Vec<DataGridColumn> {
    let mut cols = Vec::with_capacity(50);
    cols.push(
        DataGridColumn::new("account", "Account")
            .width(124)
            .width_bounds(84, 280)
            .sortable(false),
    );
    cols.push(
        DataGridColumn::new("notes", "Notes & Activity")
            .width(230)
            .width_bounds(120, 420),
    );
    cols.push(
        DataGridColumn::new("region", "Region")
            .width(104)
            .width_bounds(72, 220),
    );
    cols.push(
        DataGridColumn::new("revenue", "Revenue")
            .width(112)
            .width_bounds(80, 240),
    );
    cols.push(
        DataGridColumn::new("delta", "QoQ Δ")
            .width(92)
            .width_bounds(70, 200),
    );
    for c in 5..50 {
        cols.push(
            DataGridColumn::new(format!("m{c}"), format!("Metric {c}"))
                .width(104)
                .width_bounds(72, 240),
        );
    }
    cols
}

fn display_record_id(row: usize, sort_dir: Option<TableSortDirection>) -> usize {
    if row == 0 {
        return 0;
    }
    match sort_dir {
        Some(TableSortDirection::Descending) => 10_000 - row,
        _ => row,
    }
}

#[component]
pub(super) fn DataGridDemo() -> impl View {
    let grid = use_data_grid(
        DataGridState::new(10_000, 34, build_columns(), 760.0, 268.0)
            .with_frozen_rows(1)
            .with_frozen_cols(1)
            .with_auto_measure_rows(true)
            .with_overscan(2, 1),
    );
    let host_ref = use_node_ref();
    let host_rect = use_node_rect(host_ref);
    create_effect(move || {
        if let Some(r) = host_rect.get()
            && r.width > 0.0
            && r.height > 0.0
        {
            let body_h = (r.height - 36.0).max(120.0);
            let _ = grid.set_viewport(f64::from(r.width), f64::from(body_h));
        }
    });
    let content = LocalSignal::new(RowContent::default());
    let edge = LocalSignal::new(ScrollEdge::default());
    let last_action = LocalSignal::new(String::from("Click cells, Shift+Click range, sort headers, or drag resize handles"));

    // The options are fixed for the life of a grid, so a change mounts a new one.
    let ledger = Match::new(
        move || (content.get(), edge.get()),
        move |&(row_content, scroll_edge)| AnyView::new(view! {
            DataGrid(
                grid: grid,
                row_content: row_content,
                scroll_edge: scroll_edge,
                render_placeholder: |_| AnyView::new(view! { Text("…", style: caption_muted_style) }),
                test_id: "ks-datagrid",
                header_height: 36u32,
                accessibility_label: "10,000 by 50 financial ledger data grid",
                nv_style: move || {
                    let theme = use_theme();
                    Some(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_pct(100.0)
                            .radius(theme.radius.md)
                            .border(1.0, theme.border.default),
                    )
                },
                on_action: move |act| {
                    last_action.set(format!("Last action: {act:?}"));
                },
                render_cell: move |(row, col): (usize, usize)| {
                if row == 0 {
                    let label = match col {
                        0 => "SUMMARY".to_owned(),
                        1 => "10,000 accounts · pinned aggregate row".to_owned(),
                        2 => "Global".to_owned(),
                        3 => "$148.2M".to_owned(),
                        4 => "+12.4%".to_owned(),
                        _ => format!("Σ M{col}"),
                    };
                    return AnyView::new(view! {
                        Node(style: TypedStyle::row().width_pct(100.0).align(FlexAlign::Center)) {
                            Text(label, style: ui_bold_style)
                        }
                    });
                }
                if col == 1 {
                    return AnyView::new(view! {
                        Node(style: TypedStyle::col().width_pct(100.0).gap(2.0)) {
                            Text(
                                move || {
                                    let _ = grid.sort_rev_signal().get();
                                    let rec = display_record_id(row, grid.sort().map(|s| s.direction));
                                    if row.is_multiple_of(3) {
                                        format!("Enterprise renewal #{rec}")
                                    } else {
                                        format!("Standard ledger entry #{rec}")
                                    }
                                },
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_weight(if row.is_multiple_of(3) { 600 } else { 400 })
                                        .color(theme.text.primary)
                                },
                            )
                            if row.is_multiple_of(3) {
                                Text(
                                    "Auto-measured multi-line row — expands seamlessly across frozen and scrolled bands.",
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(11.0)
                                            .color(theme.text.secondary)
                                    },
                                )
                            }
                        }
                    });
                }
                AnyView::new(view! {
                    Node(style: TypedStyle::row().width_pct(100.0).align(FlexAlign::Center)) {
                        Text(
                            move || {
                                let _ = grid.sort_rev_signal().get();
                                let rec = display_record_id(row, grid.sort().map(|s| s.direction));
                                match col {
                                    0 => format!("ACC-{rec:05}"),
                                    2 => REGIONS[rec % REGIONS.len()].to_owned(),
                                    3 => format!("${},{:03}", 10 + (rec % 890), (rec * 37) % 1000),
                                    4 => {
                                        let pct = (rec as i32 % 25) - 6;
                                        if pct >= 0 {
                                            format!("+{pct}.{}%", rec % 10)
                                        } else {
                                            format!("{pct}.{}%", rec % 10)
                                        }
                                    }
                                    _ => format!("R{rec}·C{col}"),
                                }
                            },
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .font_weight(if col == 0 { 600 } else { 400 })
                                    .color(if col == 0 {
                                        theme.text.primary
                                    } else {
                                        theme.text.secondary
                                    })
                            },
                        )
                    }
                })
            },
            )
        }),
    );

    view! {
        Node(test_id: "ks-vl-panel-datagrid", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(
                style: TypedStyle::row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(6.0)
                    .align(FlexAlign::Center),
            ) {
                Button(
                    test_id: "ks-dg-jump-top",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Outline,
                    on_press: move |()| {
                        let _ = grid.set_scroll(0.0, 0.0);
                        let _ = grid.select_cell(CellCoord::new(1, 1), false);
                    },
                ) {
                    Text("Top-Left")
                }
                Button(
                    test_id: "ks-dg-jump-mid",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Outline,
                    on_press: move |()| {
                        let target = CellCoord::new(500, 20);
                        let _ = grid.select_cell(target, false);
                        let _ = grid.scroll_cell_into_view(target);
                    },
                ) {
                    Text("Jump R500, C20")
                }
                Button(
                    test_id: "ks-dg-select-range",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Outline,
                    on_press: move |()| {
                        let _ = grid.select_cell(CellCoord::new(1, 1), false);
                        let _ = grid.select_cell(CellCoord::new(3, 3), true);
                    },
                ) {
                    Text("Select 3×3")
                }
                Button(
                    test_id: "ks-dg-widen-col1",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Outline,
                    on_press: move |()| {
                        let next_w = grid.col_width(1).saturating_add(40);
                        let _ = grid.resize_column(1, next_w);
                    },
                ) {
                    Text("Widen Notes +40px")
                }
                Button(
                    test_id: "ks-dg-row-content",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Outline,
                    on_press: move |()| content.set(match content.get() {
                        RowContent::Exact => RowContent::Stale,
                        RowContent::Stale => RowContent::Placeholder,
                        RowContent::Placeholder => RowContent::Exact,
                    }),
                ) {
                    Text(move || format!("Rows: {:?}", content.get()))
                }
                Button(
                    test_id: "ks-dg-scroll-edge",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Outline,
                    on_press: move |()| edge.set(match edge.get() {
                        ScrollEdge::Free => ScrollEdge::Hold,
                        ScrollEdge::Hold => ScrollEdge::Free,
                    }),
                ) {
                    Text(move || format!("Edge: {:?}", edge.get()))
                }
                Badge(
                    test_id: "ks-dg-status",
                    label: move || {
                        let _ = grid.selection_rev_signal().get();
                        let _ = grid.sort_rev_signal().get();
                        let _ = grid.layout_rev_signal().get();
                        let sel = grid.selection().map_or_else(
                            || "None".to_owned(),
                            |r| {
                                if r.is_single_cell() {
                                    format!("R{}C{}", r.focus.row, r.focus.col)
                                } else {
                                    let (a, b) = r.normalized();
                                    format!(
                                        "R{}C{}..R{}C{} ({})",
                                        a.row,
                                        a.col,
                                        b.row,
                                        b.col,
                                        r.cell_count()
                                    )
                                }
                            },
                        );
                        let sort = grid.sort().map_or_else(
                            || "None".to_owned(),
                            |s| {
                                let d = match s.direction {
                                    TableSortDirection::Ascending => "Asc",
                                    TableSortDirection::Descending => "Desc",
                                    _ => "Other",
                                };
                                format!("C{} {d}", s.col)
                            },
                        );
                        format!("10k×50 · Frz 1R/1C · Sel {sel} · Sort {sort}")
                    },
                    variant: BadgeVariant::Success,
                )
            }
            Text(move || last_action.get(), style: caption_muted_style)
            Node(
                node_ref: host_ref,
                style: TypedStyle::new().width_pct(100.0).min_width_px(0.0).height_px(304.0),
            ) {
                {ledger}
            }
        }
    }
}
