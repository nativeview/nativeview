//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`Button`] (`nv.button`) nodes.

use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size};
use nativeview_store::Length;
use nativeview_tables::tables::{Layout, Typography, Visual, has_visual_children};

use crate::policy::{button_font_size, button_height, button_padding_x, button_padding_y};
use crate::Button;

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

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`Button`] (`nv.button`) nodes.
///
/// Measures the button's `label` (preserving at least the label width while `loading` so toggling
/// loading never shifts layout) using the layout engine's [`nativeview_layout::TextMeasurer`],
/// applying [`crate::policy::BUTTON_POLICY`] defaults whenever the node does not set explicit
/// `Typography` / `Layout` padding overrides. Defers (`None`) when the node owns visual children
/// (ignoring `Display::None` children).
#[derive(Debug, Default, Clone, Copy)]
pub struct ButtonMeasureHook;

impl LeafMeasureHook for ButtonMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Button>(ctx.node)?;
        let size = row.size();
        let min_h = button_height(size);
        let pad_x = button_padding_x(size);
        let pad_y = button_padding_y(size);

        // `ResolvedTextStyle::default()` populates `DEFAULT_FONT_SIZE` and weight 400, so inspect
        // `Typography`'s explicit flags directly to avoid shadowing `BUTTON_POLICY` defaults.
        let typo = ctx.store.try_row::<Typography>(ctx.node);
        let font_size = typo
            .as_ref()
            .filter(|t| t.is_font_size_explicit() && t.font_size().is_finite() && t.font_size() > 0.0)
            .map(|t| t.font_size())
            .unwrap_or_else(|| button_font_size(size));
        let font_weight = typo
            .as_ref()
            .filter(|t| t.is_font_weight_explicit() && t.font_weight() > 0)
            .map(|t| t.font_weight())
            .unwrap_or(600);

        // `LeafMeasureHook` returns content-box dimensions (Taffy adds `Layout` padding + border),
        // so only top up default policy padding/min-height beyond what the node already sets.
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
        let extra_px = (pad_x * 2.0 - exp_px).max(0.0);
        let extra_py = (pad_y * 2.0 - exp_py).max(0.0);
        let min_content_w = (min_h - exp_px - exp_bw * 2.0).max(0.0);
        let min_content_h = (min_h - exp_py - exp_bw * 2.0).max(0.0);

        let outer_max_w = ctx
            .known_dimensions
            .width
            .map(clamp_non_neg)
            .or(match ctx.available_space.width {
                AvailableSpace::Definite(w) => Some(clamp_non_neg(w)),
                AvailableSpace::MinContent => Some(0.0),
                AvailableSpace::MaxContent => None,
            });
        let max_text_w = outer_max_w.map(|w| (w - extra_px).max(0.0));

        let mut style = ctx.resolved_text.in_store(ctx.store);
        style.font_size = font_size;
        style.font_weight = font_weight;

        let label = row.label();
        let (mut text_w, mut text_h) = if label.is_empty() {
            (0.0, font_size * 1.2)
        } else {
            let (w, h) = ctx.text_measurer.measure(label, &style, max_text_w);
            (clamp_non_neg(w), clamp_non_neg(h))
        };
        if row.loading() {
            // Preserve at least the label's size while loading so toggling `loading` never shifts layout.
            let (lw, lh) = ctx.text_measurer.measure("...", &style, max_text_w);
            text_w = text_w.max(clamp_non_neg(lw));
            text_h = text_h.max(clamp_non_neg(lh));
        }

        let intrinsic_w = (text_w + extra_px).max(min_content_w);
        let intrinsic_h = (text_h + extra_py).max(min_content_h);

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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_layout::LaidOutScene;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{register_core_tables, AlignItems, Display, Layout, Typography};

    use super::*;
    use crate::ButtonSize;

    #[test]
    fn button_measure_hook_computes_intrinsic_size_and_relayouts_on_label_or_size_change() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (sm, md, lg, custom_typo, padded, with_hidden) = {
            let mut tx = store.tx();
            let sm = tx.create();
            let md = tx.create();
            let lg = tx.create();
            let custom_typo = tx.create();
            let padded = tx.create();
            let with_hidden = tx.create();
            let hidden_child = tx.create();
            tx.set_children(
                NodeId::ROOT,
                &[sm, md, lg, custom_typo, padded, with_hidden],
            );
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(400.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Button>(sm).label("Save changes").size(ButtonSize::Sm);
            tx.edit::<Button>(md).label("Save changes").size(ButtonSize::Md);
            tx.edit::<Button>(lg).label("Save changes").size(ButtonSize::Lg);
            tx.edit::<Button>(custom_typo).label("Save changes").size(ButtonSize::Sm);
            tx.edit::<Typography>(custom_typo).font_size(24.0);
            tx.edit::<Button>(padded).label("Save").size(ButtonSize::Md);
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(14.0))
                .padding_right(Length::points(14.0))
                .padding_top(Length::points(8.0))
                .padding_bottom(Length::points(8.0));
            tx.edit::<Button>(with_hidden).label("Hidden child").size(ButtonSize::Md);
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);
            tx.commit_into(&mut changes);
            (sm, md, lg, custom_typo, padded, with_hidden)
        };

        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        });
        scene.register_measure_hook(Button::slot(), Arc::new(ButtonMeasureHook));
        scene.commit_frame(&store, &changes);

        let r_sm = scene.layout_of(sm).expect("sm rect");
        let r_md = scene.layout_of(md).expect("md rect");
        let r_lg = scene.layout_of(lg).expect("lg rect");
        let r_custom = scene.layout_of(custom_typo).expect("custom typo rect");
        let r_padded = scene.layout_of(padded).expect("padded rect");
        let r_hidden = scene.layout_of(with_hidden).expect("hidden-child rect");

        // Policy font size scales strictly Sm < Md < Lg (no dead branch shadowed by default 16px).
        assert!(r_sm.width < r_md.width && r_md.width < r_lg.width, "sm={r_sm:?} md={r_md:?} lg={r_lg:?}");
        assert!((r_md.height - button_height(ButtonSize::Md)).abs() < 0.01, "md={r_md:?}");
        // Explicit Typography::font_size(24.0) widens Sm beyond default Sm.
        assert!(r_custom.width > r_sm.width, "custom={r_custom:?} sm={r_sm:?}");
        // Explicit Layout padding equal to policy padding must NOT double-pad.
        let r_unpadded_save = {
            let mut tx = store.tx();
            let u = tx.create();
            tx.edit::<Button>(u).label("Save").size(ButtonSize::Md);
            tx.set_children(NodeId::ROOT, &[sm, md, lg, custom_typo, padded, with_hidden, u]);
            tx.commit_into(&mut changes);
            scene.commit_frame(&store, &changes);
            scene.layout_of(u).expect("unpadded save")
        };
        assert!(
            (r_padded.width - r_unpadded_save.width).abs() < 0.5,
            "explicit policy-matching padding must not double-pad: padded={r_padded:?} unpadded={r_unpadded_save:?}"
        );
        // Display::None child must NOT collapse Button to 0x0.
        assert!(
            r_hidden.width >= button_height(ButtonSize::Md) && r_hidden.height >= button_height(ButtonSize::Md),
            "hidden child must not collapse button: {r_hidden:?}"
        );

        // Toggling `loading = true` must NOT shrink the button's width (zero layout shift).
        let md_width_before = r_md.width;
        {
            let mut tx = store.tx();
            tx.edit::<Button>(md).loading(true);
            tx.commit_into(&mut changes);
        }
        let outcome = scene.commit_frame(&store, &changes);
        assert!(outcome.layout_ran, "loading change must mark layout dirty");
        let r_md_loading = scene.layout_of(md).expect("loading md rect");
        assert!(
            r_md_loading.width >= md_width_before - 0.01,
            "loading must preserve label width: before={md_width_before} after={r_md_loading:?}"
        );

        // Constrained parent width wraps/clamps measurement via AvailableSpace::Definite.
        let narrow = {
            let mut tx = store.tx();
            let container = tx.create();
            let b = tx.create();
            tx.edit::<Layout>(container)
                .width(Length::points(80.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Button>(b)
                .label("A very long button label that exceeds eighty pixels")
                .size(ButtonSize::Md);
            tx.set_children(container, &[b]);
            tx.set_children(NodeId::ROOT, &[container]);
            tx.commit_into(&mut changes);
            scene.commit_frame(&store, &changes);
            scene.layout_of(b).expect("narrow rect")
        };
        assert!(
            narrow.height > button_height(ButtonSize::Md),
            "Definite narrow available_space must wrap long label taller than single line: {narrow:?}"
        );
    }
}
