//! The box that every cell of the table is in.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;

use super::Sheet;
use crate::components::collection::GridLines;
use crate::components::collection::cell::CELL_PADDING;
use crate::theme::Theme;

/// The box of a cell with the lines around it. Cells draw the line below them and the one behind them.
pub(super) fn cell_box(sheet: Sheet, theme: &Theme, is_first: bool, is_at_end: bool) -> TypedStyle {
    let has_all = sheet.frame.look.get().lines == GridLines::All;
    TypedStyle::new()
        .position_relative()
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(if is_at_end { FlexJustify::FlexEnd } else { FlexJustify::FlexStart })
        .gap(6.0)
        .width_pct(100.0)
        .height_pct(100.0)
        .min_width_px(0.0)
        .padding_xy(CELL_PADDING, 0.0)
        .overflow_clip()
        .bg(theme.surface.base)
        .border_bottom_width(1.0)
        .border_bottom_color(if has_all { theme.border.default } else { theme.border.subtle })
        .border_end_width(if has_line_behind(sheet, is_first) { 1.0 } else { 0.0 })
        .border_end_color(if is_first && sheet.is_scrolled.get() { theme.border.default } else { theme.border.subtle })
}

/// Whether a cell draws a line behind it. The first column stays while the others go below it, and a line says so as
/// soon as something is hidden.
pub(super) fn has_line_behind(sheet: Sheet, is_first: bool) -> bool {
    sheet.frame.look.get().lines == GridLines::All || (is_first && sheet.is_scrolled.get())
}
