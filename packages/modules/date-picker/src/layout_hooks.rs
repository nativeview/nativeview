//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`DatePicker`] (`nv.date_picker`) nodes.

use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_tables::tables::has_visual_children;

use crate::DatePicker;
use crate::policy::{
    date_picker_default_height, date_picker_default_width, date_picker_min_width,
};

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`DatePicker`] (`nv.date_picker`)
/// nodes.
///
/// Measures the `160x36` default trigger box from [`crate::policy::DATE_PICKER_POLICY`], clamps
/// width to definite `available_space`, preserves `(min_width - exp_px - exp_bw * 2).max(0.0)`
/// under `AvailableSpace::MinContent`, honors `known_dimensions`, subtracts explicit `Layout`
/// padding + `Visual` border so callers never hit double-padding, and defers (`None`) when visual
/// children exist (ignoring `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct DatePickerMeasureHook;

impl LeafMeasureHook for DatePickerMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let _row = ctx.store.try_row::<DatePicker>(ctx.node)?;

        Some(ctx.clamped_box(date_picker_default_width(), date_picker_default_height(), date_picker_min_width()))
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
    use nativeview_layout::AvailableSpace;

    #[test]
    fn date_picker_measure_hook_measures_box_clamps_min_content_padding_and_children() {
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

            tx.edit::<DatePicker>(bare).value(20261207);

            tx.edit::<DatePicker>(explicit_sz).value(20261207);
            tx.edit::<Layout>(explicit_sz)
                .width(Length::points(220.0))
                .height(Length::points(44.0));

            tx.edit::<DatePicker>(padded).value(20261207);
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(12.0))
                .padding_right(Length::points(12.0))
                .padding_top(Length::points(4.0))
                .padding_bottom(Length::points(4.0));
            tx.edit::<Visual>(padded).border_width(2.0);

            tx.edit::<DatePicker>(with_hidden).value(20261207);
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);

            tx.edit::<DatePicker>(with_visual).value(20261207);
            tx.edit::<Layout>(visual_child)
                .width(Length::points(56.0))
                .height(Length::points(20.0));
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
        scene.register_measure_hook(DatePicker::slot(), Arc::new(DatePickerMeasureHook));
        scene.commit_frame(&store, &changes);

        let def_w = date_picker_default_width();
        let def_h = date_picker_default_height();
        let r_bare = scene.layout_of(bare).expect("bare");
        let r_exp = scene.layout_of(explicit_sz).expect("explicit");
        let r_pad = scene.layout_of(padded).expect("padded");
        let r_hid = scene.layout_of(with_hidden).expect("hidden");
        let r_vis = scene.layout_of(with_visual).expect("visual");

        assert!((r_bare.width - def_w).abs() < 0.01 && (r_bare.height - def_h).abs() < 0.01, "{r_bare:?}");
        assert!((r_exp.width - 220.0).abs() < 0.01 && (r_exp.height - 44.0).abs() < 0.01, "{r_exp:?}");
        assert!((r_pad.width - def_w).abs() < 0.01 && (r_pad.height - def_h).abs() < 0.01, "{r_pad:?}");
        assert!((r_hid.width - def_w).abs() < 0.01 && (r_hid.height - def_h).abs() < 0.01, "{r_hid:?}");
        assert!((r_vis.width - 56.0).abs() < 0.01 && (r_vis.height - 20.0).abs() < 0.01, "{r_vis:?}");

        let measurer = nativeview_layout::HeuristicTextMeasurer;
        let resolved = nativeview_layout::ResolvedTextStyle::default();
        let min_bare = DatePickerMeasureHook
            .measure(&LeafMeasureContext {
                store: &store,
                node: bare,
                known_dimensions: Size { width: None, height: None },
                available_space: Size {
                    width: AvailableSpace::MinContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            })
            .expect("bare MinContent");
        assert!((min_bare.width - date_picker_min_width()).abs() < 0.01, "{min_bare:?}");

        let min_pad = DatePickerMeasureHook
            .measure(&LeafMeasureContext {
                store: &store,
                node: padded,
                known_dimensions: Size { width: None, height: None },
                available_space: Size {
                    width: AvailableSpace::MinContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            })
            .expect("padded MinContent");
        assert!(
            (min_pad.width - (date_picker_min_width() - 24.0 - 4.0)).abs() < 0.01,
            "{min_pad:?}"
        );
    }
}
