//! Opt-in zero-allocation [`LeafMeasureHook`] for standalone [`Select`] (`nv.select`) nodes.

use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, LineWidths, Size};
use nativeview_tables::tables::has_visual_children;

use crate::{Select, select_shows_placeholder};
use crate::policy::{
    select_default_height, select_font_size, select_min_width, select_preferred_width,
};

/// Zero-allocation intrinsic [`LeafMeasureHook`] for standalone [`Select`] (`nv.select`) nodes.
///
/// Sizes the trigger to its content: the widest `sizing_labels` line (every option label), and
/// `placeholder` while no option is selected, plus the default horizontal padding, chevron and gap from
/// [`crate::policy::SELECT_POLICY`], floored at `SELECT_MIN_WIDTH_PX`, at the policy trigger
/// height. Width clamps to a definite `available_space` and falls to the floor under
/// `AvailableSpace::MinContent`; known dimensions win, explicit `Layout` padding replaces the
/// default padding, and the hook defers (`None`) when the node has visual children (ignoring
/// `Display::None` children). Native host measurers (`nv/select/state.hpp`) apply the same rule.
#[derive(Debug, Default, Clone, Copy)]
pub struct SelectMeasureHook;

impl LeafMeasureHook for SelectMeasureHook {
    #[inline]
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Select>(ctx.node)?;
        let (font_size, font_weight) = ctx.authored_font_or(select_font_size(), 400);
        let mut style = ctx.resolved_text.in_store(ctx.store);
        style.font_size = font_size;
        style.font_weight = font_weight;
        let labels = ctx.measure_lines(row.sizing_labels(), &style);
        // The placeholder only shows (and so only sizes the trigger) without a valid selection.
        let placeholder = if select_shows_placeholder(row.selected_index().raw(), labels.count) {
            ctx.measure_lines(row.placeholder(), &style)
        } else {
            LineWidths::default()
        };
        let text_w = labels.max_width.max(placeholder.max_width);
        let text_h = labels.max_height.max(placeholder.max_height);
        let insets = ctx.insets();
        Some(ctx.clamped_box(
            select_preferred_width(text_w, insets.x(), insets.padding_x),
            select_default_height().max(text_h + insets.y()),
            select_min_width(),
        ))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_layout::{
        AvailableSpace, HeuristicTextMeasurer, LaidOutScene, ResolvedTextStyle, TextMeasurer,
    };
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{
        AlignItems, Display, Layout, TextContent, Typography, Visual, register_core_tables,
    };

    use super::*;
    use crate::policy::{select_chevron_gap, select_chevron_size, select_padding_x};
    use crate::{SelectIndex, SelectOptionItem, SelectOptions, SelectValue};

    /// Heuristic width of `text` at `font_size` (what `LaidOutScene` measures with by default).
    fn text_w(text: &str, font_size: f32) -> f32 {
        let resolved = ResolvedTextStyle::default();
        let store = NodeStore::new();
        let mut style = resolved.in_store(&store);
        style.font_size = font_size;
        HeuristicTextMeasurer.measure(text, &style, None).0.ceil()
    }

    fn chrome() -> f32 {
        select_padding_x() * 2.0 + select_chevron_size() + select_chevron_gap()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn select_measure_hook_fits_content_clamps_and_defers_to_children() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let long = "United States of America";
        let [bare, labelled, tiny, explicit_sz, padded, big_font, with_hidden, with_visual, narrow_box, narrow] = {
            let mut tx = store.tx();
            let ids: [NodeId; 10] = core::array::from_fn(|_| tx.create());
            let [bare, labelled, tiny, explicit_sz, padded, big_font, with_hidden, with_visual, narrow_box, narrow] = ids;
            let hidden_child = tx.create();
            let visual_child = tx.create();

            tx.set_children(NodeId::ROOT, &[bare, labelled, tiny, explicit_sz, padded, big_font, with_hidden, with_visual, narrow_box]);
            tx.set_children(narrow_box, &[narrow]);
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(800.0))
                .height(Length::points(800.0))
                .align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(narrow_box)
                .width(Length::points(120.0))
                .align_items(AlignItems::FlexStart);

            tx.edit::<Select>(bare).placeholder("Choose");
            let options = SelectOptions::new(vec![
                SelectOptionItem::new("de", "Germany"),
                SelectOptionItem::new("us", long),
            ]);
            SelectValue {
                sizing_labels: options.sizing_labels(),
                options: Some(options),
                selected_index: SelectIndex(0),
                placeholder: "Country".to_owned(),
                ..SelectValue::default()
            }
            .write(&mut tx, labelled);
            tx.edit::<Select>(narrow).placeholder("Choose").sizing_labels(&format!("Germany\n{long}"));
            tx.edit::<Select>(tiny)
                .sizing_labels("A\nB")
                .selected_index(SelectIndex(1))
                .placeholder("A placeholder only shown without a selection");

            tx.edit::<Select>(explicit_sz).placeholder("Explicit");
            tx.edit::<Layout>(explicit_sz)
                .width(Length::points(240.0))
                .height(Length::points(44.0));

            tx.edit::<Select>(padded).placeholder("Padded");
            tx.edit::<Layout>(padded)
                .padding_left(Length::points(16.0))
                .padding_right(Length::points(16.0))
                .padding_top(Length::points(4.0))
                .padding_bottom(Length::points(4.0));
            tx.edit::<Visual>(padded).border_width(2.0);

            tx.edit::<Select>(big_font).placeholder("Big");
            tx.edit::<Typography>(big_font).font_size(40.0);

            tx.edit::<Select>(with_hidden).placeholder("Hidden");
            tx.edit::<Layout>(hidden_child).display(Display::None);
            tx.set_children(with_hidden, &[hidden_child]);

            tx.edit::<Select>(with_visual).placeholder("Visual");
            tx.edit::<Layout>(visual_child)
                .width(Length::points(52.0))
                .height(Length::points(22.0));
            tx.edit::<TextContent>(visual_child).text("c");
            tx.set_children(with_visual, &[visual_child]);

            tx.commit_into(&mut changes);
            ids
        };

