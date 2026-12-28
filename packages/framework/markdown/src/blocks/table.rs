//! GFM tables.

use nativeview_mdx::{Inline, MdxTableAlign};
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Table, TableAlign as UiTableAlign, TableBody, TableCell, TableHead, TableHeaderCell,
    TableHeaderScope, TableRow, use_theme,
};
use nativeview_view::{AnyView, View, component};

use crate::host::test_id_prefix;
use crate::inlines::InlinesView;

#[component]
pub(super) fn TableView(
    alignments: Vec<MdxTableAlign>,
    headers: Vec<Vec<Inline>>,
    rows: Vec<Vec<Vec<Inline>>>,
    scope_key: String,
) -> impl View {
    let cell_align = |col: usize| -> UiTableAlign {
        match alignments.get(col).copied().unwrap_or(MdxTableAlign::Unset) {
            MdxTableAlign::Center => UiTableAlign::Center,
            MdxTableAlign::Right => UiTableAlign::Right,
            MdxTableAlign::Left | MdxTableAlign::Unset => UiTableAlign::Left,
        }
    };

    let col_count = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let total_rows = rows.len() + usize::from(!headers.is_empty());
    let body_row_base = if headers.is_empty() { 1 } else { 2 };
    let min_table_w = if col_count >= 3 {
        (col_count as u32).saturating_mul(135).min(680)
    } else {
        0
    };
    let table_style = (min_table_w > 0).then(|| TypedStyle::new().min_width_px(min_table_w as f32));

    let head_el = (!headers.is_empty()).then(|| {
        let th_cells: Vec<AnyView> = headers
            .into_iter()
            .enumerate()
            .map(|(col_idx, cell)| {
                AnyView::new(
                    TableHeaderCell::new()
                        .scope(TableHeaderScope::Col)
                        .align(cell_align(col_idx))
                        .col_index((col_idx + 1) as u32)
                        .children(
                            InlinesView::new(cell)
                                .font_size(move || use_theme().typography.ui.size.round() as u32)
                                .bold(true),
                        ),
                )
            })
            .collect();
        AnyView::new(TableHead::new().children(TableRow::new().row_index(1u32).children(th_cells)))
    });

    let body_el = (!rows.is_empty()).then(|| {
        let tr_views: Vec<AnyView> = rows
            .into_iter()
            .enumerate()
            .map(|(row_idx, row)| {
                let td_cells: Vec<AnyView> = row
                    .into_iter()
                    .enumerate()
                    .map(|(col_idx, cell)| {
                        AnyView::new(
                            TableCell::new()
                                .align(cell_align(col_idx))
                                .col_index((col_idx + 1) as u32)
                                .children(InlinesView::new(cell).font_size(move || {
                                    use_theme().typography.ui.size.round() as u32
                                })),
                        )
                    })
                    .collect();
                AnyView::new(
                    TableRow::new()
                        .row_index((row_idx + body_row_base) as u32)
                        .even(row_idx % 2 == 1)
                        .children(td_cells),
                )
            })
            .collect();
        AnyView::new(TableBody::new().children(tr_views))
    });

    let sections: Vec<AnyView> = [head_el, body_el].into_iter().flatten().collect();

    let prefix = test_id_prefix();
    Table::new()
        .wrapper_test_id(format!("{prefix}-table-wrap-{scope_key}"))
        .test_id(format!("{prefix}-table-{scope_key}"))
        .striped(true)
        .row_count((total_rows > 0).then_some(total_rows as u32))
        .col_count((col_count > 0).then_some(col_count as u32))
        .nv_style(table_style)
        .children(sections)
}
