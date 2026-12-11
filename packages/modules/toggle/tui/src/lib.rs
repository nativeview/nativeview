//! Terminal (`TuiTableSystem`) leaf for `nativeview-toggle` (`nv.toggle`).
//!
//! Paints standalone [`Toggle`] switches (`(○─)` off / `(─●)` on, plus optional label) onto
//! [`TuiPainter`] and sizes them to exact cell multiples via [`ToggleTuiMeasureHook`]. Defers
//! (`return false`) whenever visual children exist.

#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    contrasting_ink, default_control_watched_slots, measure_single_line_cols, rgba_to_color,
    scale_alpha, CellAttrs, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction, Visual};
use nativeview_toggle::Toggle;

const SWITCH_COLS: usize = 4; // `(○─)` / `(─●)`
const DEFAULT_ON_TINT: ColorRgba = ColorRgba::rgb(0, 122, 255);
const DEFAULT_OFF_TRACK_LIGHT: ColorRgba = ColorRgba::rgb(71, 85, 105);
const DEFAULT_OFF_TRACK_DARK: ColorRgba = ColorRgba::rgb(148, 163, 184);
const DEFAULT_OFF_THUMB_LIGHT: ColorRgba = ColorRgba::rgb(30, 41, 59);
const DEFAULT_OFF_THUMB_DARK: ColorRgba = ColorRgba::rgb(226, 232, 240);

/// Cell-multiple [`LeafMeasureHook`] for standalone [`Toggle`] (`nv.toggle`) nodes on terminal
/// grids, dynamically reading [`CellMetrics`](nativeview_backend_tui::CellMetrics) and DEC mode
/// 2027 widths from `ctx.text_measurer`.
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleTuiMeasureHook;

impl ToggleTuiMeasureHook {
    /// Creates a toggle measure hook.
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

impl LeafMeasureHook for ToggleTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Toggle>(ctx.node)?;
        let label = row.label();
        let (label_cols, metrics) = measure_single_line_cols(ctx.text_measurer, label);
        let total_cols = if label.is_empty() {
            SWITCH_COLS
        } else {
            SWITCH_COLS + 1 + label_cols
        };
        Some(Size {
            width: (total_cols as f32) * metrics.cell_width,
            height: metrics.cell_height,
        })
    }
}

/// [`TuiTableSystem`] plugin painting standalone [`Toggle`] (`nv.toggle`) nodes on a terminal
/// cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleTuiSystem;

impl CompositorTableSystem for ToggleTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Toggle::slot()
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

impl TuiTableSystem for ToggleTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Toggle>(node) else {
            return false;
        };
        let (w, h) = (painter.width(), painter.height());
        if w == 0 || h == 0 {
            return false;
        }

        let vis = store.try_row::<Visual>(node);
        let checked = row.checked();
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

        let row_y = h.saturating_sub(1) / 2;
        let focused = painter.is_focused();
        let hovered = painter.is_hovered() && !disabled;
        let active = painter.is_active() && !disabled;
        let is_dark = painter.is_dark_color_scheme();

        let off_track = if is_dark {
            DEFAULT_OFF_TRACK_DARK
        } else {
            DEFAULT_OFF_TRACK_LIGHT
        };
        let off_thumb = if is_dark {
            DEFAULT_OFF_THUMB_DARK
        } else {
            DEFAULT_OFF_THUMB_LIGHT
        };
        let (track_bg, cap_fg, thumb_fg) = if checked {
            let base = row.tint().map(rgba_to_color).unwrap_or(DEFAULT_ON_TINT);
            let bg = scale_alpha(base, alpha);
            let ink = contrasting_ink(bg);
            (Some(bg), ink, ink)
        } else {
            let fg_track = if hovered || active {
                row.tint().map(rgba_to_color).unwrap_or(DEFAULT_ON_TINT)
            } else {
                off_track
            };
            (None, fg_track, off_thumb)
        };

        let mut sw_attrs = if disabled {
            CellAttrs::DIM
        } else if checked {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };
        if active {
            sw_attrs = sw_attrs
                .union(CellAttrs::BOLD)
                .union(CellAttrs::REVERSE)
                .union(CellAttrs::UNDERLINE);
        } else if focused && !disabled {
            sw_attrs = sw_attrs.union(CellAttrs::BOLD).union(CellAttrs::REVERSE);
        } else if hovered {
            sw_attrs = sw_attrs.union(CellAttrs::UNDERLINE);
        }

        if w >= 4 {
            let (c1, c2) = if checked { ('─', '●') } else { ('○', '─') };
            painter.put_char(0, row_y, '(', cap_fg, track_bg, sw_attrs);
            painter.put_char(
                1,
                row_y,
                c1,
                if checked { cap_fg } else { thumb_fg },
                track_bg,
                sw_attrs,
            );
            painter.put_char(
                2,
                row_y,
                c2,
                if checked { thumb_fg } else { cap_fg },
                track_bg,
                sw_attrs,
            );
            painter.put_char(3, row_y, ')', cap_fg, track_bg, sw_attrs);
        } else {
            let ch = if checked { '●' } else { '○' };
            painter.put_char(0, row_y, ch, thumb_fg, track_bg, sw_attrs);
        }

        let label = row.label();
        if !label.is_empty() && w > 5 {
            let label_fg = if disabled {
                off_track
            } else {
                let inherited = painter.inherited_text_color();
                if inherited.a > 0 {
                    inherited
                } else if is_dark {
                    ColorRgba::WHITE
                } else {
                    ColorRgba::BLACK
                }
            };
            let label_attrs = if disabled {
                CellAttrs::DIM
            } else if active {
                CellAttrs::BOLD.union(CellAttrs::UNDERLINE)
            } else if focused {
                CellAttrs::BOLD
            } else if hovered {
                CellAttrs::UNDERLINE
            } else {
                CellAttrs::NONE
            };
            painter.draw_text(5, row_y, label, label_fg, label_attrs);
        }

        true
    }
}

