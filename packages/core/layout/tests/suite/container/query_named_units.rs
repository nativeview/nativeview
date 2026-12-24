//! Native CSS `@container <name> (...)` named containers and container-relative length units
//! (`cqw` / `cqh` / `cqi` / `cqb`) in `TaffyStoreLayout` and `LaidOutScene::StyleCascade`.

use crate::cq_harness::{Harness, VIEWPORT, container};
use nativeview_abi::Dimension;
use nativeview_engine::Viewport;
use nativeview_layout::LaidOutScene;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{ContainerType, FlexDirection, Layout, Responsive, Visual};

fn vp(width: f32, height: f32) -> Viewport {
    Viewport { width, height, ..VIEWPORT }
}

#[test]
fn named_container_skips_inner_containers_and_matches_by_name() {
    let mut h = Harness::default();
    let (shell, card, leaf_shell, leaf_card, leaf_nearest, leaf_missing) = h.commit(|tx| {
        let shell = container(tx, ContainerType::InlineSize, Length::points(600.0));
        tx.edit::<Responsive>(shell).container_name("shell");

        let card = container(tx, ContainerType::InlineSize, Length::points(300.0));
        tx.edit::<Responsive>(card).container_name("card");

        let unnamed = container(tx, ContainerType::InlineSize, Length::points(200.0));

        let make_leaf = |tx: &mut Transaction<'_>, rules: Vec<StyleRule>| {
            let n = tx.create();
            tx.edit::<Layout>(n).width(Length::points(10.0)).height(Length::points(10.0));
            tx.edit::<Responsive>(n).style_rules(Some(&StyleRules::new(rules)));
            n
        };

        let leaf_shell = make_leaf(
            tx,
            vec![StyleRule::new(
                RulePredicate::named_container("shell", ContainerQuery::min_width(500)),
                RowPatch::new().width(Dimension::Points(111.0)),
            )],
        );
        let leaf_card = make_leaf(
            tx,
            vec![StyleRule::new(
                RulePredicate::named_container("card", ContainerQuery::width_range(250, 350)),
                RowPatch::new().width(Dimension::Points(222.0)),
            )],
        );
        let leaf_nearest = make_leaf(
            tx,
            vec![StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(250)),
                RowPatch::new().width(Dimension::Points(333.0)),
            )],
        );
        let leaf_missing = make_leaf(
            tx,
            vec![StyleRule::new(
                RulePredicate::named_container("nonexistent", ContainerQuery::min_width(1)),
                RowPatch::new().width(Dimension::Points(444.0)),
            )],
        );

        tx.set_children(unnamed, &[leaf_shell, leaf_card, leaf_nearest, leaf_missing]);
        tx.set_children(card, &[unnamed]);
        tx.set_children(shell, &[card]);
        tx.set_children(NodeId::ROOT, &[shell]);
        (shell, card, leaf_shell, leaf_card, leaf_nearest, leaf_missing)
    });

    assert_eq!(h.width(leaf_shell), 111.0);
    assert_eq!(h.width(leaf_card), 222.0);
    assert_eq!(h.width(leaf_nearest), 333.0);
    assert_eq!(h.width(leaf_missing), 10.0);

    // Resizing outer named `"shell"` below 500px updates `leaf_shell` even through fixed-width inner containers.
    h.commit(|tx| {
        tx.edit::<Layout>(shell).width(Length::points(400.0));
    });
    assert_eq!(h.width(leaf_shell), 10.0);
    assert_eq!(h.width(leaf_card), 222.0);

    // Restoring `"shell"` width and renaming `"card"` live updates both accurately.
    h.commit(|tx| {
        tx.edit::<Layout>(shell).width(Length::points(600.0));
        tx.edit::<Responsive>(card).container_name("renamed");
    });
    assert_eq!(h.width(leaf_shell), 111.0);
    assert_eq!(h.width(leaf_card), 10.0);
}

