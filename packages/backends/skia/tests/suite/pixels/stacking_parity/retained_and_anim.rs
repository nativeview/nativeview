use super::*;

#[test]
fn p1_3_skia_retained_state_rules_visibility_overflow_position_and_display() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (
        vis_parent,
        vis_child,
        ov_box,
        ov_child,
        pos_first,
        pos_second,
        disp_box,
        disp_first,
        disp_second,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        // 1. :hover toggles Visibility::Hidden on parent; child has explicit Visibility::Visible!
        let mut hide_patch = RowPatch::new();
        hide_patch.set(Visual::VISIBILITY, Visibility::Hidden);
        let vis_parent = tx.create();
        tx.edit::<Layout>(vis_parent)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(60.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(vis_parent).background(Rgba::rgb(220, 38, 38)); // red
        tx.edit::<Interaction>(vis_parent).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_resource(
            vis_parent,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::HOVER, hide_patch)].into())),
        );
        let vis_child = tx.create();
        tx.edit::<Layout>(vis_child)
            .width(Length::points(24.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(vis_child)
            .background(Rgba::rgb(16, 185, 129)) // emerald
            .visibility(Visibility::Visible);
        tx.edit::<Interaction>(vis_child).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(vis_parent, &[vis_child]);

        // 2. :hover toggles Overflow::Hidden on a 30x40 container with a 60x30 child!
        let mut clip_patch = RowPatch::new();
        clip_patch.set(Visual::OVERFLOW_X, Overflow::Hidden);
        clip_patch.set(Visual::OVERFLOW_Y, Overflow::Hidden);
        let ov_box = tx.create();
        tx.edit::<Layout>(ov_box)
            .position(Position::Absolute)
            .inset_left(Length::points(80.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(30.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(ov_box).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_resource(
            ov_box,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::HOVER, clip_patch)].into())),
        );
        let ov_child = tx.create();
        tx.edit::<Layout>(ov_child)
            .width(Length::points(60.0))
            .height(Length::points(30.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(ov_child).background(Rgba::rgb(59, 130, 246)); // blue
        tx.edit::<Interaction>(ov_child).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(ov_box, &[ov_child]);

        // 3. :hover toggles Position::Static -> Position::Relative (z:None) on earlier sibling!
        let mut rel_patch = RowPatch::new();
        rel_patch.set(Layout::POSITION, Position::Relative);
        let pos_wrap = tx.create();
        tx.edit::<Layout>(pos_wrap)
            .display(Display::Block)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(70.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        let pos_first = tx.create();
        tx.edit::<Layout>(pos_first)
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(pos_first).background(Rgba::rgb(234, 88, 12)); // orange
        tx.edit::<Interaction>(pos_first).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_resource(
            pos_first,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::HOVER, rel_patch)].into())),
        );
        let pos_second = tx.create();
        tx.edit::<Layout>(pos_second)
            .margin_top(Length::points(-20.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(pos_second).background(Rgba::rgb(139, 92, 246)); // violet
        tx.edit::<Interaction>(pos_second).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(pos_wrap, &[pos_first, pos_second]);

        // 4. :hover toggles Display::Block -> Display::Flex so static child z_index(5) activates!
        let mut flex_patch = RowPatch::new();
        flex_patch.set(Layout::DISPLAY, Display::Flex);
        let disp_box = tx.create();
        tx.edit::<Layout>(disp_box)
            .display(Display::Block)
            .flex_direction(FlexDirection::Column)
            .position(Position::Absolute)
            .inset_left(Length::points(110.0))
            .inset_top(Length::points(70.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Interaction>(disp_box).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_resource(
            disp_box,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::HOVER, flex_patch)].into())),
        );
        let disp_first = tx.create();
        tx.edit::<Layout>(disp_first)
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(disp_first)
            .background(Rgba::rgb(250, 204, 21)) // yellow
            .z_index(Some(5));
        tx.edit::<Interaction>(disp_first).listeners(EventSet::one(InteractionEvent::Press));
        let disp_second = tx.create();
        tx.edit::<Layout>(disp_second)
            .margin_top(Length::points(-20.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(disp_second).background(Rgba::rgb(20, 184, 166)); // teal
        tx.edit::<Interaction>(disp_second).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(disp_box, &[disp_first, disp_second]);

        tx.set_children(NodeId::ROOT, &[vis_parent, ov_box, pos_wrap, disp_box]);
        tx.commit_into(&mut changes);
        (
            vis_parent, vis_child, ov_box, ov_child, pos_first, pos_second, disp_box, disp_first,
            disp_second,
        )
    };
    let _ = (ov_box, disp_box);
    commit_both(&store, &changes, &mut headless, &mut skia);

    let hover_both = |headless: &mut HeadlessBackend, skia: &mut SkiaBackend, x: f32, y: f32| {
        let mut out = EventBatchBuf::new();
        let _ = headless.scene_mut().resolve_mouse(&store, InteractionEvent::PointerMove, x, y, &mut out);
        let _ = skia.resolve_mouse(&store, InteractionEvent::PointerMove, x, y, &mut out);
    };
    let leave_both = |headless: &mut HeadlessBackend, skia: &mut SkiaBackend| {
        let mut out = EventBatchBuf::new();
        let _ = headless.scene_mut().resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut out);
        let _ = skia.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut out);
    };

    // 1. Visibility :hover test.
    assert_hit_and_pixel(&store, &headless, &mut skia, (40.0, 30.0), Some(vis_parent), (220, 38, 38), "vis before hover");
    hover_both(&mut headless, &mut skia, 40.0, 30.0);
    assert_hit_and_pixel(&store, &headless, &mut skia, (40.0, 30.0), None, (0, 0, 0), "vis_parent hidden on hover");
    assert_hit_and_pixel(&store, &headless, &mut skia, (10.0, 10.0), Some(vis_child), (16, 185, 129), "vis_child explicit Visible overrides hidden parent");
    leave_both(&mut headless, &mut skia);

    // 2. Overflow :hover test (x=125 is outside ov_box's 80..110 width).
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 15.0), Some(ov_child), (59, 130, 246), "ov_child visible before hover");
    hover_both(&mut headless, &mut skia, 90.0, 15.0);
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 15.0), None, (0, 0, 0), "ov_child clipped when ov_box hovers Overflow::Hidden");
    leave_both(&mut headless, &mut skia);

    // 3. Position :hover test (overlap at y=95..110 -> test (20, 100)).
    assert_hit_and_pixel(&store, &headless, &mut skia, (20.0, 100.0), Some(pos_second), (139, 92, 246), "pos_second beats static pos_first before hover");
    hover_both(&mut headless, &mut skia, 20.0, 75.0); // hover non-overlapping top of pos_first
    assert_hit_and_pixel(&store, &headless, &mut skia, (20.0, 100.0), Some(pos_first), (234, 88, 12), "pos_first rises to Step 8 on :hover Position::Relative");
    leave_both(&mut headless, &mut skia);

    // 4. Display :hover test (overlap at x=125, y=100; hover disp_box at (180, 140)).
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 100.0), Some(disp_second), (20, 184, 166), "Block ignores static z_index before hover");
    hover_both(&mut headless, &mut skia, 180.0, 140.0);
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 100.0), Some(disp_first), (250, 204, 21), "Flex activates static z_index:5 on :hover Display::Flex");
}

