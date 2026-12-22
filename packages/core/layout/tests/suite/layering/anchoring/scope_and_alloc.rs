use super::*;

#[test]
fn in_tree_anchor_fill_matches_tab_rects_retargets_and_relayouts_children() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (tab1, tab2, pill, pill_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .padding_left(Length::points(8.0))
            .padding_top(Length::points(8.0))
            .column_gap(Length::points(8.0));
        tx.edit::<Responsive>(NodeId::ROOT)
            .anchor_flags(AnchorFlags::SCOPE_ALL);

        let tab1 = tx.create();
        tx.edit::<Layout>(tab1)
            .width(Length::points(80.0))
            .height(Length::points(32.0));
        tx.edit::<Responsive>(tab1).anchor_name("active-tab");

        let tab2 = tx.create();
        tx.edit::<Layout>(tab2)
            .width(Length::points(140.0))
            .height(Length::points(36.0));

        let pill = tx.create();
        tx.edit::<Layout>(pill)
            .position(Position::Absolute)
            .width(Length::points(10.0))
            .height(Length::points(10.0));
        tx.edit::<Responsive>(pill)
            .anchor_target("active-tab")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);

        let pill_child = tx.create();
        tx.edit::<Layout>(pill_child)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));

        tx.set_children(pill, &[pill_child]);
        tx.set_children(NodeId::ROOT, &[tab1, tab2, pill]);
        tx.commit_into(&mut changes);
        (tab1, tab2, pill, pill_child)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let r_t1 = layout.layout_of(tab1).unwrap();
    let r_t2 = layout.layout_of(tab2).unwrap();
    let r_pill = layout.layout_of(pill).unwrap();
    let r_child = layout.layout_of(pill_child).unwrap();
    assert_eq!((r_t1.x, r_t1.y, r_t1.width, r_t1.height), (8.0, 8.0, 80.0, 32.0));
    assert_eq!(r_pill, r_t1, "anchor-fill Both must match Tab 1 rect");
    assert_eq!(r_child, r_t1, "child inside anchor-fill box must re-layout to matched size");

    // Retarget active-tab from Tab 1 to Tab 2.
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(tab1).anchor_name("");
        tx.edit::<Responsive>(tab2).anchor_name("active-tab");
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let r_pill2 = layout.layout_of(pill).unwrap();
    let r_child2 = layout.layout_of(pill_child).unwrap();
    assert_eq!((r_t2.x, r_t2.y, r_t2.width, r_t2.height), (96.0, 8.0, 140.0, 36.0));
    assert_eq!(r_pill2, r_t2, "anchor-fill Both must match Tab 2 rect after retarget");
    assert_eq!(r_child2, r_t2, "pill child must resize to Tab 2's 140x36");

    // Test Width-only and Height-only matching.
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(pill).anchor_size_match(AnchorSizeMatch::Width);
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let r_w = layout.layout_of(pill).unwrap();
    assert_eq!((r_w.x, r_w.y, r_w.width, r_w.height), (96.0, 8.0, 140.0, 10.0));

    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(pill).anchor_size_match(AnchorSizeMatch::Height);
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let r_h = layout.layout_of(pill).unwrap();
    assert_eq!((r_h.x, r_h.y, r_h.width, r_h.height), (96.0, 8.0, 10.0, 36.0));
}

