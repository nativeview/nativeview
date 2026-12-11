//! Terminal (`TuiTableSystem`) leaf for `nativeview-checkbox` (`nv.checkbox`).
//!
//! Paints standalone tri-state [`Checkbox`] nodes (`[ ]`, `[✓]`, `[─]` plus optional label) onto
//! [`TuiPainter`] using the shared color policy from [`nativeview_checkbox::policy`] and sizes
//! them to exact cell multiples via [`CheckboxTuiMeasureHook`]. Defers (`return false`) whenever
//! visual children exist.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_checkbox_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    blend_over, contrasting_ink, default_control_watched_slots, ensure_min_contrast,
    measure_single_line_cols, muted_glyph_color, rgba_to_color, CellAttrs, CellRect, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_checkbox::policy::{checkbox_accent_color, checkbox_border_color};
use nativeview_checkbox::{Checkbox, CheckboxState};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction};

const BOX_COLS: usize = 3; // `[ ]`, `[✓]`, `[─]`

/// Cell-multiple [`LeafMeasureHook`] for standalone [`Checkbox`] (`nv.checkbox`) nodes on
/// terminal grids, dynamically reading [`CellMetrics`](nativeview_backend_tui::CellMetrics) and
/// DEC mode 2027 widths from `ctx.text_measurer`.
#[derive(Debug, Default, Clone, Copy)]
pub struct CheckboxTuiMeasureHook;

impl CheckboxTuiMeasureHook {
    /// Creates a checkbox measure hook.
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

impl LeafMeasureHook for CheckboxTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Checkbox>(ctx.node)?;
        let label = row.label();
        let (label_cols, metrics) = measure_single_line_cols(ctx.text_measurer, label);
        let total_cols = if label.is_empty() {
            BOX_COLS
        } else {
            BOX_COLS + 1 + label_cols
        };
        Some(Size {
            width: (total_cols as f32) * metrics.cell_width,
            height: metrics.cell_height,
        })
    }
}

/// [`TuiTableSystem`] plugin painting standalone [`Checkbox`] (`nv.checkbox`) nodes on a terminal
/// cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct CheckboxTuiSystem;

impl CompositorTableSystem for CheckboxTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Checkbox::slot()
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        default_control_watched_slots()
    }
}

impl TuiTableSystem for CheckboxTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Checkbox>(node) else {
            return false;
        };
        let (w, h) = (painter.width(), painter.height());
        if w == 0 || h == 0 {
            return false;
        }

        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;

        let state = row.state();
        let active = !matches!(state, CheckboxState::Unchecked);
        let accent = row.tint().unwrap_or_else(checkbox_accent_color);
        let mark_ch = match state {
            CheckboxState::Unchecked => ' ',
            CheckboxState::Checked => '✓',
            CheckboxState::Indeterminate => '─',
        };

        let row_y = inner.y.saturating_add(inner.height.saturating_sub(1) / 2);
        let focused = painter.is_focused();
        let hovered = painter.is_hovered() && !disabled;
        let pressed = painter.is_active() && !disabled;
        let is_dark = painter.is_dark_color_scheme();
        let is_rtl = painter.is_rtl(store, node);
        let cell_bg = painter.bg_rgba_at(inner.x, row_y);
        let muted = ensure_min_contrast(muted_glyph_color(is_dark), cell_bg, 3.0);

        let (bracket_fg, mark_fg, box_bg) = if disabled {
            (muted, muted, None)
        } else if active {
            let accent_c = rgba_to_color(accent);
            let effective_bg = blend_over(accent_c, cell_bg);
            let ink = contrasting_ink(effective_bg);
            (ink, ink, Some(accent_c))
        } else if hovered || pressed {
            let accent_c = ensure_min_contrast(rgba_to_color(accent), cell_bg, 3.0);
            (accent_c, accent_c, None)
        } else {
            let border_c = ensure_min_contrast(rgba_to_color(checkbox_border_color()), cell_bg, 3.0);
            (border_c, border_c, None)
        };

        let mut box_attrs = if disabled {
            CellAttrs::DIM
        } else if active {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };
        if pressed {
            box_attrs = box_attrs
                .union(CellAttrs::BOLD)
                .union(CellAttrs::REVERSE)
                .union(CellAttrs::UNDERLINE);
        } else if focused && !disabled {
            box_attrs = box_attrs.union(CellAttrs::BOLD).union(CellAttrs::REVERSE);
        } else if hovered {
            box_attrs = box_attrs.union(CellAttrs::UNDERLINE);
        }

        let box_w = if inner.width >= 3 { 3u16 } else { 1u16 };
        let box_x = if is_rtl {
            inner.right().saturating_sub(box_w)
        } else {
            inner.x
        };
        if box_w == 3 {
            painter.put_char(box_x, row_y, '[', bracket_fg, box_bg, box_attrs);
            painter.put_char(box_x.saturating_add(1), row_y, mark_ch, mark_fg, box_bg, box_attrs);
            painter.put_char(box_x.saturating_add(2), row_y, ']', bracket_fg, box_bg, box_attrs);
        } else {
            painter.put_char(box_x, row_y, mark_ch, mark_fg, box_bg, box_attrs);
        }

        let label = row.label();
        if !label.is_empty() && inner.width > 4 {
            let label_fg = if disabled {
                muted
            } else {
                let raw_fg = {
                    let inherited = painter.inherited_text_color();
                    if inherited.a > 0 {
                        inherited
                    } else if is_dark {
                        ColorRgba::WHITE
                    } else {
                        ColorRgba::BLACK
                    }
                };
                ensure_min_contrast(raw_fg, cell_bg, 4.5)
            };
            let label_attrs = if disabled {
                CellAttrs::DIM
            } else if pressed {
                CellAttrs::BOLD.union(CellAttrs::UNDERLINE)
            } else if focused {
                CellAttrs::BOLD
            } else if hovered {
                CellAttrs::UNDERLINE
            } else {
                CellAttrs::NONE
            };
            let label_w = inner.width.saturating_sub(4);
            let label_rect = if is_rtl {
                CellRect::new(inner.x, row_y, label_w, 1)
            } else {
                CellRect::new(inner.x.saturating_add(4), row_y, label_w, 1)
            };
            let draw_x = if is_rtl {
                let cols = painter
                    .measure_text_cols(label)
                    .min(usize::from(label_rect.width)) as u16;
                label_rect
                    .x
                    .saturating_add(label_rect.width.saturating_sub(cols))
            } else {
                label_rect.x
            };
            painter.with_clip(label_rect, |p| {
                p.draw_text(draw_x, row_y, label, label_fg, label_attrs);
            });
        }

        true
    }
}