#[test]
fn p1_4_display_inline_parent_never_inverts_block_flex_or_text_children() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (inline_parent, blk_child, flex_child, txt_child, escaped_z10, sibling_z5) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        let inline_parent = tx.create();
        tx.edit::<Layout>(inline_parent)
            .display(Display::Inline)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(180.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(inline_parent).background(Rgba::rgb(220, 38, 38)); // red
        tx.edit::<Interaction>(inline_parent).listeners(EventSet::one(InteractionEvent::Press));

        let blk_child = tx.create();
        tx.edit::<Layout>(blk_child)
            .display(Display::Block)
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(blk_child).background(Rgba::rgb(37, 99, 235)); // blue
        tx.edit::<Interaction>(blk_child).listeners(EventSet::one(InteractionEvent::Press));

        let flex_child = tx.create();
        tx.edit::<Layout>(flex_child)
            .display(Display::Flex)
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(flex_child).background(Rgba::rgb(16, 185, 129)); // emerald
        tx.edit::<Interaction>(flex_child).listeners(EventSet::one(InteractionEvent::Press));

        let txt_child = tx.create();
        tx.edit::<Layout>(txt_child)
            .display(Display::Block)
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(txt_child).background(Rgba::rgb(147, 51, 234)); // purple
        tx.edit::<TextContent>(txt_child).text("HI");
        tx.edit::<Interaction>(txt_child).listeners(EventSet::one(InteractionEvent::Press));

        let escaped_z10 = tx.create();
        tx.edit::<Layout>(escaped_z10)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(90.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(escaped_z10)
            .background(Rgba::rgb(250, 204, 21))
            .z_index(Some(10));
        tx.edit::<Interaction>(escaped_z10).listeners(EventSet::one(InteractionEvent::Press));

        let sibling_z5 = tx.create();
        tx.edit::<Layout>(sibling_z5)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(90.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(sibling_z5)
            .background(Rgba::rgb(234, 88, 12))
            .z_index(Some(5));
        tx.edit::<Interaction>(sibling_z5).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(inline_parent, &[blk_child, flex_child, txt_child, escaped_z10]);
        tx.set_children(NodeId::ROOT, &[inline_parent, sibling_z5]);
        tx.commit_into(&mut changes);
        (inline_parent, blk_child, flex_child, txt_child, escaped_z10, sibling_z5)
    };
    let _ = sibling_z5;
    commit_both(&store, &changes, &mut headless, &mut skia);

    // Every child paints & hits ABOVE its `Display::Inline` parent (never inverted)!
    assert_hit_and_pixel(&store, &headless, &mut skia, (25.0, 20.0), Some(blk_child), (37, 99, 235), "Block child above Display::Inline parent");
    assert_hit_and_pixel(&store, &headless, &mut skia, (75.0, 20.0), Some(flex_child), (16, 185, 129), "Flex child above Display::Inline parent");
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 35.0), Some(txt_child), (147, 51, 234), "TextContent child above Display::Inline parent");
    // Uncovered area of `inline_parent` still paints & hits `inline_parent`.
    assert_hit_and_pixel(&store, &headless, &mut skia, (165.0, 50.0), Some(inline_parent), (220, 38, 38), "Display::Inline parent own area");
    // Non-SC `Display::Inline` does not trap `escaped_z10` behind `sibling_z5`.
    assert_hit_and_pixel(&store, &headless, &mut skia, (45.0, 110.0), Some(escaped_z10), (250, 204, 21), "z:10 child escapes Display::Inline parent above z:5 sibling");
}

