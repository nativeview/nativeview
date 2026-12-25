use super::*;

#[test]
fn desktop_session_accesskit_full_sync_actions_scroll_and_reload_epoch_invalidation() {
    let app = A11yTestApp::new();
    let btn_id = app.btn_id;
    let input_id = app.input_id;
    let scroll_id = app.scroll_id;
    let deep_item_id = app.deep_item_id;
    let hidden_id = app.hidden_id;
    let press_count = Arc::clone(&app.press_count);
    let last_text = Arc::clone(&app.last_text);

    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 260.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    crate::services::register_shell_skia_capabilities(session.replica_mut().backend_mut());
    session.render_and_rasterize().expect("initial render");

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let full = session.build_a11y_full_tree(&mut bridge, "A11y Demo");
    let by_id: HashMap<_, _> = full.nodes.into_iter().collect();
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(hidden_id)));
    assert_eq!(by_id[&bridge.encode_store_node_id(btn_id)].role(), Role::Button);
    assert_eq!(by_id[&bridge.encode_store_node_id(input_id)].role(), Role::TextInput);
    assert_eq!(by_id[&bridge.encode_store_node_id(input_id)].value(), Some("alice"));

    // 1. Click action increments counter and triggers minimal incremental label update.
    let click_req = ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: bridge.encode_store_node_id(btn_id),
        data: None,
    };
    let resolved = bridge.translate_action(&click_req).expect("click resolved");
    assert!(session.dispatch_mod_a11y_action(resolved).expect("dispatch click"));
    assert_eq!(press_count.load(Ordering::Relaxed), 1);
    let inc = session
        .sync_a11y_incremental(&mut bridge, "A11y Demo", false)
        .expect("incremental label update");
    assert_eq!(inc.nodes.len(), 1);
    assert_eq!(inc.nodes[0].1.label(), Some("Clicks: 1"));

    // 2. Focus + SetValue + SetTextSelection + ReplaceSelectedText on TextInput.
    let set_val = bridge
        .translate_action(&ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(input_id),
            data: Some(ActionData::Value("hello world".into())),
        })
        .expect("set_value");
    assert!(session.dispatch_mod_a11y_action(set_val).expect("dispatch set_value"));
    assert_eq!(session.focused_node(), Some(input_id));
    assert_eq!(last_text.lock().expect("last_text lock").as_str(), "hello world");

    let run_id = encode_text_run_id(bridge.epoch(), input_id);
    let set_sel = bridge
        .translate_action(&ActionRequest {
            action: Action::SetTextSelection,
            target_tree: TreeId::ROOT,
            target_node: run_id,
            data: Some(ActionData::SetTextSelection(TextSelection {
                anchor: TextPosition { node: run_id, character_index: 6 },
                focus: TextPosition { node: run_id, character_index: 11 },
            })),
        })
        .expect("set_selection");
    assert!(session.dispatch_mod_a11y_action(set_sel).expect("dispatch sel"));
    assert_eq!(session.selected_text().as_deref(), Some("world"));

    let replace_sel = bridge
        .translate_action(&ActionRequest {
            action: Action::ReplaceSelectedText,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(input_id),
            data: Some(ActionData::Value("NV".into())),
        })
        .expect("replace");
    assert!(session.dispatch_mod_a11y_action(replace_sel).expect("dispatch replace"));
    assert_eq!(last_text.lock().expect("last_text lock").as_str(), "hello NV");

    // 3. Blur clears focus cleanly.
    let blur = bridge
        .translate_action(&ActionRequest {
            action: Action::Blur,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(input_id),
            data: None,
        })
        .expect("blur");
    assert!(session.dispatch_mod_a11y_action(blur).expect("dispatch blur"));
    assert_eq!(session.focused_node(), None);

    // 4. ScrollIntoView scrolls deep item into viewport, ignores display:none, & SetScrollOffset jumps cleanly.
    assert_eq!(session.backend().scroll_offset(scroll_id), (0.0, 0.0));
    let hidden_siv = bridge
        .translate_action(&ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(hidden_id),
            data: None,
        })
        .expect("hidden scroll_into_view");
    assert!(!session.dispatch_mod_a11y_action(hidden_siv).expect("dispatch hidden siv"));

    let siv = bridge
        .translate_action(&ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(deep_item_id),
            data: None,
        })
        .expect("scroll_into_view");
    assert!(session.dispatch_mod_a11y_action(siv).expect("dispatch scroll_into_view"));
    assert!(session.backend().scroll_offset(scroll_id).1 > 100.0);

    let abs_scroll = bridge
        .translate_action(&ActionRequest {
            action: Action::SetScrollOffset,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(scroll_id),
            data: Some(ActionData::SetScrollOffset(Point { x: 0.0, y: 24.0 })),
        })
        .expect("set_scroll_offset");
    assert!(session.dispatch_mod_a11y_action(abs_scroll).expect("dispatch abs scroll"));
    assert!((session.backend().scroll_offset(scroll_id).1 - 24.0).abs() < 1e-3);

    // 5. Tier-2 DylibReload advances store_generation -> advancing bridge epoch rejects old IDs.
    let gen_before = session.store_generation();
    let stale_btn_id = bridge.encode_store_node_id(btn_id);
    session
        .handle_hot_patch(HotPatchMsg::DylibReload {
            generation: 2,
            base_generation: 1,
            dylib_path: "dummy.dylib".into(),
            build_ms: 10,
            place_remap: Vec::new(),
        })
        .expect("dylib reload");
    assert_ne!(session.store_generation(), gen_before);
    bridge.advance_epoch();
    assert!(bridge
        .translate_action(&ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: stale_btn_id,
            data: None,
        })
        .is_none());
}


