//! Terminal (`TuiTableSystem`) leaf for `nativeview-color-picker` (`nv.color_picker`).
//!
//! Paints standalone [`ColorPicker`] swatch triggers (`[ ██ #3B82F6 ]`) and bordered 4×6 terminal
//! palette swatch grids onto [`TuiPainter`] using the shared color math from
//! [`nativeview_color_picker`] and light/dark palette from [`nativeview_color_picker::policy`],
//! sized to exact cell multiples via [`ColorPickerTuiMeasureHook`].
//!
//! - Compact trigger renders `[ ██ #3B82F6 ]` (or `[ ▒▓ #3B82F680 ]` over the checkerboard policy
//!   colors when `supports_alpha` is enabled and `alpha < 255`).
//! - Expanded standalone nodes (`Accessibility::expanded == True` and bounds `>= 20×7` cells)
//!   paint a bordered 4×6 terminal palette swatch grid with nearest-swatch selection and a
//!   zero-allocation `H:… S:…% V:…%` readout.
//! - Exports [`TERMINAL_PALETTE`], [`ColorChannel`], [`step_color_channel`],
//!   [`nearest_palette_index`], and [`paint_color_palette_popup`].
//! - Defers (`return false`) whenever visual children exist.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_color_picker_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod palette;

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    default_control_watched_slots, ensure_min_contrast, measure_cell_metrics, rgba_to_color,
    BorderGlyphs, CellAttrs, CellRect, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_color_picker::policy::{
    color_picker_border_color, color_picker_checker_dark_color, color_picker_checker_light_color,
    color_picker_surface_color, color_picker_text_color,
};
use nativeview_color_picker::{normalize_color_alpha, ColorPicker};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{
    has_visual_children, Accessibility, AriaTriState, Interaction, Typography, Visual,
};

pub use self::palette::{
    format_hex_upper, format_hsv_readout, nearest_palette_index, paint_color_palette_popup,
    paint_swatch_cells, rgba_to_hsv, step_color_channel, ColorChannel, ColorChrome,
    TERMINAL_PALETTE,
};

const COMPACT_HEX_COLS: usize = 14; // `[ ██ #3B82F6 ]`
const COMPACT_HEXA_COLS: usize = 16; // `[ ▒▓ #3B82F680 ]`
const MIN_SWATCH_COLS: usize = 6; // `[ ██ ]`
const PALETTE_MIN_PAINT_COLS: usize = 20;
const PALETTE_POPUP_COLS: usize = 22;
const PALETTE_POPUP_ROWS: usize = 8; // 1 trigger row + 7-row bordered 4x6 palette + HSV readout
const LIGHT_ACCENT_RGBA: ColorRgba = ColorRgba::rgb(0x25, 0x63, 0xEB);
const DARK_ACCENT_RGBA: ColorRgba = ColorRgba::rgb(0x60, 0xA5, 0xFA);

/// Cell-multiple [`LeafMeasureHook`] for standalone [`ColorPicker`] (`nv.color_picker`) nodes on
/// terminal grids, dynamically reading [`CellMetrics`](nativeview_backend_tui::CellMetrics) from
/// `ctx.text_measurer`.
#[derive(Debug, Default, Clone, Copy)]
pub struct ColorPickerTuiMeasureHook;

impl ColorPickerTuiMeasureHook {
    /// Creates a color picker measure hook.
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

impl LeafMeasureHook for ColorPickerTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<ColorPicker>(ctx.node)?;
        let expanded = ctx
            .store
            .try_row::<Accessibility>(ctx.node)
            .is_some_and(|a| a.expanded() == Some(AriaTriState::True));
        let val = normalize_color_alpha(row.value(), row.supports_alpha());
        let mut natural_cols = if row.supports_alpha() && val.a() < 255 {
            COMPACT_HEXA_COLS
        } else {
            COMPACT_HEX_COLS
        };
        if expanded {
            natural_cols = natural_cols.max(PALETTE_POPUP_COLS);
        }