#[test]
fn named_height_query_skips_same_name_inline_size_to_enclosing_size_container() {
    let mut h = Harness::default();
    let (outer, leaf) = h.commit(|tx| {
        let outer = container(tx, ContainerType::Size, Length::points(500.0));
        tx.edit::<Layout>(outer).height(Length::points(400.0));
        tx.edit::<Responsive>(outer).container_name("panel");

        let inner = container(tx, ContainerType::InlineSize, Length::points(250.0));
        tx.edit::<Responsive>(inner).container_name("panel");

        let leaf = tx.create();
        tx.edit::<Layout>(leaf).width(Length::points(20.0)).height(Length::points(20.0));
        tx.edit::<Responsive>(leaf).style_rules(Some(&StyleRules::new(vec![
            // Width-only matches inner `panel` (250px -> matches max_width(300)).
            StyleRule::new(
                RulePredicate::named_container("panel", ContainerQuery::max_width(300)),
                RowPatch::new().width(Dimension::Points(80.0)),
            ),
            // Height query skips inline-size `panel`, resolves outer `size` `panel` (500x400).
            StyleRule::new(
                RulePredicate::named_container("panel", ContainerQuery::min_height(350)),
                RowPatch::new().height(Dimension::Points(90.0)),
            ),
        ])));
        tx.set_children(inner, &[leaf]);
        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer]);
        (outer, leaf)
    });

    assert_eq!(h.width(leaf), 80.0);
    assert_eq!(h.rect(leaf).height, 90.0);

    h.commit(|tx| {
        tx.edit::<Layout>(outer).height(Length::points(300.0));
    });
    assert_eq!(h.width(leaf), 80.0);
    assert_eq!(h.rect(leaf).height, 20.0);
}

#[test]
fn named_container_visual_overrides_resolve_through_style_cascade() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let shell = tx.create();
    let inner = tx.create();
    let leaf = tx.create();
    tx.edit::<Layout>(shell)
        .container_type(ContainerType::InlineSize)
        .width(Length::points(600.0))
        .height(Length::points(200.0));
    tx.edit::<Responsive>(shell).container_name("shell");
    tx.edit::<Layout>(inner)
        .container_type(ContainerType::InlineSize)
        .width(Length::points(200.0))
        .height(Length::points(100.0));
    tx.edit::<Layout>(leaf).width(Length::points(50.0)).height(Length::points(50.0));
    tx.edit::<Visual>(leaf).opacity(1.0);
    tx.edit::<Responsive>(leaf).style_rules(Some(&StyleRules::new(vec![
        StyleRule::new(
            RulePredicate::named_container("shell", ContainerQuery::min_width(500)),
            RowPatch::new().opacity(0.25),
        ),
    ])));
    tx.set_children(inner, &[leaf]);
    tx.set_children(shell, &[inner]);
    tx.set_children(NodeId::ROOT, &[shell]);
    tx.commit_into(&mut changes);

    let mut scene = LaidOutScene::default();
    scene.layout_engine_mut().sync_changes(&store, &changes);
    scene.layout_engine_mut().compute_layout(&store, NodeId::ROOT, VIEWPORT);
    assert_eq!(scene.effective_visual(&store, leaf).opacity, 0.25);

    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(shell).width(Length::points(400.0));
    tx.commit_into(&mut changes);
    scene.layout_engine_mut().sync_changes(&store, &changes);
    scene.layout_engine_mut().compute_layout(&store, NodeId::ROOT, VIEWPORT);
    assert_eq!(scene.effective_visual(&store, leaf).opacity, 1.0);
}

