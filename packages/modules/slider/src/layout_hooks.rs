//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`Slider`] (`nv.slider`) nodes.

use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_tables::tables::{Layout, Visual, has_visual_children};

use crate::policy::{slider_default_length, slider_thickness, slider_thumb_diameter};
use crate::Slider;

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`Slider`] (`nv.slider`) nodes.
///
/// Measures `160x28` (horizontal) or `28x160` (vertical) from [`crate::policy::SLIDER_POLICY`],
/// clamping horizontal inline width to definite `available_space.width` (with thumb-diameter
/// `MinContent` floor), preserving intrinsic vertical length `160px` unless `known_dimensions.height`
/// constrains it (matching CSS replaced-element vertical sizing and all 5 native slider leaves),
/// subtracting explicit `Layout` padding + `Visual` border so callers never hit double-padding,
/// and deferring (`None`) whenever visual children exist (ignoring `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct SliderMeasureHook;

impl LeafMeasureHook for SliderMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Slider>(ctx.node)?;
        let vertical = row.vertical();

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

        let (base_w, base_h) = if vertical {
            (slider_thickness(), slider_default_length())
        } else {
            (slider_default_length(), slider_thickness())
        };
        let content_w = (base_w - exp_px - exp_bw * 2.0).max(0.0);
        let content_h = (base_h - exp_py - exp_bw * 2.0).max(0.0);

        let non_neg = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };
        let thumb_floor_w = (slider_thumb_diameter() - exp_px - exp_bw * 2.0).max(0.0);
        let intrinsic_w = if vertical {
            content_w
        } else {
            match ctx.available_space.width {
                AvailableSpace::Definite(w) => content_w.min(non_neg(w)),
                AvailableSpace::MinContent => thumb_floor_w,
                AvailableSpace::MaxContent => content_w,
            }
        };
        // Vertical sliders preserve intrinsic `slider_default_length()` across `MinContent` and
        // `Definite` probes when `known_dimensions.height` is unset (matching CSS replaced-element
        // vertical sizing, `Slider` drawn `min_height_px`, and all 5 native leaves) so flex-wrap
        // rows never under-measure their height and overlap following siblings; explicit heights
        // (`h-*`, `align-items: stretch`, `flex-shrink`) still pass `known_dimensions.height`.
        let intrinsic_h = content_h;

        let width = ctx.known_dimensions.width.map_or(intrinsic_w, non_neg);
        let height = ctx.known_dimensions.height.map_or(intrinsic_h, non_neg);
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

    #[test]
    fn slider_measure_hook_handles_orientations_clamping_padding_and_children() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (horiz, vert, explicit_sz, padded, with_hidden, with_visual) = {
            let mut tx = store.tx();
            let horiz = tx.create();
            let vert = tx.create();
            let explicit_sz = tx.create();
            let padded = tx.create();
            let with_hidden = tx.create();
            let hidden_child = tx.create();
            let with_visual = tx.create();
            let visual_child = tx.create();

            tx.set_children(
                NodeId::ROOT,
                &[horiz, vert, explicit_sz, padded, with_hidden, with_visual],
            );
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(400.0))
                .align_items(AlignItems::FlexStart);

            tx.edit::<Slider>(horiz).value(50.0).label("Volume");
            tx.edit::<Slider>(vert).value(25.0).vertical(true);

            tx.edit::<Slider>(explicit_sz).value(10.0);
            tx.edit::<Layout>(explicit_sz)
                .width(Length::points(240.0))
                .height(Length::points(36.0));

            tx.edit::<Slider>(padded).value(50.0);
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(8.0))
                .padding_right(Length::points(8.0))
                .padding_top(Length::points(2.0))
                .padding_bottom(Length::points(2.0));
            tx.edit::<Visual>(padded).border_width(1.0);

            tx.edit::<Slider>(with_hidden).value(50.0);
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);

            tx.edit::<Slider>(with_visual).value(50.0);
            tx.edit::<Layout>(visual_child)
                .width(Length::points(42.0))
                .height(Length::points(18.0));
            tx.edit::<TextContent>(visual_child).text("c");
            tx.set_children(with_visual, &[visual_child]);

            tx.commit_into(&mut changes);
            (horiz, vert, explicit_sz, padded, with_hidden, with_visual)
        };

        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        });
        scene.register_measure_hook(Slider::slot(), Arc::new(SliderMeasureHook));
        scene.commit_frame(&store, &changes);

        let len = slider_default_length();
        let thick = slider_thickness();
        let r_h = scene.layout_of(horiz).expect("horiz");
        let r_v = scene.layout_of(vert).expect("vert");
        let r_exp = scene.layout_of(explicit_sz).expect("explicit");
        let r_pad = scene.layout_of(padded).expect("padded");
        let r_hid = scene.layout_of(with_hidden).expect("hidden");
        let r_vis = scene.layout_of(with_visual).expect("visual");

        assert!((r_h.width - len).abs() < 0.01 && (r_h.height - thick).abs() < 0.01, "{r_h:?}");
        assert!((r_v.width - thick).abs() < 0.01 && (r_v.height - len).abs() < 0.01, "{r_v:?}");
        assert!((r_exp.width - 240.0).abs() < 0.01 && (r_exp.height - 36.0).abs() < 0.01, "{r_exp:?}");
        assert!((r_pad.width - len).abs() < 0.01 && (r_pad.height - thick).abs() < 0.01, "{r_pad:?}");
        assert!((r_hid.width - len).abs() < 0.01 && (r_hid.height - thick).abs() < 0.01, "{r_hid:?}");
        assert!((r_vis.width - 42.0).abs() < 0.01 && (r_vis.height - 18.0).abs() < 0.01, "{r_vis:?}");

        // Narrow parent clamps horizontal slider width down to available_space.width.
        let narrow = {
            let mut tx = store.tx();
            let box_h = tx.create();
            let s_h = tx.create();
            tx.edit::<Layout>(box_h)
                .width(Length::points(90.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Slider>(s_h).value(50.0);
            tx.set_children(box_h, &[s_h]);
            tx.set_children(NodeId::ROOT, &[box_h]);
            tx.commit_into(&mut changes);
            scene.commit_frame(&store, &changes);
            scene.layout_of(s_h).expect("narrow horizontal")
        };
        assert!((narrow.width - 90.0).abs() < 0.01 && (narrow.height - thick).abs() < 0.01, "{narrow:?}");

        // MinContent floor preserves thumb diameter (20px) instead of collapsing to 0px.
        let measurer = nativeview_layout::HeuristicTextMeasurer;
        let resolved = nativeview_layout::ResolvedTextStyle::default();
        let min_h = SliderMeasureHook
            .measure(&LeafMeasureContext {
                store: &store,
                node: horiz,
                known_dimensions: Size { width: None, height: None },
                available_space: Size {
                    width: AvailableSpace::MinContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            })
            .expect("horiz MinContent");
        assert!((min_h.width - slider_thumb_diameter()).abs() < 0.01, "{min_h:?}");
        let min_v = SliderMeasureHook
            .measure(&LeafMeasureContext {
                store: &store,
                node: vert,
                known_dimensions: Size { width: None, height: None },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MinContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            })
            .expect("vert MinContent");
        assert!((min_v.height - len).abs() < 0.01, "{min_v:?}");
        let def_v = SliderMeasureHook
            .measure(&LeafMeasureContext {
                store: &store,
                node: vert,
                known_dimensions: Size { width: None, height: None },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::Definite(40.0),
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            })
            .expect("vert Definite without known_height");
        assert!((def_v.height - len).abs() < 0.01, "{def_v:?}");
        let known_v = SliderMeasureHook
            .measure(&LeafMeasureContext {
                store: &store,
                node: vert,
                known_dimensions: Size { width: None, height: Some(96.0) },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::Definite(96.0),
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            })
            .expect("vert explicit known_height");
        assert!((known_v.height - 96.0).abs() < 0.01, "{known_v:?}");
    }
}
