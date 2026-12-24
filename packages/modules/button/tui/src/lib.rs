//! Terminal (`TuiTableSystem`) leaf for `nativeview-button` (`nv.button`).
//!
//! Paints standalone [`Button`] nodes onto [`TuiPainter`] using the shared color policy from
//! [`nativeview_button::policy`] and sizes them to exact cell multiples via
//! [`ButtonTuiMeasureHook`]. Defers (`return false`) whenever visual children exist so composed
//! `nativeview-ui::Button` trees render their own children.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_button_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_backend_tui::{
    default_control_watched_slots, measure_single_line_cols, rgba_to_color, apply_opacity,
    BorderGlyphs, CellAttrs, CellRect, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_button::policy::{
    button_variant_border, button_variant_fg, button_variant_fill,
};
use nativeview_button::{Button, ButtonSize, ButtonVariant};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction, Typography, Visual};

const _: () = {
    assert!(ButtonSize::Sm as usize == 0);
    assert!(ButtonSize::Md as usize == 1);
    assert!(ButtonSize::Lg as usize == 2);
};

/// Total columns per horizontal side: 1 column for frame/bracket edge plus inner padding
/// (`Sm` = frame only, `Md` = frame + 1 space, `Lg` = frame + 2 spaces).
#[inline]
const fn side_cols(size: ButtonSize) -> usize {
    size as usize + 1
}

/// Cell-multiple [`LeafMeasureHook`] for standalone [`Button`] (`nv.button`) nodes on terminal
/// grids, dynamically reading [`CellMetrics`](nativeview_backend_tui::CellMetrics) and DEC mode
/// 2027 widths from `ctx.text_measurer`.
#[derive(Debug, Default, Clone, Copy)]
pub struct ButtonTuiMeasureHook;

impl ButtonTuiMeasureHook {
    /// Creates a button measure hook.
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

impl LeafMeasureHook for ButtonTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Button>(ctx.node)?;
        // The label alone decides the width: the busy ellipsis paints in its place.
        let (label_cols, metrics) = measure_single_line_cols(ctx.text_measurer, row.label());
        let side = side_cols(row.size());
        let total_cols = (label_cols + side * 2).max(4);
        Some(Size {
            width: (total_cols as f32) * metrics.cell_width,
            height: metrics.cell_height,
        })
    }
}

/// [`TuiTableSystem`] plugin painting standalone [`Button`] (`nv.button`) nodes on a terminal
/// cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct ButtonTuiSystem;

impl CompositorTableSystem for ButtonTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Button::slot()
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

