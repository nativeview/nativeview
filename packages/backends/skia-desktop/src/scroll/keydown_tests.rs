use std::path::Path;

use nativeview_abi::{
    ColorRgba, EventSet, FrameId, InteractionEvent, NodeId, ScrollEvent, SurfaceId, ValidatedEvents,
};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, Overflow, Scroll, Visual,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};

use crate::input::format_keydown_shorthand;
use crate::{DesktopApp, DesktopHostError, DesktopSession};

struct MockScrollAndKeyApp {
    scroll_events: Vec<(NodeId, f32, f32, f32, f32)>,
    keydown_payloads: Vec<(NodeId, String)>,
    palette_open: bool,
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    initialized: bool,
    frame_buf: Vec<u8>,
}

impl MockScrollAndKeyApp {
    fn new() -> Self {
        register_core_tables();
        Self {
            scroll_events: Vec::new(),
            keydown_payloads: Vec::new(),
            palette_open: false,
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            initialized: false,
            frame_buf: Vec::new(),
        }
    }
}

impl DesktopApp for MockScrollAndKeyApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut tx = self.store.tx();
        if !self.initialized {
            let _ = tx.create_at(NodeId::ROOT);
            let _ = tx.create_at(NodeId::new(2, 0));
            tx.attach::<Scroll>(NodeId::new(2, 0));
            tx.set(NodeId::new(2, 0), Layout::WIDTH, Length::points(200.0));
            tx.set(NodeId::new(2, 0), Layout::HEIGHT, Length::points(100.0));
            tx.set(NodeId::new(2, 0), Layout::FLEX_DIRECTION, FlexDirection::Column);
            tx.set(NodeId::new(2, 0), Visual::OVERFLOW_Y, Overflow::Scroll);
            tx.edit::<Interaction>(NodeId::new(2, 0))
                .focusable(true)
                .listeners(EventSet::one(InteractionEvent::KeyDown));
            tx.edit::<Scroll>(NodeId::new(2, 0))
                .listeners(EventSet::one(ScrollEvent::Scroll));
            for id in [10u32, 11, 12] {
                let nid = NodeId::new(id, 0);
                let _ = tx.create_at(nid);
                tx.set(nid, Layout::WIDTH, Length::points(200.0));
                tx.set(nid, Layout::HEIGHT, Length::points(80.0));
                tx.set(nid, Layout::FLEX_SHRINK, 0.0);
            }
            tx.set_children(
                NodeId::new(2, 0),
                &[NodeId::new(10, 0), NodeId::new(11, 0), NodeId::new(12, 0)],
            );
            tx.set_children(NodeId::ROOT, &[NodeId::new(2, 0)]);
            self.initialized = true;
        }
        for (id, color) in [
            (10u32, Rgba::rgb(239, 68, 68)),
            (11u32, Rgba::rgb(16, 185, 129)),
            (12u32, Rgba::rgb(37, 99, 235)),
        ] {
            let bg = if self.palette_open {
                Rgba::rgb(250, 204, 21)
            } else {
                color
            };
            tx.set(NodeId::new(id, 0), Visual::BACKGROUND, bg);
        }
        tx.commit_into(&mut self.changes);
        self.frame_buf.clear();
        self.encoder
            .encode(&self.store, &self.changes, &mut self.frame_buf);
        &self.frame_buf
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled = false;
        for ev in events.iter() {
            if ev.scroll_event() == Some(ScrollEvent::Scroll) {
                self.scroll_events.push((
                    ev.node(),
                    ev.x(),
                    ev.y(),
                    ev.width(),
                    ev.height(),
                ));
                handled = true;
            } else if ev.interaction() == Some(InteractionEvent::KeyDown) {
                let shorthand = format_keydown_shorthand(
                    ev.key(),
                    ev.meta(),
                    ev.ctrl(),
                    ev.shift(),
                    ev.alt(),
                );
                if ev.meta() && ev.key() == "k" {
                    self.palette_open = !self.palette_open;
                } else if ev.key() == "Escape" {
                    self.palette_open = false;
                }
                self.keydown_payloads.push((ev.node(), shorthand));
                handled = true;
            }
        }
        handled
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(
        &mut self,
        _new_dylib_path: &Path,
        _surface_id: SurfaceId,
        _generation: u64,
        _base_generation: u64,
        _place_remap: &[u8],
    ) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn desktop_session_forwards_wheel_scroll_and_typed_keydown_events() {
    let viewport = Viewport {
        width: 240.0,
        height: 160.0,
        scale_factor: 1.0,
    };
    let app = MockScrollAndKeyApp::new();
    let mut session = DesktopSession::new(app, SurfaceId::ROOT, viewport, ColorRgba::BLACK, false);
    session.render_and_rasterize().unwrap();

    assert_eq!(session.pixel_buffer().get_rgb(50, 20), Some((239, 68, 68)));
    assert_eq!(session.pixel_buffer().get_rgb(50, 120), Some((0, 0, 0)));
    assert_eq!(session.app().scroll_events, vec![(NodeId::new(2, 0), 0.0, 0.0, 200.0, 240.0)]);
    assert!(!session.handle_scroll_logical(220.0, 140.0, 0.0, 60.0).unwrap());

    assert!(session.handle_scroll_logical(50.0, 50.0, 0.0, 100.0).unwrap());
    assert_eq!(session.app().scroll_events[1], (NodeId::new(2, 0), 0.0, 100.0, 200.0, 240.0));
    assert_eq!(session.pixel_buffer().get_rgb(50, 20), Some((16, 185, 129)));
    assert_eq!(session.pixel_buffer().get_rgb(50, 80), Some((37, 99, 235)));
    assert_eq!(session.pixel_buffer().get_rgb(50, 120), Some((0, 0, 0)));
    assert!(session.handle_scroll_logical(50.0, 50.0, 0.0, 500.0).unwrap());
    assert_eq!(session.app().scroll_events[2].2, 140.0);

    assert!(session.handle_keydown("k", true, false, false, false).unwrap());
    assert!(session.app().palette_open);
    assert_eq!(session.pixel_buffer().get_rgb(50, 20), Some((250, 204, 21)));
    assert!(session.handle_keydown("ArrowDown", false, false, false, false).unwrap());
    assert!(session.handle_keydown("ArrowUp", false, false, false, false).unwrap());
    assert!(session.handle_keydown("Enter", false, true, true, false).unwrap());
    assert!(session.handle_keydown("Escape", false, false, false, false).unwrap());
    assert!(!session.app().palette_open);

    let payloads: Vec<&str> = session
        .app()
        .keydown_payloads
        .iter()
        .map(|(_, s)| s.as_str())
        .collect();
    assert_eq!(
        payloads,
        vec!["Cmd+k", "ArrowDown", "ArrowUp", "Ctrl+Shift+Enter", "Escape"]
    );
}

