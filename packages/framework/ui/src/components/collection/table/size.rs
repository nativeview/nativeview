//! How wide columns and how high rows are.

use nativeview_collection_view::prelude::{Field, FieldType};
use nativeview_reactive::{Memo, create_effect, untrack};
use nativeview_virtual_list::Px16;

use super::{HEADER_ROWS, Sheet};
use crate::theme::use_theme;

/// Height of the header, before the scale of the text.
const HEADER: f32 = 32.0;
/// A column can be made as narrow as this, and as wide.
pub(super) const MIN_WIDTH: f32 = 48.0;
pub(super) const MAX_WIDTH: f32 = 1200.0;
/// The first column stays in sight unless it takes more of the table than this.
const MAX_FROZEN: f32 = 0.6;

/// What a table measures, in whole pixels: a line between two of them would be blurred.
#[derive(Clone, PartialEq, Debug)]
struct Sizes {
    rows: usize,
    header: f32,
    row: f32,
    columns: Vec<f32>,
    frozen: usize,
}

/// Keeps the grid as large as what is in it.
pub(super) fn follow(sheet: Sheet) {
    let grid = sheet.grid;
    let widths = Memo::new(move || widths(sheet, grid.viewport_width().get()));
    let sizes = Memo::new(move || {
        let theme = use_theme();
        let (columns, room) = (widths.get(), grid.viewport_width().get());
        let is_narrow = columns.first().is_some_and(|first| room > 0.0 && *first > room * MAX_FROZEN);
        Sizes {
            rows: sheet.ends.get().rows(),
            header: theme.scaled_control_px(HEADER).round(),
            row: theme.scaled_control_px(sheet.frame.look.get().rows.height()).round(),
            columns,
            frozen: usize::from(!is_narrow),
        }
    });
    create_effect(move || {
        let sizes = sizes.get();
        sheet.is_frozen.set_if_changed(sizes.frozen > 0);
        grid.update_layout(|layout| {
            let (rows, columns) = (layout.row_count(), layout.col_count());
            if sizes.rows > rows {
                layout.append_rows(sizes.rows - rows);
            } else {
                layout.remove_rows(sizes.rows, rows - sizes.rows);
            }
            if sizes.columns.len() > columns {
                layout.append_cols(sizes.columns.len() - columns);
            } else {
                layout.remove_cols(sizes.columns.len(), columns - sizes.columns.len());
            }
            layout.set_frozen(HEADER_ROWS, sizes.frozen);
            layout.set_default_row_height(Px16::from_f32_item(sizes.row));
            layout.set_row_height(0, Px16::from_f32_item(sizes.header));
            for (at, width) in sizes.columns.iter().enumerate() {
                layout.set_col_width(at, Px16::from_f32_item(*width));
            }
            true
        });
    });
    create_effect(move || {
        let (height, sizes) = (grid.viewport_height().get(), sizes.get());
        // The last record of a page is the first of the next, so that people see where they are.
        let page = ((height - sizes.header) / sizes.row).floor() - 1.0;
        if height > 0.0 {
            sheet.frame.page.set(page.max(1.0) as usize);
        }
    });
}

/// How wide the columns are. The last one takes the room that is left, unless people chose its width.
fn widths(sheet: Sheet, room: f32) -> Vec<f32> {
    let (table, scale) = (sheet.frame.table, use_theme().scaled_control_px(1.0));
    let mut chosen = false;
    let mut widths: Vec<f32> = sheet.columns.with(|columns| {
        let widths = columns.0.iter().enumerate().map(|(at, field)| {
            let pulled = sheet
                .resized
                .with(|resized| resized.as_ref().filter(|(id, _)| *id == field.id).map(|(_, width)| *width));
            let own = pulled.or_else(|| table.width(&field.id));
            chosen = own.is_some();
            own.or_else(|| sheet.frame.column(&field.id, |column| column.width)).unwrap_or_else(|| usual(field, at))
        });
        widths.map(|width| (clamp(width) * scale).round()).collect()
    });
    let left = room - widths.iter().sum::<f32>();
    if let Some(last) = widths.last_mut().filter(|_| !chosen && left > 0.0) {
        *last += left;
    }
    widths
}

/// A width that a column can have. One that is no number comes from a view that something else wrote.
pub(super) fn clamp(width: f32) -> f32 {
    if width.is_nan() { MIN_WIDTH } else { width.clamp(MIN_WIDTH, MAX_WIDTH) }
}

/// How wide a column is unless somebody says so.
fn usual(field: &Field, at: usize) -> f32 {
    match field.kind {
        FieldType::Text if at == 0 => 216.0,
        FieldType::Text => 180.0,
        FieldType::Choice { many: true, .. } | FieldType::Reference { many: true, .. } => 168.0,
        FieldType::Choice { .. } | FieldType::Reference { .. } => 132.0,
        FieldType::Number | FieldType::Integer => 112.0,
        FieldType::Date => 112.0,
        FieldType::DateTime => 164.0,
        FieldType::Checkbox => 80.0,
        FieldType::Rank => 100.0,
    }
}

impl Sheet {
    /// The same, but the caller runs again when somebody makes the column wider or narrower.
    pub(super) fn chosen_width(self, column: usize) -> f32 {
        let chosen = self.column(column).and_then(|field| self.frame.table.width(&field.id));
        chosen.map_or_else(|| self.width_of(column), clamp)
    }

    /// How wide a column is now, before the scale of the text.
    pub(super) fn width_of(self, column: usize) -> f32 {
        untrack(|| self.grid.col_width(column) / use_theme().scaled_control_px(1.0))
    }
}