        let mut scene = LaidOutScene::default();
        scene.set_viewport(Viewport { width: 800.0, height: 800.0, scale_factor: 1.0 });
        scene.register_measure_hook(Select::slot(), Arc::new(SelectMeasureHook));
        scene.commit_frame(&store, &changes);
        let rect = |n| scene.layout_of(n).expect("laid out");
        let def_h = select_default_height();

        // Placeholder only: its text plus padding, chevron and gap, at the policy height.
        let r = rect(bare);
        assert!(close(r.width, text_w("Choose", 14.0) + chrome()) && close(r.height, def_h), "{r:?}");
        // The widest option label, not the placeholder or selected label, sets the width.
        let r = rect(labelled);
        assert!(close(r.width, text_w(long, 14.0) + chrome()), "{r:?}");
        // Short content floors at the minimum width; a selected trigger ignores its placeholder.
        assert!(close(rect(tiny).width, select_min_width()), "{:?}", rect(tiny));
        // Known dimensions win.
        let r = rect(explicit_sz);
        assert!(close(r.width, 240.0) && close(r.height, 44.0), "{r:?}");
        // Explicit padding replaces the default padding; the border adds outside the content box.
        let r = rect(padded);
        let padded_w = text_w("Padded", 14.0) + select_chevron_size() + select_chevron_gap() + 32.0 + 4.0;
        assert!(close(r.width, padded_w) && close(r.height, def_h), "{r:?}");
        // Authored font size measures the label at that size and grows the height past the policy.
        let r = rect(big_font);
        assert!(close(r.width, text_w("Big", 40.0) + chrome()) && r.height > def_h, "{r:?}");
        // Hidden children do not defer; visual children do.
        assert!(close(rect(with_hidden).width, text_w("Hidden", 14.0) + chrome()), "{:?}", rect(with_hidden));
        let r = rect(with_visual);
        assert!(close(r.width, 52.0) && close(r.height, 22.0), "{r:?}");
        // A definite narrower container clamps the width.
        let r = rect(narrow);
        assert!(close(r.width, 120.0), "{r:?}");

        // MinContent falls to the floor minus explicit padding and border.
        let measurer = HeuristicTextMeasurer;
        let resolved = ResolvedTextStyle::default();
        let min_content = |node| {
            SelectMeasureHook
                .measure(&LeafMeasureContext {
                    store: &store,
                    node,
                    known_dimensions: Size { width: None, height: None },
                    available_space: Size { width: AvailableSpace::MinContent, height: AvailableSpace::MaxContent },
                    text_measurer: &measurer,
                    resolved_text: &resolved,
                    aspect_ratio: None,
                })
                .expect("MinContent")
        };
        assert!(close(min_content(labelled).width, select_min_width()));
        assert!(close(min_content(padded).width, select_min_width() - 32.0 - 4.0));
    }

    #[test]
    fn sizing_labels_lists_every_option_label() {
        let options = SelectOptions::new(vec![
            SelectOptionItem::new("a", "Rust"),
            SelectOptionItem::new("b", "Type\nScript"),
            SelectOptionItem::new("c", ""),
        ]);
        assert_eq!(options.sizing_labels(), "Rust\nType Script\n");
        assert_eq!(SelectOptions::new(Vec::new()).sizing_labels(), "");
    }
}
