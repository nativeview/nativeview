//! Opt-in [`LeafMeasureHook`] and [`LeafHitTestHook`] implementations for [`Image`] (`nv.image`).

use nativeview_layout::{
    replaced_intrinsic_size, LeafHitTestHook, LeafMeasureContext, LeafMeasureHook, Size,
};
use nativeview_store::{NodeId, NodeStore};

use crate::table::Image;

/// Intrinsic replaced-element [`LeafMeasureHook`] for [`Image`] (`nv.image`) nodes.
///
/// Reads `Image::intrinsic_width` / `intrinsic_height` hints from the node's word row with zero
/// allocations and applies CSS replaced-element aspect-ratio transfer when one axis is definite.
#[derive(Debug, Default, Clone, Copy)]
pub struct ImageMeasureHook;

impl LeafMeasureHook for ImageMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<Image>(ctx.node)?;
        let w = f32::from(row.intrinsic_width()?);
        let h = f32::from(row.intrinsic_height()?);
        replaced_intrinsic_size(w, h, ctx.known_dimensions, ctx.aspect_ratio)
    }
}

/// [`LeafHitTestHook`] for [`Image`] (`nv.image`) nodes (images paint in `BeforeBorders`, not
/// Step 7 foreground above negative-z-index children).
#[derive(Debug, Default, Clone, Copy)]
pub struct ImageHitTestHook;

impl LeafHitTestHook for ImageHitTestHook {
    #[inline]
    fn has_foreground(&self, _store: &NodeStore, _node: NodeId) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_layout::LaidOutScene;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{AlignItems, Layout, register_core_tables};

    use super::*;

    #[test]
    fn image_measure_hook_sizes_auto_and_preserves_aspect_ratio() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (auto_img, scaled_img) = {
            let mut tx = store.tx();
            let auto_img = tx.create();
            let scaled_img = tx.create();
            tx.set_children(NodeId::ROOT, &[auto_img, scaled_img]);
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(500.0))
                .height(Length::points(500.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Image>(auto_img)
                .intrinsic_width(Some(120))
                .intrinsic_height(Some(80));
            tx.edit::<Layout>(scaled_img).width(Length::points(200.0));
            tx.edit::<Image>(scaled_img)
                .intrinsic_width(Some(400))
                .intrinsic_height(Some(200));
            tx.commit_into(&mut changes);
            (auto_img, scaled_img)
        };
        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport { width: 500.0, height: 500.0, scale_factor: 1.0 });
        scene.register_measure_hook(Image::slot(), Arc::new(ImageMeasureHook));
        scene.commit_frame(&store, &changes);

        let r_auto = scene.layout_of(auto_img).expect("auto rect");
        assert!((r_auto.width - 120.0).abs() < 0.01);
        assert!((r_auto.height - 80.0).abs() < 0.01);
        let r_scaled = scene.layout_of(scaled_img).expect("scaled rect");
        assert!((r_scaled.width - 200.0).abs() < 0.01);
        assert!((r_scaled.height - 100.0).abs() < 0.01);
    }
}