#[test]
fn p2_2_hit_test_where_with_transform_detects_live_identity_flip_without_commit() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (parent_a, child_z10, sibling_z5, mov_box) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        let mov_box = tx.create();
        tx.edit::<Layout>(mov_box)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(mov_box).listeners(EventSet::one(InteractionEvent::Press));

        let parent_a = tx.create();
        tx.edit::<Layout>(parent_a)
            .position(Position::Relative)
            .inset_top(Length::points(60.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        let child_z10 = tx.create();
        tx.edit::<Layout>(child_z10)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(child_z10).z_index(Some(10));
        tx.edit::<Interaction>(child_z10).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(parent_a, &[child_z10]);

        let sibling_z5 = tx.create();
        tx.edit::<Layout>(sibling_z5)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(60.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(sibling_z5).z_index(Some(5));
        tx.edit::<Interaction>(sibling_z5).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(NodeId::ROOT, &[mov_box, parent_a, sibling_z5]);
        tx.commit_into(&mut changes);
        (parent_a, child_z10, sibling_z5, mov_box)
    };

    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, VP);
    headless.commit(&store, &changes).unwrap();
    let scene = headless.scene();
    let accepts = |id| nativeview_layout::LaidOutScene::<nativeview_layout::TaffyStoreLayout>::is_event_target(&store, id);

    // Warm cache with identity transforms.
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 20.0, |_, b| b, accepts), Some(mov_box));
    assert_eq!(scene.hit_test_where_with_transform(&store, 80.0, 20.0, |_, b| b, accepts), None);
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 80.0, |_, b| b, accepts), Some(child_z10));

    // WITHOUT any NodeStore commit, animate `mov_box` (+60px) and `parent_a` (+1px, becoming Real SC)!
    let anim = |id: NodeId, base: Option<Transform2D>| {
        if id == mov_box {
            Some(Transform2D::translate(60.0, 0.0))
        } else if id == parent_a {
            Some(Transform2D::translate(1.0, 0.0))
        } else {
            base
        }
    };
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 20.0, anim, accepts), None);
    assert_eq!(scene.hit_test_where_with_transform(&store, 80.0, 20.0, anim, accepts), Some(mov_box));
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 80.0, anim, accepts), Some(sibling_z5));

    // Return to identity without commit -> immediately restores original hit targets!
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 20.0, |_, b| b, accepts), Some(mov_box));
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 80.0, |_, b| b, accepts), Some(child_z10));
}