impl TuiTableSystem for ButtonTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Button>(node) else {
            return false;
        };
        let (w, h) = (painter.width(), painter.height());
        if w == 0 || h == 0 {
            return false;
        }

        let variant = row.variant();
        let tint = row.tint();
        let vis = store.try_row::<Visual>(node);
        let typo = store.try_row::<Typography>(node);
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || row.loading() || core_disabled;

        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);
        let disabled_alpha = if disabled && !has_explicit_opacity {
            0.5
        } else {
            1.0
        };

        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = vis
            .as_ref()
            .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);

        let is_dark = painter.is_dark_color_scheme();
        let full_rect = CellRect::new(0, 0, w, h);
        let content = painter.content_rect(store, node);
        let paint_rect = if has_explicit_border { content } else { full_rect };

        if !has_explicit_bg {
            let default_fill = match (variant, tint) {
                (ButtonVariant::Primary, Some(t)) => t,
                _ => button_variant_fill(variant, is_dark),
            };
            let fill_eff = apply_opacity(rgba_to_color(default_fill), disabled_alpha);
            if fill_eff.a > 0 {
                painter.fill_rect(paint_rect, fill_eff);
            }
        }

        let focused = painter.is_focused();
        let hovered = painter.is_hovered() && !disabled;
        let active = painter.is_active() && !disabled;
        if !has_explicit_border {
            let default_border = match (variant, tint) {
                (ButtonVariant::Outline | ButtonVariant::Secondary, Some(t)) => t,
                _ => button_variant_border(variant, is_dark),
            };
            let border_eff = apply_opacity(rgba_to_color(default_border), disabled_alpha);
            if focused {
                let focus_color = if border_eff.a > 0 {
                    border_eff
                } else {
                    rgba_to_color(button_variant_fg(variant, is_dark))
                };
                painter.stroke_focus_ring(full_rect, focus_color);
            } else if border_eff.a > 0 {
                let radius = vis.as_ref().map_or(0.0, |v| v.border_radius());
                let glyphs = if active {
                    BorderGlyphs::HEAVY
                } else if radius > 0.5 {
                    BorderGlyphs::ROUNDED
                } else {
                    BorderGlyphs::SHARP
                };
                let b_attrs = if hovered || active {
                    CellAttrs::BOLD
                } else {
                    CellAttrs::NONE
                };
                painter.stroke_border(full_rect, glyphs, border_eff, b_attrs);
            } else if matches!(variant, ButtonVariant::Primary | ButtonVariant::Destructive) && w >= 3
            {
                let fg_edge = apply_opacity(
                    rgba_to_color(button_variant_fg(variant, is_dark)),
                    disabled_alpha,
                );
                let row_y = h.saturating_sub(1) / 2;
                let edge_attrs = if active {
                    CellAttrs::BOLD.union(CellAttrs::REVERSE)
                } else if hovered {
                    CellAttrs::BOLD
                } else {
                    CellAttrs::NONE
                };
                painter.put_char(0, row_y, '[', fg_edge, None, edge_attrs);
                painter.put_char(w - 1, row_y, ']', fg_edge, None, edge_attrs);
            }
        } else if focused {
            let focus_color = rgba_to_color(button_variant_fg(variant, is_dark));
            painter.stroke_focus_ring(full_rect, focus_color);
        }

        let default_fg = match (variant, tint) {
            (ButtonVariant::Ghost | ButtonVariant::Outline, Some(t)) => t,
            _ => button_variant_fg(variant, is_dark),
        };
        let fg = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| t.color())
            .unwrap_or(default_fg);
        let fg_eff = apply_opacity(rgba_to_color(fg), disabled_alpha);

        let mut attrs = CellAttrs::BOLD;
        if disabled {
            attrs = CellAttrs::DIM;
        } else if active {
            attrs = attrs.union(CellAttrs::REVERSE).union(CellAttrs::UNDERLINE);
        } else if focused {
            attrs = attrs.union(CellAttrs::REVERSE);
        } else if hovered {
            attrs = attrs.union(CellAttrs::UNDERLINE);
        }

        let text = if row.loading() { "…" } else { row.label() };
        if !text.is_empty() && fg_eff.a > 0 {
            let inner = if has_explicit_border {
                content
            } else {
                let inset_x = u16::from(w >= 3);
                let inset_y = u16::from(h >= 3);
                let x0 = content.x.max(inset_x);
                let y0 = content.y.max(inset_y);
                let x1 = content.right().min(w.saturating_sub(inset_x));
                let y1 = content.bottom().min(h.saturating_sub(inset_y));
                CellRect::new(x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
            };
            painter.draw_text_centered(inner, text, fg_eff, attrs);
        }

        true
    }
}

/// Registers [`ButtonTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(ButtonTuiSystem);
}

