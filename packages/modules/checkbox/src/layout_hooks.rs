//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`Checkbox`] (`nv.checkbox`) nodes.

use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_tables::tables::{Layout, Visual, has_visual_children};

use crate::policy::checkbox_box_size;
use crate::Checkbox;

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`Checkbox`] (`nv.checkbox`) nodes.
///
/// Measures the checkbox box-only (`20x20` default from [`crate::policy::CHECKBOX_POLICY`]) with
/// `Checkbox::label` serving as fallback accessibility text. Honors `known_dimensions`, subtracts
/// explicit `Layout` padding + `Visual` border so callers never hit double-padding, and defers
/// (`None`) when visual children exist (ignoring `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct CheckboxMeasureHook;

impl LeafMeasureHook for CheckboxMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let _row = ctx.store.try_row::<Checkbox>(ctx.node)?;

        let pts = |len: nativeview_store::Length| -> f32 {
            if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
                len.value()
            } else {
                0.0
            }
        };
        let (exp_px, exp_py) = ctx.store.try_row::<Layout>(ctx.node).map_or((0.0, 0.0), |l| {
            (
                pts(l.padding_left()) + pts(l.padding_right()),
                pts(l.padding_top()) + pts(l.padding_bottom()),
            )
        });
        let exp_bw = ctx
            .store
            .try_row::<Visual>(ctx.node)
            .map(|v| v.border_width())
            .filter(|bw| bw.is_finite() && *bw > 0.0)
            .unwrap_or(0.0);
        let box_sz = checkbox_box_size();
        let default_w = (box_sz - exp_px - exp_bw * 2.0).max(0.0);
        let default_h = (box_sz - exp_py - exp_bw * 2.0).max(0.0);

        let width = ctx
            .known_dimensions
            .width
            .map_or(default_w, |v| if v.is_finite() && v >= 0.0 { v } else { 0.0 });
        let height = ctx
            .known_dimensions
            .height
            .map_or(default_h, |v| if v.is_finite() && v >= 0.0 { v } else { 0.0 });
        Some(Size { width, height })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_layout::LaidOutScene;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{
        AlignItems, Display, Layout, TextContent, Visual, register_core_tables,
    };

    use super::*;
    use crate::CheckboxState;

    #[test]
    fn checkbox_measure_hook_measures_box_only_honors_known_dims_padding_and_children() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (bare, labeled, explicit_sz, padded, with_hidden, with_visual) = {
            let mut tx = store.tx();
            let bare = tx.create();
            let labeled = tx.create();
            let explicit_sz = tx.create();
            let padded = tx.create();
            let with_hidden = tx.create();
            let hidden_child = tx.create();
            let with_visual = tx.create();
            let visual_child = tx.create();

            tx.set_children(
                NodeId::ROOT,
                &[bare, labeled, explicit_sz, padded, with_hidden, with_visual],
            );
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(400.0))
                .align_items(AlignItems::FlexStart);

            tx.edit::<Checkbox>(bare).state(CheckboxState::Checked);
            tx.edit::<Checkbox>(labeled)
                .state(CheckboxState::Indeterminate)
                .label("Select all items");

            tx.edit::<Checkbox>(explicit_sz).state(CheckboxState::Checked);
            tx.edit::<Layout>(explicit_sz)
                .width(Length::points(28.0))
                .height(Length::points(28.0));

            tx.edit::<Checkbox>(padded).state(CheckboxState::Checked);
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(3.0))
                .padding_right(Length::points(3.0))
                .padding_top(Length::points(2.0))
                .padding_bottom(Length::points(2.0));
            tx.edit::<Visual>(padded).border_width(1.0);

            tx.edit::<Checkbox>(with_hidden).state(CheckboxState::Checked);
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);

            tx.edit::<Checkbox>(with_visual)
                .state(CheckboxState::Checked)
                .label("Ignored");
            tx.edit::<Layout>(visual_child)
                .width(Length::points(36.0))
                .height(Length::points(14.0));
            tx.edit::<TextContent>(visual_child).text("c");
            tx.set_children(with_visual, &[visual_child]);

            tx.commit_into(&mut changes);
            (bare, labeled, explicit_sz, padded, with_hidden, with_visual)
        };

        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        });
        scene.register_measure_hook(Checkbox::slot(), Arc::new(CheckboxMeasureHook));
        scene.commit_frame(&store, &changes);

        let box_sz = checkbox_box_size();
        let r_bare = scene.layout_of(bare).expect("bare rect");
        let r_labeled = scene.layout_of(labeled).expect("labeled rect");
        let r_explicit = scene.layout_of(explicit_sz).expect("explicit rect");
        let r_padded = scene.layout_of(padded).expect("padded rect");
        let r_hidden = scene.layout_of(with_hidden).expect("hidden rect");
        let r_visual = scene.layout_of(with_visual).expect("visual rect");

        assert!(
            (r_bare.width - box_sz).abs() < 0.01 && (r_bare.height - box_sz).abs() < 0.01,
            "bare checkbox must measure 20x20: {r_bare:?}"
        );
        assert!(
            (r_labeled.width - box_sz).abs() < 0.01 && (r_labeled.height - box_sz).abs() < 0.01,
            "box-only checkbox with accessibility label must stay 20x20: {r_labeled:?}"
        );
        assert!(
            (r_explicit.width - 28.0).abs() < 0.01 && (r_explicit.height - 28.0).abs() < 0.01,
            "explicit known_dimensions must be honored: {r_explicit:?}"
        );
        assert!(
            (r_padded.width - box_sz).abs() < 0.01 && (r_padded.height - box_sz).abs() < 0.01,
            "explicit padding + border within box floor must not double-pad: {r_padded:?}"
        );
        assert!(
            (r_hidden.width - box_sz).abs() < 0.01 && (r_hidden.height - box_sz).abs() < 0.01,
            "Display::None child must not collapse standalone checkbox: {r_hidden:?}"
        );
        assert!(
            (r_visual.width - 36.0).abs() < 0.01 && (r_visual.height - 14.0).abs() < 0.01,
            "CheckboxMeasureHook must defer when visual children exist: {r_visual:?}"
        );
    }
}
