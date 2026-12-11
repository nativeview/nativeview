//! Terminal (`TuiTableSystem`) leaf for `nativeview-date-picker` (`nv.date_picker`).
//!
//! Paints standalone [`DatePicker`] triggers (`[ 2026-12-11 ▾ ]`) and Monday-first calendar month
//! grids onto [`TuiPainter`] using the shared date math from [`nativeview_date_picker`] and color
//! policy from [`nativeview_date_picker::policy`], sized to exact cell multiples via
//! [`DatePickerTuiMeasureHook`]. Defers (`return false`) whenever visual children exist.

#![warn(missing_docs)]

mod calendar;

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    apply_opacity, str_display_width, BorderGlyphs, CellAttrs, CellMetrics, CellRect, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_date_picker::policy::{
    date_picker_disabled_alpha, DATE_PICKER_BG_RGBA, DATE_PICKER_BORDER_RGBA,
    DATE_PICKER_DARK_BG_RGBA, DATE_PICKER_DARK_BORDER_RGBA, DATE_PICKER_DARK_PLACEHOLDER_RGBA,
    DATE_PICKER_DARK_TEXT_RGBA, DATE_PICKER_PLACEHOLDER_RGBA, DATE_PICKER_TEXT_RGBA,
    DATE_PICKER_TINT_RGBA,
};
use nativeview_date_picker::{
    clamp_date, format_iso_date, normalize_date_bounds, unpack_date, DatePicker, DATE_NONE,
};
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{
    has_visual_children, Accessibility, AriaTriState, Direction, Interaction, Layout, Typography,
    Visual,
};

pub use self::calendar::{format_month_year, iso_weekday, paint_calendar_month, CalendarPalette};

const ISO_DATE_COLS: usize = 10; // `YYYY-MM-DD`
const MIN_DATE_TRIGGER_COLS: usize = 10;
const CALENDAR_POPUP_COLS: usize = 24;
const CALENDAR_POPUP_ROWS: usize = 11; // 1 trigger row + 10-row calendar box
const DEFAULT_FALLBACK_YEAR: i32 = 2026;
const DEFAULT_FALLBACK_MONTH: u8 = 1;

fn date_picker_rtl(store: &NodeStore, node: NodeId) -> bool {
    let mut cur = Some(node);
    while let Some(id) = cur {
        if let Some(dir) = store.try_row::<Layout>(id).map(|l| l.direction()) {
            if dir == Direction::Rtl {
                return true;
            }
            if dir == Direction::Ltr {
                return false;
            }
        }
        let parent = store.parent(id);
        cur = parent.filter(|&p| p != id);
    }
    false
}

/// Cell-multiple [`LeafMeasureHook`] for standalone [`DatePicker`] (`nv.date_picker`) nodes on
/// terminal grids.
#[derive(Debug, Clone, Copy)]
pub struct DatePickerTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for DatePickerTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl DatePickerTuiMeasureHook {
    /// Creates a date picker measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for DatePickerTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<DatePicker>(ctx.node)?;
        let expanded = ctx
            .store
            .try_row::<Accessibility>(ctx.node)
            .is_some_and(|a| a.expanded() == Some(AriaTriState::True));

        let text_cols = ISO_DATE_COLS
            .max(str_display_width(row.placeholder(), true))
            .min(28);
        // `[ ` + `YYYY-MM-DD` + ` ▾ ]` = 16 cols.
        let mut natural_cols = text_cols + 6;
        if expanded {
            natural_cols = natural_cols.max(CALENDAR_POPUP_COLS);
        }