#[test]
fn p2_3_skia_composite_animations_skip_overlay_reconcile_for_unanchored_or_unrelated_nodes() {
    struct GateHook {
        unrelated: NodeId,
        anchor_parent: NodeId,
        anchor: NodeId,
        step: Arc<AtomicU32>,
    }

    impl CompositorFrameHook for GateHook {
        fn register_tables(&self) {}
        fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
        fn advance(&mut self, _: f32) -> bool {
            self.step.fetch_add(1, Ordering::Relaxed) < 3
        }
        fn advance_collecting(
            &mut self,
            _: f32,
            composite_dirty: &mut Vec<NodeId>,
            _: &mut Vec<NodeId>,
        ) -> bool {
            let s = self.step.fetch_add(1, Ordering::Relaxed) + 1;
            match s {
                1 => composite_dirty.push(self.unrelated),
                2 => composite_dirty.push(self.anchor),
                3 => composite_dirty.push(self.anchor_parent),
                _ => return false,
            }
            true
        }
        fn needs_next_frame(&self) -> bool {
            self.step.load(Ordering::Relaxed) < 3
        }
        fn set_reduce_animations(&mut self, _: bool) -> bool { false }
        fn apply_visual(&self, id: NodeId, style: &mut VisualSnapshot) {
            let s = self.step.load(Ordering::Relaxed);
            if s == 1 && id == self.unrelated {
                style.opacity = 0.6;
            } else if s == 2 && id == self.anchor {
                style.opacity = 0.7;
            }
        }
        fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
            let s = self.step.load(Ordering::Relaxed);
            if s == 1 && id == self.unrelated {
                return Some(Transform2D::translate(30.0, 0.0));
            }
            if s >= 3 && id == self.anchor_parent {
                return Some(Transform2D::translate(50.0, 0.0));
            }
            base
        }
        fn reset(&mut self) { self.step.store(0, Ordering::Relaxed); }
    }

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (unrelated, anchor_parent, anchor, modal, popover) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        let unrelated = tx.create();
        tx.edit::<Layout>(unrelated)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(unrelated).opacity(1.0);

        let anchor_parent = tx.create();
        tx.edit::<Layout>(anchor_parent)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(40.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        let anchor = tx.create();
        tx.edit::<Layout>(anchor)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(anchor).opacity(1.0);
        tx.edit::<DebugId>(anchor).id("gate-anchor");
        tx.set_children(anchor_parent, &[anchor]);

        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .position(Position::Fixed)
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);

        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .position(Position::Fixed)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(popover).background(Rgba::rgb(59, 130, 246));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .anchor_id("gate-anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(4.0)
            .options(OverlayFlags::NONE);

        tx.set_children(NodeId::ROOT, &[unrelated, anchor_parent, modal, popover]);
        tx.commit_into(&mut changes);
        (unrelated, anchor_parent, anchor, modal, popover)
    };
    let _ = modal;

    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, VP);
    let step = Arc::new(AtomicU32::new(0));
    skia.register_frame_hook(GateHook {
        unrelated,
        anchor_parent,
        anchor,
        step: Arc::clone(&step),
    });
    skia.commit(&store, &changes).unwrap();

    // Open unanchored modal only -> step 1 animates `unrelated` (opacity + transform): 0 overlay reconciles!
    let r0 = skia.layout_tree().scene().overlay_reconcile_count();
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(
        skia.layout_tree().scene().overlay_reconcile_count(),
        r0,
        "unanchored modal must skip overlay reconcile during unrelated 120 Hz animation"
    );

    // Now open anchored popover as well, reset hook to test steps 1..3.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(popover).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).unwrap();
    let r1 = skia.layout_tree().scene().overlay_reconcile_count();
    let pop_x0 = skia.visual_rect_of(&store, popover).unwrap().x;
    assert_eq!(pop_x0, 10.0);

    // Step 1 (unrelated opacity+transform) and Step 2 (anchor opacity-only) MUST skip overlay reconcile!
    step.store(0, Ordering::Relaxed);
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.layout_tree().scene().overlay_reconcile_count(), r1, "unrelated node must skip overlay reconcile");
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.layout_tree().scene().overlay_reconcile_count(), r1, "anchor opacity-only must skip overlay reconcile");

    // Step 3 (anchor_parent transform +50px) MUST reconcile and move popover to x=60!
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.layout_tree().scene().overlay_reconcile_count(), r1 + 1, "anchor ancestor transform must reconcile");
    assert_eq!(skia.visual_rect_of(&store, popover).unwrap().x, 60.0);
}
