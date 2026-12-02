//! Skia adapter for `nve-toggle` (`SkiaTableSystem`).
//!
//! Paints a clean rounded capsule track + circular thumb when a [`Toggle`] node has no fallback
//! visual children, and defers immediately (`return false`) when children exist so `nve-ui::Switch`
//! renders its own track/thumb children seamlessly.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_backend_skia::{PluginCanvas, SkiaTableSystem};
use nve_store::{NodeId, NodeStore, NveTable, Rgba, TableSlot};
use nve_tables::tables::{Display, InputKind, Layout, TextInput};
use nve_toggle::Toggle;
use skia_safe::{Color, Paint, PaintStyle, RRect, Rect};

#[inline]
fn is_non_visual_child(store: &NodeStore, child: NodeId) -> bool {
    store
        .try_row::<TextInput>(child)
        .is_some_and(|ti| ti.input_kind() == InputKind::Hidden)
        || store
            .try_row::<Layout>(child)
            .is_some_and(|l| l.display() == Display::None)
}

/// `SkiaTableSystem` plugin painting standalone [`Toggle`] (`nve.toggle`) nodes natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleSkiaSystem;

impl SkiaTableSystem for ToggleSkiaSystem {
    fn slot(&self) -> TableSlot {
        Toggle::slot()
    }

    fn composites_src_over(&self) -> bool {
        true
    }

    fn invalidates_on_children(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        // Defer to visual fallback children (e.g. `nve-ui::Switch` track/thumb), but ignore
        // non-visual form/hidden children (`HiddenInput` or `display: none`).
        if store
            .children(node)
            .iter()
            .any(|&child| !is_non_visual_child(store, child))
        {
            return false;
        }
        let Some(row) = store.try_row::<Toggle>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let track_h = h.min(w / 1.5);
        let track_w = (track_h * 1.8).min(w);
        if track_h <= 0.0 || track_w <= 0.0 {
            return false;
        }
        let ox = (w - track_w) * 0.5;
        let oy = (h - track_h) * 0.5;
        let radius = track_h * 0.5;

        let checked = row.checked();
        let disabled = row.disabled();
        let track_rgba = if checked {
            let base = row.tint().unwrap_or_else(|| Rgba::rgb(0, 122, 255));
            let alpha = if disabled { base.a() / 2 } else { base.a() };
            Rgba::new(base.r(), base.g(), base.b(), alpha)
        } else {
            Rgba::new(142, 142, 147, if disabled { 48 } else { 96 })
        };

        let canvas = target.canvas();
        let mut paint = Paint::default();
        paint
            .set_anti_alias(true)
            .set_style(PaintStyle::Fill)
            .set_color(Color::from_argb(
                track_rgba.a(),
                track_rgba.r(),
                track_rgba.g(),
                track_rgba.b(),
            ));
        let track_rrect = RRect::new_rect_xy(Rect::from_xywh(ox, oy, track_w, track_h), radius, radius);
        canvas.draw_rrect(track_rrect, &paint);

        let inset = (track_h * 0.1).clamp(1.5, 3.0).min(track_h * 0.4);
        let thumb_r = (track_h * 0.5 - inset).max(1.0);
        let thumb_cx = if checked {
            ox + track_w - inset - thumb_r
        } else {
            ox + inset + thumb_r
        };
        let thumb_cy = oy + track_h * 0.5;
        let thumb_alpha = if disabled { 180 } else { 255 };
        paint.set_color(Color::from_argb(thumb_alpha, 255, 255, 255));
        canvas.draw_circle((thumb_cx, thumb_cy), thumb_r, &paint);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
    use nve_store::ChangeSet;

    nve_test_support::install_counting_allocator!();

    #[test]
    fn toggle_skia_paints_leaf_and_defers_when_fallback_children_exist() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let on_leaf = tx.create();
        let off_leaf = tx.create();
        let with_children = tx.create();
        let child = tx.create();

        tx.edit::<Toggle>(on_leaf)
            .checked(true)
            .tint(Some(Rgba::rgb(0, 200, 0)));
        tx.edit::<Toggle>(off_leaf).checked(false);
        tx.edit::<Toggle>(with_children).checked(true);
        tx.set_children(with_children, &[child]);
        tx.set_children(NodeId::ROOT, &[on_leaf, off_leaf, with_children]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut surf = CpuSkiaSurface::new_with_scale(44, 24, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);

        // Node with children defers cleanly (returns false, 0 allocs).
        let (drew_parent, parent_allocs) =
            nve_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, with_children, &target));
        assert!(!drew_parent, "must defer to fallback visual children");
        assert_eq!(parent_allocs, 0);

        // Checked leaf paints green track on left and white thumb on right with 0 allocs.
        let (drew_on, on_allocs) =
            nve_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, on_leaf, &target));
        assert!(drew_on);
        assert_eq!(on_allocs, 0, "toggle Skia paint must be 0-alloc");
        let mut buf = PixelBuffer::new(44, 24);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let left_track = buf.get_rgb(10, 12).expect("left track");
        let right_thumb = buf.get_rgb(32, 12).expect("right thumb");
        assert!(left_track.1 > 180 && left_track.0 < 20, "checked track green: {left_track:?}");
        assert!(
            right_thumb.0 > 240 && right_thumb.1 > 240 && right_thumb.2 > 240,
            "checked thumb white on right: {right_thumb:?}"
        );

        // Unchecked leaf paints white thumb on left.
        surf.canvas().clear(Color::BLACK);
        let target_off = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);
        assert!(ToggleSkiaSystem.paint(&store, off_leaf, &target_off));
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let left_thumb = buf.get_rgb(12, 12).expect("left thumb");
        assert!(
            left_thumb.0 > 240 && left_thumb.1 > 240 && left_thumb.2 > 240,
            "unchecked thumb white on left: {left_thumb:?}"
        );
    }

    #[test]
    fn toggle_skia_paints_when_only_hidden_input_or_display_none_children_exist() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let with_hidden_input = tx.create();
        let hidden_input = tx.create();
        let display_none_child = tx.create();

        tx.edit::<Toggle>(with_hidden_input)
            .checked(true)
            .tint(Some(Rgba::rgb(0, 200, 0)));
        tx.edit::<TextInput>(hidden_input)
            .input_kind(InputKind::Hidden)
            .value("on");
        tx.edit::<Layout>(display_none_child).display(Display::None);
        tx.set_children(with_hidden_input, &[hidden_input, display_none_child]);
        tx.set_children(NodeId::ROOT, &[with_hidden_input]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        assert!(ToggleSkiaSystem.invalidates_on_children());

        let mut surf = CpuSkiaSurface::new_with_scale(44, 24, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);
        let (drew, allocs) =
            nve_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, with_hidden_input, &target));
        assert!(drew, "standalone Toggle with HiddenInput/display:none children must still paint");
        assert_eq!(allocs, 0);

        let mut buf = PixelBuffer::new(44, 24);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let left_track = buf.get_rgb(10, 12).expect("left track");
        let right_thumb = buf.get_rgb(32, 12).expect("right thumb");
        assert!(left_track.1 > 180 && left_track.0 < 20, "checked track green: {left_track:?}");
        assert!(
            right_thumb.0 > 240 && right_thumb.1 > 240 && right_thumb.2 > 240,
            "checked thumb white on right: {right_thumb:?}"
        );
    }
}
