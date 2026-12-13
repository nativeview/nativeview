//! Opt-in [`LeafMeasureHook`] and [`LeafHitTestHook`] implementations for [`Svg`] (`nv.svg`).

use nativeview_layout::{
    replaced_intrinsic_size, LeafHitTestHook, LeafMeasureContext, LeafMeasureHook, Size,
};
use nativeview_store::{NodeId, NodeStore};

use crate::{Svg, SvgPicture};

/// Intrinsic replaced-element [`LeafMeasureHook`] for [`Svg`] (`nv.svg`) nodes.
///
/// Reads the zero-copy [`SvgPicture`] `viewBox` dimensions (`vw`, `vh`) from `NodeStore` with
/// zero allocations and applies CSS replaced-element aspect-ratio transfer.
#[derive(Debug, Default, Clone, Copy)]
pub struct SvgMeasureHook;

impl LeafMeasureHook for SvgMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<Svg>(ctx.node)?;
        let pic = ctx.store.resource::<SvgPicture>(row.picture())?;
        let (_, _, vw, vh) = pic.view_box();
        replaced_intrinsic_size(vw, vh, ctx.known_dimensions, ctx.aspect_ratio)
    }
}

/// [`LeafHitTestHook`] for [`Svg`] (`nv.svg`) nodes, reporting Step 7 foreground coverage when
/// the node holds a drawable [`SvgPicture`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SvgHitTestHook;

impl LeafHitTestHook for SvgHitTestHook {
    #[inline]
    fn has_foreground(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<Svg>(node)
            .and_then(|row| store.resource::<SvgPicture>(row.picture()))
            .is_some_and(|pic| {
                let (_, _, vw, vh) = pic.view_box();
                vw.is_finite() && vh.is_finite() && vw > 0.0 && vh > 0.0
            })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_layout::LaidOutScene;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{AlignItems, Layout, register_core_tables};

    use super::*;
    use crate::{FillRule, Paint, StrokeCap, StrokeJoin, VectorPathCmd, VectorShape};

    #[test]
    fn svg_measure_and_hit_hooks_use_viewbox() {
        register_core_tables();
        let pic = SvgPicture::new(
            (0.0, 0.0, 48.0, 24.0),
            vec![VectorShape {
                path: vec![
                    VectorPathCmd::MoveTo(0.0, 0.0),
                    VectorPathCmd::LineTo(48.0, 24.0),
                    VectorPathCmd::Close,
                ]
                .into(),
                fill: Some(Paint::CurrentColor { alpha: 255 }),
                stroke: None,
                stroke_width: 0.0,
                stroke_cap: StrokeCap::Round,
                stroke_join: StrokeJoin::Round,
                fill_rule: FillRule::NonZero,
                fill_gradient: None,
                stroke_gradient: None,
                stroke_dash: None,
            }],
        );
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(300.0))
                .height(Length::points(300.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Svg>(n).picture(Some(&pic));
            tx.commit_into(&mut changes);
            n
        };
        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 });
        scene.register_measure_hook(Svg::slot(), Arc::new(SvgMeasureHook));
        scene.register_hit_test_hook(Svg::slot(), Arc::new(SvgHitTestHook));
        scene.commit_frame(&store, &changes);

        let rect = scene.layout_of(node).expect("svg rect");
        assert!((rect.width - 48.0).abs() < 0.01);
        assert!((rect.height - 24.0).abs() < 0.01);
        assert!(scene.has_leaf_foreground(&store, node));

        // P0-3: swapping `Svg::picture` alone (`#[effect(measure)]`) must trigger incremental
        // relayout without touching `Layout`.
        let pic2 = SvgPicture::new(
            (0.0, 0.0, 120.0, 30.0),
            vec![VectorShape {
                path: vec![
                    VectorPathCmd::MoveTo(0.0, 0.0),
                    VectorPathCmd::LineTo(120.0, 30.0),
                    VectorPathCmd::Close,
                ]
                .into(),
                fill: Some(Paint::CurrentColor { alpha: 255 }),
                stroke: None,
                stroke_width: 0.0,
                stroke_cap: StrokeCap::Round,
                stroke_join: StrokeJoin::Round,
                fill_rule: FillRule::NonZero,
                fill_gradient: None,
                stroke_gradient: None,
                stroke_dash: None,
            }],
        );
        {
            let mut tx = store.tx();
            tx.edit::<Svg>(node).picture(Some(&pic2));
            tx.commit_into(&mut changes);
        }
        let outcome = scene.commit_frame(&store, &changes);
        assert!(outcome.layout_ran, "Svg::picture swap must mark layout dirty");
        let rect2 = scene.layout_of(node).expect("updated svg rect");
        assert!((rect2.width - 120.0).abs() < 0.01, "rect2={rect2:?}");
        assert!((rect2.height - 30.0).abs() < 0.01, "rect2={rect2:?}");
    }
}
