//! Terminal (`TuiTableSystem`) leaf for `nativeview-select` (`nv.select`).
//!
//! Paints standalone [`Select`] nodes onto [`TuiPainter`] using the shared light/dark color
//! policy from [`nativeview_select::policy`] and sizes them to exact cell multiples via
//! [`SelectTuiMeasureHook`]. Defers (`return false`) whenever visual children exist so composed
//! `nativeview-ui::Select` trees (including `OverlayLayer::Popover` listboxes) render directly.

#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    apply_opacity, str_display_width, BorderGlyphs, CellAttrs, CellMetrics, CellRect, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_select::policy::{
    select_disabled_alpha, SELECT_BG_RGBA, SELECT_BORDER_RGBA, SELECT_DARK_BG_RGBA,
    SELECT_DARK_BORDER_RGBA, SELECT_DARK_PLACEHOLDER_RGBA, SELECT_DARK_TEXT_RGBA,
    SELECT_PLACEHOLDER_RGBA, SELECT_TEXT_RGBA, SELECT_TINT_RGBA,
};
use nativeview_select::{read_select_options, Select, SelectOptionsView};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{
    has_visual_children, Accessibility, AriaTriState, Direction, Interaction, Layout, Typography,
    Visual,
};

/// Minimum column width reserved for a compact select trigger (`[ X ▾ ]`).
const MIN_TRIGGER_COLS: usize = 8;
/// Maximum intrinsic text column width before truncation on unconstrained layouts.
const MAX_INTRINSIC_TEXT_COLS: usize = 36;
/// Maximum inline popup rows measured when `Aria::expanded == True` without an explicit height.
const MAX_INLINE_POPUP_ROWS: usize = 6;

#[inline]
fn select_is_expanded(store: &NodeStore, node: NodeId) -> bool {
    store
        .try_row::<Accessibility>(node)
        .is_some_and(|a| a.expanded() == Some(AriaTriState::True))
}

#[inline]
fn select_is_rtl(store: &NodeStore, mut node: NodeId) -> bool {
    loop {
        if let Some(layout) = store.try_row::<Layout>(node) {
            match layout.direction() {
                Direction::Rtl => return true,
                Direction::Ltr => return false,
                Direction::Inherit => {}
            }
        }
        let Some(parent) = store.parent(node) else {
            return false;
        };
        if parent == node {
            return false;
        }
        node = parent;
    }
}

#[inline]
fn selected_or_placeholder<'a>(
    options: Option<SelectOptionsView<'a>>,
    selected_index: i32,
    placeholder: &'a str,
) -> (&'a str, bool) {
    if selected_index >= 0
        && let Some(opts) = options
        && let Some(item) = opts.get(selected_index as usize)
    {
        return (item.label, false);
    }
    (placeholder, true)
}

/// Cell-multiple [`LeafMeasureHook`] for standalone [`Select`] (`nv.select`) nodes on terminal
/// grids.
#[derive(Debug, Clone, Copy)]
pub struct SelectTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for SelectTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl SelectTuiMeasureHook {
    /// Creates a select measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for SelectTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Select>(ctx.node)?;
        let opts = read_select_options(ctx.store, row.options());
        let (display, _) = selected_or_placeholder(opts, row.selected_index(), row.placeholder());

        let mut text_cols = str_display_width(display, true)
            .max(str_display_width(row.placeholder(), true));
        if let Some(view) = opts {
            for item in view.iter() {
                text_cols = text_cols.max(str_display_width(item.label, true));
            }
        }
        text_cols = text_cols.min(MAX_INTRINSIC_TEXT_COLS);
        // `[ ` (2) + label + ` ▾ ]` (4) = label + 6 cols.
        let natural_cols = (text_cols + 6).max(MIN_TRIGGER_COLS);
        let cw = self.metrics.cell_width.max(1.0);
        let ch = self.metrics.cell_height.max(1.0);