/// Registers [`CheckboxTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(CheckboxTuiSystem);
}

/// Registers both [`CheckboxTuiSystem`] and [`CheckboxTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(CheckboxTuiSystem);
    backend.register_measure_hook(Checkbox::slot(), Arc::new(CheckboxTuiMeasureHook::new()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_tui::contrast_ratio;
    use nativeview_checkbox::CheckboxValue;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeStore};
    use nativeview_tables::tables::{FlexDirection, Layout, TextContent};

    #[test]
    fn paints_unchecked_checked_indeterminate_labels_and_defers_on_children() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(32.0 * 8.0))
                .height(Length::points(6.0 * 16.0));

            let n1 = tx.create();
            CheckboxValue {
                state: CheckboxState::Unchecked,
                disabled: false,
                label: "Alpha".into(),
                tint: None,
            }
            .write(&mut tx, n1);

            let n2 = tx.create();
            CheckboxValue {
                state: CheckboxState::Checked,
                disabled: false,
                label: "Beta".into(),
                tint: None,
            }
            .write(&mut tx, n2);

            let n3 = tx.create();
            CheckboxValue {
                state: CheckboxState::Indeterminate,
                disabled: true,
                label: "Gamma".into(),
                tint: None,
            }
            .write(&mut tx, n3);

            let n4 = tx.create();
            CheckboxValue {
                state: CheckboxState::Checked,
                disabled: false,
                label: "Suppressed".into(),
                tint: None,
            }
            .write(&mut tx, n4);
            let mut child = tx.spawn();
            child.edit::<TextContent>().text("ChildContent");
            let cid = child.id();
            tx.set_children(n4, &[cid]);

            tx.set_children(NodeId::ROOT, &[n1, n2, n3, n4]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(32, 6);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");

        let snap = backend.snapshot_text();
        assert!(snap.contains("[ ] Alpha"), "expected unchecked checkbox:\n{snap}");
        assert!(snap.contains("[✓] Beta"), "expected checked checkbox:\n{snap}");
        assert!(snap.contains("[─] Gamma"), "expected indeterminate checkbox:\n{snap}");
        assert!(snap.contains("ChildContent"), "visual child must render:\n{snap}");
        assert!(!snap.contains("Suppressed"), "checkbox with visual child defers:\n{snap}");

        // Checked `[` `✓` `]` on row 1 must all maintain >= 4.5:1 contrast against their cell bg.
        for col in 0..3u16 {
            let cell = backend.grid().get(col, 1).expect("checked cell");
            let fg = cell.fg.to_rgb().map(|(r, g, b)| ColorRgba::rgb(r, g, b)).expect("fg");
            let bg = backend.grid().cell_bg_rgba(col, 1);
            let ratio = contrast_ratio(fg, bg);
            assert!(
                ratio >= 4.5,
                "checked checkbox col {col} must have >= 4.5:1 contrast, got {ratio:.2}"
            );
        }
    }

    #[test]
    fn light_contrast_content_rect_and_rtl_layout() {
        use nativeview_tables::tables::Direction;

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(24.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            let n_idle = tx.create();
            CheckboxValue {
                state: CheckboxState::Unchecked,
                disabled: false,
                label: "Idle".into(),
                tint: None,
            }
            .write(&mut tx, n_idle);

            let n_dis = tx.create();
            CheckboxValue {
                state: CheckboxState::Unchecked,
                disabled: true,
                label: "Off".into(),
                tint: None,
            }
            .write(&mut tx, n_dis);

            let n_rtl = tx.create();
            tx.edit::<Layout>(n_rtl)
                .direction(Direction::Rtl)
                .width(Length::points(12.0 * 8.0))
                .height(Length::points(16.0));
            CheckboxValue {
                state: CheckboxState::Checked,
                disabled: false,
                label: "Yes".into(),
                tint: None,
            }
            .write(&mut tx, n_rtl);

            tx.set_children(NodeId::ROOT, &[n_idle, n_dis, n_rtl]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(24, 4);
        backend.set_default_bg(ColorRgba::WHITE);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");

        for row in [0u16, 1u16] {
            let cell = backend.grid().get(0, row).expect("bracket cell");
            let fg = cell.fg.to_rgb().map(|(r, g, b)| ColorRgba::rgb(r, g, b)).expect("fg");
            assert!(
                contrast_ratio(fg, ColorRgba::WHITE) >= 3.0,
                "light checkbox row {row} bracket contrast must be >= 3.0:1"
            );
        }
        // RTL places `[✓]` at cols 9..=11.
        assert_eq!(backend.grid().glyph_str(9, 2), "[");
        assert_eq!(backend.grid().glyph_str(10, 2), "✓");
        assert_eq!(backend.grid().glyph_str(11, 2), "]");
    }
}
