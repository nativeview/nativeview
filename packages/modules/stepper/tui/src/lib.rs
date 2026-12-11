//! TUI [`TuiTableSystem`] leaf adapter painting standalone [`Stepper`] (`nv.stepper`) controls
//! as compact `[-] value [+]` cell chrome with zero hot-path heap allocations.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::fmt::Write as _;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    CellAttrs, CellMetrics, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_stepper::policy::{
    stepper_accent_color, stepper_border_color, stepper_glyph_color, stepper_surface_color,
};
use nativeview_stepper::{can_decrement, can_increment, Stepper};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction, Layout, Typography, Visual};

/// Which half of a standalone [`Stepper`] control was hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepperPart {
    /// Leading decrement (`-`) button half.
    Decrement,
    /// Trailing increment (`+`) button half.
    Increment,
}

/// Fixed-capacity stack buffer for zero-allocation numeric formatting.
struct StackStr {
    buf: [u8; 24],
    len: usize,
}

impl StackStr {
    const fn new() -> Self {
        Self {
            buf: [0; 24],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl std::fmt::Write for StackStr {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        let avail = self.buf.len().saturating_sub(self.len);
        let take = bytes.len().min(avail);
        self.buf[self.len..self.len + take].copy_from_slice(&bytes[..take]);
        self.len += take;
        Ok(())
    }
}

fn format_stepper_value(value: f32) -> StackStr {
    let mut out = StackStr::new();
    if !value.is_finite() {
        let _ = out.write_str("0");
        return out;
    }
    let rounded = value.round();
    if (value - rounded).abs() < 1e-4 && rounded.abs() < 1e9 {
        let _ = write!(&mut out, "{}", rounded as i64);
    } else {
        let _ = write!(&mut out, "{value:.2}");
        while out.len > 1 && out.buf[out.len - 1] == b'0' {
            out.len -= 1;
        }
        if out.len > 1 && out.buf[out.len - 1] == b'.' {
            out.len -= 1;
        }
    }
    out
}

/// Hit-tests node-local cell column `local_col` inside a `width`-column stepper control,
/// returning the enabled [`StepperPart`] (`Decrement` on leading half, `Increment` on trailing
/// half, honoring `is_rtl`).
#[inline]
pub fn hit_test_stepper_cell(
    store: &NodeStore,
    node: NodeId,
    local_col: u16,
    width: u16,
    is_rtl: bool,
) -> Option<StepperPart> {
    if width == 0 || local_col >= width {
        return None;
    }
    let row = store.try_row::<Stepper>(node)?;
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return None;
    }
    let in_left = local_col < width / 2;
    let part = if in_left != is_rtl {
        StepperPart::Decrement
    } else {
        StepperPart::Increment
    };
    let enabled = match part {
        StepperPart::Decrement => {
            can_decrement(row.value(), row.min(), row.max(), row.wraps(), false)
        }
        StepperPart::Increment => {
            can_increment(row.value(), row.min(), row.max(), row.wraps(), false)
        }
    };
    enabled.then_some(part)
}

/// Cell-multiple [`LeafMeasureHook`] for standalone `nv.stepper` nodes on terminal grids.
pub struct StepperTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for StepperTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl StepperTuiMeasureHook {
    /// Creates a stepper measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for StepperTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Stepper>(ctx.node)?;
        let val = format_stepper_value(row.value());
        // `[-] <value> [+]` = 3 + 1 + val_len + 1 + 3, min 11 cols.
        let cols = (val.as_str().len() + 8).max(11);
        Some(Size {
            width: (cols as f32) * self.metrics.cell_width,
            height: self.metrics.cell_height,
        })
    }
}

/// [`TuiTableSystem`] plugin painting standalone [`Stepper`] (`nv.stepper`) nodes on a terminal
/// cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct StepperTuiSystem;

impl CompositorTableSystem for StepperTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Stepper::slot()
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
                | Layout::slot().bit(),
        )
    }
}

