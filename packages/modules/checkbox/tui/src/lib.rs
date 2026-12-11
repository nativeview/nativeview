//! Terminal (`TuiTableSystem`) leaf for `nativeview-checkbox` (`nv.checkbox`).
//!
//! Paints standalone tri-state [`Checkbox`] nodes (`[ ]`, `[✓]`, `[─]` plus optional label) onto
//! [`TuiPainter`] using the shared color policy from [`nativeview_checkbox::policy`] and sizes
//! them to exact cell multiples via [`CheckboxTuiMeasureHook`]. Defers (`return false`) whenever
//! visual children exist.

#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    contrasting_ink, default_control_watched_slots, measure_single_line_cols, rgba_to_color,
    scale_alpha, CellAttrs, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_checkbox::policy::{
    checkbox_accent_color, checkbox_border_color, checkbox_disabled_color,
};
use nativeview_checkbox::{Checkbox, CheckboxState};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction, Visual};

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

        let vis = store.try_row::<Visual>(node);
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);
        let alpha = if disabled && !has_explicit_opacity {
            0.5
        } else {
            1.0
        };

        let state = row.state();
        let active = !matches!(state, CheckboxState::Unchecked);
        let accent = row.tint().unwrap_or_else(checkbox_accent_color);
        let mark_ch = match state {
            CheckboxState::Unchecked => ' ',
            CheckboxState::Checked => '✓',
            CheckboxState::Indeterminate => '─',
        };

        let row_y = h.saturating_sub(1) / 2;
        let focused = painter.is_focused();
        let hovered = painter.is_hovered() && !disabled;
        let pressed = painter.is_active() && !disabled;

        let (bracket_fg, mark_fg, box_bg) = if disabled {
            let muted = rgba_to_color(checkbox_disabled_color());
            (muted, muted, None)
        } else if active {
            let accent_c = scale_alpha(rgba_to_color(accent), alpha);
            let ink = contrasting_ink(accent_c);
            (ink, ink, Some(accent_c))
        } else if hovered || pressed {
            let accent_c = scale_alpha(rgba_to_color(accent), alpha);
            (accent_c, accent_c, None)
        } else {
            let border_c = scale_alpha(rgba_to_color(checkbox_border_color()), alpha);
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

        if w >= 3 {
            painter.put_char(0, row_y, '[', bracket_fg, box_bg, box_attrs);
            painter.put_char(1, row_y, mark_ch, mark_fg, box_bg, box_attrs);
            painter.put_char(2, row_y, ']', bracket_fg, box_bg, box_attrs);
        } else {
            painter.put_char(0, row_y, mark_ch, mark_fg, box_bg, box_attrs);
        }

        let label = row.label();
        if !label.is_empty() && w > 4 {
            let label_fg = if disabled {
                rgba_to_color(checkbox_disabled_color())
            } else {
                let inherited = painter.inherited_text_color();
                if inherited.a > 0 {
                    inherited
                } else if painter.is_dark_color_scheme() {
                    ColorRgba::WHITE
                } else {
                    ColorRgba::BLACK
                }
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
            painter.draw_text(4, row_y, label, label_fg, label_attrs);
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
}
