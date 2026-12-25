use super::*;

#[test]
fn hover_wire_frame_during_cursor_moved_and_leave_syncs_accesskit() {
    struct HoverTooltipApp {
        store: NodeStore,
        changes: ChangeSet,
        encoder: WireEncoder,
        frame_buf: Vec<u8>,
        trigger_id: NodeId,
        tooltip_id: NodeId,
        generation: u64,
    }
    impl HoverTooltipApp {
        fn new() -> Self {
            register_core_tables();
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let (trigger_id, tooltip_id) = {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT)
                    .width(Length::points(320.0))
                    .height(Length::points(200.0))
                    .flex_direction(FlexDirection::Column);
                let trigger = tx.create();
                tx.edit::<Layout>(trigger)
                    .width(Length::points(120.0))
                    .height(Length::points(40.0))
                    .flex_shrink(0.0);
                tx.edit::<Accessibility>(trigger)
                    .role(Some(AriaRole::Button))
                    .label("Info");
                tx.edit::<Interaction>(trigger)
                    .listen(InteractionEvent::PointerEnter)
                    .listen(InteractionEvent::PointerLeave);

                let tip = tx.create();
                tx.edit::<Layout>(tip)
                    .display(Display::None)
                    .width(Length::points(160.0))
                    .height(Length::points(28.0))
                    .flex_shrink(0.0);
                tx.edit::<Accessibility>(tip)
                    .role(Some(AriaRole::Tooltip))
                    .label("Helpful hover tip");

                tx.set_children(NodeId::ROOT, &[trigger, tip]);
                tx.commit_into(&mut changes);
                (trigger, tip)
            };
            let mut encoder = WireEncoder::default();
            let mut frame_buf = Vec::new();
            encoder.encode_full(&store, &mut frame_buf);
            Self {
                store,
                changes,
                encoder,
                frame_buf,
                trigger_id,
                tooltip_id,
                generation: 1,
            }
        }
    }
    impl DesktopApp for HoverTooltipApp {
        fn render(&mut self, _: FrameId) -> &[u8] {
            &self.frame_buf
        }
        fn dispatch_events(&mut self, batch: ValidatedEvents<'_>) -> bool {
            let mut changed = false;
            for ev in batch.iter() {
                if ev.node() != self.trigger_id {
                    continue;
                }
                let next_display = match ev.interaction() {
                    Some(InteractionEvent::PointerEnter) => Some(Display::Flex),
                    Some(InteractionEvent::PointerLeave) => Some(Display::None),
                    _ => None,
                };
                if let Some(display) = next_display {
                    let mut tx = self.store.tx();
                    tx.edit::<Layout>(self.tooltip_id).display(display);
                    tx.commit_into(&mut self.changes);
                    self.frame_buf.clear();
                    self.encoder
                        .encode(&self.store, &self.changes, &mut self.frame_buf);
                    changed = true;
                }
            }
            changed
        }
        fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
            false
        }
        fn reload(&mut self, _: &std::path::Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> {
            self.generation += 1;
            Ok(self.generation)
        }
        fn generation(&self) -> u64 {
            self.generation
        }
    }

    let app = HoverTooltipApp::new();
    let tooltip_id = app.tooltip_id;
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("initial render");

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let full = session.build_a11y_full_tree(&mut bridge, "Hover Demo");
    let initial_map: HashMap<_, _> = full.nodes.into_iter().collect();
    assert!(!initial_map.contains_key(&bridge.encode_store_node_id(tooltip_id)));
    assert!(!session.has_pending_a11y_dirty());

    // Hovering onto trigger renders a synchronous wire frame showing the tooltip.
    assert!(session.handle_pointer_move_logical(40.0, 20.0).unwrap());
    assert!(
        session.has_pending_a11y_dirty(),
        "hover wire frame during CursorMoved must mark pending a11y dirty"
    );
    let show_upd = session
        .sync_a11y_incremental(&mut bridge, "Hover Demo", false)
        .expect("tooltip reveal must sync to AccessKit");
    let show_map: HashMap<_, _> = show_upd.nodes.into_iter().collect();
    let tip = show_map
        .get(&bridge.encode_store_node_id(tooltip_id))
        .expect("tooltip node emitted");
    assert_eq!(tip.role(), Role::Tooltip);
    assert_eq!(tip.label(), Some("Helpful hover tip"));
    assert!(!session.has_pending_a11y_dirty());

    // Leaving window/trigger hides the tooltip and marks pending a11y dirty again.
    assert!(session.handle_pointer_leave());
    assert!(session.has_pending_a11y_dirty());
    let hide_upd = session
        .sync_a11y_incremental(&mut bridge, "Hover Demo", false)
        .expect("tooltip hide must sync to AccessKit");
    let hide_map: HashMap<_, _> = hide_upd.nodes.into_iter().collect();
    let root = hide_map
        .get(&bridge.encode_store_node_id(NodeId::ROOT))
        .expect("root children updated");
    assert!(!root.children().contains(&bridge.encode_store_node_id(tooltip_id)));
    assert!(!session.has_pending_a11y_dirty());
}