impl TuiTableSystem for StepperTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Stepper>(node) else {
            return false;
        };
        if painter.width() == 0 || painter.height() == 0 {
            return false;
        }

        let inner = painter.content_rect(store, node);
        let row_y = inner.y.saturating_add(inner.height.saturating_sub(1) / 2);
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;
        let focused = painter.is_focused();
        let is_dark = painter.is_dark_color_scheme();
        let is_rtl = painter.is_rtl(store, node);

        let dec_enabled = can_decrement(row.value(), row.min(), row.max(), row.wraps(), disabled);
        let inc_enabled = can_increment(row.value(), row.min(), row.max(), row.wraps(), disabled);

        let surface = ColorRgba::from_u32(stepper_surface_color(is_dark).to_word());
        let border = ColorRgba::from_u32(stepper_border_color(is_dark).to_word());
        let accent = ColorRgba::from_u32(
            row.tint()
                .unwrap_or_else(|| stepper_accent_color(is_dark))
                .to_word(),
        );
        let glyph_base = ColorRgba::from_u32(stepper_glyph_color(is_dark).to_word());

        let has_explicit_bg = store
            .try_row::<Visual>(node)
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        if !has_explicit_bg {
            painter.fill_rect(inner, surface);
        }

        let (left_sym, left_enabled, right_sym, right_enabled) = if is_rtl {
            ('+', inc_enabled, '-', dec_enabled)
        } else {
            ('-', dec_enabled, '+', inc_enabled)
        };

        let btn_style = |enabled: bool| -> (ColorRgba, Option<ColorRgba>, CellAttrs) {
            if disabled || !enabled {
                (border, None, CellAttrs::DIM)
            } else if focused {
                (ColorRgba::WHITE, Some(accent), CellAttrs::BOLD)
            } else {
                (accent, None, CellAttrs::BOLD)
            }
        };

        let (l_fg, l_bg, l_attrs) = btn_style(left_enabled);
        let (r_fg, r_bg, r_attrs) = btn_style(right_enabled);

        if inner.width >= 9 {
            // Leading button `[−]` (or `[+]` in RTL)
            painter.put_char(inner.x, row_y, '[', l_fg, l_bg, l_attrs);
            painter.put_char(inner.x + 1, row_y, left_sym, l_fg, l_bg, l_attrs);
            painter.put_char(inner.x + 2, row_y, ']', l_fg, l_bg, l_attrs);

            // Trailing button `[+]` (or `[−]` in RTL)
            let rx = inner.x.saturating_add(inner.width - 3);
            painter.put_char(rx, row_y, '[', r_fg, r_bg, r_attrs);
            painter.put_char(rx + 1, row_y, right_sym, r_fg, r_bg, r_attrs);
            painter.put_char(rx + 2, row_y, ']', r_fg, r_bg, r_attrs);

            // Centered numeric value between buttons
            let val = format_stepper_value(row.value());
            let val_str = val.as_str();
            let mid_x = inner.x + 3;
            let mid_w = inner.width.saturating_sub(6);
            let val_len = val_str.len().min(usize::from(mid_w));
            let pad = usize::from(mid_w).saturating_sub(val_len) / 2;
            let val_fg = if disabled { border } else { glyph_base };
            let val_attrs = if disabled {
                CellAttrs::DIM
            } else if focused {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            painter.draw_text(
                mid_x.saturating_add(pad as u16),
                row_y,
                val_str,
                val_fg,
                val_attrs,
            );
        } else if inner.width >= 5 {
            // Compact `[-|+]` fallback for tight widths
            painter.put_char(inner.x, row_y, '[', border, None, CellAttrs::NONE);
            painter.put_char(inner.x + 1, row_y, left_sym, l_fg, l_bg, l_attrs);
            painter.put_char(inner.x + 2, row_y, '|', border, None, CellAttrs::NONE);
            painter.put_char(inner.x + 3, row_y, right_sym, r_fg, r_bg, r_attrs);
            painter.put_char(inner.x + 4, row_y, ']', border, None, CellAttrs::NONE);
        } else {
            painter.put_char(inner.x, row_y, left_sym, l_fg, l_bg, l_attrs);
            if inner.width >= 2 {
                painter.put_char(inner.x + 1, row_y, right_sym, r_fg, r_bg, r_attrs);
            }
        }

        true
    }
}

/// Registers [`StepperTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(StepperTuiSystem);
}

/// Registers both [`StepperTuiSystem`] and [`StepperTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(StepperTuiSystem);
    backend.register_measure_hook(
        Stepper::slot(),
        Arc::new(StepperTuiMeasureHook::new(metrics)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::StoreBackend;
    use nativeview_stepper::StepperValue;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{Direction, FlexDirection, Interaction, Layout};
    use nativeview_tables::FocusModality;

    #[test]
    fn stepper_renders_chrome_min_max_dimming_rtl_and_focus() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (mid_id, min_id, rtl_id);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(20.0 * 8.0))
                .height(Length::points(6.0 * 16.0));

            mid_id = tx.create();
            tx.edit::<Interaction>(mid_id).focusable(true);
            StepperValue {
                value: 5.0,
                min: 0.0,
                max: 10.0,
                step: 1.0,
                ..Default::default()
            }
            .write(&mut tx, mid_id);

            min_id = tx.create();
            StepperValue {
                value: 0.0,
                min: 0.0,
                max: 10.0,
                step: 1.0,
                wraps: false,
                ..Default::default()
            }
            .write(&mut tx, min_id);

            rtl_id = tx.create();
            tx.edit::<Layout>(rtl_id).direction(Direction::Rtl);
            StepperValue {
                value: 3.0,
                min: 0.0,
                max: 10.0,
                step: 1.0,
                ..Default::default()
            }
            .write(&mut tx, rtl_id);

            tx.set_children(NodeId::ROOT, &[mid_id, min_id, rtl_id]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(20, 6);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");

        let text = backend.snapshot_text();
        assert!(text.contains("[-]"), "expected [-] button in:\n{text}");
        assert!(text.contains("[+]"), "expected [+] button in:\n{text}");
        assert!(text.contains("5"), "expected value 5 in:\n{text}");

        // At min (row 1), `-` half is dimmed while `+` half is active bold.
        let min_dec_cell = backend.grid().get(1, 1).expect("min dec cell");
        assert!(min_dec_cell.attrs.contains(CellAttrs::DIM));
        assert_eq!(hit_test_stepper_cell(&store, min_id, 1, 11, false), None);
        assert_eq!(
            hit_test_stepper_cell(&store, min_id, 9, 11, false),
            Some(StepperPart::Increment)
        );

        // RTL row swaps leading button to `[+]`.
        assert_eq!(backend.grid().glyph_str(1, 2), "+");

        // Focus highlights enabled buttons.
        backend.set_focus(&store, Some(mid_id), FocusModality::Keyboard);
        let focused_dec = backend.grid().get(1, 0).expect("focused dec");
        assert!(focused_dec.attrs.contains(CellAttrs::BOLD));
    }
}
