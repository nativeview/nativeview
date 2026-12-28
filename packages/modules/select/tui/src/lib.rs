//! Terminal (`TuiTableSystem`) leaf for `nativeview-select` (`nv.select`).
//!
//! Paints standalone [`Select`] nodes onto [`TuiPainter`] using the shared light/dark color
//! policy from [`nativeview_select::policy`] and sizes them to exact cell multiples via
//! [`SelectTuiMeasureHook`].
//!
//! - Compact trigger renders `[ Selected Option ▾ ]` (or `[ Selected Option ▴ ]` when
//!   `Accessibility::expanded` is `AriaTriState::True`), with focus framing, disabled dimming,
//!   RTL chevron mirroring, and clipped wide-character truncation.
//! - Expanded standalone nodes (`Accessibility::expanded == True` and height `>= 4` rows) paint
//!   a bordered inline option list with scroll windowing and disabled-option styling.
//! - Defers (`return false`) whenever visual children exist so composed `nativeview-ui::Select`
//!   trees (including `OverlayLayer::Popover` listboxes) render directly.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_select_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    contrasting_ink, default_control_watched_slots, ensure_min_contrast, measure_single_line_cols,
    paint_dropdown_trigger_chrome, paint_trigger_label, rgba_to_color, BorderGlyphs, CellAttrs,
    CellRect, DropdownTriggerStyle, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_select::policy::{
    select_border_color_for, select_placeholder_color_for, select_surface_color,
    select_text_color_for, select_tint_color,
};
use nativeview_select::{read_select_options, Select, SelectOptionsView};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{
    has_visual_children, Accessibility, AriaTriState, Interaction, Typography, Visual,
};

/// Minimum column width reserved for a compact select trigger (`[ X ▾ ]`).
const MIN_TRIGGER_COLS: usize = 8;
/// Minimum column width needed to paint an inline listbox popup.
const MIN_POPUP_COLS: usize = 4;
/// Maximum intrinsic text column width before truncation on unconstrained layouts.
const MAX_INTRINSIC_TEXT_COLS: usize = 36;
/// Maximum inline popup rows measured when `Aria::expanded == True` without an explicit height.
const MAX_INLINE_POPUP_ROWS: usize = 6;
/// High-contrast dark-mode accent (`#60A5FA`, WCAG 5.87:1 on `#1E293B`).
const DARK_ACCENT_RGBA: ColorRgba = ColorRgba::rgb(0x60, 0xA5, 0xFA);

