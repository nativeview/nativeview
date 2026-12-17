//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`Toggle`] (`nv.toggle`) nodes.

use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_tables::tables::has_visual_children;

use crate::Toggle;
pub use crate::{TOGGLE_CAPSULE_HEIGHT, TOGGLE_CAPSULE_WIDTH};

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`Toggle`] (`nv.toggle`) nodes.
///
/// Every native platform leaf (Web `<input type="checkbox" role="switch">`, Apple `NSSwitch`/
/// `UISwitch`, Android/Compose `Switch`, Flutter, Skia) renders standalone `nv.toggle` as a
/// capsule-only switch (`44x24` default) with `Toggle::label` serving as fallback accessibility
/// text. Honors `known_dimensions`, subtracts explicit `Layout` padding + `Visual` border so
/// callers never hit double-padding, and defers (`None`) when visual children exist (ignoring
/// `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleMeasureHook;

impl LeafMeasureHook for ToggleMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let _row = ctx.store.try_row::<Toggle>(ctx.node)?;

        // Content box: Taffy adds explicit `Layout` padding + border around the capsule.
        Some(ctx.fixed_box(TOGGLE_CAPSULE_WIDTH, TOGGLE_CAPSULE_HEIGHT))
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

    #[test]
    fn toggle_measure_hook_measures_capsule_only_honors_known_dims_padding_and_children() {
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

            tx.edit::<Toggle>(bare).checked(true);
            tx.edit::<Toggle>(labeled).checked(false).label("Wi-Fi");

            tx.edit::<Toggle>(explicit_sz).checked(true);
            tx.edit::<Layout>(explicit_sz)
                .width(Length::points(60.0))
                .height(Length::points(32.0));

            tx.edit::<Toggle>(padded).checked(true);
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(4.0))
                .padding_right(Length::points(4.0))
                .padding_top(Length::points(2.0))
                .padding_bottom(Length::points(2.0));
            tx.edit::<Visual>(padded).border_width(1.0);

            tx.edit::<Toggle>(with_hidden).checked(true);
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);

            tx.edit::<Toggle>(with_visual).checked(true).label("Ignored");
            tx.edit::<Layout>(visual_child)
                .width(Length::points(18.0))
                .height(Length::points(10.0));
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
        scene.register_measure_hook(Toggle::slot(), Arc::new(ToggleMeasureHook));
        scene.commit_frame(&store, &changes);

        let r_bare = scene.layout_of(bare).expect("bare rect");
        let r_labeled = scene.layout_of(labeled).expect("labeled rect");
        let r_explicit = scene.layout_of(explicit_sz).expect("explicit rect");
        let r_padded = scene.layout_of(padded).expect("padded rect");
        let r_hidden = scene.layout_of(with_hidden).expect("hidden rect");
        let r_visual = scene.layout_of(with_visual).expect("visual rect");

        assert!(
            (r_bare.width - TOGGLE_CAPSULE_WIDTH).abs() < 0.01
                && (r_bare.height - TOGGLE_CAPSULE_HEIGHT).abs() < 0.01,
            "bare switch must measure 44x24: {r_bare:?}"
        );
        assert!(
            (r_labeled.width - TOGGLE_CAPSULE_WIDTH).abs() < 0.01
                && (r_labeled.height - TOGGLE_CAPSULE_HEIGHT).abs() < 0.01,
            "capsule-only switch with accessibility label must stay 44x24 (no phantom width): {r_labeled:?}"
        );
        assert!(
            (r_explicit.width - 60.0).abs() < 0.01 && (r_explicit.height - 32.0).abs() < 0.01,
            "explicit known_dimensions must be honored: {r_explicit:?}"
        );
        assert!(
            (r_padded.width - TOGGLE_CAPSULE_WIDTH).abs() < 0.01
                && (r_padded.height - TOGGLE_CAPSULE_HEIGHT).abs() < 0.01,
            "explicit padding + border within capsule floor must not double-pad: {r_padded:?}"
        );
        assert!(
            (r_hidden.width - TOGGLE_CAPSULE_WIDTH).abs() < 0.01
                && (r_hidden.height - TOGGLE_CAPSULE_HEIGHT).abs() < 0.01,
            "Display::None child must not collapse standalone toggle: {r_hidden:?}"
        );
        assert!(
            (r_visual.width - 18.0).abs() < 0.01 && (r_visual.height - 10.0).abs() < 0.01,
            "ToggleMeasureHook must defer when visual children exist: {r_visual:?}"
        );
    }
}
