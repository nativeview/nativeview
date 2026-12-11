//! Terminal (`TuiTableSystem`) leaf for `nativeview-time-picker` (`nv.time_picker`).
//!
//! Paints standalone [`TimePicker`] triggers (`[ 14:30 ▾ ]`, `[ 2:30 PM ▾ ]`) with focused
//! hour/minute/second/AM-PM segment highlighting onto [`TuiPainter`] using the shared time math
//! from [`nativeview_time_picker`] and light/dark palette from
//! [`nativeview_time_picker::policy`], sized to exact cell multiples via
//! [`TimePickerTuiMeasureHook`].
//!
//! - Compact trigger renders `[ 14:30 ▾ ]` (24-hour) or `[ 2:30 PM ▾ ]` (12-hour, plus `:SS` when
//!   `step_seconds % 60 != 0`).
//! - Focused triggers highlight editable time segments (`Hour`, `Minute`, optional `Second`, and
//!   `AM`/`PM` period) with an accented active segment and underlined sibling segments, plus an
//!   expanded segment stepper panel when `Accessibility::expanded == True` and bounds `>= 14×5`
//!   cells.
//! - Exports [`TimeSegment`], [`step_time_segment`], [`paint_time_segments`], and
//!   [`paint_time_stepper_popup`] for zero-allocation segment stepping and custom popover
//!   rendering.
//! - Defers (`return false`) whenever visual children exist.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_time_picker_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod segments;

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    default_control_watched_slots, ensure_min_contrast, measure_single_line_cols,
    paint_dropdown_trigger_chrome, paint_trigger_label, rgba_to_color, CellRect,
    DropdownTriggerStyle, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{
    has_visual_children, Accessibility, AriaTriState, Interaction, Typography, Visual,
};
use nativeview_time_picker::policy::{
    time_picker_border_color, time_picker_icon_color, time_picker_placeholder_color,
    time_picker_surface_color, time_picker_text_color, time_picker_tint_color,
};
use nativeview_time_picker::{
    clamp_time, format_display_time, shows_seconds, TimePicker,
};

pub use self::segments::{
    paint_time_segments, paint_time_stepper_popup, step_time_segment, TimePalette, TimeSegment,
};

const MIN_TIME_TRIGGER_COLS: usize = 9;
const POPUP_MIN_PAINT_COLS: usize = 14;
const POPUP_MIN_COLS: usize = 16;
const POPUP_ROWS: usize = 6; // 1 trigger row + 5-row bordered segment stepper
const DARK_ACCENT_RGBA: ColorRgba = ColorRgba::rgb(0x60, 0xA5, 0xFA);

/// Returns the segment stepped by `NativeTimePicker`'s `ArrowUp` / `ArrowDown` key handler for
/// `step_seconds`.
#[inline]
pub const fn default_active_segment(step_seconds: u32) -> TimeSegment {
    if shows_seconds(step_seconds) {
        TimeSegment::Second
    } else if step_seconds >= 3600 {
        TimeSegment::Hour
    } else {
        TimeSegment::Minute
    }
}

/// Cell-multiple [`LeafMeasureHook`] for standalone [`TimePicker`] (`nv.time_picker`) nodes on
/// terminal grids, dynamically reading [`CellMetrics`](nativeview_backend_tui::CellMetrics) and
/// DEC mode 2027 widths from `ctx.text_measurer`.
#[derive(Debug, Default, Clone, Copy)]
pub struct TimePickerTuiMeasureHook;

impl TimePickerTuiMeasureHook {
    /// Creates a time picker measure hook.
    #[inline]
    pub const fn new() -> Self {
        Self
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
        let (ph_cols, metrics) = measure_single_line_cols(ctx.text_measurer, row.placeholder());
        let text_cols = format_cols.max(ph_cols).min(24);
        let mut natural_cols = text_cols + 6; // `[ ` + time + ` ▾ ]`
        if expanded {
            natural_cols = natural_cols.max(POPUP_MIN_COLS);
        }

        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);
        let intrinsic_cols = match ctx.available_space.width {
            AvailableSpace::Definite(w) if w.is_finite() && w >= 0.0 => {
                natural_cols.min(((w / cw).floor() as usize).max(1))
            }
            AvailableSpace::MinContent => MIN_TIME_TRIGGER_COLS,
            AvailableSpace::MaxContent | AvailableSpace::Definite(_) => natural_cols,
        };
        let effective_cols = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map_or(intrinsic_cols, |w| (w / cw).floor() as usize);
        let rows = if expanded && effective_cols >= POPUP_MIN_PAINT_COLS {
            POPUP_ROWS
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
        default_control_watched_slots()
    }
}

