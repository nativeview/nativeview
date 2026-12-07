//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`Button`] (`nv.button`) nodes.

use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size};

use crate::policy::{button_font_size, button_height, button_padding_x, button_padding_y};
use crate::Button;

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`Button`] (`nv.button`) nodes.
///
/// Measures the button's `label` (or `"..."` while `loading`) using the layout engine's
/// [`nativeview_layout::TextMeasurer`] plus the horizontal/vertical padding and minimum height
/// from [`crate::policy::BUTTON_POLICY`]. Defers (`None`) when the node owns children so
/// container layout governs composite buttons.
#[derive(Debug, Default, Clone, Copy)]
pub struct ButtonMeasureHook;

impl LeafMeasureHook for ButtonMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if !ctx.store.children(ctx.node).is_empty() {
            return None;
        }
        let row = ctx.store.try_row::<Button>(ctx.node)?;
        let size = row.size();
        let min_h = button_height(size);
        let pad_x = button_padding_x(size);
        let pad_y = button_padding_y(size);

        let font_size = if ctx.resolved_text.font_size.is_finite() && ctx.resolved_text.font_size > 0.0
        {
            ctx.resolved_text.font_size
        } else {
            button_font_size(size)
        };
        let font_weight = if ctx.resolved_text.font_weight > 0 {
            ctx.resolved_text.font_weight
        } else {
            600
        };

        let text = if row.loading() { "..." } else { row.label() };
        let (text_w, text_h) = if text.is_empty() {
            (0.0, font_size * 1.2)
        } else {
            let mut style = ctx.resolved_text.in_store(ctx.store);
            style.font_size = font_size;
            style.font_weight = font_weight;
            let max_w = ctx
                .known_dimensions
                .width
                .map(|w| (w - pad_x * 2.0).max(0.0));
            ctx.text_measurer.measure(text, &style, max_w)
        };

        let intrinsic_w = (text_w + pad_x * 2.0).max(min_h);
        let intrinsic_h = (text_h + pad_y * 2.0).max(min_h);

        let width = ctx
            .known_dimensions
            .width
            .filter(|v| v.is_finite())
            .unwrap_or(intrinsic_w)
            .max(0.0);
        let height = ctx
            .known_dimensions
            .height
            .filter(|v| v.is_finite())
            .unwrap_or(intrinsic_h)
            .max(0.0);
        Some(Size { width, height })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_layout::LaidOutScene;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{register_core_tables, AlignItems, Layout};

    use super::*;
    use crate::ButtonSize;

    #[test]
    fn button_measure_hook_computes_intrinsic_size_and_relayouts_on_label_or_size_change() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(300.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Button>(n).label("Save").size(ButtonSize::Md);
            tx.commit_into(&mut changes);
            n
        };

        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        });
        scene.register_measure_hook(Button::slot(), Arc::new(ButtonMeasureHook));
        scene.commit_frame(&store, &changes);

        let r1 = scene.layout_of(node).expect("button rect");
        assert!(r1.width >= button_height(ButtonSize::Md), "r1={r1:?}");
        assert!((r1.height - button_height(ButtonSize::Md)).abs() < 0.01, "r1={r1:?}");

        // Growing the label and switching to Lg triggers incremental relayout via #[effect(measure)].
        {
            let mut tx = store.tx();
            tx.edit::<Button>(node)
                .label("Save all pending changes")
                .size(ButtonSize::Lg);
            tx.commit_into(&mut changes);
        }
        let outcome = scene.commit_frame(&store, &changes);
        assert!(outcome.layout_ran, "label/size change must mark layout dirty");
        let r2 = scene.layout_of(node).expect("updated button rect");
        assert!(r2.width > r1.width, "longer label must widen button: r1={r1:?} r2={r2:?}");
        assert!(r2.height >= button_height(ButtonSize::Lg), "r2={r2:?}");
    }
}
