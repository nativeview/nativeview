use super::*;

#[test]
fn accesskit_action_dispatch_enforces_visibility_focusable_target_scroll_and_no_spurious_gen_bump() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (
        focus_only_btn,
        tab_index_btn,
        slider_ok,
        slider_disabled,
        disp_none_child,
        aria_hidden_child,
        hidden_input,
        detached,
        scroll_id,
        deep_row,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(260.0))
            .flex_direction(FlexDirection::Column);

        let fbtn = tx.create();
        tx.edit::<Layout>(fbtn).width(Length::points(80.0)).height(Length::points(24.0));
        tx.edit::<Interaction>(fbtn).focusable(true);

        let tbtn = tx.create();
        tx.edit::<Layout>(tbtn).width(Length::points(80.0)).height(Length::points(24.0));
        tx.edit::<Interaction>(tbtn).tab_index(Some(0));

        let sl_ok = tx.create();
        tx.edit::<Layout>(sl_ok).width(Length::points(120.0)).height(Length::points(24.0));
        tx.edit::<Accessibility>(sl_ok).role(Some(AriaRole::Slider));
        tx.edit::<Interaction>(sl_ok)
            .focusable(true)
            .listen(InteractionEvent::KeyDown);

        let sl_dis = tx.create();
        tx.edit::<Layout>(sl_dis).width(Length::points(120.0)).height(Length::points(24.0));
        tx.edit::<Accessibility>(sl_dis).role(Some(AriaRole::Slider));
        tx.edit::<Interaction>(sl_dis)
            .focusable(true)
            .disabled(true)
            .listen(InteractionEvent::KeyDown);

        let dn_parent = tx.create();
        tx.edit::<Layout>(dn_parent).display(Display::None);
        let dn_child = tx.create();
        tx.edit::<Interaction>(dn_child).focusable(true).listen(InteractionEvent::Press);
        tx.set_children(dn_parent, &[dn_child]);

        let ah_parent = tx.create();
        tx.edit::<Accessibility>(ah_parent).hidden(true);
        let ah_child = tx.create();
        tx.edit::<Layout>(ah_child).width(Length::points(80.0)).height(Length::points(24.0));
        tx.edit::<Interaction>(ah_child).focusable(true).listen(InteractionEvent::Press);
        tx.set_children(ah_parent, &[ah_child]);

        let hid_in = tx.create();
        tx.edit::<Layout>(hid_in)
            .display(Display::None)
            .width(Length::points(80.0))
            .height(Length::points(24.0));
        tx.edit::<TextInput>(hid_in).input_kind(InputKind::Hidden).value("secret");

        let det = tx.create();
        tx.edit::<Interaction>(det).focusable(true).listen(InteractionEvent::Press);

        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(260.0))
            .height(Length::points(80.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(scroll).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);
        let mut rows = Vec::new();
        for i in 0..8u32 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(240.0))
                .height(Length::points(36.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(r).text(&format!("SRow {i}"));
            rows.push(r);
        }
        let drow = rows[7];
        tx.set_children(scroll, &rows);

        tx.set_children(
            NodeId::ROOT,
            &[fbtn, tbtn, sl_ok, sl_dis, dn_parent, ah_parent, hid_in, scroll],
        );
        tx.commit_into(&mut changes);
        (fbtn, tbtn, sl_ok, sl_dis, dn_child, ah_child, hid_in, det, scroll, drow)
    };

    let app = RecordingApp::from_store(&store);
    let presses = Arc::clone(&app.presses);
    let keydowns = Arc::clone(&app.keydowns);
    let scrolls = Arc::clone(&app.scrolls);
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 260.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("render");

    // P1#8: Repeated identical wire frame (frame == 1? No, create a delta frame 2 and repeat it!)
    let mut delta_enc = WireEncoder::default();
    let mut init_bytes = Vec::new();
    delta_enc.encode_full(&store, &mut init_bytes);
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(focus_only_btn).label("Focused");
        tx.commit_into(&mut changes);
    }
    let mut frame2 = Vec::new();
    delta_enc.encode(&store, &changes, &mut frame2);
    session.app_mut().frame_buf = frame2;
    let gen_before = session.store_generation();
    session.render_and_rasterize().expect("frame 2 first");
    session.render_and_rasterize().expect("frame 2 repeated");
    assert_eq!(
        session.store_generation(),
        gen_before,
        "repeating a cached wire frame number must NOT bump store_generation"
    );

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let _ = session.build_a11y_full_tree(&mut bridge, "Actions");

    // P1#7a: Focus works on focusable(true) and tab_index(Some(0)) buttons WITHOUT listeners!
    let focus_act = |node: NodeId| {
        bridge
            .translate_action(&ActionRequest {
                action: Action::Focus,
                target_tree: TreeId::ROOT,
                target_node: bridge.encode_store_node_id(node),
                data: None,
            })
            .unwrap()
    };
    assert!(session.dispatch_mod_a11y_action(focus_act(focus_only_btn)).unwrap());
    assert_eq!(session.focused_node(), Some(focus_only_btn));
    assert!(session.dispatch_mod_a11y_action(focus_act(tab_index_btn)).unwrap());
    assert_eq!(session.focused_node(), Some(tab_index_btn));

    // P1#7b: Hidden / detached / ancestor-excluded / InputKind::Hidden reject ALL actions!
    for &excluded in &[disp_none_child, aria_hidden_child, hidden_input, detached] {
        for action in [
            Action::Click,
            Action::Focus,
            Action::Increment,
            Action::Decrement,
            Action::ShowContextMenu,
            Action::ScrollIntoView,
        ] {
            let res = bridge
                .translate_action(&ActionRequest {
                    action,
                    target_tree: TreeId::ROOT,
                    target_node: bridge.encode_store_node_id(excluded),
                    data: None,
                })
                .unwrap();
            assert!(
                !session.dispatch_mod_a11y_action(res).unwrap(),
                "excluded target {excluded:?} must reject {action:?}"
            );
        }
        let sv = bridge
            .translate_action(&ActionRequest {
                action: Action::SetValue,
                target_tree: TreeId::ROOT,
                target_node: bridge.encode_store_node_id(excluded),
                data: Some(ActionData::Value("hack".into())),
            })
            .unwrap();
        assert!(!session.dispatch_mod_a11y_action(sv).unwrap());
    }
    assert!(presses.lock().unwrap().is_empty());

    // P1#7c: Increment/Decrement/ShowContextMenu reject disabled & route to resolved.target!
    for action in [Action::Increment, Action::Decrement, Action::ShowContextMenu] {
        let dis = bridge
            .translate_action(&ActionRequest {
                action,
                target_tree: TreeId::ROOT,
                target_node: bridge.encode_store_node_id(slider_disabled),
                data: None,
            })
            .unwrap();
        assert!(!session.dispatch_mod_a11y_action(dis).unwrap());
    }
    assert!(keydowns.lock().unwrap().is_empty());

    // While `tab_index_btn` holds focus, targeting `slider_ok` focuses `slider_ok` and delivers
    // ArrowUp / ArrowDown / ContextMenu directly to `slider_ok`!
    assert_eq!(session.focused_node(), Some(tab_index_btn));
    for (action, expected_key) in [
        (Action::Increment, "ArrowUp"),
        (Action::Decrement, "ArrowDown"),
        (Action::ShowContextMenu, "ContextMenu"),
    ] {
        let req = bridge
            .translate_action(&ActionRequest {
                action,
                target_tree: TreeId::ROOT,
                target_node: bridge.encode_store_node_id(slider_ok),
                data: None,
            })
            .unwrap();
        let _ = session.dispatch_mod_a11y_action(req).unwrap();
        assert_eq!(session.focused_node(), Some(slider_ok));
        assert_eq!(
            keydowns.lock().unwrap().last().cloned(),
            Some((slider_ok, expected_key.to_owned()))
        );
    }

    // P1#7d: ScrollIntoView emits ScrollEvent::Scroll to app!
    let siv = bridge
        .translate_action(&ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(deep_row),
            data: None,
        })
        .unwrap();
    assert!(session.dispatch_mod_a11y_action(siv).unwrap());
    let emitted = scrolls.lock().unwrap();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, scroll_id);
    assert!(emitted[0].2 > 100.0);
}

