//! Layout surfaces: [`SurfaceCard`] (a layered card) and [`SpanGrid`] / [`SpanItem`] (a CSS Grid
//! whose children span explicit line ranges and that collapses to one column when narrow).

use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::{GridTrack, GridTrackPlacement};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{Display, Layout};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Theme};
use nativeview_view::{AnyView, Node};

use crate::render::focusable_mod;
use crate::tokens::{card, card_link, COMPACT_MAX_PX};

/// Placement of one [`SpanGrid`] child, in 1-based grid lines with exclusive ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpanItem {
    /// `(start, end)` column lines.
    pub cols: (i16, i16),
    /// `(start, end)` row lines; `None` auto-places the row.
    pub rows: Option<(i16, i16)>,
}

impl SpanItem {
    /// Spans columns `col_start..col_end` and rows `row_start..row_end`.
    pub const fn area(col_start: i16, col_end: i16, row_start: i16, row_end: i16) -> Self {
        Self { cols: (col_start, col_end), rows: Some((row_start, row_end)) }
    }

    /// Spans columns `col_start..col_end` in the next free row.
    pub const fn cols(col_start: i16, col_end: i16) -> Self {
        Self { cols: (col_start, col_end), rows: None }
    }

    /// Adds this placement to `style` (also lets the child shrink below its content size).
    pub fn place(self, style: TypedStyle) -> TypedStyle {
        let style = style
            .min_width_px(0.0)
            .min_height_px(0.0)
            .grid_column(GridTrackPlacement::range(self.cols.0, self.cols.1));
        match self.rows {
            Some((start, end)) => style.grid_row(GridTrackPlacement::range(start, end)),
            None => style,
        }
    }
}

/// A grid of `columns` equal `minmax(0, 1fr)` tracks. Children either auto-flow one per cell or
/// span lines via [`SpanItem::place`]. At or below `collapse_max_px` it becomes a single column
/// stack and explicit spans are ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct SpanGrid {
    columns: u16,
    rows: Vec<GridTrack>,
    gap: f32,
    collapse_max_px: u16,
}

impl SpanGrid {
    /// A grid of `columns` equal columns with auto rows, 16px gaps, collapsing at the compact
    /// breakpoint.
    pub fn new(columns: u16) -> Self {
        Self { columns: columns.max(1), rows: Vec::new(), gap: 16.0, collapse_max_px: COMPACT_MAX_PX }
    }

    /// Explicit row tracks.
    #[must_use]
    pub fn rows(mut self, rows: Vec<GridTrack>) -> Self {
        self.rows = rows;
        self
    }

    /// Fixed-height rows in px.
    #[must_use]
    pub fn row_heights(self, heights: impl IntoIterator<Item = f32>) -> Self {
        self.rows(heights.into_iter().map(GridTrack::px).collect())
    }

    /// Gap between cells in px.
    #[must_use]
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Viewport width (inclusive) at or below which the grid collapses to one column.
    #[must_use]
    pub fn collapse_below(mut self, max_px: u16) -> Self {
        self.collapse_max_px = max_px;
        self
    }

    /// The grid container style.
    pub fn style(&self) -> TypedStyle {
        let mut stacked = RowPatch::new();
        stacked.set(Layout::DISPLAY, Display::Flex);
        let stacked = stacked.flex_col();
        let mut style = TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .display(Display::Grid)
            .grid_cols(vec![GridTrack::minmax_zero_fr(1.0); usize::from(self.columns)])
            .gap(self.gap)
            .at(MediaQuery::max_width(self.collapse_max_px), stacked);
        if !self.rows.is_empty() {
            style = style.grid_rows(self.rows.clone());
        }
        style
    }

    /// The grid node holding `children`.
    pub fn build(self, children: Vec<AnyView>) -> Node {
        Node::new().style(self.style()).children(children)
    }
}

/// A layered card container: elevated surface on the canvas, hairline border, the look's card
/// radius and raised shadow. Interactive cards add hover tint + border lift, `scale(0.97)` press,
/// and a focus ring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceCard {
    interactive: bool,
    padding: f32,
    span: Option<SpanItem>,
}

impl Default for SurfaceCard {
    fn default() -> Self {
        Self::new()
    }
}

impl SurfaceCard {
    /// A static card with 16px padding.
    pub const fn new() -> Self {
        Self { interactive: false, padding: 16.0, span: None }
    }

    /// Adds hover, press, and focus feedback (pair with `on_press` or
    /// [`crate::ZoomNodeExt::zoom_link`]).
    #[must_use]
    pub const fn interactive(mut self) -> Self {
        self.interactive = true;
        self
    }

    /// Inner padding in px.
    #[must_use]
    pub const fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// Places the card in a [`SpanGrid`].
    #[must_use]
    pub const fn span(mut self, span: SpanItem) -> Self {
        self.span = Some(span);
        self
    }

    /// The card style for `theme`.
    pub fn style(&self, theme: &Theme) -> TypedStyle {
        let base = if self.interactive { card_link(theme) } else { card(theme) };
        let style = base.position_relative().overflow_clip().padding(self.padding).gap(8.0);
        match self.span {
            Some(span) => span.place(style),
            None => style,
        }
    }

    /// The card node; chain `.children(..)`, `.test_id(..)`, `.on_press(..)` as needed. An
    /// [`Self::interactive`] card is keyboard focusable.
    pub fn node(self) -> Node {
        let node = Node::new().style(move || self.style(&use_theme()));
        if self.interactive { node.with(focusable_mod()) } else { node }
    }
}
