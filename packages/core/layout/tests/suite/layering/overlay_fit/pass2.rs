//! Pass-2 adversarial regression matrix on [`TaffyStoreLayout`] verified against headless Chrome
//! Blink reference measurements (`P1-1`, `P1-2`, `P1-3`, `P1-4`, `P2-1`, `P2-2`).

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LeafMeasureContext, LeafMeasureHook, Size, SizeConstraints, TaffyStoreLayout,
    replaced_intrinsic_size,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, RowPatch, Transaction};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AlignItems, Display, FlexDirection, Layout, Position, Responsive, Visual,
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
fn pass2_ratio_transfer_and_min_size_parity() {
    // P1-1: `P1c_def_row` — definite row width: 200, child flex-grow: 1; min-h: 50; ar: 2.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .width(px(200.0));
            tx.edit::<Layout>(c)
                .flex_grow(1.0)
                .flex_shrink(0.0)
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0));
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(rect_wh(&taffy, c), (200.0, 100.0), "P1c_def_row");
    }

    // P1-1: `P1c_row_grow1_minh50_ar2_fit` — fit-content col with stretched row containing grow+min-h+ar.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, sib, row, c) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(200.0)).height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(row).flex_direction(FlexDirection::Row).flex_shrink(0.0);
            tx.edit::<Layout>(c)
                .flex_grow(1.0)
                .flex_shrink(0.0)
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0));
            tx.set_children(row, &[c]);
            tx.set_children(b, &[sib, row]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, c)),
            ((208.0, 138.0), (200.0, 100.0)),
            "P1c_row_grow1_minh50_ar2_fit"
        );
    }

    // P2-1: `P1d_flexstart_minw140_minh50_ar2` — dual min-width + min-height ratio transfer.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c)
                .min_width(px(140.0))
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, c)),
            ((148.0, 108.0), (140.0, 70.0)),
            "P1d_flexstart_minw140_minh50_ar2"
        );
    }

    // P2-1: `C5a_rep_indef_row_minh50` & `C5f_rep_pct100_minh80`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).min_height(px(50.0)).flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(20.0, 10.0)));
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, c)),
            ((138.0, 108.0), (100.0, 100.0)),
            "C5a_rep_indef_row_minh50"
        );
    }
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c)
                .width(Length::percent(100.0))
                .min_height(px(80.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, c)),
            ((168.0, 118.0), (160.0, 80.0)),
            "C5f_rep_pct100_minh80"
        );
    }
}