#[test]
fn inactive_bridge_keeps_a11y_dirty_nodes_bounded_and_cleared_across_120_plus_frames() {
    struct ContinuousTransformHook {
        target: NodeId,
        tick: u32,
    }
    impl CompositorFrameHook for ContinuousTransformHook {
        fn register_tables(&self) {}
        fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: nativeview_backend_skia::TargetsOf<'_>) {}
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: nativeview_backend_skia::TargetsOf<'_>) {}
        fn advance(&mut self, _: f32) -> bool {
            self.tick = self.tick.wrapping_add(1);
            true
        }
        fn advance_collecting(
            &mut self,
            dt_s: f32,
            composite_dirty: &mut Vec<NodeId>,
            _: &mut Vec<NodeId>,
        ) -> bool {
            self.advance(dt_s);
            composite_dirty.push(self.target);
            true
        }
        fn needs_next_frame(&self) -> bool {
            true
        }
        fn set_reduce_animations(&mut self, _: bool) -> bool {
            false
        }
        fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
            if node == self.target {
                let mut t = target.unwrap_or_default();
                t.translate_x = (self.tick % 64) as f32 + 1.0;
                Some(t)
            } else {
                target
            }
        }
        fn reset(&mut self) {}
    }

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (input_id, anim_id) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(260.0))
            .flex_direction(FlexDirection::Column);
        let input = tx.create();
        tx.edit::<Layout>(input)
            .width(Length::points(240.0))
            .height(Length::points(32.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(input).captures_text_keys(true);
        tx.edit::<TextInput>(input).value("hello world");

        let anim = tx.create();
        tx.edit::<Layout>(anim)
            .width(Length::points(100.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Accessibility>(anim).role(Some(AriaRole::Button)).label("Spinner");

        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(300.0))
            .height(Length::points(140.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(scroll).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);
        let mut rows = Vec::new();
        for i in 0..20u32 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(280.0))
                .height(Length::points(24.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(r).text(&format!("Line {i}"));
            rows.push(r);
        }
        tx.set_children(scroll, &rows);
        tx.set_children(NodeId::ROOT, &[input, anim, scroll]);
        tx.commit_into(&mut changes);
        (input, anim)
    };

    let mut session = DesktopSession::new(
        RecordingApp::from_store(&store),
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 260.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    crate::services::register_shell_skia_capabilities(session.replica_mut().backend_mut());
    session.replica_mut().backend_mut().register_frame_hook(ContinuousTransformHook {
        target: anim_id,
        tick: 0,
    });
    session.render_and_rasterize().expect("render");
    let mut inactive_bridge = AccessKitTreeBridge::new();
    assert!(!inactive_bridge.is_active());

    // 1. Even without syncing, continuous transform ticks deduplicate `a11y_dirty_nodes`.
    for _ in 0..140 {
        assert!(session.tick_animations());
    }
    assert_eq!(session.a11y_dirty_nodes_len(), 1);

    // 2. Inactive sync clears pending dirty nodes & flags immediately across 140 mixed frames.
    assert!(session.sync_a11y_incremental(&mut inactive_bridge, "Inactive", false).is_none());
    assert_eq!(session.a11y_dirty_nodes_len(), 0);
    assert!(!session.has_pending_a11y_dirty());

    assert!(session.focus_node(Some(input_id)).unwrap());
    for frame in 0..140u32 {
        assert!(session.tick_animations());
        let dy = if frame % 2 == 0 { 8.0 } else { -8.0 };
        let _ = session.handle_scroll_logical(60.0, 120.0, 0.0, dy).unwrap();
        let _ = session
            .handle_keyboard_input(&Key::Character("a".into()), Some("a"), ModifiersState::empty())
            .unwrap();
        let _ = session.handle_ime(&Ime::Preedit("x".into(), Some((0, 1)))).unwrap();
        let _ = session.handle_ime(&Ime::Commit("x".into())).unwrap();
        let _ = session
            .handle_pointer_down_logical(4.0, 16.0, 0, ModifiersState::empty())
            .unwrap();
        let _ = session.handle_pointer_move_logical(64.0, 16.0).unwrap();
        session.handle_pointer_up_logical();

        assert!(session.sync_a11y_incremental(&mut inactive_bridge, "Inactive", false).is_none());
        assert_eq!(
            session.a11y_dirty_nodes_len(),
            0,
            "inactive bridge must drain a11y_dirty_nodes every frame (frame {frame})"
        );
        assert!(!session.has_pending_a11y_dirty());
    }

    // 3. `tick_animations_for_a11y(false)` skips dirty tracking completely while inactive.
    for _ in 0..140 {
        assert!(session.tick_animations_for_a11y(false));
        assert_eq!(session.a11y_dirty_nodes_len(), 0);
        assert!(!session.has_pending_a11y_dirty());
    }
}