/// Registers [`ToggleTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(ToggleTuiSystem);
}

/// Registers both [`ToggleTuiSystem`] and [`ToggleTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(ToggleTuiSystem);
    backend.register_measure_hook(Toggle::slot(), Arc::new(ToggleTuiMeasureHook::new()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_tui::contrast_ratio;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeStore};
    use nativeview_tables::tables::{FlexDirection, Layout, TextContent};
    use nativeview_toggle::ToggleValue;

    #[test]
    fn paints_off_on_labels_and_defers_on_visual_children() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(32.0 * 8.0))
                .height(Length::points(6.0 * 16.0));

            let off = tx.create();
            ToggleValue {
                checked: false,
                disabled: false,
                label: "Notifications".into(),
                tint: None,
            }
            .write(&mut tx, off);

            let on = tx.create();
            ToggleValue {
                checked: true,
                disabled: false,
                label: "Dark Mode".into(),
                tint: None,
            }
            .write(&mut tx, on);

            let with_child = tx.create();
            ToggleValue {
                checked: true,
                disabled: false,
                label: "Suppressed".into(),
                tint: None,
            }
            .write(&mut tx, with_child);
            let mut child = tx.spawn();
            child.edit::<TextContent>().text("CustomSwitch");
            let cid = child.id();
            tx.set_children(with_child, &[cid]);

            tx.set_children(NodeId::ROOT, &[off, on, with_child]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(32, 6);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");

        let snap = backend.snapshot_text();
        assert!(snap.contains("(○─) Notifications"), "expected OFF toggle:\n{snap}");
        assert!(snap.contains("(─●) Dark Mode"), "expected ON toggle:\n{snap}");
        assert!(snap.contains("CustomSwitch"), "visual child must render:\n{snap}");
        assert!(!snap.contains("Suppressed"), "toggle with visual child defers:\n{snap}");

        // Light-mode OFF toggle (`○` at col 1, row 0) must maintain >= 3.0:1 contrast over WHITE.
        let mut light_backend = TuiBackend::new(32, 6);
        light_backend.set_default_bg(ColorRgba::WHITE);
        register_on(&mut light_backend);
        light_backend.commit(&store, &changes).expect("light commit");
        let thumb_cell = light_backend.grid().get(1, 0).expect("off thumb cell");
        assert_eq!(light_backend.grid().glyph_str(1, 0), "○");
        let fg = thumb_cell
            .fg
            .to_rgb()
            .map(|(r, g, b)| ColorRgba::rgb(r, g, b))
            .expect("thumb fg");
        let ratio = contrast_ratio(fg, ColorRgba::WHITE);
        assert!(
            ratio >= 4.5,
            "light-mode OFF toggle thumb '○' must contrast against white bg, got {ratio:.2}"
        );
    }
}