#[test]
fn display_contents_subtree_and_virtualized_sticky_coords_match_skia_visual_rect() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (contents_wrap, contents_btn, scroll_id, sticky_hdr, sticky_btn, normal_row) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(260.0))
            .flex_direction(FlexDirection::Column);

        let wrap = tx.create();
        tx.edit::<Layout>(wrap).display(Display::Contents);
        let cbtn = tx.create();
        tx.edit::<Layout>(cbtn)
            .width(Length::points(120.0))
            .height(Length::points(32.0))
            .flex_shrink(0.0);
        tx.edit::<Accessibility>(cbtn)
            .role(Some(AriaRole::Button))
            .label("Inside Contents");
        tx.edit::<Interaction>(cbtn).listen(InteractionEvent::Press);
        tx.set_children(wrap, &[cbtn]);

        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(300.0))
            .height(Length::points(160.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(scroll)
            .axes(ScrollAxes::Vertical)
            .virtual_top_spacer(Some(400.0));
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

        let hdr = tx.create();
        tx.edit::<Layout>(hdr)
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .width(Length::points(300.0))
            .height(Length::points(32.0))
            .flex_shrink(0.0);
        let sbtn = tx.create();
        tx.edit::<Layout>(sbtn)
            .width(Length::points(80.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Accessibility>(sbtn)
            .role(Some(AriaRole::Button))
            .label("Pinned Action");
        tx.set_children(hdr, &[sbtn]);

        let mut rows = vec![hdr];
        for i in 0..20u32 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(280.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(r).text(&format!("VRow {i}"));
            rows.push(r);
        }
        let nrow = rows[3];
        tx.set_children(scroll, &rows);
        tx.set_children(NodeId::ROOT, &[wrap, scroll]);
        tx.commit_into(&mut changes);
        (wrap, cbtn, scroll, hdr, sbtn, nrow)
    };

    let app = RecordingApp::from_store(&store);
    let presses = Arc::clone(&app.presses);
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 260.0, scale_factor: 2.0 },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("render");

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let full = session.build_a11y_full_tree(&mut bridge, "VirtSticky");
    let by_id: HashMap<_, _> = full.nodes.into_iter().collect();
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(contents_wrap)));
    let cbtn_node = by_id
        .get(&bridge.encode_store_node_id(contents_btn))
        .expect("display:contents child MUST stay in AccessKit tree");
    assert_eq!(cbtn_node.label(), Some("Inside Contents"));
    assert!(cbtn_node.bounds().is_some_and(|b| b.width() > 100.0));

    // Clicking the child inside display:contents succeeds!
    let click = bridge
        .translate_action(&ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(contents_btn),
            data: None,
        })
        .unwrap();
    assert!(session.dispatch_mod_a11y_action(click).unwrap());
    assert_eq!(presses.lock().unwrap().as_slice(), &[contents_btn]);

    // Scroll virtualized container past virtual_top_spacer=400.0 -> visual_shift = 60.0.
    let scroll_act = bridge
        .translate_action(&ActionRequest {
            action: Action::SetScrollOffset,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(scroll_id),
            data: Some(ActionData::SetScrollOffset(Point { x: 0.0, y: 460.0 })),
        })
        .unwrap();
    assert!(session.dispatch_mod_a11y_action(scroll_act).unwrap());

    let post_full = session.build_a11y_full_tree(&mut bridge, "VirtSticky");
    let map: HashMap<_, _> = post_full.nodes.into_iter().collect();
    let tf_of = |id: NodeId| {
        map[&bridge.encode_store_node_id(id)]
            .transform()
            .copied()
            .unwrap_or(Affine::IDENTITY)
    };
    let root_tf = tf_of(NodeId::ROOT);
    let scroll_tf = tf_of(scroll_id);
    let sticky_tf = tf_of(sticky_hdr);

    let check_rect = |chain: Affine, target: NodeId| {
        let b = map[&bridge.encode_store_node_id(target)].bounds().unwrap();
        let p0 = chain * Point::new(b.x0, b.y0);
        let p1 = chain * Point::new(b.x1, b.y1);
        let expected = session.backend().visual_rect_of(session.store(), target).unwrap();
        assert!((p0.x - f64::from(expected.x * 2.0)).abs() < 1e-2, "x mismatch for {target:?}");
        assert!((p0.y - f64::from(expected.y * 2.0)).abs() < 1e-2, "y mismatch for {target:?}");
        assert!((p1.y - p0.y - f64::from(expected.height * 2.0)).abs() < 1e-2);
    };
    check_rect(root_tf * scroll_tf * sticky_tf, sticky_btn);
    check_rect(root_tf * scroll_tf, normal_row);
}