#[test]
fn pass2_measure_root_and_responsive_display_max_height_clamps() {
    // P1-2: `M1_measure_root_fit_content` (loose ROOT, loose card, ideal card).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let card = {
            let mut tx = store.tx();
            let (card, sib, cover) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(card).flex_direction(FlexDirection::Column).flex_shrink(0.0);
            pad(&mut tx, card, 4.0);
            tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(cover)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(card, &[sib, cover]);
            tx.set_children(NodeId::ROOT, &[card]);
            tx.commit_into(&mut changes);
            card
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        let loose = SizeConstraints { min_w: 0.0, max_w: 402.0, min_h: 0.0, max_h: 874.0 };
        let m_root = taffy.measure_root(&store, NodeId::ROOT, loose, false);
        let m_card = taffy.measure_root(&store, card, loose, false);
        let m_ideal = taffy.measure_root(&store, card, loose, true);
        assert_eq!((m_root.width, m_root.height), (108.0, 88.0), "M1 loose ROOT");
        assert_eq!((m_card.width, m_card.height), (108.0, 88.0), "M1 loose card");
        assert_eq!((m_ideal.width, m_ideal.height), (108.0, 88.0), "M1 ideal card");
    }

    // P1-3: `R1_base_display_none_media_flex`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, cover) = {
            let mut tx = store.tx();
            let (b, sib, cover) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(cover)
                .display(Display::None)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            let mut patch = RowPatch::new();
            patch.set(Layout::DISPLAY, Display::Flex);
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(300)),
                patch,
            )]);
            tx.edit::<Responsive>(cover).style_rules(Some(&rules));
            tx.set_children(b, &[sib, cover]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, cover)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, cover)),
            ((108.0, 88.0), (100.0, 50.0)),
            "R1 at 402x874"
        );
        let narrow = Viewport { width: 200.0, height: 874.0, scale_factor: 1.0 };
        assert!(taffy.compute_layout(&store, NodeId::ROOT, narrow));
        assert_eq!(rect_wh(&taffy, b), (108.0, 38.0), "R1 at 200x874");
    }

    // P1-4: `C1a`, `C1b`, `C1c`, `C5d`, `C7b`, `P5_responsive_max_height_30`.
    enum C2Kind {
        ArLeaf,
        FixedH100,
        Replaced,
        ArContainer,
    }
    for (name, kind) in [
        ("C1a", C2Kind::ArLeaf),
        ("C1b", C2Kind::FixedH100),
        ("C5d", C2Kind::Replaced),
        ("C7b", C2Kind::ArContainer),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c1, c2) = {
            let mut tx = store.tx();
            let (b, c1, inner, c2) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(c1)
                .flex_direction(FlexDirection::Column)
                .width(px(100.0))
                .flex_basis(px(0.0))
                .min_height(px(0.0))
                .flex_grow(1.0)
                .flex_shrink(1.0);
            tx.edit::<Layout>(inner).width(px(100.0)).height(px(60.0)).flex_shrink(0.0);
            tx.set_children(c1, &[inner]);
            tx.edit::<Layout>(c2)
                .width(Length::percent(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            match kind {
                C2Kind::ArLeaf => {
                    tx.edit::<Layout>(c2).aspect_ratio(Some(2.0));
                }
                C2Kind::FixedH100 => {
                    tx.edit::<Layout>(c2).height(px(100.0));
                }
                C2Kind::Replaced => {
                    tx.edit::<Visual>(c2).opacity(1.0);
                }
                C2Kind::ArContainer => {
                    let sub = tx.create();
                    tx.edit::<Layout>(c2)
                        .flex_direction(FlexDirection::Column)
                        .aspect_ratio(Some(2.0));
                    tx.edit::<Layout>(sub).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
                    tx.set_children(c2, &[sub]);
                }
            }
            tx.set_children(b, &[c1, c2]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c1, c2)
        };
        let mut taffy = TaffyStoreLayout::new();
        if matches!(kind, C2Kind::Replaced) {
            taffy.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        }
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, c1), rect_wh(&taffy, c2)),
            ((108.0, 38.0), (100.0, 0.0), (100.0, 30.0)),
            "{name}"
        );
    }

    // `C1c_fixed_h100_maxh30` (both `compute_layout` and `measure_root`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c1, c2) = {
            let mut tx = store.tx();
            let (b, c1, c2) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(c1).width(px(100.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c2)
                .width(px(100.0))
                .height(px(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c1, c2]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c1, c2)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, c1), rect_wh(&taffy, c2)),
            ((108.0, 58.0), (100.0, 20.0), (100.0, 30.0)),
            "C1c_fixed_h100_maxh30"
        );
        let loose = SizeConstraints { min_w: 0.0, max_w: 402.0, min_h: 0.0, max_h: 874.0 };
        let m = taffy.measure_root(&store, b, loose, false);
        assert_eq!((m.width, m.height), (108.0, 58.0), "C1c measure_root");
    }

    // `P5_responsive_max_height_30`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, cover) = {
            let mut tx = store.tx();
            let (b, sib, cover) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(cover)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            let mut patch = RowPatch::new();
            patch.set(Layout::MAX_HEIGHT, px(30.0));
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(300)),
                patch,
            )]);
            tx.edit::<Responsive>(cover).style_rules(Some(&rules));
            tx.set_children(b, &[sib, cover]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, cover)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(
            (rect_wh(&taffy, b), rect_wh(&taffy, cover)),
            ((108.0, 68.0), (100.0, 30.0)),
            "P5_responsive_max_height_30"
        );
    }
}
