use super::*;

#[test]
fn in_tree_anchored_fallback_queries_and_stale_clearing_on_hide_remove_and_overlay_close() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (bar, spacer, trigger, tip, caret, ov, ov_caret) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        // Put trigger inside a `ContainerType::Size` boundary to verify hiding/removing it
        // invalidates dependent anchored siblings outside the boundary too.
        let bar = tx.create();
        tx.edit::<Layout>(bar)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(300.0))
            .height(Length::points(290.0))
            .container_type(ContainerType::Size);
        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(10.0))
            .height(Length::points(250.0));
        let trigger = tx.create();
        tx.edit::<Layout>(trigger)
            .margin_left(Length::points(40.0))
            .width(Length::points(80.0))
            .height(Length::points(30.0));
        tx.edit::<Responsive>(trigger).anchor_name("in-tree-btn");
        tx.set_children(bar, &[spacer, trigger]);

        // Pure IN-TREE anchored tooltip (no Overlay row!).
        let tip = tx.create();
        tx.edit::<Layout>(tip)
            .position(Position::Absolute)
            .inset_left(Length::points(12.0))
            .inset_top(Length::points(14.0))
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Responsive>(tip)
            .anchor_target("in-tree-btn")
            .anchor_placement(AnchorPlacement::Bottom)
            .anchor_offset_px(8.0)
            .anchor_flags(AnchorFlags::FLIP);
        let caret = tx.create();
        tx.edit::<Layout>(caret)
            .position(Position::Absolute)
            .inset_top(Length::points(2.0))
            .width(Length::points(10.0))
            .height(Length::points(10.0));
        let mut flip_patch = RowPatch::new();
        flip_patch.set(Visual::BACKGROUND, Rgba::rgb(220, 38, 38));
        flip_patch.set(Layout::INSET_TOP, Length::points(28.0));
        tx.edit::<Responsive>(caret).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock)),
                flip_patch.clone(),
            ),
        ])));
        tx.set_children(tip, &[caret]);

        let ov = tx.create();
        tx.edit::<Layout>(ov)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Hint)
            .anchor_id("in-tree-btn")
            .placement(OverlayPlacement::Bottom)
            .offset_px(8.0)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
        let ov_caret = tx.create();
        tx.edit::<Layout>(ov_caret)
            .width(Length::points(10.0))
            .height(Length::points(10.0));
        tx.edit::<Responsive>(ov_caret).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock)),
                flip_patch,
            ),
        ])));
        tx.set_children(ov, &[ov_caret]);

        tx.set_children(NodeId::ROOT, &[bar, tip, ov]);
        tx.commit_into(&mut changes);
        (bar, spacer, trigger, tip, caret, ov, ov_caret)
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);

    // 1. In-tree tooltip flipped above trigger AND its caret matched `FlipBlock` (paint + layout)!
    let tip_r = scene.layout_of(tip).unwrap();
    let caret_r = scene.layout_of(caret).unwrap();
    assert!(tip_r.y < 250.0, "in-tree tip must flip above trigger, got {tip_r:?}");
    assert_eq!(
        scene.style_cascade().patched(&store, caret, Visual::BACKGROUND),
        Some(Rgba::rgb(220, 38, 38))
    );
    assert_eq!(caret_r.y - tip_r.y, 28.0);
    assert_eq!(
        scene.style_cascade().patched(&store, ov_caret, Visual::BACKGROUND),
        Some(Rgba::rgb(220, 38, 38))
    );

    // 2. Close overlay -> `ov_caret` fallback MUST clear cleanly!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov).options(OverlayFlags::FLIP);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(
        scene.style_cascade().patched(&store, ov_caret, Visual::BACKGROUND),
        None,
        "closing overlay must clear stale fallback scope on descendants"
    );

    // 3. Hide trigger (`display: none`) INSIDE `ContainerType::Size` boundary `bar` ->
    //    in-tree `tip` outside `bar` must lose its anchor, return to natural `(12, 14)`, and clear caret fallback!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(trigger).display(Display::None);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let tip_unanchored = scene.layout_of(tip).unwrap();
    assert_eq!((tip_unanchored.x, tip_unanchored.y), (12.0, 14.0));
    assert_eq!(
        scene.style_cascade().patched(&store, caret, Visual::BACKGROUND),
        None,
        "hiding anchor inside Size boundary must clear in-tree fallback on sibling descendants"
    );
    assert_eq!(scene.layout_of(caret).unwrap().y - tip_unanchored.y, 2.0);
    let _ = (bar, spacer);
}

