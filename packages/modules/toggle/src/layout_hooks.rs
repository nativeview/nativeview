//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`Toggle`] (`nv.toggle`) nodes.

use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_store::Length;
use nativeview_tables::tables::{Layout, Typography, Visual, has_visual_children};

use crate::Toggle;

/// Default switch capsule track width in logical points.
pub const TOGGLE_CAPSULE_WIDTH: f32 = 44.0;
/// Default switch capsule track height in logical points.
pub const TOGGLE_CAPSULE_HEIGHT: f32 = 24.0;
/// Horizontal gap between the switch capsule and a non-empty inline label in logical points.
pub const TOGGLE_LABEL_GAP: f32 = 8.0;
/// Fallback label font size in logical points when `Typography::font_size` is not explicitly set.
pub const TOGGLE_DEFAULT_FONT_SIZE: f32 = 14.0;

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

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`Toggle`] (`nv.toggle`) nodes.
///
/// Returns the standard `44x24` switch capsule dimensions when `label` is empty, or
/// `capsule + gap + label` when `label` is non-empty, honoring `known_dimensions`,
/// `available_space`, and explicit `Layout` padding / `Visual` border without double-padding.
/// Defers (`None`) whenever the node owns visual children (ignoring `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleMeasureHook;

impl LeafMeasureHook for ToggleMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Toggle>(ctx.node)?;

        // `LeafMeasureHook` returns content-box dimensions (Taffy adds `Layout` padding + border),
        // so subtract explicit padding/border from the minimum outer capsule floor to avoid
        // double-padding when callers style the switch container directly.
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
        let min_content_w = (TOGGLE_CAPSULE_WIDTH - exp_px - exp_bw * 2.0).max(0.0);
        let min_content_h = (TOGGLE_CAPSULE_HEIGHT - exp_py - exp_bw * 2.0).max(0.0);

        let label = row.label();
        let (intrinsic_w, intrinsic_h) = if label.is_empty() {
            (min_content_w, min_content_h)
        } else {
            let typo = ctx.store.try_row::<Typography>(ctx.node);
            let font_size = typo
                .as_ref()
                .filter(|t| {
                    t.is_font_size_explicit() && t.font_size().is_finite() && t.font_size() > 0.0
                })
                .map(|t| t.font_size())
                .unwrap_or(TOGGLE_DEFAULT_FONT_SIZE);
            let font_weight = typo
                .as_ref()
                .filter(|t| t.is_font_weight_explicit() && t.font_weight() > 0)
                .map(|t| t.font_weight())
                .unwrap_or(400);

            let content_max_w = ctx
                .known_dimensions
                .width
                .map(clamp_non_neg)
                .or(match ctx.available_space.width {
                    AvailableSpace::Definite(w) => Some(clamp_non_neg(w)),
                    AvailableSpace::MinContent => Some(0.0),
                    AvailableSpace::MaxContent => None,
                });
            let max_text_w =
                content_max_w.map(|w| (w - TOGGLE_CAPSULE_WIDTH - TOGGLE_LABEL_GAP).max(0.0));

            let mut style = ctx.resolved_text.in_store(ctx.store);
            style.font_size = font_size;
            style.font_weight = font_weight;

            let (tw, th) = ctx.text_measurer.measure(label, &style, max_text_w);
            let text_w = clamp_non_neg(tw);
            let text_h = clamp_non_neg(th);

            (
                (TOGGLE_CAPSULE_WIDTH + TOGGLE_LABEL_GAP + text_w).max(min_content_w),
                text_h.max(min_content_h),
            )
        };

        let width = ctx
            .known_dimensions
            .width
            .map_or(intrinsic_w, clamp_non_neg);
        let height = ctx
            .known_dimensions
            .height
            .map_or(intrinsic_h, clamp_non_neg);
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
        AlignItems, Display, Layout, TextContent, Typography, register_core_tables,
    };

    use super::*;

    #[test]
    fn toggle_measure_hook_handles_capsule_label_padding_hidden_and_visual_children() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (bare, labeled, custom_typo, padded, with_hidden, with_visual) = {
            let mut tx = store.tx();
            let bare = tx.create();
            let labeled = tx.create();
            let custom_typo = tx.create();
            let padded = tx.create();
            let with_hidden = tx.create();
            let hidden_child = tx.create();
            let with_visual = tx.create();
            let visual_child = tx.create();

            tx.set_children(
                NodeId::ROOT,
                &[bare, labeled, custom_typo, padded, with_hidden, with_visual],
            );
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(400.0))
                .align_items(AlignItems::FlexStart);

            tx.edit::<Toggle>(bare).checked(true);
            tx.edit::<Toggle>(labeled).checked(false).label("Wi-Fi");
            tx.edit::<Toggle>(custom_typo).label("Wi-Fi");
            tx.edit::<Typography>(custom_typo).font_size(24.0);

            tx.edit::<Toggle>(padded).checked(true);
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(4.0))
                .padding_right(Length::points(4.0))
                .padding_top(Length::points(2.0))
                .padding_bottom(Length::points(2.0));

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
            (bare, labeled, custom_typo, padded, with_hidden, with_visual)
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
        let r_custom = scene.layout_of(custom_typo).expect("custom typo rect");
        let r_padded = scene.layout_of(padded).expect("padded rect");
        let r_hidden = scene.layout_of(with_hidden).expect("hidden rect");
        let r_visual = scene.layout_of(with_visual).expect("visual rect");

        assert!(
            (r_bare.width - TOGGLE_CAPSULE_WIDTH).abs() < 0.01
                && (r_bare.height - TOGGLE_CAPSULE_HEIGHT).abs() < 0.01,
            "bare switch must measure 44x24: {r_bare:?}"
        );
        assert!(
            r_labeled.width > TOGGLE_CAPSULE_WIDTH + TOGGLE_LABEL_GAP,
            "labeled switch must include capsule + gap + label: {r_labeled:?}"
        );
        assert!(
            r_custom.width > r_labeled.width,
            "explicit Typography::font_size must widen labeled switch: custom={r_custom:?} labeled={r_labeled:?}"
        );
        assert!(
            (r_padded.width - TOGGLE_CAPSULE_WIDTH).abs() < 0.01
                && (r_padded.height - TOGGLE_CAPSULE_HEIGHT).abs() < 0.01,
            "explicit padding within capsule floor must not double-pad: {r_padded:?}"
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

        // Mutating label marks layout dirty (`#[effect(measure, paint, semantics)]`) and relayouts.
        {
            let mut tx = store.tx();
            tx.edit::<Toggle>(bare).label("Bluetooth audio");
            tx.commit_into(&mut changes);
        }
        let outcome = scene.commit_frame(&store, &changes);
        assert!(outcome.layout_ran, "label change must re-run layout");
        let r_bare_after = scene.layout_of(bare).expect("bare after label");
        assert!(
            r_bare_after.width > r_labeled.width,
            "longer label must widen toggle: before={r_labeled:?} after={r_bare_after:?}"
        );

        // Narrow Definite available_space wraps long labels taller than the 24px capsule.
        let narrow = {
            let mut tx = store.tx();
            let container = tx.create();
            let t = tx.create();
            tx.edit::<Layout>(container)
                .width(Length::points(110.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Toggle>(t).label("Enable automatic background synchronization");
            tx.set_children(container, &[t]);
            tx.set_children(NodeId::ROOT, &[container]);
            tx.commit_into(&mut changes);
            scene.commit_frame(&store, &changes);
            scene.layout_of(t).expect("narrow rect")
        };
        assert!(
            narrow.height > TOGGLE_CAPSULE_HEIGHT,
            "narrow available_space must wrap long label taller than capsule: {narrow:?}"
        );
    }
}