        let cw = self.metrics.cell_width.max(1.0);
        let ch = self.metrics.cell_height.max(1.0);
        let intrinsic_cols = match ctx.available_space.width {
            AvailableSpace::Definite(w) if w.is_finite() && w >= 0.0 => {
                natural_cols.min(((w / cw).floor() as usize).max(1))
            }
            AvailableSpace::MinContent => MIN_DATE_TRIGGER_COLS,
            AvailableSpace::MaxContent | AvailableSpace::Definite(_) => natural_cols,
        };
        let rows = if expanded { CALENDAR_POPUP_ROWS } else { 1 };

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

/// [`TuiTableSystem`] plugin painting standalone [`DatePicker`] (`nv.date_picker`) nodes on a
/// terminal cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct DatePickerTuiSystem;

impl CompositorTableSystem for DatePickerTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        DatePicker::slot()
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

impl DatePickerTuiSystem {
    #[allow(clippy::too_many_arguments)]
    fn paint_trigger(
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
        palette: &CalendarPalette,
    ) {
        if !has_explicit_bg && palette.bg.a > 0 {
            painter.fill_rect(rect, palette.bg);
        }
        let (w, h) = (rect.width, rect.height);
        let row_y = rect.y.saturating_add(h.saturating_sub(1) / 2);
        let glyph = if is_open { '▴' } else { '▾' };
        let frame_fg = if focused || is_open {
            palette.accent
        } else {
            palette.border
        };

        if !has_explicit_border {
            if focused {
                painter.stroke_focus_ring(rect, frame_fg);
            } else if h >= 3 && w >= 4 {
                let b = if radius > 0.5 {
                    BorderGlyphs::ROUNDED
                } else {
                    BorderGlyphs::SHARP
                };
                painter.stroke_border(rect, b, frame_fg, CellAttrs::NONE);
            } else if w >= 3 {
                let attrs = if disabled {
                    CellAttrs::DIM
                } else if is_open {
                    CellAttrs::BOLD
                } else {
                    CellAttrs::NONE
                };
                painter.put_char(rect.x, row_y, '[', frame_fg, None, attrs);
                painter.put_char(rect.x + w - 1, row_y, ']', frame_fg, None, attrs);
            }
        } else if focused {
            painter.stroke_focus_ring(rect, frame_fg);
        }

        let glyph_fg = if disabled {
            palette.muted
        } else if focused || is_open {
            palette.accent
        } else {
            palette.text
        };
        let glyph_attrs = if disabled {
            CellAttrs::DIM
        } else if focused || is_open {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };

        if w <= 3 {
            painter.put_char(rect.x + w / 2, row_y, glyph, glyph_fg, None, glyph_attrs);
            return;
        }

        let pad = u16::from(w >= 6);
        let left = rect.x.saturating_add(1 + pad);
        let right = rect.x.saturating_add(w.saturating_sub(1 + pad));
        if right <= left {
            return;
        }
        let gx = if is_rtl { left } else { right.saturating_sub(1) };
        painter.put_char(gx, row_y, glyph, glyph_fg, None, glyph_attrs);

        let gap = u16::from(w >= 6);
        let (tx, tw) = if is_rtl {
            let s = left.saturating_add(1 + gap);
            (s, right.saturating_sub(s))
        } else {
            (left, gx.saturating_sub(gap).saturating_sub(left))
        };

        if tw > 0 && !display_text.is_empty() {
            let fg = if is_placeholder {
                palette.muted
            } else {
                palette.text
            };
            let mut attrs = if disabled {
                CellAttrs::DIM
            } else if is_placeholder {
                CellAttrs::ITALIC
            } else {
                CellAttrs::NONE
            };
            if focused && !disabled {
                attrs = attrs.union(CellAttrs::BOLD).union(CellAttrs::REVERSE);
            }
            painter.with_clip(CellRect::new(tx, row_y, tw, 1), |p| {
                p.draw_text(tx, row_y, display_text, fg, attrs);
            });
        }
    }
}

impl TuiTableSystem for DatePickerTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<DatePicker>(node) else {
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
            date_picker_disabled_alpha()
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
        let bg_raw = ColorRgba::from_u32(if is_dark {
            DATE_PICKER_DARK_BG_RGBA as u32
        } else {
            DATE_PICKER_BG_RGBA as u32
        });
        let border_raw = row
            .tint()
            .map(|c| ColorRgba::from_u32(c.to_word()))
            .unwrap_or_else(|| {
                ColorRgba::from_u32(if is_dark {
                    DATE_PICKER_DARK_BORDER_RGBA as u32
                } else {
                    DATE_PICKER_BORDER_RGBA as u32
                })
            });
        let text_raw = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| ColorRgba::from_u32(t.color().to_word()))
            .unwrap_or_else(|| {
                ColorRgba::from_u32(if is_dark {
                    DATE_PICKER_DARK_TEXT_RGBA as u32
                } else {
                    DATE_PICKER_TEXT_RGBA as u32
                })
            });
        let muted_raw = ColorRgba::from_u32(if is_dark {
            DATE_PICKER_DARK_PLACEHOLDER_RGBA as u32
        } else {
            DATE_PICKER_PLACEHOLDER_RGBA as u32
        });
        let accent_raw = row
            .tint()
            .map(|c| ColorRgba::from_u32(c.to_word()))
            .unwrap_or_else(|| ColorRgba::from_u32(DATE_PICKER_TINT_RGBA as u32));

        let palette = CalendarPalette {
            bg: apply_opacity(bg_raw, alpha),
            border: apply_opacity(border_raw, alpha),
            text: apply_opacity(text_raw, alpha),
            muted: apply_opacity(muted_raw, alpha),
            accent: apply_opacity(accent_raw, alpha),
        };

        let clamped = clamp_date(row.value(), row.min(), row.max());
        let mut iso_buf = [0u8; 10];
        let (display_text, is_placeholder) = match format_iso_date(clamped, &mut iso_buf) {
            Some(iso) => (iso, false),
            None => {
                let ph = row.placeholder();
                (if ph.is_empty() { "YYYY-MM-DD" } else { ph }, true)
            }
        };

        let is_open = store
            .try_row::<Accessibility>(node)
            .is_some_and(|a| a.expanded() == Some(AriaTriState::True));
        let is_rtl = date_picker_rtl(store, node);
        let focused = painter.is_focused();

        if w >= 22 && h >= 9 {
            let (lo, hi) = normalize_date_bounds(row.min(), row.max());
            let (year, month) = unpack_date(clamped)
                .or_else(|| unpack_date(lo))
                .or_else(|| unpack_date(hi))
                .map_or((DEFAULT_FALLBACK_YEAR, DEFAULT_FALLBACK_MONTH), |(y, m, _)| (y, m));

            if h >= 11 {
                Self::paint_trigger(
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
                paint_calendar_month(
                    painter,
                    CellRect::new(0, 1, w, h - 1),
                    year,
                    month,
                    clamped,
                    DATE_NONE,
                    row.min(),
                    row.max(),
                    disabled,
                    focused,
                    &palette,
                );
            } else {
                paint_calendar_month(
                    painter,
                    CellRect::new(0, 0, w, h),
                    year,
                    month,
                    clamped,
                    DATE_NONE,
                    row.min(),
                    row.max(),
                    disabled,
                    focused,
                    &palette,
                );
            }
        } else {
            Self::paint_trigger(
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

/// Registers [`DatePickerTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(DatePickerTuiSystem);
}

/// Registers both [`DatePickerTuiSystem`] and [`DatePickerTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(DatePickerTuiSystem);
    backend.register_measure_hook(
        DatePicker::slot(),
        Arc::new(DatePickerTuiMeasureHook::new(metrics)),
    );
}

#[cfg(test)]
mod tests;
