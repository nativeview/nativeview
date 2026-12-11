use super::*;

#[test]
fn live_frame_hook_sc_flip_and_animated_anchor_overlay_p2_3_and_p1_2_p2_1() {
    struct AnimHook {
        sc_node: NodeId,
        anchor: NodeId,
        phase: Arc<AtomicU32>,
    }

    impl CompositorFrameHook for AnimHook {
        fn register_tables(&self) {}

        fn after_commit(&mut self, _store: &NodeStore, _changes: &ChangeSet, _targets: TargetsOf<'_>) {}

        fn sync_nodes(&mut self, _store: &NodeStore, _dirty: &[NodeId], _targets: TargetsOf<'_>) {}

        fn advance(&mut self, _dt_s: f32) -> bool {
            let p = self.phase.fetch_add(1, Ordering::Relaxed) + 1;
            p <= 2
        }

        fn advance_collecting(
            &mut self,
            _dt_s: f32,
            composite_dirty: &mut Vec<NodeId>,
            _paint_dirty: &mut Vec<NodeId>,
        ) -> bool {
            let p = self.phase.fetch_add(1, Ordering::Relaxed) + 1;
            if p == 1 {
                composite_dirty.push(self.sc_node);
                composite_dirty.push(self.anchor);
                true
            } else if p == 2 {
                composite_dirty.push(self.sc_node);
                true
            } else {
                false
            }
        }

        fn needs_next_frame(&self) -> bool {
            self.phase.load(Ordering::Relaxed) < 2
        }

        fn set_reduce_animations(&mut self, _reduced: bool) -> bool {
            false
        }

        fn apply_visual(&self, id: NodeId, style: &mut VisualSnapshot) {
            let p = self.phase.load(Ordering::Relaxed);
            if id == self.sc_node && p == 1 {
                style.opacity = 0.5;
            }
        }

        fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
            let p = self.phase.load(Ordering::Relaxed);
            if id == self.anchor && p >= 1 {
                return Some(Transform2D {
                    translate_x: 60.0,
                    ..Transform2D::IDENTITY
                });
            }
            base
        }

        fn reset(&mut self) {
            self.phase.store(0, Ordering::Relaxed);
        }
    }

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc_node, child_z10, sibling_z5, anchor_a, anchor_b, overlay, focus_btn) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        let sc_node = tx.create();
        tx.edit::<Layout>(sc_node)
            .position(Position::Relative)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        let child_z10 = tx.create();
        tx.edit::<Layout>(child_z10)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(child_z10)
            .background(Rgba::rgb(34, 197, 94))
            .z_index(Some(10));
        tx.edit::<Interaction>(child_z10).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(sc_node, &[child_z10]);

        let sibling_z5 = tx.create();
        tx.edit::<Layout>(sibling_z5)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(sibling_z5)
            .background(Rgba::rgb(234, 88, 12))
            .z_index(Some(5));
        tx.edit::<Interaction>(sibling_z5).listeners(EventSet::one(InteractionEvent::Press));

        let anchor_a = tx.create();
        tx.edit::<Layout>(anchor_a)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(80.0))
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<DebugId>(anchor_a).id("anch");

        let anchor_b = tx.create();
        tx.edit::<Layout>(anchor_b)
            .position(Position::Absolute)
            .inset_left(Length::points(150.0))
            .inset_top(Length::points(80.0))
            .width(Length::points(20.0))
            .height(Length::points(20.0));

        let overlay = tx.create();
        tx.edit::<Layout>(overlay)
            .position(Position::Fixed)
            .width(Length::points(40.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(overlay).background(Rgba::rgb(59, 130, 246)); // blue
        tx.edit::<Interaction>(overlay).listeners(EventSet::one(InteractionEvent::Press));
        tx.edit::<Overlay>(overlay)
            .layer(OverlayLayer::Popover)
            .anchor_id("anch")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(4.0)
            .options(OverlayFlags::OPEN);

        let mut fv = RowPatch::new();
        fv.set(Visual::BACKGROUND, Rgba::rgb(250, 204, 21));
        let focus_btn = tx.create();
        tx.edit::<Layout>(focus_btn)
            .position(Position::Absolute)
            .inset_left(Length::points(180.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(focus_btn).background(Rgba::rgb(100, 100, 100));
        tx.edit::<Interaction>(focus_btn).focusable(true);
        tx.set_resource(
            focus_btn,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::FOCUS_VISIBLE, fv)].into())),
        );

        tx.set_children(
            NodeId::ROOT,
            &[sc_node, sibling_z5, anchor_a, anchor_b, overlay, focus_btn],
        );
        tx.commit_into(&mut changes);
        (sc_node, child_z10, sibling_z5, anchor_a, anchor_b, overlay, focus_btn)
    };

    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, VP);
    let phase = Arc::new(AtomicU32::new(0));
    skia.register_frame_hook(AnimHook {
        sc_node,
        anchor: anchor_a,
        phase: Arc::clone(&phase),
    });
    skia.commit(&store, &changes).unwrap();

    // Initially `sc_node` is NOT an SC -> `child_z10` beats `sibling_z5`; overlay is under `anchor_a` at x=10..50, y=104..134.
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(child_z10));
    assert_eq!(skia.hit_test(&store, 25.0, 115.0), Some(overlay));
    assert_eq!(skia.visual_rect_of(&store, anchor_a).unwrap().x, 10.0);

    // Phase 1 via `advance_animations`: `sc_node` flips to opacity:0.5 (Real SC -> traps `child_z10` under `sibling_z5`)
    // AND animated `anchor_a` translates +60px -> overlay MUST move to x=70..110 (P2-3)!
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(sibling_z5));
    assert_eq!(skia.visual_rect_of(&store, anchor_a).unwrap().x, 70.0);
    assert_eq!(skia.hit_test(&store, 25.0, 115.0), None);
    assert_eq!(skia.hit_test(&store, 85.0, 115.0), Some(overlay));
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(85, 115), Some((59, 130, 246)));

    // Phase 2: `sc_node` returns to opacity:1.0 (Non-SC) -> `child_z10` immediately beats `sibling_z5` again!
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(child_z10));

    // P1-2 (tier None): moving `DebugId("anch")` from `anchor_a` to `anchor_b` (effect=0 -> SceneDirtyKind::None)
    // MUST still refresh top-layer overlay to x=150..190!
    {
        let mut tx = store.tx();
        tx.edit::<DebugId>(anchor_a).id("");
        tx.edit::<DebugId>(anchor_b).id("anch");
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).unwrap();
    assert_eq!(skia.hit_test(&store, 85.0, 115.0), None);
    assert_eq!(skia.hit_test(&store, 165.0, 115.0), Some(overlay));
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(165, 115), Some((59, 130, 246)));

    // P1-2 (tier PaintOnly): changing `Transform` on `anchor_b` + `Visual::background` on `focus_btn`
    // in the same commit MUST refresh top-layer overlay to x=150-30=120!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(anchor_b).translate_x(-30.0);
        tx.edit::<Visual>(focus_btn).background(Rgba::rgb(120, 120, 120));
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).unwrap();
    assert_eq!(
        skia.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::PaintOnly)
    );
    assert_eq!(skia.hit_test(&store, 135.0, 115.0), Some(overlay));
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(135, 115), Some((59, 130, 246)));

    // P2-1: disabling focused `focus_btn` drops focus and emits its chunk ONLY ONCE (no redundant emit).
    skia.set_focused_node_with_modality(&store, Some(focus_btn), FocusModality::Keyboard);
    let emitted_before = skia.scene().stats().chunks_emitted;
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(focus_btn).disabled(true);
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).unwrap();
    assert_eq!(skia.focused_node(), None);
    assert_eq!(
        skia.scene().stats().chunks_emitted - emitted_before,
        1,
        "P2-1: disabling focused node must re-emit its chunk once, not twice"
    );
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(195, 20), Some((120, 120, 120)));
}

