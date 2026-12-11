//! Terminal (`TuiTableSystem`) leaf for `nativeview-toggle` (`nv.toggle`).
//!
//! Paints standalone [`Toggle`] switches (`(○─)` off / `(─●)` on, plus optional label) onto
//! [`TuiPainter`] and sizes them to exact cell multiples via [`ToggleTuiMeasureHook`]. Defers
//! (`return false`) whenever visual children exist.

#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    str_display_width, CellAttrs, CellMetrics, TuiBackend, TuiPainter, TuiTableRegistry,
    TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction, Layout, Visual};
use nativeview_toggle::Toggle;

const SWITCH_COLS: usize = 4; // `(○─)` / `(─●)`
const DEFAULT_ON_TINT: ColorRgba = ColorRgba::rgb(0, 122, 255);
const DEFAULT_OFF_TRACK: ColorRgba = ColorRgba::rgb(142, 142, 147);

#[inline]
fn rgba_to_color(c: Rgba) -> ColorRgba {
    ColorRgba::from_u32(c.to_word())
}

#[inline]
fn scale_alpha(c: ColorRgba, factor: f32) -> ColorRgba {
    let a = (f32::from(c.a) * factor.clamp(0.0, 1.0)).round() as u8;
    ColorRgba::rgba(c.r, c.g, c.b, a)
}

/// Cell-multiple [`LeafMeasureHook`] for standalone [`Toggle`] (`nv.toggle`) nodes on terminal
/// grids.
#[derive(Debug, Clone, Copy)]
pub struct ToggleTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for ToggleTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl ToggleTuiMeasureHook {
    /// Creates a toggle measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for ToggleTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Toggle>(ctx.node)?;
        let label = row.label();
        let total_cols = if label.is_empty() {
            SWITCH_COLS
        } else {
            SWITCH_COLS + 1 + str_display_width(label, true)
        };
        Some(Size {
            width: (total_cols as f32) * self.metrics.cell_width,
            height: self.metrics.cell_height,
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
        TableSet(Visual::slot().bit() | Interaction::slot().bit() | Layout::slot().bit())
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

        let track_color = if checked {
            let base = row.tint().map(rgba_to_color).unwrap_or(DEFAULT_ON_TINT);
            scale_alpha(base, alpha)
        } else {
            scale_alpha(DEFAULT_OFF_TRACK, alpha)
        };
        let thumb_fg = scale_alpha(ColorRgba::WHITE, alpha);
        let track_bg = if checked { Some(track_color) } else { None };
        let cap_fg = if checked { thumb_fg } else { track_color };

        let mut sw_attrs = if disabled {
            CellAttrs::DIM
        } else if checked {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };
        if focused && !disabled {
            sw_attrs = sw_attrs.union(CellAttrs::BOLD).union(CellAttrs::REVERSE);
        }

        if w >= 4 {
            let (c1, c2) = if checked { ('─', '●') } else { ('○', '─') };
            painter.put_char(0, row_y, '(', cap_fg, track_bg, sw_attrs);
            painter.put_char(1, row_y, c1, if checked { cap_fg } else { thumb_fg }, track_bg, sw_attrs);
            painter.put_char(2, row_y, c2, if checked { thumb_fg } else { cap_fg }, track_bg, sw_attrs);
            painter.put_char(3, row_y, ')', cap_fg, track_bg, sw_attrs);
        } else {
            let ch = if checked { '●' } else { '○' };
            painter.put_char(0, row_y, ch, thumb_fg, track_bg, sw_attrs);
        }

        let label = row.label();
        if !label.is_empty() && w > 5 {
            let label_fg = if disabled {
                scale_alpha(DEFAULT_OFF_TRACK, alpha)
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
            } else if focused {
                CellAttrs::BOLD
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
    let metrics = backend.metrics();
    backend.register_table_system(ToggleTuiSystem);
    backend.register_measure_hook(Toggle::slot(), Arc::new(ToggleTuiMeasureHook::new(metrics)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeStore};
    use nativeview_tables::tables::{FlexDirection, TextContent};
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
    }
}
