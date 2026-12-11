//! Terminal (`TuiTableSystem`) leaf for `nativeview-date-picker` (`nv.date_picker`).
//!
//! Paints standalone [`DatePicker`] triggers (`[ 2026-12-11 ▾ ]`) and Monday-first calendar month
//! grids onto [`TuiPainter`] using the shared date math from [`nativeview_date_picker`] and color
//! policy from [`nativeview_date_picker::policy`], sized to exact cell multiples via
//! [`DatePickerTuiMeasureHook`].
//!
//! - Compact trigger renders `[ 2026-12-11 ▾ ]` with focus framing, placeholder fallback,
//!   disabled dimming, and RTL chevron mirroring.
//! - Expanded standalone nodes (`Accessibility::expanded == True` and bounds `>= 22×10` cells)
//!   paint a zero-allocation Monday-first calendar month grid (`Mo Tu We Th Fr Sa Su`) with month
//!   navigation arrows (`‹`/`›`), highlighted selected/today cells, and dimmed out-of-bounds days.
//! - Exports [`paint_calendar_month`] for direct reuse inside custom terminal popovers.
//! - Defers (`return false`) whenever visual children exist so composed `nativeview-ui::DatePicker`
//!   popovers render their own children.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_date_picker_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod calendar;

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    default_control_watched_slots, ensure_min_contrast, measure_single_line_cols,
    paint_dropdown_trigger_chrome, paint_trigger_label, rgba_to_color, CellRect,
    DropdownTriggerStyle, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_date_picker::policy::{
    date_picker_border_color_for, date_picker_placeholder_color_for, date_picker_surface_color,
    date_picker_text_color_for, date_picker_tint_color,
};
use nativeview_date_picker::{
    clamp_date, format_iso_date, normalize_date_bounds, unpack_date, DatePicker, DATE_NONE,
};
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{
    has_visual_children, Accessibility, AriaTriState, Interaction, Typography, Visual,
};

pub use self::calendar::{format_month_year, iso_weekday, paint_calendar_month, CalendarPalette};

const ISO_DATE_COLS: usize = 10; // `YYYY-MM-DD`
const MIN_DATE_TRIGGER_COLS: usize = 10;
const CALENDAR_MIN_COLS: usize = 22;
const CALENDAR_POPUP_COLS: usize = 24;
const CALENDAR_POPUP_ROWS: usize = 11; // 1 trigger row + 10-row 6-week calendar box
const DEFAULT_FALLBACK_YEAR: i32 = 2026;
const DEFAULT_FALLBACK_MONTH: u8 = 1;
const DARK_ACCENT_RGBA: ColorRgba = ColorRgba::rgb(0x60, 0xA5, 0xFA);

/// Cell-multiple [`LeafMeasureHook`] for standalone [`DatePicker`] (`nv.date_picker`) nodes on
/// terminal grids, dynamically reading [`CellMetrics`](nativeview_backend_tui::CellMetrics) and
/// DEC mode 2027 widths from `ctx.text_measurer`.
#[derive(Debug, Default, Clone, Copy)]
pub struct DatePickerTuiMeasureHook;