#[test]
fn subtree_anchor_scope_enforces_w3c_boundary_and_last_in_tree_order_duplicates() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (avatar_a, badge_a, avatar_b, badge_b, nested_badge, orphan_badge, dup_last, dup_follower) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        let outer_hdr = tx.create();
        tx.edit::<Layout>(outer_hdr)
            .width(Length::points(300.0))
            .height(Length::points(24.0));
        tx.edit::<Responsive>(outer_hdr).anchor_name("header");
        tx.edit::<DebugId>(outer_hdr).id("header-id");

        let card_a = tx.create();
        tx.edit::<Layout>(card_a)
            .width(Length::points(200.0))
            .height(Length::points(60.0));
        tx.edit::<Responsive>(card_a).anchor_flags(AnchorFlags::SCOPE_ALL);
        let avatar_a = tx.create();
        tx.edit::<Layout>(avatar_a)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Responsive>(avatar_a).anchor_name("avatar");
        let badge_a = tx.create();
        tx.edit::<Layout>(badge_a)
            .position(Position::Absolute)
            .width(Length::points(12.0))
            .height(Length::points(12.0));
        tx.edit::<Responsive>(badge_a)
            .anchor_target("avatar")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        // W3C `anchor-scope: all` stops lookup at `card_a` (including `DebugId` fallback), so
        // `nested_badge` inside `card_a` MUST NOT match `outer_hdr` outside `card_a`.
        let nested_badge = tx.create();
        tx.edit::<Layout>(nested_badge)
            .position(Position::Absolute)
            .inset_left(Length::points(7.0))
            .inset_top(Length::points(9.0))
            .width(Length::points(16.0))
            .height(Length::points(16.0));
        tx.edit::<Responsive>(nested_badge)
            .anchor_target("header-id")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Width);
        tx.set_children(card_a, &[avatar_a, badge_a, nested_badge]);

        let card_b = tx.create();
        tx.edit::<Layout>(card_b)
            .width(Length::points(200.0))
            .height(Length::points(80.0));
        tx.edit::<Responsive>(card_b).anchor_flags(AnchorFlags::SCOPE_ALL);
        let avatar_b = tx.create();
        tx.edit::<Layout>(avatar_b)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        tx.edit::<Responsive>(avatar_b).anchor_name("avatar");
        let badge_b = tx.create();
        tx.edit::<Layout>(badge_b)
            .position(Position::Absolute)
            .width(Length::points(12.0))
            .height(Length::points(12.0));
        tx.edit::<Responsive>(badge_b)
            .anchor_target("avatar")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.set_children(card_b, &[avatar_b, badge_b]);

        // External node outside Card A and Card B cannot see scoped "avatar" anchors.
        let orphan_badge = tx.create();
        tx.edit::<Layout>(orphan_badge)
            .position(Position::Absolute)
            .inset_left(Length::points(5.0))
            .inset_top(Length::points(5.0))
            .width(Length::points(10.0))
            .height(Length::points(10.0));
        tx.edit::<Responsive>(orphan_badge)
            .anchor_target("avatar")
            .anchor_size_match(AnchorSizeMatch::Both);

        // Duplicate anchor names in the same scope: last in document tree order MUST win,
        // even when `dup_last` is created BEFORE `dup_first` (reverse storage order).
        let dup_last = tx.create();
        tx.edit::<Layout>(dup_last)
            .width(Length::points(99.0))
            .height(Length::points(22.0));
        tx.edit::<Responsive>(dup_last).anchor_name("dup");
        let dup_first = tx.create();
        tx.edit::<Layout>(dup_first)
            .width(Length::points(33.0))
            .height(Length::points(11.0));
        tx.edit::<Responsive>(dup_first).anchor_name("dup");
        let dup_follower = tx.create();
        tx.edit::<Layout>(dup_follower)
            .position(Position::Absolute)
            .width(Length::points(8.0))
            .height(Length::points(8.0));
        tx.edit::<Responsive>(dup_follower)
            .anchor_target("dup")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);

        // Put `dup_first` BEFORE `dup_last` in tree order (opposite of creation order!).
        tx.set_children(
            NodeId::ROOT,
            &[outer_hdr, card_a, card_b, orphan_badge, dup_first, dup_last, dup_follower],
        );
        tx.commit_into(&mut changes);
        (
            avatar_a,
            badge_a,
            avatar_b,
            badge_b,
            nested_badge,
            orphan_badge,
            dup_last,
            dup_follower,
        )
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    assert_eq!(layout.layout_of(badge_a), layout.layout_of(avatar_a));
    assert_eq!(layout.layout_of(badge_b), layout.layout_of(avatar_b));
    assert_ne!(layout.layout_of(badge_a), layout.layout_of(badge_b));

    // W3C `anchor-scope: all` blocks outer anchor (and outer DebugId) from leaking inside `card_a`.
    let nested_r = layout.layout_of(nested_badge).unwrap();
    assert_eq!(
        (nested_r.width, nested_r.height),
        (16.0, 16.0),
        "anchor-scope: all must stop lookup at scope boundary (including DebugId)"
    );

    // Scoped anchors inside Card A / B are invisible to orphan_badge outside their scopes.
    let orphan_r = layout.layout_of(orphan_badge).unwrap();
    assert_eq!((orphan_r.x, orphan_r.y, orphan_r.width, orphan_r.height), (5.0, 5.0, 10.0, 10.0));

    // Last-in-tree-order duplicate (`dup_last`, 99x22) wins despite earlier TableStorage index.
    assert_eq!(layout.layout_of(dup_follower), layout.layout_of(dup_last));
}