#[test]
fn handle_keyboard_input_sets_in_text_input_flag_before_interceptors_and_respects_priority() {
    use std::sync::{Arc, Mutex};

    use nativeview_abi::{EventBatchBuf, ValidatedEvent};
    use nativeview_backend_skia::{
        A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
        FocusModality, PluginCanvas, SkiaTableSystem, TextExchange,
    };
    use nativeview_layout::TextMeasurer;
    use nativeview_engine::ext::input::{
        Disposition, InputInterceptor, InputPriority, KEY_DOWN,
    };
    use nativeview_engine::LayoutRect;
    use nativeview_store::{NvTable, TableSlot};
    use winit::keyboard::{Key, ModifiersState, NamedKey};

    struct MockEditableSystem {
        editable_node: NodeId,
        handle_key_hits: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl EditHandler for MockEditableSystem {
        fn handles_node(&self, _store: &NodeStore, node: NodeId) -> bool {
            node == self.editable_node
        }
        fn on_focus_changed(&self, _: &NodeStore, _: Option<NodeId>, _: Option<NodeId>) {}
        fn on_commit_sync(&self, _: &NodeStore, _: NodeId) {}
        fn reset_edit_state(&self) {}
        fn node_value(&self, _: &NodeStore, _: NodeId) -> Option<String> { None }
        fn selection_bytes(&self, _: NodeId) -> Option<(usize, usize)> { None }
        fn selected_text(&self, _: &NodeStore, _: NodeId) -> Option<String> { None }
        fn is_composing(&self) -> bool { false }
        fn cancel_composition(
            &self,
            _: NodeId,
            _: SurfaceId,
            _: nativeview_abi::TimestampUs,
            _: &mut EventBatchBuf,
        ) -> bool {
            false
        }
        fn ime_cursor_rect(
            &self,
            _: &NodeStore,
            _: NodeId,
            _: LayoutRect,
            _: f32,
            _: &dyn TextMeasurer,
        ) -> Option<LayoutRect> {
            None
        }
        fn handle_ime(&self, _: &mut EditCtx<'_>, _: NodeId, _: EditImeEvent<'_>) -> EditOutcome {
            EditOutcome::default()
        }
        fn handle_key(
            &self,
            _: &mut EditCtx<'_>,
            _: NodeId,
            _: LayoutRect,
            _: EditKeyInput<'_>,
            _: &mut dyn TextExchange,
        ) -> EditKeyOutcome {
            self.handle_key_hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            EditKeyOutcome::Ignored
        }
        fn handle_pointer_down(
            &self,
            _: &mut EditCtx<'_>,
            _: NodeId,
            _: f32,
            _: f32,
            _: LayoutRect,
            _: u32,
        ) -> bool {
            false
        }
        fn handle_pointer_move(
            &self,
            _: &mut EditCtx<'_>,
            _: Option<NodeId>,
            _: f32,
            _: f32,
            _: Option<LayoutRect>,
        ) -> Option<NodeId> {
            None
        }
        fn clear_pointer_drag(&self) {}
        fn is_dragging_selection(&self) -> bool { false }
        fn handle_a11y_edit(
            &self,
            _: &mut EditCtx<'_>,
            _: NodeId,
            _: A11yEditOp<'_>,
        ) -> Option<EditOutcome> {
            None
        }
    }

    impl nativeview_backend_skia::CompositorTableSystem for MockEditableSystem {
        fn slot(&self) -> TableSlot {
            Interaction::slot()
        }
        fn edit_handler(&self) -> Option<&dyn EditHandler> {
            Some(self)
        }
    }

    impl SkiaTableSystem for MockEditableSystem {
        fn paint(&self, _: &NodeStore, _: NodeId, _: &PluginCanvas<'_>) -> bool {
            false
        }
    }

    struct SpyInterceptor {
        label: &'static str,
        consume_tab: bool,
        log: Arc<Mutex<Vec<(&'static str, bool)>>>,
    }

    impl InputInterceptor<DesktopSession<MockScrollAndKeyApp>> for SpyInterceptor {
        fn intercept(
            &mut self,
            ev: &ValidatedEvent<'_>,
            _cx: &mut DesktopSession<MockScrollAndKeyApp>,
        ) -> Disposition {
            self.log.lock().unwrap().push((self.label, ev.in_text_input()));
            if self.consume_tab && ev.key() == "Tab" {
                Disposition::Consumed
            } else {
                Disposition::PassThrough
            }
        }
    }

    let viewport = Viewport {
        width: 240.0,
        height: 160.0,
        scale_factor: 1.0,
    };
    let app = MockScrollAndKeyApp::new();
    let mut session = DesktopSession::new(app, SurfaceId::ROOT, viewport, ColorRgba::BLACK, false);
    session.render_and_rasterize().unwrap();
    let editable = NodeId::new(2, 0);
    let edit_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    session
        .replica
        .backend_mut()
        .register_table_system(MockEditableSystem {
            editable_node: editable,
            handle_key_hits: Arc::clone(&edit_hits),
        });

    let log: Arc<Mutex<Vec<(&'static str, bool)>>> = Arc::new(Mutex::new(Vec::new()));
    // Register NORMAL first, then HIGH: HIGH must still execute first, and NORMAL must execute
    // before the built-in TabMovesFocus (LOW).
    session.push_key_interceptor(
        KEY_DOWN,
        Box::new(SpyInterceptor {
            label: "normal",
            consume_tab: true,
            log: Arc::clone(&log),
        }),
    );
    session.push_key_interceptor_with_priority(
        KEY_DOWN,
        InputPriority::HIGH,
        Box::new(SpyInterceptor {
            label: "high",
            consume_tab: false,
            log: Arc::clone(&log),
        }),
    );

    // Unfocused: IN_TEXT_INPUT must be false.
    let _ = session
        .handle_keyboard_input(&Key::Character("a".into()), Some("a"), ModifiersState::empty())
        .unwrap();
    assert_eq!(*log.lock().unwrap(), vec![("high", false), ("normal", false)]);

    // Focus the editable node: IN_TEXT_INPUT must be set BEFORE intercept_key_down runs.
    log.lock().unwrap().clear();
    let _ = session.focus_node_with_modality(Some(editable), FocusModality::Keyboard);
    assert_eq!(session.focused_node(), Some(editable));
    let _ = session
        .handle_keyboard_input(&Key::Named(NamedKey::Tab), None, ModifiersState::empty())
        .unwrap();
    assert_eq!(*log.lock().unwrap(), vec![("high", true), ("normal", true)]);
    // Because NORMAL consumed Tab before TabMovesFocus (LOW), focus must stay on `editable`.
    assert_eq!(session.focused_node(), Some(editable));

    // Pass-through interceptor blurring `editable` must prevent stale `in_text_input` from
    // routing the key into `EditHandler::handle_key`.
    struct BlurOnX;
    impl InputInterceptor<DesktopSession<MockScrollAndKeyApp>> for BlurOnX {
        fn intercept(
            &mut self,
            ev: &ValidatedEvent<'_>,
            cx: &mut DesktopSession<MockScrollAndKeyApp>,
        ) -> Disposition {
            if ev.key() == "x" {
                let _ = cx.focus_node_with_modality(None, FocusModality::Programmatic);
            }
            Disposition::PassThrough
        }
    }
    session.push_key_interceptor(KEY_DOWN, Box::new(BlurOnX));
    edit_hits.store(0, std::sync::atomic::Ordering::Relaxed);
    let _ = session
        .handle_keyboard_input(&Key::Character("x".into()), Some("x"), ModifiersState::empty())
        .unwrap();
    assert_eq!(session.focused_node(), None);
    assert_eq!(
        edit_hits.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "post-interceptor focus blur must skip EditHandler::handle_key"
    );
}