        let metrics = measure_cell_metrics(ctx.text_measurer);
        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);
        let intrinsic_cols = match ctx.available_space.width {
            AvailableSpace::Definite(w) if w.is_finite() && w >= 0.0 => {
                natural_cols.min(((w / cw).floor() as usize).max(1))
            }
            AvailableSpace::MinContent => MIN_SWATCH_COLS,
            AvailableSpace::MaxContent | AvailableSpace::Definite(_) => natural_cols,
        };
        let effective_cols = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map_or(intrinsic_cols, |w| (w / cw).floor() as usize);
        let rows = if expanded && effective_cols >= PALETTE_MIN_PAINT_COLS {
            PALETTE_POPUP_ROWS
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

/// [`TuiTableSystem`] plugin painting standalone [`ColorPicker`] (`nv.color_picker`) nodes on a
/// terminal cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct ColorPickerTuiSystem;

impl CompositorTableSystem for ColorPickerTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        ColorPicker::slot()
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

impl ColorPickerTuiSystem {
    #[allow(clippy::too_many_arguments)]
    fn paint_swatch_trigger(
        painter: &mut TuiPainter<'_>,
        rect: CellRect,
        swatch_color: ColorRgba,
        hex_str: &str,
        is_rtl: bool,
        disabled: bool,
        focused: bool,
        has_explicit_bg: bool,
        has_explicit_border: bool,
        radius: f32,
        chrome: &ColorChrome,
    ) {
        if !has_explicit_bg && chrome.bg.a > 0 {
            painter.fill_rect(rect, chrome.bg);
        }
        let (w, h) = (rect.width, rect.height);
        let row_y = rect.y.saturating_add(h.saturating_sub(1) / 2);
        let hovered = painter.is_hovered() && !disabled;
        let active = painter.is_active() && !disabled;
        let frame_fg = if disabled {
            chrome.border
        } else if focused || hovered || active {
            chrome.accent
        } else {
            chrome.border
        };

        if !has_explicit_border {
            if focused && !disabled {
                painter.stroke_focus_ring(rect, frame_fg);
            } else if h >= 3 && w >= 4 {
                let glyphs = if active {
                    BorderGlyphs::HEAVY
                } else if radius > 0.5 {
                    BorderGlyphs::ROUNDED
                } else {
                    BorderGlyphs::SHARP
                };
                let b_attrs = if disabled {
                    CellAttrs::DIM
                } else if hovered || active {
                    CellAttrs::BOLD
                } else {
                    CellAttrs::NONE
                };
                painter.stroke_border(rect, glyphs, frame_fg, b_attrs);
            } else if w >= 4 {
                let attrs = if disabled {
                    CellAttrs::DIM
                } else if active {
                    CellAttrs::BOLD.union(CellAttrs::REVERSE)
                } else if hovered {
                    CellAttrs::BOLD
                } else {
                    CellAttrs::NONE
                };
                painter.put_char(rect.x, row_y, '[', frame_fg, None, attrs);
                painter.put_char(rect.x.saturating_add(w - 1), row_y, ']', frame_fg, None, attrs);
            }
        } else if focused && !disabled {
            painter.stroke_focus_ring(rect, frame_fg);
        }

        if w <= 3 {
            paint_swatch_cells(
                painter,
                rect.x,
                row_y,
                w.min(2),
                swatch_color,
                (chrome.checker_light, chrome.checker_dark),
                disabled,
            );
            return;
        }

        let hex_len = hex_str.len() as u16;
        // Need `[ ` (2) + `██` (2) + ` ` (1) + hex + ` ]` (2) = hex_len + 7 cols so hex never truncates.
        let show_hex = w >= hex_len.saturating_add(7);
        let pad = u16::from(w >= 6);
        let inner_l = rect.x.saturating_add(1 + pad);
        let inner_r = rect.x.saturating_add(w.saturating_sub(1 + pad));

        if !show_hex {
            let sw = inner_r.saturating_sub(inner_l).clamp(1, 2);
            let sx = inner_l.saturating_add(inner_r.saturating_sub(inner_l).saturating_sub(sw) / 2);
            paint_swatch_cells(
                painter,
                sx,
                row_y,
                sw,
                swatch_color,
                (chrome.checker_light, chrome.checker_dark),
                disabled,
            );
            return;
        }

        let (swatch_x, text_x, text_w) = if is_rtl {
            let sx = inner_r.saturating_sub(2);
            let tw = sx.saturating_sub(1).saturating_sub(inner_l);
            (sx, inner_l, tw)
        } else {
            let sx = inner_l;
            let tx = inner_l.saturating_add(3);
            let tw = inner_r.saturating_sub(tx);
            (sx, tx, tw)
        };

        // Keep swatch cells in true color even when focused (avoid REVERSE on color block).
        paint_swatch_cells(
            painter,
            swatch_x,
            row_y,
            2,
            swatch_color,
            (chrome.checker_light, chrome.checker_dark),
            disabled,
        );

        if text_w > 0 {
            let mut text_attrs = if disabled {
                CellAttrs::DIM
            } else {
                CellAttrs::NONE
            };
            if active {
                text_attrs = text_attrs
                    .union(CellAttrs::BOLD)
                    .union(CellAttrs::REVERSE)
                    .union(CellAttrs::UNDERLINE);
            } else if focused && !disabled {
                text_attrs = text_attrs.union(CellAttrs::BOLD).union(CellAttrs::REVERSE);
            } else if hovered {
                text_attrs = text_attrs.union(CellAttrs::UNDERLINE);
            }
            let draw_x = if is_rtl {
                let cols = painter.measure_text_cols(hex_str).min(usize::from(text_w)) as u16;
                text_x.saturating_add(text_w.saturating_sub(cols))
            } else {
                text_x
            };
            painter.with_clip(CellRect::new(text_x, row_y, text_w, 1), |p| {
                p.draw_text(draw_x, row_y, hex_str, chrome.text, text_attrs);
            });
        }
    }
}

impl TuiTableSystem for ColorPickerTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<ColorPicker>(node) else {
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
        let bg_raw = rgba_to_color(color_picker_surface_color(is_dark));
        let bg_ref = if !has_explicit_bg {
            bg_raw
        } else {
            painter.bg_rgba_at(inner.x, inner.y)
        };
        let norm_val = normalize_color_alpha(row.value(), row.supports_alpha());
        let swatch_raw = rgba_to_color(norm_val);
        let tint_c = row.tint().map(rgba_to_color);
        let text_raw = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| rgba_to_color(t.color()))
            .unwrap_or_else(|| rgba_to_color(color_picker_text_color(is_dark)));
        let border_raw =
            tint_c.unwrap_or_else(|| rgba_to_color(color_picker_border_color(is_dark)));
        let accent_raw = tint_c.unwrap_or(if is_dark {
            DARK_ACCENT_RGBA
        } else {
            LIGHT_ACCENT_RGBA
        });

        let chrome = ColorChrome {
            bg: bg_raw,
            border: ensure_min_contrast(border_raw, bg_ref, 3.0),
            text: ensure_min_contrast(text_raw, bg_ref, 4.5),
            accent: ensure_min_contrast(accent_raw, bg_ref, 3.0),
            checker_light: rgba_to_color(color_picker_checker_light_color(is_dark)),
            checker_dark: rgba_to_color(color_picker_checker_dark_color(is_dark)),
        };

        let mut hex_buf = [0u8; 9];
        let hex_str = format_hex_upper(norm_val, row.supports_alpha(), &mut hex_buf);
        let is_open = store
            .try_row::<Accessibility>(node)
            .is_some_and(|a| a.expanded() == Some(AriaTriState::True));
        let is_rtl = painter.is_rtl(store, node);
        let focused = painter.is_focused();

        if is_open && inner.width >= 20 && inner.height >= 7 {
            if inner.height >= 8 {
                Self::paint_swatch_trigger(
                    painter,
                    CellRect::new(inner.x, inner.y, inner.width, 1),
                    swatch_raw,
                    hex_str,
                    is_rtl,
                    disabled,
                    focused,
                    has_explicit_bg,
                    has_explicit_border,
                    radius,
                    &chrome,
                );
                paint_color_palette_popup(
                    painter,
                    CellRect::new(inner.x, inner.y.saturating_add(1), inner.width, inner.height - 1),
                    norm_val,
                    is_rtl,
                    disabled,
                    focused,
                    &chrome,
                );
            } else {
                paint_color_palette_popup(
                    painter,
                    inner,
                    norm_val,
                    is_rtl,
                    disabled,
                    focused,
                    &chrome,
                );
            }
        } else {
            Self::paint_swatch_trigger(
                painter,
                inner,
                swatch_raw,
                hex_str,
                is_rtl,
                disabled,
                focused,
                has_explicit_bg,
                has_explicit_border,
                radius,
                &chrome,
            );
        }

        true
    }
}

/// Registers [`ColorPickerTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(ColorPickerTuiSystem);
}

/// Registers both [`ColorPickerTuiSystem`] and [`ColorPickerTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(ColorPickerTuiSystem);
    backend.register_measure_hook(
        ColorPicker::slot(),
        Arc::new(ColorPickerTuiMeasureHook::new()),
    );
}

#[cfg(test)]
mod tests;