#[test]
fn a11y_click_and_scroll_into_view_on_inline_link_dispatch_inline_glyph_center() {
    use nativeview_tables::tables::{Accessibility, AriaRole, Typography};

    struct InlineLinkApp {
        frame_buf: Vec<u8>,
        presses: Arc<Mutex<Vec<(NodeId, f32, f32)>>>,
    }
    impl DesktopApp for InlineLinkApp {
        fn render(&mut self, _: FrameId) -> &[u8] {
            &self.frame_buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() {
                if ev.interaction() == Some(InteractionEvent::Press) {
                    self.presses
                        .lock()
                        .unwrap()
                        .push((ev.node(), ev.x(), ev.y()));
                }
            }
            false
        }
        fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
            false
        }
        fn reload(
            &mut self,
            _: &std::path::Path,
            _: SurfaceId,
            _: u64,
            _: u64,
            _: &[u8],
        ) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
        fn generation(&self) -> u64 {
            1
        }
    }

    register_core_tables();
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    let (scroller, para, link) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let spacer = tx.create();
        let p = tx.create();
        let pre = tx.create();
        let lnk = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(280.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(280.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Layout>(spacer)
            .width(Length::points(260.0))
            .height(Length::points(180.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(p)
            .width(Length::points(260.0))
            .flex_shrink(0.0);
        tx.edit::<Typography>(p).font_size(16.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(pre).text("Read the ");
        tx.edit::<Accessibility>(lnk).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(lnk)
            .listen(InteractionEvent::Press)
            .focusable(true);
        tx.edit::<TextContent>(lnk).text("Guide");
        tx.set_children(p, &[pre, lnk]);
        tx.set_children(sc, &[spacer, p]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut ch);
        (sc, p, lnk)
    };

    let mut enc = WireEncoder::default();
    let mut frame_buf = Vec::new();
    enc.encode_full(&store, &mut frame_buf);
    let presses = Arc::new(Mutex::new(Vec::new()));
    let app = InlineLinkApp {
        frame_buf,
        presses: Arc::clone(&presses),
    };
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport { width: 280.0, height: 100.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    session.render_and_rasterize().expect("initial render");
    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let _ = session.build_a11y_full_tree(&mut bridge, "Inline A11y");

    let siv = bridge
        .translate_action(&ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(link),
            data: None,
        })
        .expect("translate ScrollIntoView");
    assert!(session.dispatch_mod_a11y_action(siv).expect("dispatch ScrollIntoView"));
    assert!(
        session.replica().backend().scroll_offset(scroller).1 > 80.0,
        "ScrollIntoView on inline Link must scroll ancestor container"
    );

    let click = bridge
        .translate_action(&ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: bridge.encode_store_node_id(link),
            data: None,
        })
        .expect("translate Click");
    assert!(session.dispatch_mod_a11y_action(click).expect("dispatch Click"));
    let got = presses.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, link);
    let expected = session
        .replica()
        .backend()
        .inline_node_bounds(session.replica().store(), para, link)
        .expect("inline link bounds");
    assert!(
        got[0].1 > 20.0 && (got[0].1 - (expected.x + expected.width * 0.5)).abs() < 1.0,
        "a11y Click on inline Link must send glyph center x, got {:?} vs {expected:?}",
        got[0]
    );
    assert!(
        (got[0].2 - (expected.y + expected.height * 0.5)).abs() < 1.0,
        "a11y Click on inline Link must send glyph center y, got {:?} vs {expected:?}",
        got[0]
    );
}