        let intrinsic_cols = match ctx.available_space.width {
            AvailableSpace::Definite(w) if w.is_finite() && w >= 0.0 => {
                let avail_cols = (w / cw).floor() as usize;
                natural_cols.min(avail_cols.max(1))
            }
            AvailableSpace::MinContent => MIN_TRIGGER_COLS,
            AvailableSpace::MaxContent | AvailableSpace::Definite(_) => natural_cols,
        };

        let rows = if select_is_expanded(ctx.store, ctx.node) {
            let count = opts.map_or(0, |v| v.len());
            if count > 0 {
                // 1 trigger row + top/bottom popup border (2) + visible option rows.
                1 + 2 + count.min(MAX_INLINE_POPUP_ROWS)
            } else {
                1
            }
        } else {
            1
        };

        let width = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w >= 0.0)
            .unwrap_or((intrinsic_cols as f32) * cw);
        let height = ctx
            .known_dimensions
            .height
            .filter(|h| h.is_finite() && *h >= 0.0)
            .unwrap_or((rows as f32) * ch);
        Some(Size { width, height })
    }
}

/// [`TuiTableSystem`] plugin painting standalone [`Select`] (`nv.select`) nodes on a terminal
/// cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct SelectTuiSystem;

impl CompositorTableSystem for SelectTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Select::slot()
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn suppresses_text_content(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(
            Visual::slot().bit()
                | Typography::slot().bit()
                | Interaction::slot().bit()
                | Layout::slot().bit()
                | Accessibility::slot().bit(),
        )
    }
}

struct SelectPalette {
    bg: ColorRgba,
    border: ColorRgba,
    text: ColorRgba,
    placeholder: ColorRgba,
    accent: ColorRgba,
}

