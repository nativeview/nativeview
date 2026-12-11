//! Terminal (`TuiTableSystem`) leaf for `nativeview-time-picker` (`nv.time_picker`).
//!
//! Paints standalone [`TimePicker`] triggers (`[ 14:30 ▾ ]`, `[ 2:30 PM ▾ ]`) with focused
//! hour/minute/second/AM-PM segment highlighting onto [`TuiPainter`] using the shared time math
//! from [`nativeview_time_picker`] and light/dark palette from
//! [`nativeview_time_picker::policy`], sized to exact cell multiples via
//! [`TimePickerTuiMeasureHook`]. Defers (`return false`) whenever visual children exist.

#![warn(missing_docs)]

mod segments;

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    apply_opacity, str_display_width, BorderGlyphs, CellAttrs, CellMetrics, CellRect, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{
    has_visual_children, Accessibility, AriaTriState, Direction, Interaction, Layout, Typography,
    Visual,
};
use nativeview_time_picker::policy::{
    time_picker_border_color, time_picker_disabled_alpha, time_picker_icon_color,
    time_picker_placeholder_color, time_picker_surface_color, time_picker_text_color,
    time_picker_tint_color,
};
use nativeview_time_picker::{
    clamp_time, format_display_time, shows_seconds, TimePicker,
};

pub use self::segments::{
    paint_time_segments, paint_time_stepper_popup, step_time_segment, TimePalette, TimeSegment,
};

const MIN_TIME_TRIGGER_COLS: usize = 9;
const POPUP_MIN_COLS: usize = 16;
const POPUP_ROWS: usize = 6; // 1 trigger row + 5-row bordered segment stepper

/// Cell-multiple [`LeafMeasureHook`] for standalone [`TimePicker`] (`nv.time_picker`) nodes on
/// terminal grids.
#[derive(Debug, Clone, Copy)]
pub struct TimePickerTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for TimePickerTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl TimePickerTuiMeasureHook {
    /// Creates a time picker measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for TimePickerTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<TimePicker>(ctx.node)?;
        let expanded = ctx
            .store
            .try_row::<Accessibility>(ctx.node)
            .is_some_and(|a| a.expanded() == Some(AriaTriState::True));
        let with_secs = shows_seconds(row.step_seconds());
        let format_cols = match (row.use_24h(), with_secs) {
            (true, false) => 5,  // `23:59`
            (true, true) => 8,   // `23:59:59`
            (false, false) => 8, // `12:59 PM`
            (false, true) => 11, // `12:59:59 PM`
        };
        let text_cols = format_cols
            .max(str_display_width(row.placeholder(), true))
            .min(24);
        let mut natural_cols = text_cols + 6; // `[ ` + time + ` ▾ ]`
        if expanded {
            natural_cols = natural_cols.max(POPUP_MIN_COLS);
        }

        let cw = self.metrics.cell_width.max(1.0);
        let ch = self.metrics.cell_height.max(1.0);
        let intrinsic_cols = match ctx.available_space.width {
            AvailableSpace::Definite(w) if w.is_finite() && w >= 0.0 => {
                natural_cols.min(((w / cw).floor() as usize).max(1))
            }
            AvailableSpace::MinContent => MIN_TIME_TRIGGER_COLS,
            AvailableSpace::MaxContent | AvailableSpace::Definite(_) => natural_cols,
        };
        let rows = if expanded { POPUP_ROWS } else { 1 };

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

/// [`TuiTableSystem`] plugin painting standalone [`TimePicker`] (`nv.time_picker`) nodes on a
/// terminal cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct TimePickerTuiSystem;

impl CompositorTableSystem for TimePickerTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TimePicker::slot()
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

impl TimePickerTuiSystem {
    #[allow(clippy::too_many_arguments)]
    fn paint_time_trigger(
        painter: &mut TuiPainter<'_>,
        rect: CellRect,
        formatted_time: Option<&str>,
        placeholder: &str,
        is_open: bool,
        is_rtl: bool,
        disabled: bool,
        focused: bool,
        has_explicit_bg: bool,
        has_explicit_border: bool,
        radius: f32,
        palette: &TimePalette,
    ) {
        if !has_explicit_bg && palette.bg.a > 0 {
            painter.fill_rect(rect, palette.bg);
        }
        let (w, h) = (rect.width, rect.height);
        let row_y = rect.y.saturating_add(h.saturating_sub(1) / 2);
        let chev = if is_open { '▴' } else { '▾' };
        let edge_fg = if focused || is_open {
            palette.accent
        } else {
            palette.border
        };

        if !has_explicit_border {
            if focused {
                painter.stroke_focus_ring(rect, edge_fg);
            } else if h >= 3 && w >= 4 {
                let glyphs = if radius > 0.5 {
                    BorderGlyphs::ROUNDED
                } else {
                    BorderGlyphs::SHARP
                };
                painter.stroke_border(rect, glyphs, edge_fg, CellAttrs::NONE);
            } else if w >= 3 {
                let b_attrs = if disabled {
                    CellAttrs::DIM
                } else if is_open {
                    CellAttrs::BOLD
                } else {
                    CellAttrs::NONE
                };
                painter.put_char(rect.x, row_y, '[', edge_fg, None, b_attrs);
                painter.put_char(rect.x + w - 1, row_y, ']', edge_fg, None, b_attrs);
            }
        } else if focused {
            painter.stroke_focus_ring(rect, edge_fg);
        }

        let chev_fg = if disabled {
            palette.muted
        } else if focused || is_open {
            palette.accent
        } else {
            palette.icon
        };
        let chev_attrs = if disabled {
            CellAttrs::DIM
        } else if focused || is_open {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };

        if w <= 3 {
            painter.put_char(rect.x + w / 2, row_y, chev, chev_fg, None, chev_attrs);
            return;
        }

        let pad = u16::from(w >= 6);
        let left = rect.x.saturating_add(1 + pad);
        let right = rect.x.saturating_add(w.saturating_sub(1 + pad));
        if right <= left {
            return;
        }
        let cx = if is_rtl { left } else { right.saturating_sub(1) };
        painter.put_char(cx, row_y, chev, chev_fg, None, chev_attrs);

        let gap = u16::from(w >= 6);
        let (tx, tw) = if is_rtl {
            let s = left.saturating_add(1 + gap);
            (s, right.saturating_sub(s))
        } else {
            (left, cx.saturating_sub(gap).saturating_sub(left))
        };

        if tw == 0 {
            return;
        }

        match formatted_time {
            Some(time_str) => {
                paint_time_segments(
                    painter,
                    tx,
                    row_y,
                    tw,
                    time_str,
                    TimeSegment::Hour,
                    focused,
                    disabled,
                    palette,
                );
            }
            None => {
                let fallback = if placeholder.is_empty() {
                    "HH:MM"
                } else {
                    placeholder
                };
                let mut attrs = if disabled {
                    CellAttrs::DIM
                } else {
                    CellAttrs::ITALIC
                };
                if focused && !disabled {
                    attrs = attrs.union(CellAttrs::BOLD).union(CellAttrs::REVERSE);
                }
                painter.with_clip(CellRect::new(tx, row_y, tw, 1), |p| {
                    p.draw_text(tx, row_y, fallback, palette.muted, attrs);
                });
            }
        }
    }
}

impl TuiTableSystem for TimePickerTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<TimePicker>(node) else {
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
            time_picker_disabled_alpha()
        } else {
            1.0
        };
        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = vis
            .as_ref()
            .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
        let radius = vis.as_ref().map_or(8.0, |v| v.border_radius());