#[test]
fn nested_anchored_containers_isolate_outer_flip_and_preserve_inner_position() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (inner_anchor, outer_box, inner_box, outer_caret, inner_caret) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        let inner_anchor = tx.create();
        tx.edit::<Layout>(inner_anchor)
            .width(Length::points(60.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(inner_anchor).anchor_name("inner-a");

        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(10.0))
            .height(Length::points(230.0));
        let outer_anchor = tx.create();
        tx.edit::<Layout>(outer_anchor)
            .width(Length::points(120.0))
            .height(Length::points(30.0));
        tx.edit::<Responsive>(outer_anchor).anchor_name("outer-a");

        // Outer box flips (near bottom edge) AND resizes via Width size_match.
        let outer_box = tx.create();
        tx.edit::<Layout>(outer_box)
            .position(Position::Absolute)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Responsive>(outer_box)
            .anchor_target("outer-a")
            .anchor_placement(AnchorPlacement::Bottom)
            .anchor_size_match(AnchorSizeMatch::Width)
            .anchor_offset_px(8.0)
            .anchor_flags(AnchorFlags::FLIP);

        let mut flip_patch = RowPatch::new();
        flip_patch.set(Visual::BACKGROUND, Rgba::rgb(220, 38, 38));
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::container(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock)),
            flip_patch,
        )]);

        let outer_caret = tx.create();
        tx.edit::<Layout>(outer_caret)
            .width(Length::points(8.0))
            .height(Length::points(8.0));
        tx.edit::<Responsive>(outer_caret).style_rules(Some(&rules));

        // Inner anchored box sits INSIDE `outer_box`, anchored to `inner_anchor` near top (unflipped!).
        let inner_box = tx.create();
        tx.edit::<Layout>(inner_box)
            .position(Position::Absolute)
            .width(Length::points(30.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(inner_box)
            .anchor_target("inner-a")
            .anchor_placement(AnchorPlacement::Bottom)
            .anchor_offset_px(4.0)
            .anchor_flags(AnchorFlags::FLIP);
        let inner_caret = tx.create();
        tx.edit::<Layout>(inner_caret)
            .width(Length::points(6.0))
            .height(Length::points(6.0));
        tx.edit::<Responsive>(inner_caret).style_rules(Some(&rules));
        tx.set_children(inner_box, &[inner_caret]);
        tx.set_children(outer_box, &[outer_caret, inner_box]);

        tx.set_children(NodeId::ROOT, &[inner_anchor, spacer, outer_anchor, outer_box]);
        tx.commit_into(&mut changes);
        (inner_anchor, outer_box, inner_box, outer_caret, inner_caret)
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);

    assert_eq!(
        scene.style_cascade().patched(&store, outer_caret, Visual::BACKGROUND),
        Some(Rgba::rgb(220, 38, 38)),
        "outer caret must see outer FlipBlock"
    );
    assert_eq!(
        scene.style_cascade().patched(&store, inner_caret, Visual::BACKGROUND),
        None,
        "inner unflipped anchored container must block outer FlipBlock from leaking in"
    );
    let ia_r = scene.layout_of(inner_anchor).unwrap();
    let ib_r = scene.layout_of(inner_box).unwrap();
    assert_eq!(
        ib_r.y,
        ia_r.y + ia_r.height + 4.0,
        "parent relayout_anchored_subtree must not clobber nested anchored child position"
    );
    let _ = outer_box;
}