impl SelectTuiSystem {
    #[allow(clippy::too_many_arguments)]
    fn paint_trigger_row(
        painter: &mut TuiPainter<'_>,
        rect: CellRect,
        display_text: &str,
        is_placeholder: bool,
        is_open: bool,
        is_rtl: bool,
        disabled: bool,
        focused: bool,
        has_explicit_bg: bool,
        has_explicit_border: bool,
        radius: f32,
        palette: &SelectPalette,
    ) {
        if !has_explicit_bg && palette.bg.a > 0 {
            painter.fill_rect(rect, palette.bg);
        }

        let (w, h) = (rect.width, rect.height);
        let row_y = rect.y.saturating_add(h.saturating_sub(1) / 2);
        let chevron = if is_open { '▴' } else { '▾' };
        let frame_color = if focused || is_open {
            palette.accent
        } else {
            palette.border
        };

        if !has_explicit_border {
            if focused {
                painter.stroke_focus_ring(rect, frame_color);
            } else if h >= 3 && w >= 4 {
                let glyphs = if radius > 0.5 {
                    BorderGlyphs::ROUNDED
                } else {
                    BorderGlyphs::SHARP
                };
                painter.stroke_border(rect, glyphs, frame_color, CellAttrs::NONE);
            } else if w >= 3 {
                let b_attrs = if disabled {
                    CellAttrs::DIM
                } else if is_open {
                    CellAttrs::BOLD
                } else {
                    CellAttrs::NONE
                };
                painter.put_char(rect.x, row_y, '[', frame_color, None, b_attrs);
                painter.put_char(
                    rect.x.saturating_add(w - 1),
                    row_y,
                    ']',
                    frame_color,
                    None,
                    b_attrs,
                );
            }
        } else if focused {
            painter.stroke_focus_ring(rect, frame_color);
        }

        let chev_color = if disabled {
            palette.placeholder
        } else if focused || is_open {
            palette.accent
        } else {
            palette.text
        };
        let chev_attrs = if disabled {
            CellAttrs::DIM
        } else if focused || is_open {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };

        if w == 1 {
            painter.put_char(rect.x, row_y, chevron, chev_color, None, chev_attrs);
            return;
        }
        if w <= 3 {
            let cx = rect.x.saturating_add(w / 2);
            painter.put_char(cx, row_y, chevron, chev_color, None, chev_attrs);
            return;
        }

        // Compute horizontal layout inside the trigger row.
        let compact_pad = u16::from(w >= 6);
        let inner_left = rect.x.saturating_add(1 + compact_pad);
        let inner_right = rect.x.saturating_add(w.saturating_sub(1 + compact_pad));
        if inner_right <= inner_left {
            return;
        }

        let chev_x = if is_rtl {
            inner_left
        } else {
            inner_right.saturating_sub(1)
        };
        painter.put_char(chev_x, row_y, chevron, chev_color, None, chev_attrs);

        let gap = u16::from(w >= 6);
        let (text_x, text_w) = if is_rtl {
            let start = inner_left.saturating_add(1 + gap);
            (start, inner_right.saturating_sub(start))
        } else {
            let end = chev_x.saturating_sub(gap);
            (inner_left, end.saturating_sub(inner_left))
        };

        if text_w > 0 && !display_text.is_empty() {
            let fg = if is_placeholder {
                palette.placeholder
            } else {
                palette.text
            };
            let mut text_attrs = if disabled {
                CellAttrs::DIM
            } else if is_placeholder {
                CellAttrs::ITALIC
            } else {
                CellAttrs::NONE
            };
            if focused && !disabled {
                text_attrs = text_attrs.union(CellAttrs::BOLD).union(CellAttrs::REVERSE);
            }
            let text_clip = CellRect::new(text_x, row_y, text_w, 1);
            painter.with_clip(text_clip, |p| {
                p.draw_text(text_x, row_y, display_text, fg, text_attrs);
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_inline_popup(
        painter: &mut TuiPainter<'_>,
        popup_rect: CellRect,
        options: SelectOptionsView<'_>,
        selected_index: i32,
        disabled: bool,
        palette: &SelectPalette,
    ) {
        if popup_rect.width < 4 || popup_rect.height < 3 {
            return;
        }
        painter.fill_rect(popup_rect, palette.bg);
        painter.stroke_border(popup_rect, BorderGlyphs::ROUNDED, palette.accent, CellAttrs::NONE);

        let inner_w = popup_rect.width.saturating_sub(2);
        let visible_rows = usize::from(popup_rect.height.saturating_sub(2));
        let total = options.len();
        if total == 0 || inner_w == 0 || visible_rows == 0 {
            return;
        }

        let sel_idx = (selected_index >= 0).then_some(selected_index as usize);
        let max_scroll = total.saturating_sub(visible_rows);
        let scroll_offset = sel_idx
            .map(|idx| idx.saturating_sub(visible_rows / 2).min(max_scroll))
            .unwrap_or(0);

        // Scroll indicators on top/bottom border edges when list extends beyond visible rows.
        let right_edge = popup_rect.x.saturating_add(popup_rect.width - 2);
        if scroll_offset > 0 {
            painter.put_char(
                right_edge,
                popup_rect.y,
                '↑',
                palette.accent,
                None,
                CellAttrs::BOLD,
            );
        }
        if scroll_offset + visible_rows < total {
            painter.put_char(
                right_edge,
                popup_rect.y.saturating_add(popup_rect.height - 1),
                '↓',
                palette.accent,
                None,
                CellAttrs::BOLD,
            );
        }

        for row_i in 0..visible_rows {
            let opt_idx = scroll_offset + row_i;
            let Some(item) = options.get(opt_idx) else {
                break;
            };
            let y = popup_rect.y.saturating_add(1 + row_i as u16);
            let is_sel = sel_idx == Some(opt_idx);
            let opt_disabled = disabled || item.disabled;

            let row_rect = CellRect::new(popup_rect.x + 1, y, inner_w, 1);
            if is_sel && !opt_disabled {
                painter.fill_rect(row_rect, palette.accent);
            }

            let fg = if opt_disabled {
                palette.placeholder
            } else if is_sel {
                ColorRgba::WHITE
            } else {
                palette.text
            };
            let attrs = if opt_disabled {
                CellAttrs::DIM
            } else if is_sel {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };

            let marker = if is_sel { '▸' } else { ' ' };
            painter.put_char(row_rect.x, y, marker, fg, None, attrs);
            if inner_w > 2 {
                let label_rect = CellRect::new(row_rect.x + 2, y, inner_w - 2, 1);
                painter.with_clip(label_rect, |p| {
                    p.draw_text(label_rect.x, y, item.label, fg, attrs);
                });
            }
        }
    }
}

impl TuiTableSystem for SelectTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Select>(node) else {
            return false;
        };
        let (w, h) = (painter.width(), painter.height());
        if w == 0 || h == 0 {
            return false;
        }

        let vis = store.try_row::<Visual>(node);
        let typo = store.try_row::<Typography>(node);
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);
        let alpha = if disabled && !has_explicit_opacity {
            select_disabled_alpha()
        } else {
            1.0
        };
        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = vis
            .as_ref()
            .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
        let radius = vis.as_ref().map_or(6.0, |v| v.border_radius());

        let is_dark = painter.is_dark_color_scheme();
        let default_bg = ColorRgba::from_u32(if is_dark {
            SELECT_DARK_BG_RGBA as u32
        } else {
            SELECT_BG_RGBA as u32
        });
        let default_border = ColorRgba::from_u32(if is_dark {
            SELECT_DARK_BORDER_RGBA as u32
        } else {
            SELECT_BORDER_RGBA as u32
        });
        let default_text = ColorRgba::from_u32(if is_dark {
            SELECT_DARK_TEXT_RGBA as u32
        } else {
            SELECT_TEXT_RGBA as u32
        });
        let default_placeholder = ColorRgba::from_u32(if is_dark {
            SELECT_DARK_PLACEHOLDER_RGBA as u32
        } else {
            SELECT_PLACEHOLDER_RGBA as u32
        });
        let accent_raw = row
            .tint()
            .map(|c| ColorRgba::from_u32(c.to_word()))
            .unwrap_or_else(|| ColorRgba::from_u32(SELECT_TINT_RGBA as u32));
        let text_raw = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| ColorRgba::from_u32(t.color().to_word()))
            .unwrap_or(default_text);

        let palette = SelectPalette {
            bg: apply_opacity(default_bg, alpha),
            border: apply_opacity(
                row.tint()
                    .map(|c| ColorRgba::from_u32(c.to_word()))
                    .unwrap_or(default_border),
                alpha,
            ),
            text: apply_opacity(text_raw, alpha),
            placeholder: apply_opacity(default_placeholder, alpha),
            accent: apply_opacity(accent_raw, alpha),
        };

        let opts = read_select_options(store, row.options());
        let (display_text, is_placeholder) =
            selected_or_placeholder(opts, row.selected_index(), row.placeholder());
        let is_open = select_is_expanded(store, node);
        let is_rtl = select_is_rtl(store, node);
        let focused = painter.is_focused();

        if is_open && h >= 4 && opts.is_some_and(|v| !v.is_empty()) {
            Self::paint_trigger_row(
                painter,
                CellRect::new(0, 0, w, 1),
                display_text,
                is_placeholder,
                true,
                is_rtl,
                disabled,
                focused,
                has_explicit_bg,
                has_explicit_border,
                radius,
                &palette,
            );
            if let Some(view) = opts {
                Self::paint_inline_popup(
                    painter,
                    CellRect::new(0, 1, w, h - 1),
                    view,
                    row.selected_index(),
                    disabled,
                    &palette,
                );
            }
        } else {
            Self::paint_trigger_row(
                painter,
                CellRect::new(0, 0, w, h),
                display_text,
                is_placeholder,
                is_open,
                is_rtl,
                disabled,
                focused,
                has_explicit_bg,
                has_explicit_border,
                radius,
                &palette,
            );
        }

        true
    }
}

/// Registers [`SelectTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(SelectTuiSystem);
}

/// Registers both [`SelectTuiSystem`] and [`SelectTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(SelectTuiSystem);
    backend.register_measure_hook(Select::slot(), Arc::new(SelectTuiMeasureHook::new(metrics)));
}

#[cfg(test)]
mod tests;
