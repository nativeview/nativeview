//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`SegmentedControl`]
//! (`nv.segmented_control`) nodes.

use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_tables::tables::{Layout, Visual, has_visual_children};

use crate::policy::{
    segmented_control_default_height, segmented_control_inner_inset,
    segmented_control_min_segment_width, segmented_control_segment_padding_x,
};
use crate::{SegmentedControl, read_segmented_options};

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`SegmentedControl`]
/// (`nv.segmented_control`) nodes.
///
/// Computes equal-width segment sizing from `SEGMENTED_CONTROL_POLICY` (`min_segment_width` and
/// label measurement + horizontal padding per segment + outer inset), clamps width to definite
/// `available_space`, preserves `(min_width - exp_px - exp_bw * 2).max(0.0)` under
/// `AvailableSpace::MinContent`, honors `known_dimensions`, subtracts explicit `Layout` padding +
/// `Visual` border so callers never hit double-padding, and defers (`None`) when visual children
/// exist (ignoring `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct SegmentedControlMeasureHook;

impl LeafMeasureHook for SegmentedControlMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<SegmentedControl>(ctx.node)?;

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

        let min_seg_w = segmented_control_min_segment_width();
        let pad_x = segmented_control_segment_padding_x();
        let inset = segmented_control_inner_inset();

        let text_style = ctx.resolved_text.in_store(ctx.store);
        let (count, max_seg_w) = match read_segmented_options(ctx.store, row.options()) {
            Some(view) if !view.is_empty() => {
                let mut widest = min_seg_w;
                for opt in view.iter() {
                    if !opt.label.is_empty() {
                        let (mw, _) =
                            ctx.text_measurer.measure(opt.label, &text_style, None);
                        if mw.is_finite() {
                            widest = widest.max(mw.ceil() + pad_x * 2.0);
                        }
                    }
                }
                (view.len(), widest)
            }
            _ => (1usize, min_seg_w),
        };

        let preferred_total_w = (count as f32) * max_seg_w + inset * 2.0;
        let min_total_w = (count as f32) * min_seg_w + inset * 2.0;
        let content_w = (preferred_total_w - exp_px - exp_bw * 2.0).max(0.0);
        let content_h = (segmented_control_default_height() - exp_py - exp_bw * 2.0).max(0.0);
        let min_floor_w = (min_total_w - exp_px - exp_bw * 2.0).max(0.0);
        let non_neg = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };

        let intrinsic_w = match ctx.available_space.width {
            AvailableSpace::Definite(w) => content_w.min(non_neg(w)),
            AvailableSpace::MinContent => min_floor_w,
            AvailableSpace::MaxContent => content_w,
        };

        let width = ctx.known_dimensions.width.map_or(intrinsic_w, non_neg);
        let height = ctx.known_dimensions.height.map_or(content_h, non_neg);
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
    use crate::{SegmentOptionItem, SegmentedControlValue, SegmentedOptions};

    #[test]
    fn segmented_control_measure_hook_measures_segments_min_content_padding_and_children() {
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
                .width(Length::points(500.0))
                .height(Length::points(400.0))
                .align_items(AlignItems::FlexStart);

            let opts = SegmentedOptions::new(vec![
                SegmentOptionItem::new("a", "Day"),
                SegmentOptionItem::new("b", "Week"),
                SegmentOptionItem::new("c", "Month"),
            ]);

            SegmentedControlValue {
                options: Some(opts.clone()),
                selected_index: 0,
                disabled: false,
                label: "Period".to_owned(),
                tint: None,
            }
            .write(&mut tx, bare);

            SegmentedControlValue {
                options: Some(opts.clone()),
                selected_index: 1,
                disabled: false,
                label: "Explicit".to_owned(),
                tint: None,
            }
            .write(&mut tx, explicit_sz);
            tx.edit::<Layout>(explicit_sz)
                .width(Length::points(280.0))
                .height(Length::points(40.0));

            SegmentedControlValue {
                options: Some(opts.clone()),
                selected_index: 0,
                disabled: false,
                label: "Padded".to_owned(),
                tint: None,
            }
            .write(&mut tx, padded);
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(8.0))
                .padding_right(Length::points(8.0))
                .padding_top(Length::points(4.0))
                .padding_bottom(Length::points(4.0));
            tx.edit::<Visual>(padded).border_width(2.0);

            SegmentedControlValue {
                options: Some(opts.clone()),
                selected_index: 0,
                disabled: false,
                label: "Hidden".to_owned(),
                tint: None,
            }
            .write(&mut tx, with_hidden);
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);

            SegmentedControlValue {
                options: Some(opts),
                selected_index: 0,
                disabled: false,
                label: "Visual".to_owned(),
                tint: None,
            }
            .write(&mut tx, with_visual);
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
            width: 500.0,
            height: 400.0,
            scale_factor: 1.0,
        });
        scene.register_measure_hook(
            SegmentedControl::slot(),
            Arc::new(SegmentedControlMeasureHook),
        );
        scene.commit_frame(&store, &changes);

        let expected_w = 3.0 * segmented_control_min_segment_width()
            + segmented_control_inner_inset() * 2.0;
        let def_h = segmented_control_default_height();

        let r_bare = scene.layout_of(bare).expect("bare");
        let r_exp = scene.layout_of(explicit_sz).expect("explicit");
        let r_pad = scene.layout_of(padded).expect("padded");
        let r_hid = scene.layout_of(with_hidden).expect("hidden");
        let r_vis = scene.layout_of(with_visual).expect("visual");

        assert!(
            r_bare.width >= expected_w - 0.01 && (r_bare.height - def_h).abs() < 0.01,
            "{r_bare:?}"
        );
        assert!(
            (r_exp.width - 280.0).abs() < 0.01 && (r_exp.height - 40.0).abs() < 0.01,
            "{r_exp:?}"
        );
        assert!(
            (r_pad.width - r_bare.width).abs() < 0.01 && (r_pad.height - def_h).abs() < 0.01,
            "{r_pad:?}"
        );
        assert!(
            (r_hid.width - r_bare.width).abs() < 0.01 && (r_hid.height - def_h).abs() < 0.01,
            "{r_hid:?}"
        );
        assert!(
            (r_vis.width - 52.0).abs() < 0.01 && (r_vis.height - 22.0).abs() < 0.01,
            "{r_vis:?}"
        );

        // MinContent floor subtracts explicit padding + border cleanly.
        let measurer = nativeview_layout::HeuristicTextMeasurer;
        let resolved = nativeview_layout::ResolvedTextStyle::default();
        let min_pad = SegmentedControlMeasureHook
            .measure(&LeafMeasureContext {
                store: &store,
                node: padded,
                known_dimensions: Size {
                    width: None,
                    height: None,
                },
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
            (min_pad.width - (expected_w - 16.0 - 4.0)).abs() < 0.01,
            "{min_pad:?}"
        );
    }
}