impl TimePickerTuiSystem {
    #[allow(clippy::too_many_arguments)]
    fn paint_time_trigger(
        painter: &mut TuiPainter<'_>,
        rect: CellRect,
        formatted_time: Option<&str>,
        placeholder: &str,
        active_segment: TimeSegment,
        is_open: bool,
        is_rtl: bool,
        disabled: bool,
        focused: bool,
        has_explicit_bg: bool,
        has_explicit_border: bool,
        radius: f32,
        palette: &TimePalette,
    ) {
        let style = DropdownTriggerStyle {
            bg: palette.bg,
            border: palette.border,
            accent: palette.accent,
            chevron: palette.icon,
            muted: palette.muted,
            radius,
            has_explicit_bg,
            has_explicit_border,
        };
        let Some(slot) =
            paint_dropdown_trigger_chrome(painter, rect, is_open, is_rtl, disabled, &style)
        else {
            return;
        };

        match formatted_time {
            Some(time_str) => {
                let draw_x = if is_rtl {
                    let cols = painter
                        .measure_text_cols(time_str)
                        .min(usize::from(slot.width)) as u16;
                    slot.x.saturating_add(slot.width.saturating_sub(cols))
                } else {
                    slot.x
                };
                let rem_w = slot
                    .x
                    .saturating_add(slot.width)
                    .saturating_sub(draw_x);
                paint_time_segments(
                    painter,
                    draw_x,
                    slot.y,
                    rem_w,
                    time_str,
                    active_segment,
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
                paint_trigger_label(
                    painter,
                    slot,
                    fallback,
                    true,
                    is_rtl,
                    disabled,
                    palette.text,
                    palette.muted,
                );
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
        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = vis
            .as_ref()
            .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
        let radius = vis.as_ref().map_or(8.0, |v| v.border_radius());

        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }
        let is_dark = painter.is_dark_color_scheme();
        let bg_raw = rgba_to_color(time_picker_surface_color(is_dark));
        let bg_ref = if !has_explicit_bg {
            bg_raw
        } else {
            painter.bg_rgba_at(inner.x, inner.y)
        };
        let tint_c = row.tint().map(rgba_to_color);
        let text_raw = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| rgba_to_color(t.color()))
            .unwrap_or_else(|| rgba_to_color(time_picker_text_color(is_dark)));
        let border_raw = tint_c.unwrap_or_else(|| rgba_to_color(time_picker_border_color(is_dark)));
        let muted_raw = rgba_to_color(time_picker_placeholder_color(is_dark));
        let icon_raw = tint_c.unwrap_or_else(|| rgba_to_color(time_picker_icon_color(is_dark)));
        let accent_raw = tint_c.unwrap_or_else(|| {
            if is_dark {
                DARK_ACCENT_RGBA
            } else {
                rgba_to_color(time_picker_tint_color(is_dark))
            }
        });

        let palette = TimePalette {
            bg: bg_raw,
            border: ensure_min_contrast(border_raw, bg_ref, 3.0),
            text: ensure_min_contrast(text_raw, bg_ref, 4.5),
            muted: ensure_min_contrast(muted_raw, bg_ref, 3.0),
            icon: ensure_min_contrast(icon_raw, bg_ref, 3.0),
            accent: ensure_min_contrast(accent_raw, bg_ref, 3.0),
        };

        let clamped = clamp_time(row.value(), row.min(), row.max());
        let with_secs = shows_seconds(row.step_seconds());
        let active_seg = default_active_segment(row.step_seconds());
        let mut disp_buf = [0u8; 11];
        let formatted = format_display_time(clamped, row.use_24h(), with_secs, &mut disp_buf);

        let is_open = store
            .try_row::<Accessibility>(node)
            .is_some_and(|a| a.expanded() == Some(AriaTriState::True));
        let is_rtl = painter.is_rtl(store, node);
        let focused = painter.is_focused();

        if is_open && inner.width >= 14 && inner.height >= 5 {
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
            if inner.height >= 6 {
                Self::paint_time_trigger(
                    painter,
                    CellRect::new(inner.x, inner.y, inner.width, 1),
                    formatted,
                    row.placeholder(),
                    active_seg,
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
                    CellRect::new(inner.x, inner.y.saturating_add(1), inner.width, inner.height - 1),
                    popup_text,
                    active_seg,
                    is_rtl,
                    focused,
                    disabled,
                    &palette,
                );
            } else {
                paint_time_stepper_popup(
                    painter,
                    inner,
                    popup_text,
                    active_seg,
                    is_rtl,
                    focused,
                    disabled,
                    &palette,
                );
            }
        } else {
            Self::paint_time_trigger(
                painter,
                inner,
                formatted,
                row.placeholder(),
                active_seg,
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
    backend.register_table_system(TimePickerTuiSystem);
    backend.register_measure_hook(TimePicker::slot(), Arc::new(TimePickerTuiMeasureHook::new()));
}

#[cfg(test)]
mod tests;