#[test]
fn p1_2_transformed_static_container_is_containing_block_for_absolute_and_fixed() {
    register_core_tables();
    let vp = Viewport {
        width: 320.0,
        height: 220.0,
        scale_factor: 1.0,
    };
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, vp);
    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, vp);

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (t_box, abs_c, fixed_c) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .width(Length::points(320.0))
            .height(Length::points(220.0));

        // Position::Static container at (200, 100) with overflow:hidden + non-identity Transform.
        let t_box = tx.create();
        tx.edit::<Layout>(t_box)
            .position(Position::Static)
            .margin_left(Length::points(200.0))
            .margin_top(Length::points(100.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(t_box)
            .background(Rgba::rgb(30, 41, 59))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Transform>(t_box).translate_x(10.0);

        let abs_c = tx.create();
        tx.edit::<Layout>(abs_c)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(90.0))
            .height(Length::points(22.0));
        tx.edit::<Visual>(abs_c).background(Rgba::rgb(220, 38, 38)); // red
        tx.edit::<Interaction>(abs_c).listeners(EventSet::one(InteractionEvent::Press));

        let fixed_c = tx.create();
        tx.edit::<Layout>(fixed_c)
            .position(Position::Fixed)
            .inset_left(Length::points(15.0))
            .inset_top(Length::points(36.0))
            .width(Length::points(90.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(fixed_c).background(Rgba::rgb(16, 185, 129)); // emerald
        tx.edit::<Interaction>(fixed_c).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(t_box, &[abs_c, fixed_c]);
        tx.set_children(NodeId::ROOT, &[t_box]);
        tx.commit_into(&mut changes);
        (t_box, abs_c, fixed_c)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);

    // Taffy layout MUST position both Absolute and Fixed relative to `t_box` at (200, 100)!
    let tr = headless.layout_of(t_box).expect("t_box layout");
    let ar = headless.layout_of(abs_c).expect("abs_c layout");
    let fr = headless.layout_of(fixed_c).expect("fixed_c layout");
    assert_eq!((tr.x, tr.y, tr.width, tr.height), (200.0, 100.0, 80.0, 60.0));
    assert_eq!((ar.x, ar.y, ar.width, ar.height), (210.0, 110.0, 90.0, 22.0));
    assert_eq!((fr.x, fr.y, fr.width, fr.height), (215.0, 136.0, 90.0, 20.0));

    let mut px = PixelBuffer::new(320, 220);
    skia.rasterize(&mut px, ColorRgba::BLACK);

    // Inside transformed & clipped `t_box` (visual x = 210..290): both abs_c & fixed_c hit & paint!
    assert_eq!(headless.hit_test(&store, 230.0, 120.0), Some(abs_c));
    assert_eq!(skia.hit_test(&store, 230.0, 120.0), Some(abs_c));
    assert_eq!(px.get_rgb(230, 120), Some((220, 38, 38)));

    assert_eq!(headless.hit_test(&store, 235.0, 145.0), Some(fixed_c));
    assert_eq!(skia.hit_test(&store, 235.0, 145.0), Some(fixed_c));
    assert_eq!(px.get_rgb(235, 145), Some((16, 185, 129)));

    // Past `t_box` right edge (visual x = 290): overflow:hidden clips BOTH abs_c & fixed_c!
    assert_eq!(headless.hit_test(&store, 295.0, 120.0), None);
    assert_eq!(skia.hit_test(&store, 295.0, 120.0), None);
    assert_eq!(px.get_rgb(295, 120), Some((0, 0, 0)));

    assert_eq!(headless.hit_test(&store, 295.0, 145.0), None);
    assert_eq!(skia.hit_test(&store, 295.0, 145.0), None);
    assert_eq!(px.get_rgb(295, 145), Some((0, 0, 0)));

    // Neither hoisted to ROOT (20, 20) / (25, 45).
    assert_eq!(headless.hit_test(&store, 20.0, 20.0), None);
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), None);
    assert_eq!(px.get_rgb(20, 20), Some((0, 0, 0)));

    // Reset Transform back to identity -> `t_box` ceases to be CB, both relocate to ROOT!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(t_box).translate_x(0.0);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    let ar2 = headless.layout_of(abs_c).expect("abs_c after clear");
    let fr2 = headless.layout_of(fixed_c).expect("fixed_c after clear");
    assert_eq!((ar2.x, ar2.y), (10.0, 10.0));
    assert_eq!((fr2.x, fr2.y), (15.0, 36.0));
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(headless.hit_test(&store, 20.0, 20.0), Some(abs_c));
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(abs_c));
    assert_eq!(px.get_rgb(20, 20), Some((220, 38, 38)));
    assert_eq!(headless.hit_test(&store, 25.0, 45.0), Some(fixed_c));
    assert_eq!(skia.hit_test(&store, 25.0, 45.0), Some(fixed_c));
    assert_eq!(px.get_rgb(25, 45), Some((16, 185, 129)));
}