#[test]
fn overlay_size_match_relayouts_children_and_in_tree_text_wraps_with_min_max_clamps() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (ov, ov_row, text_tip, clamped_pill) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        let anchor = tx.create();
        tx.edit::<Layout>(anchor)
            .width(Length::points(220.0))
            .height(Length::points(36.0));
        tx.edit::<Responsive>(anchor).anchor_name("combo-trig");

        // 1. Overlay with `size_match(Width)` and `width: 100%` combobox row child.
        let ov = tx.create();
        tx.edit::<Layout>(ov).height(Length::points(60.0));
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Popover)
            .anchor_id("combo-trig")
            .placement(OverlayPlacement::BottomStart)
            .size_match(AnchorSizeMatch::Width)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
        let ov_row = tx.create();
        tx.edit::<Layout>(ov_row)
            .width(Length::percent(100.0))
            .height(Length::points(28.0));
        tx.set_children(ov, &[ov_row]);

        // 2. Narrow anchor (80px) + `TextView` with `anchor_size_match(Width)` (height auto!)
        //    placed `Top` — text must wrap taller at 80px wide and position above without overlap!
        let narrow = tx.create();
        tx.edit::<Layout>(narrow)
            .margin_top(Length::points(120.0))
            .width(Length::points(80.0))
            .height(Length::points(24.0));
        tx.edit::<Responsive>(narrow).anchor_name("narrow-a");

        let text_tip = tx.create();
        tx.edit::<Layout>(text_tip).position(Position::Absolute);
        tx.edit::<TextContent>(text_tip)
            .text("This long tooltip paragraph wraps across multiple lines when matched to narrow anchor width.");
        tx.edit::<Responsive>(text_tip)
            .anchor_target("narrow-a")
            .anchor_placement(AnchorPlacement::Top)
            .anchor_size_match(AnchorSizeMatch::Width)
            .anchor_offset_px(4.0);

        // 3. `anchor-fill` with `max_width: 150px` & `min_height: 50px` clamps matched 220x36 -> 150x50.
        let clamped_pill = tx.create();
        tx.edit::<Layout>(clamped_pill)
            .position(Position::Absolute)
            .max_width(Length::points(150.0))
            .min_height(Length::points(50.0));
        tx.edit::<Responsive>(clamped_pill)
            .anchor_target("combo-trig")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);

        tx.set_children(NodeId::ROOT, &[anchor, ov, narrow, text_tip, clamped_pill]);
        tx.commit_into(&mut changes);
        (ov, ov_row, text_tip, clamped_pill)
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);

    let ro = scene.resolved_overlay(ov).expect("overlay open");
    assert_eq!(ro.width, 220.0);
    assert_eq!(
        scene.layout_of(ov_row).unwrap().width,
        220.0,
        "Overlay::size_match child row (width: 100%) must lay out at matched anchor width"
    );

    let text_r = scene.layout_of(text_tip).unwrap();
    assert_eq!(text_r.width, 80.0);
    assert!(
        text_r.height > 30.0,
        "TextView matched to 80px width must wrap taller than single line, got {text_r:?}"
    );
    // Placed `Top` with 4px offset above `narrow` (y = 36 + 120 = 156): bottom edge must sit at 152.
    assert!(
        (text_r.y + text_r.height - 152.0).abs() <= 1.0,
        "wrapped TextView placed Top must position using post-wrap height: {text_r:?}"
    );

    let clamped_r = scene.layout_of(clamped_pill).unwrap();
    assert_eq!((clamped_r.width, clamped_r.height), (150.0, 50.0));
}