#[test]
fn real_desktop_session_scroll_typing_ime_drag_and_animation_sync_in_o1() {
    struct StepTransformHook {
        target: NodeId,
        steps: Vec<(f32, f32)>,
        cursor: usize,
        tx: f32,
        opacity: f32,
    }
    impl CompositorFrameHook for StepTransformHook {
        fn register_tables(&self) {}
        fn after_commit(
            &mut self,
            _: &NodeStore,
            _: &ChangeSet,
            _: nativeview_backend_skia::TargetsOf<'_>,
        ) {
        }
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: nativeview_backend_skia::TargetsOf<'_>) {}
        fn advance(&mut self, _: f32) -> bool {
            let Some(&(next_tx, next_opacity)) = self.steps.get(self.cursor) else {
                return false;
            };
            self.cursor += 1;
            self.tx = next_tx;
            self.opacity = next_opacity;
            true
        }
        fn advance_collecting(
            &mut self,
            dt_s: f32,
            composite_dirty: &mut Vec<NodeId>,
            _: &mut Vec<NodeId>,
        ) -> bool {
            if self.advance(dt_s) {
                composite_dirty.push(self.target);
                true
            } else {
                false
            }
        }
        fn needs_next_frame(&self) -> bool {
            self.cursor < self.steps.len()
        }
        fn set_reduce_animations(&mut self, _: bool) -> bool {
            false
        }
        fn apply_visual(&self, node: NodeId, style: &mut nativeview_engine::snapshots::VisualSnapshot) {
            if node == self.target {
                style.opacity = self.opacity;
            }
        }
        fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
            if node == self.target && self.tx != 0.0 {
                let mut t = target.unwrap_or_default();
                t.translate_x = self.tx;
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
    let (input_id, anim_id, scroll_id) = {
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
        tx.edit::<Accessibility>(anim).role(Some(AriaRole::Button)).label("Animated");

        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(300.0))
            .height(Length::points(160.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(scroll).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);
        let mut rows = Vec::with_capacity(210);
        for i in 0..210u32 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(280.0))
                .height(Length::points(24.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(r).text(&format!("Item {i}"));
            rows.push(r);
        }
        tx.set_children(scroll, &rows);
        tx.set_children(NodeId::ROOT, &[input, anim, scroll]);
        tx.commit_into(&mut changes);
        (input, anim, scroll)
    };

    let mut session = DesktopSession::new(
        RecordingApp::from_store(&store),
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 260.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    crate::services::register_shell_skia_capabilities(session.replica_mut().backend_mut());
    session.replica_mut().backend_mut().register_frame_hook(StepTransformHook {
        target: anim_id,
        steps: vec![(12.0, 1.0), (0.0, 1.0), (0.0, 0.5)],
        cursor: 0,
        tx: 0.0,
        opacity: 1.0,
    });
    session.render_and_rasterize().expect("render");
    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let full = session.build_a11y_full_tree(&mut bridge, "Perf");
    assert!(full.nodes.len() > 210);

    // 1. Real scroll path -> O(1) incremental sync!
    assert!(session.handle_scroll_logical(60.0, 120.0, 0.0, 48.0).unwrap());
    let sc_upd = session
        .sync_a11y_incremental(&mut bridge, "Perf", false)
        .expect("scroll incremental");
    assert_eq!(bridge.last_sync_nodes_built(), 1, "scroll must build 1 node");
    assert_eq!(sc_upd.nodes[0].0, bridge.encode_store_node_id(scroll_id));
    assert_eq!(sc_upd.nodes[0].1.scroll_y(), Some(48.0));

    // 2. Real typing + IME preedit/commit -> O(1) incremental sync!
    assert!(session.focus_node(Some(input_id)).unwrap());
    let _ = session.sync_a11y_incremental(&mut bridge, "Perf", false);
    assert!(session
        .handle_keyboard_input(&Key::Character("!".into()), Some("!"), ModifiersState::empty())
        .unwrap());
    let key_upd = session
        .sync_a11y_incremental(&mut bridge, "Perf", false)
        .expect("typing incremental");
    assert!(bridge.last_sync_nodes_built() <= 2);
    let key_map: HashMap<_, _> = key_upd.nodes.into_iter().collect();
    assert!(key_map[&bridge.encode_store_node_id(input_id)]
        .value()
        .unwrap()
        .contains('!'));

    assert!(session.handle_ime(&Ime::Preedit("ni".into(), Some((0, 2)))).unwrap());
    let _ = session.sync_a11y_incremental(&mut bridge, "Perf", false);
    assert!(bridge.last_sync_nodes_built() <= 2);
    assert!(session.handle_ime(&Ime::Commit("你".into())).unwrap());
    let ime_upd = session
        .sync_a11y_incremental(&mut bridge, "Perf", false)
        .expect("ime commit incremental");
    assert!(bridge.last_sync_nodes_built() <= 2);
    let ime_map: HashMap<_, _> = ime_upd.nodes.into_iter().collect();
    assert!(ime_map[&bridge.encode_store_node_id(input_id)]
        .value()
        .unwrap()
        .contains('你'));

    // 3. Real drag selection -> marks dirty & syncs selection in O(1)!
    assert!(session
        .handle_pointer_down_logical(4.0, 16.0, 0, winit::keyboard::ModifiersState::empty())
        .unwrap());
    let _ = session.sync_a11y_incremental(&mut bridge, "Perf", false);
    assert!(session.handle_pointer_move_logical(96.0, 16.0).unwrap());
    assert!(session.has_pending_a11y_dirty());
    let drag_upd = session
        .sync_a11y_incremental(&mut bridge, "Perf", false)
        .expect("drag selection incremental");
    assert!(bridge.last_sync_nodes_built() <= 2);
    let drag_map: HashMap<_, _> = drag_upd.nodes.into_iter().collect();
    let sel = drag_map[&bridge.encode_store_node_id(input_id)]
        .text_selection()
        .expect("drag selection present");
    assert_ne!(sel.anchor.character_index, sel.focus.character_index);
    session.handle_pointer_up_logical();

    // 4a. Real transform animation tick -> marks dirty & updates AccessKit transform in O(1)!
    let _ = session.tick_animations();
    assert!(session.has_pending_a11y_dirty());
    let anim_upd = session
        .sync_a11y_incremental(&mut bridge, "Perf", false)
        .expect("animation transform incremental");
    assert!(bridge.last_sync_nodes_built() <= 2);
    assert_eq!(anim_upd.nodes.len(), 1);
    assert_eq!(anim_upd.nodes[0].0, bridge.encode_store_node_id(anim_id));
    assert_eq!(
        anim_upd.nodes[0].1.transform(),
        Some(&Affine::translate((12.0, 0.0)))
    );

    // 4b. Settling frame returning to Transform2D::IDENTITY on a node without a static Transform
    // row MUST emit an O(1) update clearing AccessKit `transform()` to `None`!
    let _ = session.tick_animations();
    assert!(session.has_pending_a11y_dirty());
    let settle_upd = session
        .sync_a11y_incremental(&mut bridge, "Perf", false)
        .expect("settling to identity must emit AccessKit update");
    assert!(bridge.last_sync_nodes_built() <= 2);
    assert_eq!(settle_upd.nodes.len(), 1);
    assert_eq!(settle_upd.nodes[0].0, bridge.encode_store_node_id(anim_id));
    assert_eq!(settle_upd.nodes[0].1.transform(), None);

    // 4c. Pure opacity-only animation step MUST NOT mark a11y dirty or emit an update!
    let _ = session.tick_animations();
    assert!(!session.has_pending_a11y_dirty());
    assert!(session.sync_a11y_incremental(&mut bridge, "Perf", false).is_none());
    assert_eq!(bridge.last_sync_nodes_built(), 0);
}

