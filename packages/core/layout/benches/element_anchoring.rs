//! Criterion micro-benchmark measuring in-tree element anchoring, subtree `anchor_scope`,
//! and `anchor-fill` resolution overhead in `TaffyStoreLayout`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_engine::Viewport;
    use nativeview_layout::TaffyStoreLayout;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        AnchorFlags, AnchorPlacement, AnchorSizeMatch, FlexDirection, Layout, Position, Responsive,
        register_core_tables,
    };

    const VP: Viewport = Viewport {
        width: 1200.0,
        height: 800.0,
        scale_factor: 1.0,
    };

    fn bench_element_anchoring(c: &mut Criterion) {
        register_core_tables();
        let mut group = c.benchmark_group("element_anchoring");

        // 1. Tab bar retargeting an `anchor-fill` pill between two tabs.
        {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let (tabs, pill) = {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
                tx.edit::<Responsive>(NodeId::ROOT).anchor_flags(AnchorFlags::SCOPE_ALL);
                let mut tabs = Vec::with_capacity(8);
                for i in 0..8 {
                    let t = tx.create();
                    tx.edit::<Layout>(t)
                        .width(Length::points(72.0 + (i as f32) * 12.0))
                        .height(Length::points(36.0));
                    if i == 0 {
                        tx.edit::<Responsive>(t).anchor_name("active-tab");
                    }
                    tabs.push(t);
                }
                let pill = tx.create();
                tx.edit::<Layout>(pill)
                    .position(Position::Absolute)
                    .width(Length::points(10.0))
                    .height(Length::points(10.0));
                tx.edit::<Responsive>(pill)
                    .anchor_target("active-tab")
                    .anchor_placement(AnchorPlacement::Inset)
                    .anchor_size_match(AnchorSizeMatch::Both);
                let mut children = tabs.clone();
                children.push(pill);
                tx.set_children(NodeId::ROOT, &children);
                tx.commit_into(&mut changes);
                (tabs, pill)
            };
            let mut layout = TaffyStoreLayout::new();
            layout.sync_changes(&store, &changes);
            assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

            let mut active = 0usize;
            group.bench_function("tab_bar_anchor_fill_retarget", |b| {
                b.iter(|| {
                    let next = (active + 1) % tabs.len();
                    {
                        let mut tx = store.tx();
                        tx.edit::<Responsive>(tabs[active]).anchor_name("");
                        tx.edit::<Responsive>(tabs[next]).anchor_name("active-tab");
                        tx.commit_into(&mut changes);
                    }
                    active = next;
                    layout.sync_changes(&store, &changes);
                    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
                    black_box(layout.layout_of(pill));
                })
            });
        }

        // 2. 16 scoped cards (`anchor_scope: all`) each with a local anchor + anchored badge.
        {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let (first_avatar, last_badge) = {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
                let mut cards = Vec::with_capacity(16);
                let mut first_avatar = NodeId::NULL;
                let mut last_badge = NodeId::NULL;
                for i in 0..16 {
                    let card = tx.create();
                    tx.edit::<Layout>(card)
                        .width(Length::points(320.0))
                        .height(Length::points(48.0));
                    tx.edit::<Responsive>(card).anchor_flags(AnchorFlags::SCOPE_ALL);
                    let avatar = tx.create();
                    tx.edit::<Layout>(avatar)
                        .width(Length::points(36.0))
                        .height(Length::points(36.0));
                    tx.edit::<Responsive>(avatar).anchor_name("avatar");
                    let badge = tx.create();
                    tx.edit::<Layout>(badge)
                        .position(Position::Absolute)
                        .width(Length::points(12.0))
                        .height(Length::points(12.0));
                    tx.edit::<Responsive>(badge)
                        .anchor_target("avatar")
                        .anchor_placement(AnchorPlacement::TopEnd)
                        .anchor_offset_px(4.0)
                        .anchor_flags(AnchorFlags::FLIP | AnchorFlags::SHIFT);
                    tx.set_children(card, &[avatar, badge]);
                    if i == 0 {
                        first_avatar = avatar;
                    }
                    last_badge = badge;
                    cards.push(card);
                }
                tx.set_children(NodeId::ROOT, &cards);
                tx.commit_into(&mut changes);
                (first_avatar, last_badge)
            };
            let mut layout = TaffyStoreLayout::new();
            layout.sync_changes(&store, &changes);
            assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

            let mut tick = 0usize;
            group.bench_function("scoped_16_cards_relayout", |b| {
                b.iter(|| {
                    tick += 1;
                    let w = 32.0 + (tick % 16) as f32;
                    {
                        let mut tx = store.tx();
                        tx.edit::<Layout>(first_avatar).width(Length::points(w));
                        tx.commit_into(&mut changes);
                    }
                    layout.sync_changes(&store, &changes);
                    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
                    black_box(layout.layout_of(last_badge));
                })
            });
        }

        group.finish();
    }

    criterion_group!(benches, bench_element_anchoring);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