#[test]
fn overlay_and_in_tree_anchored_fallback_queries_drive_paint_and_layout_cascade() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (spacer, tooltip, caret) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(10.0))
            .height(Length::points(250.0));

        let trigger = tx.create();
        tx.edit::<Layout>(trigger)
            .margin_left(Length::points(40.0))
            .width(Length::points(80.0))
            .height(Length::points(30.0));
        tx.edit::<Responsive>(trigger).anchor_name("tip-btn");

        let tooltip = tx.create();
        tx.edit::<Layout>(tooltip)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(tooltip)
            .layer(OverlayLayer::Hint)
            .anchor_id("tip-btn")
            .placement(OverlayPlacement::Bottom)
            .offset_px(8.0)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT);

        let caret = tx.create();
        tx.edit::<Layout>(caret)
            .position(Position::Absolute)
            .inset_top(Length::points(2.0))
            .width(Length::points(12.0))
            .height(Length::points(12.0));
        tx.edit::<Visual>(caret).background(Rgba::rgb(37, 99, 235)); // blue default
        let mut flip_patch = RowPatch::new();
        flip_patch.set(Visual::BACKGROUND, Rgba::rgb(220, 38, 38)); // red on flip-block
        flip_patch.set(Layout::INSET_TOP, Length::points(26.0));
        tx.edit::<Responsive>(caret).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock)),
                flip_patch,
            ),
        ])));

        tx.set_children(tooltip, &[caret]);
        tx.set_children(NodeId::ROOT, &[spacer, trigger, tooltip]);
        tx.commit_into(&mut changes);
        (spacer, tooltip, caret)
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);

    // Near bottom edge (y=250..280): Bottom overflows 300 -> flips to Top (FlipBlock).
    let ro = scene.resolved_overlay(tooltip).expect("tooltip open");
    assert_eq!(ro.placement, OverlayPlacement::Top);
    assert_eq!(ro.fallback.kind, AnchorFallbackKind::FlipBlock);
    assert_eq!(ro.fallback.side, Some(Side::Top));
    let caret_bg = scene
        .style_cascade()
        .patched(&store, caret, Visual::BACKGROUND);
    assert_eq!(caret_bg, Some(Rgba::rgb(220, 38, 38)));
    let caret_r = scene.layout_of(caret).unwrap();
    let tip_r = scene.layout_of(tooltip).unwrap();
    assert_eq!(
        caret_r.y - tip_r.y,
        26.0,
        "layout-affecting anchored-fallback rule must update caret inset immediately"
    );

    // Move trigger near top (y=10..40): Bottom fits -> FlipBlock clears back to None.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(10.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let ro2 = scene.resolved_overlay(tooltip).expect("tooltip open");
    assert_eq!(ro2.placement, OverlayPlacement::Bottom);
    assert_eq!(ro2.fallback.kind, AnchorFallbackKind::None);
    assert_eq!(ro2.fallback.side, Some(Side::Bottom));
    assert_eq!(
        scene.style_cascade().patched(&store, caret, Visual::BACKGROUND),
        None
    );
    let caret_r2 = scene.layout_of(caret).unwrap();
    let tip_r2 = scene.layout_of(tooltip).unwrap();
    assert_eq!(caret_r2.y - tip_r2.y, 2.0);
}