impl DatePickerTuiMeasureHook {
    /// Creates a date picker measure hook.
    #[inline]
    pub const fn new() -> Self {
        Self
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

        let (ph_cols, metrics) = measure_single_line_cols(ctx.text_measurer, row.placeholder());
        let text_cols = ISO_DATE_COLS.max(ph_cols).min(28);
        // `[ ` + `YYYY-MM-DD` + ` ▾ ]` = 16 cols.
        let mut natural_cols = text_cols + 6;
        if expanded {
            natural_cols = natural_cols.max(CALENDAR_POPUP_COLS);
        }

        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);
        let intrinsic_cols = match ctx.available_space.width {
            AvailableSpace::Definite(w) if w.is_finite() && w >= 0.0 => {
                natural_cols.min(((w / cw).floor() as usize).max(1))
            }
            AvailableSpace::MinContent => MIN_DATE_TRIGGER_COLS,
            AvailableSpace::MaxContent | AvailableSpace::Definite(_) => natural_cols,
        };
        let effective_cols = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map_or(intrinsic_cols, |w| (w / cw).floor() as usize);
        let rows = if expanded && effective_cols >= CALENDAR_MIN_COLS {
            CALENDAR_POPUP_ROWS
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
        default_control_watched_slots()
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
        has_explicit_bg: bool,
        has_explicit_border: bool,
        radius: f32,
        palette: &CalendarPalette,
    ) {
        let style = DropdownTriggerStyle {
            bg: palette.bg,
            border: palette.border,
            accent: palette.accent,
            chevron: palette.text,
            muted: palette.muted,
            radius,
            has_explicit_bg,
            has_explicit_border,
        };
        if let Some(slot) =
            paint_dropdown_trigger_chrome(painter, rect, is_open, is_rtl, disabled, &style)
        {
            paint_trigger_label(
                painter,
                slot,
                display_text,
                is_placeholder,
                is_rtl,
                disabled,
                palette.text,
                palette.muted,
            );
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
        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = vis
            .as_ref()
            .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
        let radius = vis.as_ref().map_or(6.0, |v| v.border_radius());

        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }
        let is_dark = painter.is_dark_color_scheme();
        let bg_raw = rgba_to_color(date_picker_surface_color(is_dark));
        let bg_ref = if !has_explicit_bg {
            bg_raw
        } else {
            painter.bg_rgba_at(inner.x, inner.y)
        };
        let border_raw = row
            .tint()
            .map(rgba_to_color)
            .unwrap_or_else(|| rgba_to_color(date_picker_border_color_for(is_dark)));
        let text_raw = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| rgba_to_color(t.color()))
            .unwrap_or_else(|| rgba_to_color(date_picker_text_color_for(is_dark)));
        let muted_raw = rgba_to_color(date_picker_placeholder_color_for(is_dark));
        let accent_raw = row.tint().map(rgba_to_color).unwrap_or_else(|| {
            if is_dark {
                DARK_ACCENT_RGBA
            } else {
                rgba_to_color(date_picker_tint_color())
            }
        });

        let palette = CalendarPalette {
            bg: bg_raw,
            border: ensure_min_contrast(border_raw, bg_ref, 3.0),
            text: ensure_min_contrast(text_raw, bg_ref, 4.5),
            muted: ensure_min_contrast(muted_raw, bg_ref, 3.0),
            accent: ensure_min_contrast(accent_raw, bg_ref, 3.0),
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
        let is_rtl = painter.is_rtl(store, node);
        let focused = painter.is_focused();

        if is_open && inner.width >= 22 && inner.height >= 10 {
            let (lo, hi) = normalize_date_bounds(row.min(), row.max());
            let (year, month) = unpack_date(clamped)
                .or_else(|| unpack_date(lo))
                .or_else(|| unpack_date(hi))
                .map_or((DEFAULT_FALLBACK_YEAR, DEFAULT_FALLBACK_MONTH), |(y, m, _)| (y, m));

            if inner.height >= 11 {
                Self::paint_trigger(
                    painter,
                    CellRect::new(inner.x, inner.y, inner.width, 1),
                    display_text,
                    is_placeholder,
                    true,
                    is_rtl,
                    disabled,
                    has_explicit_bg,
                    has_explicit_border,
                    radius,
                    &palette,
                );
                paint_calendar_month(
                    painter,
                    CellRect::new(inner.x, inner.y.saturating_add(1), inner.width, inner.height - 1),
                    year,
                    month,
                    clamped,
                    DATE_NONE,
                    row.min(),
                    row.max(),
                    is_rtl,
                    disabled,
                    focused,
                    &palette,
                );
            } else {
                paint_calendar_month(
                    painter,
                    inner,
                    year,
                    month,
                    clamped,
                    DATE_NONE,
                    row.min(),
                    row.max(),
                    is_rtl,
                    disabled,
                    focused,
                    &palette,
                );
            }
        } else {
            Self::paint_trigger(
                painter,
                inner,
                display_text,
                is_placeholder,
                is_open,
                is_rtl,
                disabled,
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
    backend.register_table_system(DatePickerTuiSystem);
    backend.register_measure_hook(DatePicker::slot(), Arc::new(DatePickerTuiMeasureHook::new()));
}

#[cfg(test)]
mod tests;
