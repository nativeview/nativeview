//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`Progress`] (`nv.progress`) nodes.

use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_store::Length;
use nativeview_tables::tables::{Layout, Visual, has_visual_children};

use crate::Progress;

/// Default intrinsic width of a standalone linear progress bar in logical points.
pub const PROGRESS_DEFAULT_WIDTH: f32 = 120.0;
/// Default intrinsic height of a standalone linear progress bar in logical points.
pub const PROGRESS_DEFAULT_HEIGHT: f32 = 8.0;

#[inline]
fn clamp_non_neg(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        0.0
    }
}

#[inline]
fn positive_points(len: Length) -> f32 {
    if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
        len.value()
    } else {
        0.0
    }
}

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`Progress`] (`nv.progress`) nodes.
///
/// Returns standard linear progress intrinsic dimensions (`120x8` default), clamping width to
/// `available_space.width` when definite, honoring `known_dimensions`, and subtracting explicit
/// `Layout` padding / `Visual` border from the default intrinsic floor so callers never hit
/// double-padding. Defers (`None`) whenever the node owns visual children (ignoring
/// `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct ProgressMeasureHook;

impl LeafMeasureHook for ProgressMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let _row = ctx.store.try_row::<Progress>(ctx.node)?;

        let (exp_px, exp_py) = ctx.store.try_row::<Layout>(ctx.node).map_or((0.0, 0.0), |l| {
            (
                positive_points(l.padding_left()) + positive_points(l.padding_right()),
                positive_points(l.padding_top()) + positive_points(l.padding_bottom()),
            )
        });
        let exp_bw = ctx
            .store
            .try_row::<Visual>(ctx.node)
            .map(|v| v.border_width())
            .filter(|bw| bw.is_finite() && *bw > 0.0)
            .unwrap_or(0.0);
        let default_content_w = (PROGRESS_DEFAULT_WIDTH - exp_px - exp_bw * 2.0).max(0.0);
        let default_content_h = (PROGRESS_DEFAULT_HEIGHT - exp_py - exp_bw * 2.0).max(0.0);

        let intrinsic_w = match ctx.available_space.width {
            AvailableSpace::Definite(w) => default_content_w.min(clamp_non_neg(w)),
            AvailableSpace::MinContent => 0.0,
            AvailableSpace::MaxContent => default_content_w,
        };

        let width = ctx
            .known_dimensions
            .width
            .map_or(intrinsic_w, clamp_non_neg);
        let height = ctx
            .known_dimensions
            .height
            .map_or(default_content_h, clamp_non_neg);
        Some(Size { width, height })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_layout::LaidOutScene;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{
        AlignItems, Display, Layout, TextContent, register_core_tables,
    };

    use super::*;

    #[test]
    fn progress_measure_hook_handles_defaults_clamping_padding_hidden_and_visual_children() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (default_bar, explicit_bar, padded_bar, with_hidden, with_visual) = {
            let mut tx = store.tx();
            let default_bar = tx.create();
            let explicit_bar = tx.create();
            let padded_bar = tx.create();
            let with_hidden = tx.create();
            let hidden_child = tx.create();
            let with_visual = tx.create();
            let visual_child = tx.create();

            tx.set_children(
                NodeId::ROOT,
                &[
                    default_bar,
                    explicit_bar,
                    padded_bar,
                    with_hidden,
                    with_visual,
                ],
            );
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(400.0))
                .align_items(AlignItems::FlexStart);

            tx.edit::<Progress>(default_bar).value(40.0).total(100.0);

            tx.edit::<Progress>(explicit_bar).value(75.0).total(100.0);
            tx.edit::<Layout>(explicit_bar)
                .width(Length::points(240.0))
                .height(Length::points(14.0));

            tx.edit::<Progress>(padded_bar).value(50.0).total(100.0);
            tx.edit::<Layout>(padded_bar)
                .padding_left(Length::points(6.0))
                .padding_right(Length::points(6.0))
                .padding_top(Length::points(2.0))
                .padding_bottom(Length::points(2.0));

            tx.edit::<Progress>(with_hidden).indeterminate(true);
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);

            tx.edit::<Progress>(with_visual).value(50.0).total(100.0);
            tx.edit::<Layout>(visual_child)
                .width(Length::points(30.0))
                .height(Length::points(16.0));
            tx.edit::<TextContent>(visual_child).text("c");
            tx.set_children(with_visual, &[visual_child]);

            tx.commit_into(&mut changes);
            (
                default_bar,
                explicit_bar,
                padded_bar,
                with_hidden,
                with_visual,
            )
        };

        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        });
        scene.register_measure_hook(Progress::slot(), Arc::new(ProgressMeasureHook));
        scene.commit_frame(&store, &changes);

        let r_def = scene.layout_of(default_bar).expect("default rect");
        let r_exp = scene.layout_of(explicit_bar).expect("explicit rect");
        let r_pad = scene.layout_of(padded_bar).expect("padded rect");
        let r_hid = scene.layout_of(with_hidden).expect("hidden rect");
        let r_vis = scene.layout_of(with_visual).expect("visual rect");

        assert!(
            (r_def.width - PROGRESS_DEFAULT_WIDTH).abs() < 0.01
                && (r_def.height - PROGRESS_DEFAULT_HEIGHT).abs() < 0.01,
            "default progress must measure 120x8: {r_def:?}"
        );
        assert!(
            (r_exp.width - 240.0).abs() < 0.01 && (r_exp.height - 14.0).abs() < 0.01,
            "explicit known_dimensions must be honored: {r_exp:?}"
        );
        assert!(
            (r_pad.width - PROGRESS_DEFAULT_WIDTH).abs() < 0.01
                && (r_pad.height - PROGRESS_DEFAULT_HEIGHT).abs() < 0.01,
            "explicit padding within default floor must not double-pad: {r_pad:?}"
        );
        assert!(
            (r_hid.width - PROGRESS_DEFAULT_WIDTH).abs() < 0.01
                && (r_hid.height - PROGRESS_DEFAULT_HEIGHT).abs() < 0.01,
            "Display::None child must not collapse progress: {r_hid:?}"
        );
        assert!(
            (r_vis.width - 30.0).abs() < 0.01 && (r_vis.height - 16.0).abs() < 0.01,
            "ProgressMeasureHook must defer when visual children exist: {r_vis:?}"
        );

        // Constrained parent width clamps default 120px down to available_space.width.
        let narrow = {
            let mut tx = store.tx();
            let container = tx.create();
            let p = tx.create();
            tx.edit::<Layout>(container)
                .width(Length::points(64.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Progress>(p).value(0.5);
            tx.set_children(container, &[p]);
            tx.set_children(NodeId::ROOT, &[container]);
            tx.commit_into(&mut changes);
            scene.commit_frame(&store, &changes);
            scene.layout_of(p).expect("narrow rect")
        };
        assert!(
            (narrow.width - 64.0).abs() < 0.01
                && (narrow.height - PROGRESS_DEFAULT_HEIGHT).abs() < 0.01,
            "narrow definite available_space must clamp width to 64: {narrow:?}"
        );
    }
}