#[test]
fn chained_and_cyclic_in_tree_anchors_are_deterministic_and_safe() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (a, b, c, cyc1, cyc2) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
        let a = tx.create();
        tx.edit::<Layout>(a)
            .width(Length::points(50.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(a).anchor_name("a");

        let b = tx.create();
        tx.edit::<Layout>(b)
            .position(Position::Absolute)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(b)
            .anchor_name("b")
            .anchor_target("a")
            .anchor_placement(AnchorPlacement::Right)
            .anchor_offset_px(10.0);

        let c = tx.create();
        tx.edit::<Layout>(c)
            .position(Position::Absolute)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(c)
            .anchor_target("b")
            .anchor_placement(AnchorPlacement::Right)
            .anchor_offset_px(10.0);

        // Mutual cycle: cyc1 -> cyc2 -> cyc1 must terminate without panic or hang.
        let cyc1 = tx.create();
        tx.edit::<Layout>(cyc1)
            .position(Position::Absolute)
            .width(Length::points(10.0))
            .height(Length::points(10.0));
        tx.edit::<Responsive>(cyc1)
            .anchor_name("c1")
            .anchor_target("c2");
        let cyc2 = tx.create();
        tx.edit::<Layout>(cyc2)
            .position(Position::Absolute)
            .width(Length::points(10.0))
            .height(Length::points(10.0));
        tx.edit::<Responsive>(cyc2)
            .anchor_name("c2")
            .anchor_target("c1");

        tx.set_children(NodeId::ROOT, &[a, c, b, cyc1, cyc2]);
        tx.commit_into(&mut changes);
        (a, b, c, cyc1, cyc2)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(layout.layout_of(a).unwrap().x, 0.0);
    assert_eq!(layout.layout_of(b).unwrap().x, 60.0);
    assert_eq!(layout.layout_of(c).unwrap().x, 90.0);
    assert!(layout.layout_of(cyc1).is_some());
    assert!(layout.layout_of(cyc2).is_some());
}

#[test]
fn zero_alloc_guards_for_non_anchored_and_warm_anchored_relayout() {
    assert_counts_only_this_thread();
    register_core_tables();
    // 1. Plain scene without anchors: 0 allocs on steady-state relayout.
    {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let leaf = {
            let mut tx = store.tx();
            let leaf = tx.create();
            tx.edit::<Layout>(leaf)
                .width(Length::points(60.0))
                .height(Length::points(20.0));
            tx.set_children(NodeId::ROOT, &[leaf]);
            tx.commit_into(&mut changes);
            leaf
        };
        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

        // Warm 2 frames so all scratch vectors have steady capacity.
        for w in [64.0, 68.0] {
            let mut tx = store.tx();
            tx.edit::<Layout>(leaf).width(Length::points(w));
            tx.commit_into(&mut changes);
            layout.sync_changes(&store, &changes);
            assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        }

        let mut tx = store.tx();
        tx.edit::<Layout>(leaf).width(Length::points(72.0));
        tx.commit_into(&mut changes);
        let (_, allocs) = count_allocs(|| {
            layout.sync_changes(&store, &changes);
            assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        });
        assert_eq!(
            allocs, 0,
            "non-anchored layout pass must allocate 0 bytes, got {allocs}"
        );
    }

    // 2. Warm anchored scene re-layout (anchor resizes inside a `ContainerType::Size` flex1d bar
    //    and `anchor-fill` pill tracks it via `resolve_in_tree_anchors`): strictly 0 allocs!
    {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (tab1, pill, pill_child) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
            tx.edit::<Responsive>(NodeId::ROOT).anchor_flags(AnchorFlags::SCOPE_ALL);

            let bar = tx.create();
            tx.edit::<Layout>(bar)
                .flex_direction(FlexDirection::Row)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .container_type(ContainerType::Size);

            let tab1 = tx.create();
            tx.edit::<Layout>(tab1)
                .width(Length::points(80.0))
                .height(Length::points(32.0));
            tx.edit::<Responsive>(tab1).anchor_name("active-tab");

            let pill = tx.create();
            tx.edit::<Layout>(pill)
                .position(Position::Absolute)
                .width(Length::points(10.0))
                .height(Length::points(10.0));
            tx.edit::<Responsive>(pill)
                .anchor_target("active-tab")
                .anchor_placement(AnchorPlacement::Inset)
                .anchor_size_match(AnchorSizeMatch::Both);
            let pill_child = tx.create();
            tx.edit::<Layout>(pill_child)
                .width(Length::percent(100.0))
                .height(Length::percent(100.0));
            tx.set_children(pill, &[pill_child]);

            tx.set_children(bar, &[tab1]);
            tx.set_children(NodeId::ROOT, &[bar, pill]);
            tx.commit_into(&mut changes);
            (tab1, pill, pill_child)
        };
        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

        // Warm 2 resize cycles so AnchorIndex HashMap + scratch buffers hold steady capacity.
        for w in [90.0, 100.0] {
            let mut tx = store.tx();
            tx.edit::<Layout>(tab1).width(Length::points(w));
            tx.commit_into(&mut changes);
            layout.sync_changes(&store, &changes);
            assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        }

        let mut tx = store.tx();
        tx.edit::<Layout>(tab1).width(Length::points(112.0));
        tx.commit_into(&mut changes);
        let (_, allocs) = count_allocs(|| {
            layout.sync_changes(&store, &changes);
            assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        });
        assert_eq!(
            allocs, 0,
            "warm anchored re-layout (incl. relayout_anchored_subtree) must allocate 0 bytes, got {allocs}"
        );
        assert_eq!(layout.layout_of(pill).unwrap().width, 112.0);
        assert_eq!(layout.layout_of(pill_child).unwrap().width, 112.0);

        // Steady-state clean frame on anchored scene: 0 allocs.
        let (_, clean_allocs) = count_allocs(|| {
            assert!(!layout.compute_layout(&store, NodeId::ROOT, VP));
        });
        assert_eq!(clean_allocs, 0);
    }

    // 3. Warm translate_subtree_rects + propagate_anchored_fallback_to_subtree +
    //    sync_overlay_anchor_fallbacks (scroll-driven flip): strictly 0 allocs!
    {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (scroll_box, tooltip, in_tree_tip, in_caret, ov_caret) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
            let scroll_box = tx.create();
            tx.edit::<Layout>(scroll_box)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(400.0))
                .height(Length::points(300.0));
            tx.edit::<Scroll>(scroll_box).axes(ScrollAxes::Vertical);
            let spacer = tx.create();
            tx.edit::<Layout>(spacer)
                .width(Length::points(10.0))
                .height(Length::points(250.0))
                .flex_shrink(0.0);
            let trig = tx.create();
            tx.edit::<Layout>(trig)
                .margin_left(Length::points(40.0))
                .width(Length::points(80.0))
                .height(Length::points(30.0))
                .flex_shrink(0.0);
            tx.edit::<Responsive>(trig).anchor_name("z-trig");
            let tail = tx.create();
            tx.edit::<Layout>(tail)
                .width(Length::points(10.0))
                .height(Length::points(300.0))
                .flex_shrink(0.0);

            let in_tree_tip = tx.create();
            tx.edit::<Layout>(in_tree_tip)
                .position(Position::Absolute)
                .width(Length::points(80.0))
                .height(Length::points(40.0));
            tx.edit::<Responsive>(in_tree_tip)
                .anchor_target("z-trig")
                .anchor_placement(AnchorPlacement::Bottom)
                .anchor_offset_px(8.0)
                .anchor_flags(AnchorFlags::FLIP);
            let in_caret = tx.create();
            tx.edit::<Layout>(in_caret)
                .width(Length::points(8.0))
                .height(Length::points(8.0));
            let mut p = RowPatch::new();
            p.set(Visual::BACKGROUND, Rgba::rgb(220, 38, 38));
            tx.edit::<Responsive>(in_caret).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(
                    RulePredicate::container(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock)),
                    p.clone(),
                ),
            ])));
            tx.set_children(in_tree_tip, &[in_caret]);
            tx.set_children(scroll_box, &[spacer, trig, tail, in_tree_tip]);

            let tooltip = tx.create();
            tx.edit::<Layout>(tooltip)
                .width(Length::points(80.0))
                .height(Length::points(40.0));
            tx.edit::<Overlay>(tooltip)
                .layer(OverlayLayer::Hint)
                .anchor_id("z-trig")
                .placement(OverlayPlacement::Bottom)
                .offset_px(8.0)
                .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
            let ov_caret = tx.create();
            tx.edit::<Layout>(ov_caret)
                .width(Length::points(8.0))
                .height(Length::points(8.0));
            tx.edit::<Responsive>(ov_caret).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(
                    RulePredicate::container(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock)),
                    p,
                ),
            ])));
            tx.set_children(tooltip, &[ov_caret]);
            tx.set_children(NodeId::ROOT, &[scroll_box, tooltip]);
            tx.commit_into(&mut changes);
            (scroll_box, tooltip, in_tree_tip, in_caret, ov_caret)
        };
        let mut scene = LaidOutScene::default();
        scene.set_viewport(VP);
        scene.commit_frame(&store, &changes);
        // Warm flip (y=0 -> near bottom -> FlipBlock) and unflip (y=200 -> near top -> None).
        for sy in [200.0, 0.0, 200.0] {
            scene.set_scroll_offset_raw(scroll_box, 0.0, sy);
            scene.commit_frame(&store, &ChangeSet::default());
        }
        assert_eq!(scene.resolved_overlay(tooltip).unwrap().fallback.kind, AnchorFallbackKind::None);
        assert_eq!(scene.style_cascade().patched(&store, in_caret, Visual::BACKGROUND), None);

        scene.set_scroll_offset_raw(scroll_box, 0.0, 0.0);
        let (_, flip_allocs) = count_allocs(|| {
            scene.commit_frame(&store, &ChangeSet::default());
        });
        assert_eq!(
            flip_allocs, 0,
            "warm translate_subtree_rects + propagate_anchored_fallback_to_subtree + sync_overlay_anchor_fallbacks must allocate 0 bytes, got {flip_allocs}"
        );
        assert_eq!(scene.resolved_overlay(tooltip).unwrap().fallback.kind, AnchorFallbackKind::FlipBlock);
        assert!(scene.layout_of(in_tree_tip).unwrap().y < 250.0);
        assert_eq!(
            scene.style_cascade().patched(&store, in_caret, Visual::BACKGROUND),
            Some(Rgba::rgb(220, 38, 38))
        );
        assert_eq!(
            scene.style_cascade().patched(&store, ov_caret, Visual::BACKGROUND),
            Some(Rgba::rgb(220, 38, 38))
        );
    }
}