#[test]
fn container_units_resolve_against_inline_size_and_size_containers_with_viewport_fallback() {
    let mut h = Harness::default();
    // Viewport is 1000 x 800.
    let (inline_c, size_c, a, b, gap_box) = h.commit(|tx| {
        let inline_c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        let a = tx.create();
        // Inside inline-size container (600px wide): cqw/cqi use 600, cqh/cqb fall back to viewport height 800.
        tx.edit::<Layout>(a)
            .width(Length::cqw(50.0))
            .height(Length::cqh(25.0))
            .padding_left(Length::cqi(10.0))
            .margin_top(Length::cqb(5.0));

        let size_c = container(tx, ContainerType::Size, Length::points(400.0));
        tx.edit::<Layout>(size_c).height(Length::points(300.0));
        let b = tx.create();
        // Inside size container (400x300): all 4 resolve against container content box.
        tx.edit::<Layout>(b)
            .width(Length::cqi(50.0))
            .height(Length::cqb(50.0));

        let gap_box = tx.create();
        tx.edit::<Layout>(gap_box)
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::cqw(10.0));
        let g1 = tx.create();
        let g2 = tx.create();
        tx.edit::<Layout>(g1).width(Length::points(10.0)).height(Length::points(10.0));
        tx.edit::<Layout>(g2).width(Length::points(10.0)).height(Length::points(10.0));
        tx.set_children(gap_box, &[g1, g2]);

        tx.set_children(inline_c, &[a]);
        tx.set_children(size_c, &[b, gap_box]);
        tx.set_children(NodeId::ROOT, &[inline_c, size_c]);
        (inline_c, size_c, a, b, gap_box)
    });

    assert_eq!(h.rect(a).width, 300.0); // 50cqw of 600
    assert_eq!(h.rect(a).height, 200.0); // 25cqh fallback to viewport height 800
    assert_eq!(h.rect(a).y, 40.0); // margin-top 5cqb fallback to viewport height 800

    assert_eq!(h.rect(b).width, 200.0); // 50cqi of 400
    assert_eq!(h.rect(b).height, 150.0); // 50cqb of 300
    // Two 10px boxes + 10cqw (40px) gap = 60px wide row.
    let g2 = h.store.children(gap_box)[1];
    assert_eq!(h.rect(g2).x - h.rect(gap_box).x, 50.0);

    // Resizing containers updates cqw/cqh/cqi/cqb immediately.
    h.commit(|tx| {
        tx.edit::<Layout>(inline_c).width(Length::points(500.0));
        tx.edit::<Layout>(size_c)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
    });
    assert_eq!(h.rect(a).width, 250.0);
    assert_eq!(h.rect(b).width, 100.0);
    assert_eq!(h.rect(b).height, 50.0);
    assert_eq!(h.rect(g2).x - h.rect(gap_box).x, 30.0); // 10 + 10% of 200
}

#[test]
fn container_units_outside_container_update_on_viewport_resize_through_fixed_wrapper() {
    let mut h = Harness::default();
    let leaf = h.commit(|tx| {
        // Fixed-width non-container wrapper: must NOT serve stale cache on viewport resize!
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper)
            .width(Length::points(400.0))
            .height(Length::points(400.0));
        let leaf = tx.create();
        tx.edit::<Layout>(leaf)
            .width(Length::cqw(25.0))
            .height(Length::cqh(25.0));
        tx.set_children(wrapper, &[leaf]);
        tx.set_children(NodeId::ROOT, &[wrapper]);
        leaf
    });

    assert_eq!(h.rect(leaf).width, 250.0); // 25% of 1000
    assert_eq!(h.rect(leaf).height, 200.0); // 25% of 800

    assert!(h.relayout(vp(800.0, 600.0)));
    assert_eq!(h.rect(leaf).width, 200.0); // 25% of 800
    assert_eq!(h.rect(leaf).height, 150.0); // 25% of 600
}