/// Registers both [`ButtonTuiSystem`] and [`ButtonTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(ButtonTuiSystem);
    backend.register_measure_hook(Button::slot(), Arc::new(ButtonTuiMeasureHook::new()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::FocusMove;
    use nativeview_button::ButtonValue;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeStore};
    use nativeview_tables::tables::{FlexDirection, Layout, TextContent};

    #[test]
    fn loading_keeps_the_width_of_the_label() {
        for (label, size) in [("Save changes", ButtonSize::Md), ("i", ButtonSize::Sm), ("", ButtonSize::Sm)] {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).align_items(nativeview_tables::tables::AlignItems::FlexStart);
            let button = tx.create();
            tx.edit::<Button>(button).label(label).size(size);
            tx.set_children(NodeId::ROOT, &[button]);
            tx.commit_into(&mut changes);
            let mut backend = TuiBackend::new(40, 4);
            register_on(&mut backend);
            backend.commit(&store, &changes).expect("commit");
            let idle = backend.layout_of(button);
            assert!(idle.is_some());

            let mut tx = store.tx();
            tx.edit::<Button>(button).loading(true);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("commit");
            assert_eq!(backend.layout_of(button), idle, "{label:?}");
            assert!(backend.snapshot_text().contains("…"), "{label:?}: {}", backend.snapshot_text());
        }
    }

    #[test]
    fn paints_variants_loading_focus_and_defers_on_visual_children() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let primary;
        let secondary;
        let loading;
        let with_child;
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .align_items(nativeview_tables::tables::AlignItems::FlexStart)
                .width(Length::points(40.0 * 8.0))
                .height(Length::points(8.0 * 16.0));

            let mut b1 = tx.spawn();
            b1.edit::<Interaction>().focusable(true).tab_index(Some(0));
            primary = b1.id();
            ButtonValue {
                label: "Save".into(),
                variant: ButtonVariant::Primary,
                size: ButtonSize::Md,
                ..ButtonValue::default()
            }
            .write(&mut tx, primary);

            let b2 = tx.spawn();
            secondary = b2.id();
            ButtonValue {
                label: "Cancel".into(),
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                ..ButtonValue::default()
            }
            .write(&mut tx, secondary);

            let b3 = tx.spawn();
            loading = b3.id();
            ButtonValue {
                label: "Hidden".into(),
                variant: ButtonVariant::Primary,
                size: ButtonSize::Sm,
                loading: true,
                ..ButtonValue::default()
            }
            .write(&mut tx, loading);

            let b4 = tx.spawn();
            with_child = b4.id();
            ButtonValue {
                label: "Suppressed".into(),
                variant: ButtonVariant::Outline,
                size: ButtonSize::Md,
                ..ButtonValue::default()
            }
            .write(&mut tx, with_child);

            let mut child = tx.spawn();
            child.edit::<TextContent>().text("CustomChild");
            let child_id = child.id();
            tx.set_children(with_child, &[child_id]);

            tx.set_children(NodeId::ROOT, &[primary, secondary, loading, with_child]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(40, 8);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");

        let snap = backend.snapshot_text();
        assert!(snap.contains("[ Save ]"), "expected bracketed primary button:\n{snap}");
        assert!(snap.contains("│Cancel│"), "expected bordered secondary button:\n{snap}");
        assert!(snap.contains("…"), "expected loading ellipsis:\n{snap}");
        assert!(!snap.contains("Hidden"), "loading button hides label:\n{snap}");
        assert!(snap.contains("CustomChild"), "visual child must render:\n{snap}");
        assert!(!snap.contains("Suppressed"), "button with visual child defers:\n{snap}");

        // Tab focus applies focus ring and reverse highlight.
        assert_eq!(backend.traverse_focus(&store, FocusMove::Next), Some(primary));
        let focused_snap = backend.snapshot_text();
        assert!(focused_snap.contains("┃ Save ┃"), "expected heavy focus ring:\n{focused_snap}");

        // Hover and active states via real pointer resolution produce distinct visual feedback.
        backend.set_focus(&store, None, nativeview_tables::FocusModality::Programmatic);
        let (px, py) = backend.metrics().cell_center_points(2, 0);
        let mut raw = nativeview_abi::EventBatchBuf::new();
        let mut out = nativeview_abi::EventBatchBuf::new();
        raw.push_pointer_raw(nativeview_abi::RawPointerInput {
            surface: nativeview_abi::SurfaceId::ROOT,
            timestamp: nativeview_abi::TimestampUs(10),
            event: nativeview_abi::InteractionEvent::PointerMove,
            x: px,
            y: py,
            pointer_id: 1,
            pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE,
            buttons: 0,
            flags: nativeview_abi::EventFlags::EMPTY,
        });
        let raw_ev = raw.as_validated().iter().next().expect("move ev");
        let _ = backend.scene_mut().resolve_pointer(&store, &raw_ev, &mut out);
        backend.paint_with_store(&store);
        let hover_cell = backend.grid().get(2, 0).expect("label cell");
        assert!(hover_cell.attrs.contains(CellAttrs::UNDERLINE));
        assert!(!hover_cell.attrs.contains(CellAttrs::REVERSE));

        raw.clear();
        raw.push_pointer_raw(nativeview_abi::RawPointerInput {
            surface: nativeview_abi::SurfaceId::ROOT,
            timestamp: nativeview_abi::TimestampUs(20),
            event: nativeview_abi::InteractionEvent::PointerDown,
            x: px,
            y: py,
            pointer_id: 1,
            pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE,
            buttons: 1,
            flags: nativeview_abi::EventFlags::EMPTY,
        });
        let down_ev = raw.as_validated().iter().next().expect("down ev");
        let _ = backend.scene_mut().resolve_pointer(&store, &down_ev, &mut out);
        backend.paint_with_store(&store);
        let active_cell = backend.grid().get(2, 0).expect("label cell");
        assert!(active_cell.attrs.contains(CellAttrs::REVERSE));
        assert!(active_cell.attrs.contains(CellAttrs::UNDERLINE));
    }
}
