//! Pass-3 adversarial regression matrix on [`TaffyStoreLayout`] verified against Chrome Blink
//! (`P1-1`, `P1-2` #1-#5, `P2-1`, `P2-2`, `P2-3`).

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LeafMeasureContext, LeafMeasureHook, Size, SizeConstraints, TaffyStoreLayout,
    replaced_intrinsic_size,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::{
    Accessibility, AlignItems, AriaRole, BoxSizing, FlexDirection, GeneratedText, Layout,
    ListStylePosition, ListStyleType, Overflow, Position, TextContent, Typography, Visual,
};

const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

fn pad(tx: &mut Transaction<'_>, id: NodeId, v: f32) {
    tx.edit::<Layout>(id)
        .padding_top(px(v))
        .padding_right(px(v))
        .padding_bottom(px(v))
        .padding_left(px(v));
}

struct FixedReplaced(f32, f32);
impl LeafMeasureHook for FixedReplaced {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        replaced_intrinsic_size(self.0, self.1, ctx.known_dimensions, ctx.aspect_ratio)
    }
}

fn rect_wh(layout: &TaffyStoreLayout, id: NodeId) -> (f32, f32) {
    let r = layout.layout_of(id).expect("laid out");
    (r.width, r.height)
}

#[test]
fn pass3_column_clamp_oof_fixed_and_flexbox_spec_edge_cases() {
    // P1-1: `Position::Fixed` child in auto-height column must NOT count as in-flow.
    for fixed_max_h in [Some(150.0f32), None] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c1, f) = {
            let mut tx = store.tx();
            let (b, c1, f) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c1)
                .width(px(100.0))
                .height(px(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(f)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .width(px(50.0))
                .height(px(200.0));
            if let Some(mh) = fixed_max_h {
                tx.edit::<Layout>(f).max_height(px(mh));
            }
            tx.set_children(b, &[c1, f]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c1, f)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(rect_wh(&taffy, b), (200.0, 30.0), "P1-1 fixed_max_h={fixed_max_h:?} b");
        assert_eq!(rect_wh(&taffy, c1), (100.0, 30.0), "P1-1 c1");
        assert_eq!(rect_wh(&taffy, f), (50.0, fixed_max_h.unwrap_or(200.0)), "P1-1 f");
    }

    // P1-2 #1: `T3b_1` (`w: 100%; max-w: 100; max-h: 200; ar: 2`) & `T3b_2` (`min-w: 300`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c, g) = {
            let mut tx = store.tx();
            let (b, c, g) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c)
                .width(Length::percent(100.0))
                .max_width(px(100.0))
                .max_height(px(200.0))
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(g)
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis(px(0.0))
                .min_height(px(0.0));
            tx.set_children(b, &[c, g]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c, g)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, c), rect_wh(&taffy, g)),
            ((200.0, 50.0), (100.0, 50.0), (200.0, 0.0)),
            "T3b_1"
        );
    }
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let b = {
            let mut tx = store.tx();
            let (b, c, g) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c)
                .width(Length::percent(100.0))
                .min_width(px(300.0))
                .max_height(px(200.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(g)
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis(px(0.0))
                .min_height(px(0.0));
            tx.set_children(b, &[c, g]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            b
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(rect_wh(&taffy, b), (200.0, 150.0), "T3b_2");
    }

    // P1-2 #2: `T3c_2` — `aspect-ratio` container with `overflow: visible` and tall child `120px`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, card) = {
            let mut tx = store.tx();
            let (b, c1, card, tall) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c1)
                .width(px(200.0))
                .height(px(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(card)
                .flex_direction(FlexDirection::Column)
                .width(px(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(tall).width(px(100.0)).height(px(120.0)).flex_shrink(0.0);
            tx.set_children(card, &[tall]);
            tx.set_children(b, &[c1, card]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, card)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(rect_wh(&taffy, b), (200.0, 150.0), "T3c_2 explicit-width card parent b");
        // Upstream `taffy-0.17.0` `compute/flexbox.rs:863,1244` caps an explicit-width `aspect-ratio`
        // container item's own border-box height at its transferred ratio height (`100 / 2 = 50`)
        // while `column_clamp` preserves the outer column's content-based height (`b = 150`).
        assert_eq!(
            rect_wh(&taffy, card),
            (100.0, 50.0),
            "T3c_2 explicit-width card (upstream taffy-0.17.0 flexbox.rs:863/1244 cap)"
        );
        // Stretched (`width: auto`) `aspect-ratio` container with `overflow: visible` also gives
        // `card=(100, 120)` and `b=(100, 150)`.
        let (mut store2, mut changes2) = (NodeStore::new(), ChangeSet::default());
        let (b2, card2) = {
            let mut tx = store2.tx();
            let (b2, c1, card2, tall) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b2)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(100.0));
            tx.edit::<Layout>(c1)
                .width(px(100.0))
                .height(px(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(card2)
                .flex_direction(FlexDirection::Column)
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(tall).width(px(100.0)).height(px(120.0)).flex_shrink(0.0);
            tx.set_children(card2, &[tall]);
            tx.set_children(b2, &[c1, card2]);
            tx.set_children(NodeId::ROOT, &[b2]);
            tx.commit_into(&mut changes2);
            (b2, card2)
        };
        let mut taffy2 = TaffyStoreLayout::new();
        taffy2.sync_changes(&store2, &changes2);
        assert!(taffy2.compute_layout(&store2, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy2, b2), rect_wh(&taffy2, card2)),
            ((100.0, 150.0), (100.0, 120.0)),
            "T3c_2 stretched card"
        );
    }

    // P1-2 #3: `T3c_1` — `specified size suggestion` (`flex-basis: 0px; height: 20px; overflow: visible`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c2) = {
            let mut tx = store.tx();
            let (b, c1, c2, tall) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c1)
                .width(px(200.0))
                .height(px(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(c2)
                .flex_direction(FlexDirection::Column)
                .flex_basis(px(0.0))
                .height(px(20.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(tall).width(px(200.0)).height(px(60.0)).flex_shrink(0.0);
            tx.set_children(c2, &[tall]);
            tx.set_children(b, &[c1, c2]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c2)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, c2)),
            ((200.0, 50.0), (200.0, 20.0)),
            "T3c_1"
        );
    }

    // P1-2 #4: `T3_col_ar_overflow_hidden` — container own `aspect-ratio: 2` + `overflow: hidden`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let b = {
            let mut tx = store.tx();
            let (b, ch) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .aspect_ratio(Some(2.0));
            tx.edit::<Visual>(b).overflow_y(Overflow::Hidden);
            tx.edit::<Layout>(ch)
                .width(px(200.0))
                .height(px(300.0))
                .max_height(px(200.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[ch]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            b
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(rect_wh(&taffy, b), (200.0, 100.0), "T3_col_ar_overflow_hidden");
    }

    // P1-2 #5: Auto-height column re-run in `PerformLayout` (`measure_root`) must keep
    // `known_dimensions_are_definite.height = false` so sibling `height: 50%` stays indefinite (`0`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, pct_sib) = {
            let mut tx = store.tx();
            let (b, c1, pct_sib) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).flex_direction(FlexDirection::Column).width(px(200.0));
            tx.edit::<Layout>(c1)
                .width(px(200.0))
                .height(px(100.0))
                .max_height(px(40.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(pct_sib)
                .width(px(100.0))
                .height(Length::percent(50.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c1, pct_sib]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, pct_sib)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        let loose = SizeConstraints { min_w: 0.0, max_w: 402.0, min_h: 0.0, max_h: 874.0 };
        let m = taffy.measure_root(&store, b, loose, false);
        assert_eq!((m.width, m.height), (200.0, 40.0), "P1-2 #5 measure_root");
        // Lay `b` out directly as an auto-height root (`RootSizing::Intrinsic` -> `PerformLayout`
        // hits `intrinsic.rs:297`), verifying `pct_sib` stays indefinite (`0`) rather than `20`.
        let br = taffy
            .compute_subtree_layout(&store, b, (402.0, 874.0), false, 1.0, None)
            .expect("intrinsic root b");
        assert_eq!((br.width, br.height), (200.0, 40.0), "P1-2 #5 intrinsic root b");
        assert_eq!(rect_wh(&taffy, pct_sib), (100.0, 0.0), "P1-2 #5 pct_sib stays indefinite");
    }
}

#[test]
fn pass3_replaced_border_box_ratio_and_settled_width_markers_and_cache() {
    // P2-1: Replaced leaf `img(40x20)` with `border-box; pad: 10; min-h: 100; ar: 2` -> `(200, 100)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, img) = {
            let mut tx = store.tx();
            let (b, sib, img) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(sib).width(px(100.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(img)
                .box_sizing(BoxSizing::BorderBox)
                .min_height(px(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            pad(&mut tx, img, 10.0);
            tx.edit::<Visual>(img).opacity(1.0);
            tx.set_children(b, &[sib, img]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, img)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(rect_wh(&taffy, img), (200.0, 100.0), "P2-1 replaced border-box explicit ar");
        assert_eq!(rect_wh(&taffy, b), (200.0, 120.0), "P2-1 parent b");
    }

    // P2-2: Auto-width root column with width-dependent child AND direct outside list marker
    // propagates `direct_oof_markers` through `compute_column_with_settled_width`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (item, marker) = {
            let mut tx = store.tx();
            let (item, marker, body, cover) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(item).flex_direction(FlexDirection::Column);
            tx.edit::<Accessibility>(item).role(Some(AriaRole::ListItem));
            tx.edit::<Typography>(item)
                .list_style_type(ListStyleType::Disc)
                .list_style_position(ListStylePosition::Outside);
            tx.edit::<TextContent>(marker).generated(GeneratedText::ListMarker).text("•");
            tx.edit::<Layout>(body).width(px(100.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(cover)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(item, &[marker, body, cover]);
            tx.set_children(NodeId::ROOT, &[item]);
            tx.commit_into(&mut changes);
            (item, marker)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        let root_rect = taffy
            .compute_subtree_layout(&store, item, (402.0, 874.0), false, 1.0, None)
            .expect("intrinsic root item laid out");
        assert_eq!((root_rect.width, root_rect.height), (100.0, 70.0), "P2-2 root item size");
        let mr = taffy.layout_of(marker).expect("marker laid out");
        assert!(mr.width > 0.0 && mr.height > 0.0 && mr.x < 0.0, "P2-2 outside marker laid out: {mr:?}");
    }

    // P2-3: Indefinite-height row child with `known_dimensions.height = None` must not poison
    // definite-height cache lookups for the same node on subsequent passes.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (gp, p, c) = {
            let mut tx = store.tx();
            let (gp, sib, p, c) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(gp)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(200.0)).flex_shrink(0.0);
            tx.edit::<Layout>(p).flex_direction(FlexDirection::Row).flex_shrink(0.0);
            tx.edit::<Layout>(c)
                .height(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(p, &[c]);
            tx.set_children(gp, &[sib, p]);
            tx.set_children(NodeId::ROOT, &[gp]);
            tx.commit_into(&mut changes);
            (gp, p, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        let vp = Viewport { width: 1000.0, height: 300.0, scale_factor: 1.0 };
        assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
        assert_eq!(rect_wh(&taffy, gp), (30.0, 200.0), "P2-3 gp");
        assert_eq!(rect_wh(&taffy, p), (0.0, 200.0), "P2-3 p");
        assert_eq!(rect_wh(&taffy, c), (400.0, 200.0), "P2-3 c");
    }
}
