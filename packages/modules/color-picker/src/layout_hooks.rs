//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`ColorPicker`] (`nv.color_picker`)
//! nodes.

use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_tables::tables::has_visual_children;

use crate::ColorPicker;
use crate::policy::{color_picker_default_height, color_picker_default_width};

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`ColorPicker`] (`nv.color_picker`)
/// nodes.
///
/// Measures the `44x32` default swatch box from [`crate::policy::COLOR_PICKER_POLICY`], clamps
/// width to definite `available_space`, honors `known_dimensions`, subtracts explicit `Layout`
/// padding + `Visual` border so callers never hit double-padding, and defers (`None`) when visual
/// children exist (ignoring `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct ColorPickerMeasureHook;

impl LeafMeasureHook for ColorPickerMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let _row = ctx.store.try_row::<ColorPicker>(ctx.node)?;

        // Fixed swatch width: no narrower min-content size.
        Some(ctx.clamped_box(color_picker_default_width(), color_picker_default_height(), color_picker_default_width()))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_layout::LaidOutScene;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba};
    use nativeview_tables::tables::{
        AlignItems, Display, Layout, TextContent, Visual, register_core_tables,
    };

    use super::*;

    #[test]
    fn color_picker_measure_hook_measures_swatch_padding_explicit_size_and_children() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (bare, explicit_sz, padded, with_hidden, with_visual) = {
            let mut tx = store.tx();
            let bare = tx.create();
            let explicit_sz = tx.create();
            let padded = tx.create();
            let with_hidden = tx.create();
            let hidden_child = tx.create();
            let with_visual = tx.create();
            let visual_child = tx.create();

            tx.set_children(
                NodeId::ROOT,
                &[bare, explicit_sz, padded, with_hidden, with_visual],
            );
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(400.0))
                .align_items(AlignItems::FlexStart);

            tx.edit::<ColorPicker>(bare).value(Rgba::rgb(37, 99, 235));

            tx.edit::<ColorPicker>(explicit_sz).value(Rgba::rgb(220, 38, 38));
            tx.edit::<Layout>(explicit_sz)
                .width(Length::points(120.0))
                .height(Length::points(36.0));

            tx.edit::<ColorPicker>(padded).value(Rgba::rgb(16, 185, 129));
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(6.0))
                .padding_right(Length::points(6.0))
                .padding_top(Length::points(4.0))
                .padding_bottom(Length::points(4.0));
            tx.edit::<Visual>(padded).border_width(2.0);

            tx.edit::<ColorPicker>(with_hidden);
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);

            tx.edit::<ColorPicker>(with_visual);
            tx.edit::<Layout>(visual_child)
                .width(Length::points(52.0))
                .height(Length::points(22.0));
            tx.edit::<TextContent>(visual_child).text("c");
            tx.set_children(with_visual, &[visual_child]);

            tx.commit_into(&mut changes);
            (bare, explicit_sz, padded, with_hidden, with_visual)
        };

        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        });
        scene.register_measure_hook(ColorPicker::slot(), Arc::new(ColorPickerMeasureHook));
        scene.commit_frame(&store, &changes);

        let def_w = color_picker_default_width();
        let def_h = color_picker_default_height();
        let r_bare = scene.layout_of(bare).expect("bare");
        let r_exp = scene.layout_of(explicit_sz).expect("explicit");
        let r_pad = scene.layout_of(padded).expect("padded");
        let r_hid = scene.layout_of(with_hidden).expect("hidden");
        let r_vis = scene.layout_of(with_visual).expect("visual");

        assert!(
            (r_bare.width - def_w).abs() < 0.01 && (r_bare.height - def_h).abs() < 0.01,
            "{r_bare:?}"
        );
        assert!(
            (r_exp.width - 120.0).abs() < 0.01 && (r_exp.height - 36.0).abs() < 0.01,
            "{r_exp:?}"
        );
        assert!(
            (r_pad.width - def_w).abs() < 0.01 && (r_pad.height - def_h).abs() < 0.01,
            "{r_pad:?}"
        );
        assert!(
            (r_hid.width - def_w).abs() < 0.01 && (r_hid.height - def_h).abs() < 0.01,
            "{r_hid:?}"
        );
        assert!(
            (r_vis.width - 52.0).abs() < 0.01 && (r_vis.height - 22.0).abs() < 0.01,
            "{r_vis:?}"
        );
    }
}