#[inline]
fn select_is_expanded(store: &NodeStore, node: NodeId) -> bool {
    store
        .try_row::<Accessibility>(node)
        .is_some_and(|a| a.expanded() == Some(AriaTriState::True))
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
/// grids, dynamically reading [`CellMetrics`](nativeview_backend_tui::CellMetrics) and DEC mode
/// 2027 widths from `ctx.text_measurer`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SelectTuiMeasureHook;

impl SelectTuiMeasureHook {
    /// Creates a select measure hook.
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

impl LeafMeasureHook for SelectTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Select>(ctx.node)?;
        let opts = read_select_options(ctx.store, row.options());
        let (display, _) =
            selected_or_placeholder(opts, row.selected_index().raw(), row.placeholder());

        let (disp_cols, metrics) = measure_single_line_cols(ctx.text_measurer, display);
        let (ph_cols, _) = measure_single_line_cols(ctx.text_measurer, row.placeholder());
        let mut text_cols = disp_cols.max(ph_cols);
        if let Some(view) = opts {
            for item in view.iter() {
                let (c, _) = measure_single_line_cols(ctx.text_measurer, item.label);
                text_cols = text_cols.max(c);
            }
        }
        text_cols = text_cols.min(MAX_INTRINSIC_TEXT_COLS);
        // `[ ` (2) + label + ` ▾ ]` (4) = label + 6 cols.
        let natural_cols = (text_cols + 6).max(MIN_TRIGGER_COLS);
        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);

        let intrinsic_cols = match ctx.available_space.width {
            AvailableSpace::Definite(w) if w.is_finite() && w >= 0.0 => {
                let avail_cols = (w / cw).floor() as usize;
                natural_cols.min(avail_cols.max(1))
            }
            AvailableSpace::MinContent => MIN_TRIGGER_COLS,
            AvailableSpace::MaxContent | AvailableSpace::Definite(_) => natural_cols,
        };

        let effective_cols = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map_or(intrinsic_cols, |w| (w / cw).floor() as usize);

        let rows = if select_is_expanded(ctx.store, ctx.node) && effective_cols >= MIN_POPUP_COLS {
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
        default_control_watched_slots()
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
        has_explicit_bg: bool,
        has_explicit_border: bool,
        radius: f32,
        palette: &SelectPalette,
    ) {
        let style = DropdownTriggerStyle {
            bg: palette.bg,
            border: palette.border,
            accent: palette.accent,
            chevron: palette.text,
            muted: palette.placeholder,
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
                palette.placeholder,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_inline_popup(
        painter: &mut TuiPainter<'_>,
        popup_rect: CellRect,
        options: SelectOptionsView<'_>,
        selected_index: i32,
        is_rtl: bool,
        disabled: bool,
        palette: &SelectPalette,
    ) {
        if popup_rect.width < 4 || popup_rect.height < 3 {
            return;
        }
        painter.fill_rect(popup_rect, palette.bg);
        let popup_border_attrs = if painter.is_hovered() && !disabled {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };
        painter.stroke_border(
            popup_rect,
            BorderGlyphs::ROUNDED,
            palette.accent,
            popup_border_attrs,
        );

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
        let scroll_x = if is_rtl {
            popup_rect.x.saturating_add(1)
        } else {
            popup_rect.x.saturating_add(popup_rect.width - 2)
        };
        if scroll_offset > 0 {
            painter.put_char(
                scroll_x,
                popup_rect.y,
                '↑',
                palette.accent,
                None,
                CellAttrs::BOLD,
            );
        }
        if scroll_offset + visible_rows < total {
            painter.put_char(
                scroll_x,
                popup_rect.y.saturating_add(popup_rect.height - 1),
                '↓',
                palette.accent,
                None,
                CellAttrs::BOLD,
            );
        }

        let sel_ink = contrasting_ink(palette.accent);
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
                sel_ink
            } else {
                palette.text
            };
            let mut attrs = if opt_disabled {
                CellAttrs::DIM
            } else if is_sel {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            if is_sel && !opt_disabled && painter.is_active() {
                attrs = attrs.union(CellAttrs::UNDERLINE);
            }

            let marker = if is_sel {
                if is_rtl { '◂' } else { '▸' }
            } else {
                ' '
            };
            let marker_x = if is_rtl {
                row_rect.x.saturating_add(inner_w - 1)
            } else {
                row_rect.x
            };
            painter.put_char(marker_x, y, marker, fg, None, attrs);
            if inner_w > 2 {
                let label_rect = if is_rtl {
                    CellRect::new(row_rect.x, y, inner_w - 2, 1)
                } else {
                    CellRect::new(row_rect.x + 2, y, inner_w - 2, 1)
                };
                let draw_x = if is_rtl {
                    let cols = painter
                        .measure_text_cols(item.label)
                        .min(usize::from(label_rect.width)) as u16;
                    label_rect.x.saturating_add(label_rect.width.saturating_sub(cols))
                } else {
                    label_rect.x
                };
                painter.with_clip(label_rect, |p| {
                    p.draw_text(draw_x, y, item.label, fg, attrs);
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
        let default_bg = rgba_to_color(select_surface_color(is_dark));
        let bg_ref = if !has_explicit_bg {
            default_bg
        } else {
            painter.bg_rgba_at(inner.x, inner.y)
        };
        let default_border = rgba_to_color(select_border_color_for(is_dark));
        let default_text = rgba_to_color(select_text_color_for(is_dark));
        let default_placeholder = rgba_to_color(select_placeholder_color_for(is_dark));
        let accent_raw = row.tint().map(rgba_to_color).unwrap_or_else(|| {
            if is_dark {
                DARK_ACCENT_RGBA
            } else {
                rgba_to_color(select_tint_color())
            }
        });
        let text_raw = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| rgba_to_color(t.color()))
            .unwrap_or(default_text);
        let border_raw = row.tint().map(rgba_to_color).unwrap_or(default_border);

        // Keep `bg` opaque and foreground full-alpha even when disabled (avoid stacking opacity +
        // `CellAttrs::DIM`), guarding every chrome/text role against WCAG minimum contrast.
        let palette = SelectPalette {
            bg: default_bg,
            border: ensure_min_contrast(border_raw, bg_ref, 3.0),
            text: ensure_min_contrast(text_raw, bg_ref, 4.5),
            placeholder: ensure_min_contrast(default_placeholder, bg_ref, 3.0),
            accent: ensure_min_contrast(accent_raw, bg_ref, 3.0),
        };

        let opts = read_select_options(store, row.options());
        let (display_text, is_placeholder) =
            selected_or_placeholder(opts, row.selected_index().raw(), row.placeholder());
        let is_open = select_is_expanded(store, node);
        let is_rtl = painter.is_rtl(store, node);

        if is_open && inner.height >= 4 && opts.is_some_and(|v| !v.is_empty()) {
            Self::paint_trigger_row(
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
            if let Some(view) = opts {
                Self::paint_inline_popup(
                    painter,
                    CellRect::new(inner.x, inner.y.saturating_add(1), inner.width, inner.height - 1),
                    view,
                    row.selected_index().raw(),
                    is_rtl,
                    disabled,
                    &palette,
                );
            }
        } else {
            Self::paint_trigger_row(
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

/// Registers [`SelectTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(SelectTuiSystem);
}

/// Registers both [`SelectTuiSystem`] and [`SelectTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(SelectTuiSystem);
    backend.register_measure_hook(Select::slot(), Arc::new(SelectTuiMeasureHook::new()));
}

#[cfg(test)]
mod tests;