#[test]
fn mutating_existing_responsive_node_to_add_cq_unit_rebuilds_subtree_flag() {
    use nativeview_tables::media::MediaQuery;

    let mut h = Harness::default();
    let leaf = h.commit(|tx| {
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper)
            .width(Length::points(400.0))
            .height(Length::points(400.0));
        let leaf = tx.create();
        tx.edit::<Layout>(leaf)
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        // Node already has a `Responsive` row before gaining `cqw`.
        tx.edit::<Responsive>(leaf)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(1200)),
                RowPatch::new().opacity(0.5),
            )])));
        tx.set_children(wrapper, &[leaf]);
        tx.set_children(NodeId::ROOT, &[wrapper]);
        leaf
    });
    assert_eq!(h.rect(leaf).width, 50.0);

    // Mutate existing Responsive node to use 25cqw, then resize viewport without crossing media breakpoint.
    h.commit(|tx| {
        tx.edit::<Layout>(leaf).width(Length::cqw(25.0));
    });
    assert_eq!(h.rect(leaf).width, 250.0); // 25% of 1000
    assert!(h.relayout(vp(800.0, 600.0)));
    assert_eq!(h.rect(leaf).width, 200.0); // 25% of 800 (wrapper cache must not be stale)
}

#[test]
fn named_inline_size_container_content_height_change_does_not_bump_responsive_epoch() {
    use nativeview_layout::StoreLayoutEngine;

    let mut h = Harness::default();
    let child = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        tx.edit::<Responsive>(c).container_name("shell");
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(100.0))
            .height(Length::points(50.0));
        tx.edit::<Responsive>(child).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::named_container("shell", ContainerQuery::min_width(500)),
                RowPatch::new().opacity(0.8),
            ),
        ])));
        tx.set_children(c, &[child]);
        tx.set_children(NodeId::ROOT, &[c]);
        child
    });

    let epoch_before = h.layout.responsive_epoch();
    // Changing uncontained content height inside a named `InlineSize` container must NOT bump responsive_epoch.
    h.commit(|tx| {
        tx.edit::<Layout>(child).height(Length::points(180.0));
    });
    assert_eq!(h.layout.responsive_epoch(), epoch_before);
}

#[test]
fn paragraph_content_insets_and_unanchored_overlay_resolve_container_units() {
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, TextContent};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    // Paragraph inside a 400x300 size container with `10cqw` / `5cqh` padding.
    let size_c = tx.create();
    tx.edit::<Layout>(size_c)
        .container_type(ContainerType::Size)
        .width(Length::points(400.0))
        .height(Length::points(300.0));
    let para = tx.create();
    tx.edit::<Layout>(para)
        .width(Length::points(200.0))
        .padding_left(Length::cqw(10.0))
        .padding_top(Length::cqh(5.0))
        .padding_right(Length::cqi(2.5))
        .padding_bottom(Length::cqb(10.0));
    tx.edit::<TextContent>(para).text("hello");
    tx.set_children(size_c, &[para]);

    // Unanchored modal overlay sized/inset with `cqw`/`cqh` (viewport fallback 1000x800).
    let modal = tx.create();
    tx.edit::<Layout>(modal)
        .width(Length::cqw(50.0))
        .height(Length::cqh(25.0))
        .inset_left(Length::cqw(10.0))
        .inset_top(Length::cqh(10.0));
    tx.edit::<Overlay>(modal)
        .layer(OverlayLayer::Modal)
        .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);

    tx.set_children(NodeId::ROOT, &[size_c, modal]);
    tx.commit_into(&mut changes);

    let mut scene = LaidOutScene::default();
    scene.set_viewport(VIEWPORT);
    scene.commit_frame(&store, &changes);

    let (l, t, r, b) = scene.paragraph_content_insets(&store, para, 200.0);
    assert_eq!((l, t, r, b), (40.0, 15.0, 10.0, 30.0));

    let ro = scene
        .open_overlays()
        .iter()
        .find(|ro| ro.node == modal)
        .expect("open modal resolved");
    assert_eq!(ro.origin_x, 100.0);
    assert_eq!(ro.origin_y, 80.0);
    assert_eq!(ro.width, 500.0);
    assert_eq!(ro.height, 200.0);
}