        let is_dark = painter.is_dark_color_scheme();
        let tint_c = row.tint().map(|c| ColorRgba::from_u32(c.to_word()));
        let text_raw = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| ColorRgba::from_u32(t.color().to_word()))
            .unwrap_or_else(|| ColorRgba::from_u32(time_picker_text_color(is_dark).to_word()));

        let palette = TimePalette {
            bg: apply_opacity(
                ColorRgba::from_u32(time_picker_surface_color(is_dark).to_word()),
                alpha,
            ),
            border: apply_opacity(
                tint_c.unwrap_or_else(|| {
                    ColorRgba::from_u32(time_picker_border_color(is_dark).to_word())
                }),
                alpha,
            ),
            text: apply_opacity(text_raw, alpha),
            muted: apply_opacity(
                ColorRgba::from_u32(time_picker_placeholder_color(is_dark).to_word()),
                alpha,
            ),
            icon: apply_opacity(
                tint_c.unwrap_or_else(|| {
                    ColorRgba::from_u32(time_picker_icon_color(is_dark).to_word())
                }),
                alpha,
            ),
            accent: apply_opacity(
                tint_c.unwrap_or_else(|| {
                    ColorRgba::from_u32(time_picker_tint_color(is_dark).to_word())
                }),
                alpha,
            ),
        };

        let clamped = clamp_time(row.value(), row.min(), row.max());
        let with_secs = shows_seconds(row.step_seconds());
        let mut disp_buf = [0u8; 11];
        let formatted = format_display_time(clamped, row.use_24h(), with_secs, &mut disp_buf);

        let is_open = store
            .try_row::<Accessibility>(node)
            .is_some_and(|a| a.expanded() == Some(AriaTriState::True));
        let is_rtl = store
            .try_row::<Layout>(node)
            .is_some_and(|l| l.direction() == Direction::Rtl);
        let focused = painter.is_focused();

        if w >= 14 && h >= 5 && (is_open || h >= 6) {
            let popup_text = formatted.unwrap_or(if row.use_24h() {
                if with_secs {
                    "00:00:00"
                } else {
                    "00:00"
                }
            } else if with_secs {
                "12:00:00 AM"
            } else {
                "12:00 AM"
            });
            if h >= 6 {
                Self::paint_time_trigger(
                    painter,
                    CellRect::new(0, 0, w, 1),
                    formatted,
                    row.placeholder(),
                    true,
                    is_rtl,
                    disabled,
                    focused,
                    has_explicit_bg,
                    has_explicit_border,
                    radius,
                    &palette,
                );
                paint_time_stepper_popup(
                    painter,
                    CellRect::new(0, 1, w, h - 1),
                    popup_text,
                    TimeSegment::Hour,
                    focused,
                    disabled,
                    &palette,
                );
            } else {
                paint_time_stepper_popup(
                    painter,
                    CellRect::new(0, 0, w, h),
                    popup_text,
                    TimeSegment::Hour,
                    focused,
                    disabled,
                    &palette,
                );
            }
        } else {
            Self::paint_time_trigger(
                painter,
                CellRect::new(0, 0, w, h),
                formatted,
                row.placeholder(),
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

/// Registers [`TimePickerTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(TimePickerTuiSystem);
}

/// Registers both [`TimePickerTuiSystem`] and [`TimePickerTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(TimePickerTuiSystem);
    backend.register_measure_hook(
        TimePicker::slot(),
        Arc::new(TimePickerTuiMeasureHook::new(metrics)),
    );
}

#[cfg(test)]
mod tests;