#[test]
fn scrolled_container_and_fixed_transform_in_tree_anchoring_and_ancestor_cycle_guard() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroll_box, abs_tip, fixed_tip, ancestor_box, static_mid, hop_end, dbg_anchor, dbg_follower) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        let scroll_box = tx.create();
        tx.edit::<Layout>(scroll_box)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(300.0))
            .height(Length::points(180.0));
        tx.edit::<Scroll>(scroll_box).axes(ScrollAxes::Vertical);

        let top_pad = tx.create();
        tx.edit::<Layout>(top_pad)
            .width(Length::points(10.0))
            .height(Length::points(240.0))
            .flex_shrink(0.0);
        let item = tx.create();
        tx.edit::<Layout>(item)
            .width(Length::points(80.0))
            .height(Length::points(30.0))
            .flex_shrink(0.0);
        tx.edit::<Transform>(item).translate_x(25.0);
        tx.edit::<Responsive>(item).anchor_name("scroll-item");
        let bot_pad = tx.create();
        tx.edit::<Layout>(bot_pad)
            .width(Length::points(10.0))
            .height(Length::points(240.0))
            .flex_shrink(0.0);

        // `position: absolute` inside `scroll_box`: evaluates FLIP against scrollport (180px tall).
        let abs_tip = tx.create();
        tx.edit::<Layout>(abs_tip)
            .position(Position::Absolute)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Responsive>(abs_tip)
            .anchor_target("scroll-item")
            .anchor_placement(AnchorPlacement::Bottom)
            .anchor_offset_px(4.0)
            .anchor_flags(AnchorFlags::FLIP);
        tx.set_children(scroll_box, &[top_pad, item, bot_pad, abs_tip]);

        // `position: fixed` outside `scroll_box`: tracks `visual_rect_of_with_transform` (scroll + Transform2D).
        let fixed_tip = tx.create();
        tx.edit::<Layout>(fixed_tip)
            .position(Position::Fixed)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(fixed_tip)
            .anchor_target("scroll-item")
            .anchor_placement(AnchorPlacement::Inset);

        // Ancestor-to-descendant cycle guard: `ancestor_box` targets its own child -> MUST reject!
        let ancestor_box = tx.create();
        tx.edit::<Layout>(ancestor_box)
            .position(Position::Absolute)
            .inset_left(Length::points(15.0))
            .inset_top(Length::points(15.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Responsive>(ancestor_box)
            .anchor_target("own-child")
            .anchor_placement(AnchorPlacement::Right)
            .anchor_offset_px(10.0);
        let own_child = tx.create();
        tx.edit::<Layout>(own_child)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(own_child).anchor_name("own-child");
        tx.set_children(ancestor_box, &[own_child]);

        // 3-hop chain + ineligible `position: static` intermediate must NOT be moved!
        let static_mid = tx.create();
        tx.edit::<Layout>(static_mid)
            .width(Length::points(30.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(static_mid)
            .anchor_name("mid-static")
            .anchor_target("scroll-item")
            .anchor_placement(AnchorPlacement::Right);
        let hop2 = tx.create();
        tx.edit::<Layout>(hop2)
            .position(Position::Absolute)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(hop2)
            .anchor_name("hop2")
            .anchor_target("mid-static")
            .anchor_placement(AnchorPlacement::Right)
            .anchor_offset_px(5.0);
        let hop_end = tx.create();
        tx.edit::<Layout>(hop_end)
            .position(Position::Absolute)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(hop_end)
            .anchor_target("hop2")
            .anchor_placement(AnchorPlacement::Right)
            .anchor_offset_px(5.0);

        // `DebugId` dirty tracking: updating `DebugId` re-runs layout & resolves target.
        let dbg_anchor = tx.create();
        tx.edit::<Layout>(dbg_anchor)
            .width(Length::points(77.0))
            .height(Length::points(19.0));
        let dbg_follower = tx.create();
        tx.edit::<Layout>(dbg_follower)
            .position(Position::Absolute)
            .width(Length::points(10.0))
            .height(Length::points(10.0));
        tx.edit::<Responsive>(dbg_follower)
            .anchor_target("late-debug-id")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Width);

        tx.set_children(
            NodeId::ROOT,
            &[scroll_box, fixed_tip, ancestor_box, static_mid, hop2, hop_end, dbg_anchor, dbg_follower],
        );
        tx.commit_into(&mut changes);
        (scroll_box, abs_tip, fixed_tip, ancestor_box, static_mid, hop_end, dbg_anchor, dbg_follower)
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);

    // Scroll `scroll_box` down by 200px so `item` (layout y=240..270) is visually at y=40..70 (near TOP).
    scene.set_scroll_offset_raw(scroll_box, 0.0, 200.0);
    scene.commit_frame(&store, &ChangeSet::default());
    let abs_r1 = scene.layout_of(abs_tip).unwrap();
    assert_eq!(abs_r1.y, 274.0, "when scrolled near top of scrollport, Bottom must fit (240+30+4)");
    // `fixed_tip` tracks visual rect of `item`: x = 0 + 25 (Transform2D), y = 240 - 200 (scroll) = 40.
    let fixed_r = scene.layout_of(fixed_tip).unwrap();
    assert_eq!((fixed_r.x, fixed_r.y), (25.0, 40.0));

    // Scroll `scroll_box` to 100px so `item` (layout y=240..270) is visually at y=140..170 (near BOTTOM of 180px scrollport).
    scene.set_scroll_offset_raw(scroll_box, 0.0, 100.0);
    scene.commit_frame(&store, &ChangeSet::default());
    let abs_r2 = scene.layout_of(abs_tip).unwrap();
    assert_eq!(abs_r2.y, 196.0, "near bottom of 180px scrollport, Bottom must flip to Top (240-4-40)");

    // Ancestor-to-descendant `ancestor_box` stays at natural `(15, 15)` without drift.
    let anc_r = scene.layout_of(ancestor_box).unwrap();
    assert_eq!((anc_r.x, anc_r.y), (15.0, 15.0));

    // Ineligible `position: static` intermediate `static_mid` stayed at x=0 (not shifted by `scroll-item`),
    // while `hop2` and `hop_end` chained from `static_mid`'s true rect (0+30+5=35, 35+20+5=60).
    assert_eq!(scene.layout_of(static_mid).unwrap().x, 0.0);
    assert_eq!(scene.layout_of(hop_end).unwrap().x, 60.0);

    // Mutating ONLY `DebugId` marks layout dirty and resolves `dbg_follower` to width 77.
    assert_eq!(scene.layout_of(dbg_follower).unwrap().width, 10.0);
    {
        let mut tx = store.tx();
        tx.edit::<DebugId>(dbg_anchor).id("late-debug-id");
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran, "DebugId edit with active in-tree anchors must run layout");
    assert_eq!(scene.layout_of(dbg_follower).unwrap().width, 77.0);
}