#[test]
fn p2_1_round2_display_none_transform_reveal_then_clear_releases_oof_cb() {
    register_core_tables();
    let vp = Viewport {
        width: 320.0,
        height: 220.0,
        scale_factor: 1.0,
    };
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, vp);
    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, vp);

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    // 1. Created with `Display::None` + non-identity `Transform` (`was_transformed` must still be true!).
    let (t_box, abs_c, fixed_c) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .width(Length::points(320.0))
            .height(Length::points(220.0));

        let t_box = tx.create();
        tx.edit::<Layout>(t_box)
            .display(Display::None)
            .position(Position::Static)
            .margin_left(Length::points(200.0))
            .margin_top(Length::points(100.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(t_box)
            .background(Rgba::rgb(30, 41, 59))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Transform>(t_box).translate_x(10.0);

        let abs_c = tx.create();
        tx.edit::<Layout>(abs_c)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(90.0))
            .height(Length::points(22.0));
        tx.edit::<Visual>(abs_c).background(Rgba::rgb(220, 38, 38));
        tx.edit::<Interaction>(abs_c).listeners(EventSet::one(InteractionEvent::Press));

        let fixed_c = tx.create();
        tx.edit::<Layout>(fixed_c)
            .position(Position::Fixed)
            .inset_left(Length::points(15.0))
            .inset_top(Length::points(36.0))
            .width(Length::points(90.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(fixed_c).background(Rgba::rgb(16, 185, 129));
        tx.edit::<Interaction>(fixed_c).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(t_box, &[abs_c, fixed_c]);
        tx.set_children(NodeId::ROOT, &[t_box]);
        tx.commit_into(&mut changes);
        (t_box, abs_c, fixed_c)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_eq!(headless.hit_test(&store, 230.0, 120.0), None);
    assert_eq!(skia.hit_test(&store, 230.0, 120.0), None);

    // 2. Reveal `t_box` (`Display::None -> Display::Flex`): Taffy lays out both OOF children inside `t_box`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(t_box).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    let ar1 = headless.layout_of(abs_c).expect("abs_c revealed");
    let fr1 = headless.layout_of(fixed_c).expect("fixed_c revealed");
    assert_eq!((ar1.x, ar1.y), (210.0, 110.0));
    assert_eq!((fr1.x, fr1.y), (215.0, 136.0));
    let mut px = PixelBuffer::new(320, 220);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(headless.hit_test(&store, 230.0, 120.0), Some(abs_c));
    assert_eq!(skia.hit_test(&store, 230.0, 120.0), Some(abs_c));
    assert_eq!(px.get_rgb(230, 120), Some((220, 38, 38)));
    assert_eq!(headless.hit_test(&store, 235.0, 145.0), Some(fixed_c));
    assert_eq!(skia.hit_test(&store, 235.0, 145.0), Some(fixed_c));
    assert_eq!(px.get_rgb(235, 145), Some((16, 185, 129)));

    // 3. Clear `Transform` to identity: `was_transformed` MUST detect `true -> false`, dirty layout,
    //    and escape BOTH `abs_c` and `fixed_c` back to `NodeId::ROOT` across layout/StackingPlan/Skia/hit-test!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(t_box).translate_x(0.0);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    let ar2 = headless.layout_of(abs_c).expect("abs_c after clear");
    let fr2 = headless.layout_of(fixed_c).expect("fixed_c after clear");
    assert_eq!((ar2.x, ar2.y), (10.0, 10.0), "abs_c must escape back to ROOT after Transform clear");
    assert_eq!((fr2.x, fr2.y), (15.0, 36.0), "fixed_c must escape back to ROOT after Transform clear");
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(headless.hit_test(&store, 20.0, 20.0), Some(abs_c));
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(abs_c));
    assert_eq!(px.get_rgb(20, 20), Some((220, 38, 38)));
    assert_eq!(headless.hit_test(&store, 25.0, 45.0), Some(fixed_c));
    assert_eq!(skia.hit_test(&store, 25.0, 45.0), Some(fixed_c));
    assert_eq!(px.get_rgb(25, 45), Some((16, 185, 129)));
    assert_eq!(headless.hit_test(&store, 230.0, 120.0), None);
    assert_eq!(skia.hit_test(&store, 230.0, 120.0), None);
}

