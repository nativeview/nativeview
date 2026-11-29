//! End-to-end `DesktopSession` tests for:
//! 1. `Press` firing on pointer release only (and drag-off cancellation).
//! 2. Declarative pointer capture (`OnPrimaryDown`) surviving `CursorLeft` + `Focused(false)` ->
//!    `PointerCancel`.
//! 3. `Tab` / `Shift+Tab` keyboard focus traversal (`FocusModality::Keyboard` / `:focus-visible`),
//!    `Interaction::focusable()`, `tab_index` ordering, and disabled skipping.

use std::path::Path;

use nve_abi::{
    ColorRgba, EventSet, FrameId, InteractionEvent, NodeId, SurfaceId, ValidatedEvents,
};
use nve_backend_skia::{FocusModality, InteractionState};
use nve_engine::Viewport;
use nve_store::wire::WireEncoder;
use nve_store::{ChangeSet, Length, NodeStore};
use nve_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, PointerCaptureMode,
};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{DesktopApp, DesktopHostError, DesktopSession};

struct PointerAndFocusApp {
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    initialized: bool,
    frame_buf: Vec<u8>,
    log: Vec<(NodeId, InteractionEvent, bool, bool)>,
    pointer_buttons_log: Vec<(NodeId, InteractionEvent, u8, u16)>,
}

impl PointerAndFocusApp {
    fn new() -> Self {
        register_core_tables();
        Self {
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            initialized: false,
            frame_buf: Vec::new(),
            log: Vec::new(),
            pointer_buttons_log: Vec::new(),
        }
    }
}

impl DesktopApp for PointerAndFocusApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut tx = self.store.tx();
        if !self.initialized {
            // 10: button (focusable, Press + PointerDown/Up)
            // 11: slider thumb (capture_mode = OnPrimaryDown, PointerDown/Move/Up/Cancel)
            // 12: tab_index=1 button (comes first in Tab order!)
            // 13: disabled focusable button (must be skipped!)
            // 14: tab_index=-1 node (clickable focus, skipped by Tab!)
            for id in [10u32, 11, 12, 13, 14] {
                let nid = NodeId::new(id, 0);
                let _ = tx.create_at(nid);
                tx.edit::<Layout>(nid)
                    .width(Length::points(120.0))
                    .height(Length::points(30.0));
            }
            tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

            tx.edit::<Interaction>(NodeId::new(10, 0))
                .focusable(true)
                .listeners(
                    EventSet::one(InteractionEvent::Press)
                        .with(InteractionEvent::PointerDown)
                        .with(InteractionEvent::PointerUp)
                        .with(InteractionEvent::Focus)
                        .with(InteractionEvent::Blur),
                );
            tx.edit::<Interaction>(NodeId::new(11, 0))
                .capture_mode(PointerCaptureMode::OnPrimaryDown)
                .listeners(
                    EventSet::one(InteractionEvent::PointerDown)
                        .with(InteractionEvent::PointerMove)
                        .with(InteractionEvent::PointerUp)
                        .with(InteractionEvent::PointerCancel),
                );
            tx.edit::<Interaction>(NodeId::new(12, 0))
                .focusable(true)
                .tab_index(Some(1))
                .listeners(EventSet::one(InteractionEvent::Focus));
            tx.edit::<Interaction>(NodeId::new(13, 0))
                .focusable(true)
                .disabled(true);
            tx.edit::<Interaction>(NodeId::new(14, 0))
                .focusable(true)
                .tab_index(Some(-1));

            tx.set_children(
                NodeId::ROOT,
                &[
                    NodeId::new(10, 0),
                    NodeId::new(11, 0),
                    NodeId::new(12, 0),
                    NodeId::new(13, 0),
                    NodeId::new(14, 0),
                ],
            );
            self.initialized = true;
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
            if let Some(ie) = ev.interaction() {
                self.log
                    .push((ev.node(), ie, ev.is_capture(), ev.bubbles()));
                if matches!(
                    ie,
                    InteractionEvent::PointerDown
                        | InteractionEvent::PointerMove
                        | InteractionEvent::PointerUp
                ) {
                    self.pointer_buttons_log
                        .push((ev.node(), ie, ev.pointer_button(), ev.pointer_buttons()));
                }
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
    ) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn press_fires_on_release_only_and_capture_survives_cursor_left_until_window_blur() {
    let vp = Viewport {
        width: 300.0,
        height: 240.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PointerAndFocusApp::new(),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    let n10 = NodeId::new(10, 0);
    let n11 = NodeId::new(11, 0);
    let r10 = session.layout_of(n10).unwrap();
    let r11 = session.layout_of(n11).unwrap();
    let none = ModifiersState::empty();

    // 1. PointerDown on button 10 must NOT emit Press yet; PointerUp on button 10 emits Press.
    session
        .handle_pointer_down_logical(r10.x + 20.0, r10.y + 15.0, 0, none)
        .unwrap();
    assert!(
        !session
            .app()
            .log
            .iter()
            .any(|&(_, ev, _, _)| ev == InteractionEvent::Press),
        "Press must NOT fire on pointer down"
    );
    assert!(session
        .app()
        .log
        .iter()
        .any(|&(id, ev, _, _)| id == n10 && ev == InteractionEvent::PointerDown));

    session
        .handle_pointer_up_logical_ex(r10.x + 20.0, r10.y + 15.0, 0, none)
        .unwrap();
    assert!(session
        .app()
        .log
        .iter()
        .any(|&(id, ev, _, _)| id == n10 && ev == InteractionEvent::Press));

    // 2. Dragging off button 10 before release cancels Press.
    session.app_mut().log.clear();
    session
        .handle_pointer_down_logical(r10.x + 20.0, r10.y + 15.0, 0, none)
        .unwrap();
    session.handle_pointer_move_logical(260.0, 200.0).unwrap();
    session
        .handle_pointer_up_logical_ex(260.0, 200.0, 0, none)
        .unwrap();
    assert!(!session
        .app()
        .log
        .iter()
        .any(|&(_, ev, _, _)| ev == InteractionEvent::Press));

    // 3. Synchronous declarative capture on slider thumb 11 survives CursorLeft and cancels on blur.
    session.app_mut().log.clear();
    session
        .handle_pointer_down_logical(r11.x + 20.0, r11.y + 15.0, 0, none)
        .unwrap();
    assert_eq!(session.backend().captured_node(), Some(n11));

    // Cursor leaves window -> capture MUST survive!
    let _ = session.handle_pointer_leave();
    assert_eq!(session.backend().captured_node(), Some(n11));

    // Drag move outside window bounds still routes CAPTURE | NO_BUBBLE PointerMove to n11!
    session.handle_pointer_move_logical(280.0, 220.0).unwrap();
    assert!(session.app().log.iter().any(|&(id, ev, cap, bubbles)| {
        id == n11 && ev == InteractionEvent::PointerMove && cap && !bubbles
    }));

    // OS WindowEvent::Focused(false) -> releases capture and emits PointerCancel!
    session.handle_window_blur().unwrap();
    assert_eq!(session.backend().captured_node(), None);
    assert!(session.app().log.iter().any(|&(id, ev, cap, bubbles)| {
        id == n11 && ev == InteractionEvent::PointerCancel && cap && !bubbles
    }));
}

#[test]
fn tab_traversal_honors_tab_index_skips_disabled_and_sets_keyboard_focus_visible() {
    let vp = Viewport {
        width: 300.0,
        height: 240.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PointerAndFocusApp::new(),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    let n10 = NodeId::new(10, 0);
    let n12 = NodeId::new(12, 0);
    let n14 = NodeId::new(14, 0);
    let tab = Key::Named(NamedKey::Tab);
    let none = ModifiersState::empty();
    let shift = ModifiersState::SHIFT;

    // Tab 1 -> n12 (positive tab_index=1 comes first!), Keyboard modality -> FOCUS_VISIBLE!
    assert!(session.handle_keyboard_input(&tab, None, none).unwrap());
    assert_eq!(session.focused_node(), Some(n12));
    assert_eq!(
        session.backend().interaction_tracker().focus_modality(),
        FocusModality::Keyboard
    );
    assert_eq!(
        session.backend().interaction_state(n12),
        InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE
    );

    // Tab 2 -> n10 (natural order; skips disabled n13 and tab_index=-1 n14!).
    assert!(session.handle_keyboard_input(&tab, None, none).unwrap());
    assert_eq!(session.focused_node(), Some(n10));

    // Shift+Tab wraps back to n12.
    assert!(session.handle_keyboard_input(&tab, None, shift).unwrap());
    assert_eq!(session.focused_node(), Some(n12));

    // Clicking tab_index=-1 node n14 focuses it with Pointer modality (FOCUS without FOCUS_VISIBLE).
    let r14 = session.layout_of(n14).unwrap();
    session.handle_click_logical(r14.x + 15.0, r14.y + 15.0).unwrap();
    assert_eq!(session.focused_node(), Some(n14));
    assert_eq!(
        session.backend().interaction_tracker().focus_modality(),
        FocusModality::Pointer
    );
    let st14 = session.backend().interaction_state(n14);
    assert!(st14.contains(InteractionState::FOCUS));
    assert!(!st14.contains(InteractionState::FOCUS_VISIBLE));
}

#[test]
fn non_primary_chord_preserves_primary_active_and_capture_and_isolates_hover() {
    let vp = Viewport {
        width: 300.0,
        height: 240.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PointerAndFocusApp::new(),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    let n10 = NodeId::new(10, 0);
    let n11 = NodeId::new(11, 0);
    let r10 = session.layout_of(n10).unwrap();
    let r11 = session.layout_of(n11).unwrap();
    let none = ModifiersState::empty();

    // 1. Non-primary button down/up on n10 must NOT activate :active, focus, or fire Press.
    session
        .handle_pointer_down_logical(r10.x + 10.0, r10.y + 10.0, 2, none)
        .unwrap();
    assert!(!session.backend().interaction_state(n10).contains(InteractionState::ACTIVE));
    assert_eq!(session.focused_node(), None);
    session
        .handle_pointer_up_logical_ex(r10.x + 10.0, r10.y + 10.0, 2, none)
        .unwrap();
    assert!(
        !session
            .app()
            .log
            .iter()
            .any(|&(_, ev, _, _)| ev == InteractionEvent::Press),
        "right-click must never emit Press"
    );

    // 2. Primary capture on n11 isolates hover (moving over n10 does NOT hover n10) AND survives
    //    chorded right-button down+up without clobbering primary :active or capture!
    session.app_mut().log.clear();
    session.app_mut().pointer_buttons_log.clear();
    session
        .handle_pointer_down_logical(r11.x + 15.0, r11.y + 15.0, 0, none)
        .unwrap();
    assert_eq!(session.backend().captured_node(), Some(n11));
    assert!(session.backend().interaction_state(n11).contains(InteractionState::ACTIVE));

    session
        .handle_pointer_move_logical(r10.x + 15.0, r10.y + 15.0)
        .unwrap();
    assert!(
        !session.backend().interaction_state(n10).contains(InteractionState::HOVER),
        "active pointer capture on n11 must not hover background node n10"
    );

    session
        .handle_pointer_down_logical(r10.x + 15.0, r10.y + 15.0, 2, none)
        .unwrap();
    assert_eq!(session.backend().captured_node(), Some(n11));
    assert!(session.backend().interaction_state(n11).contains(InteractionState::ACTIVE));

    session
        .handle_pointer_up_logical_ex(r10.x + 15.0, r10.y + 15.0, 2, none)
        .unwrap();
    assert_eq!(session.backend().captured_node(), Some(n11));
    assert!(session.backend().interaction_state(n11).contains(InteractionState::ACTIVE));
    assert!(session.app().pointer_buttons_log.contains(&(n11, InteractionEvent::PointerDown, 2, 3)));
    assert!(session.app().pointer_buttons_log.contains(&(n11, InteractionEvent::PointerUp, 2, 1)));

    // 3. Releasing primary button releases capture and clears :active.
    session
        .handle_pointer_up_logical_ex(r10.x + 15.0, r10.y + 15.0, 0, none)
        .unwrap();
    assert_eq!(session.backend().captured_node(), None);
    assert!(!session.backend().interaction_state(n11).contains(InteractionState::ACTIVE));
}

#[test]
fn p1_3_disabled_ancestor_blocks_and_revokes_desktop_pointer_capture() {
    struct AncestorDisabledApp {
        store: NodeStore,
        encoder: WireEncoder,
        changes: ChangeSet,
        buf: Vec<u8>,
        disable_ancestor: bool,
        inited: bool,
        rev: u64,
        parent: NodeId,
        thumb: NodeId,
        events: Vec<(NodeId, InteractionEvent, bool)>,
    }

    impl AncestorDisabledApp {
        fn new(disable_ancestor: bool) -> Self {
            register_core_tables();
            Self {
                store: NodeStore::new(),
                encoder: WireEncoder::default(),
                changes: ChangeSet::default(),
                buf: Vec::new(),
                disable_ancestor,
                inited: false,
                rev: 1,
                parent: NodeId::NULL,
                thumb: NodeId::NULL,
                events: Vec::new(),
            }
        }
    }

    impl DesktopApp for AncestorDisabledApp {
        fn generation(&self) -> u64 {
            self.rev
        }
        fn render(&mut self, _: FrameId) -> &[u8] {
            let mut tx = self.store.tx();
            if !self.inited {
                tx.edit::<Layout>(NodeId::ROOT)
                    .width(Length::points(200.0))
                    .height(Length::points(120.0));
                let p = tx.create();
                tx.edit::<Layout>(p)
                    .width(Length::points(100.0))
                    .height(Length::points(60.0));
                tx.edit::<Interaction>(p).disabled(self.disable_ancestor);

                let thumb = tx.create();
                tx.edit::<Layout>(thumb)
                    .width(Length::points(80.0))
                    .height(Length::points(40.0));
                tx.edit::<Interaction>(thumb)
                    .capture_mode(PointerCaptureMode::OnPrimaryDown)
                    .listeners(
                        EventSet::one(InteractionEvent::PointerDown)
                            | EventSet::one(InteractionEvent::PointerMove)
                            | EventSet::one(InteractionEvent::PointerUp),
                    );
                tx.set_children(p, &[thumb]);
                tx.set_children(NodeId::ROOT, &[p]);
                self.parent = p;
                self.thumb = thumb;
                self.inited = true;
            } else {
                tx.edit::<Interaction>(self.parent).disabled(self.disable_ancestor);
            }
            tx.commit_into(&mut self.changes);
            self.buf.clear();
            self.encoder.encode(&self.store, &self.changes, &mut self.buf);
            &self.buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() {
                if let Some(ie) = ev.interaction() {
                    self.events.push((ev.node(), ie, ev.is_capture()));
                }
            }
            false
        }
        fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
            false
        }
        fn reload(&mut self, _: &Path, _: SurfaceId) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
    }

    let vp = Viewport {
        width: 200.0,
        height: 120.0,
        scale_factor: 1.0,
    };
    let none = ModifiersState::empty();

    // 1. Ancestor disabled from start -> pressing capture thumb MUST NOT grant pointer capture.
    let mut s1 = DesktopSession::new(
        AncestorDisabledApp::new(true),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    s1.render_and_rasterize().unwrap();
    s1.handle_pointer_down_logical(20.0, 20.0, 0, none).unwrap();
    assert_eq!(
        s1.backend().captured_node(),
        None,
        "disabled ancestor must prevent granting pointer capture"
    );

    // 2. Capture granted while enabled -> disabling ancestor mid-drag MUST revoke capture on commit!
    let mut s2 = DesktopSession::new(
        AncestorDisabledApp::new(false),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    s2.render_and_rasterize().unwrap();
    let thumb = s2.app().thumb;
    s2.handle_pointer_down_logical(20.0, 20.0, 0, none).unwrap();
    assert_eq!(s2.backend().captured_node(), Some(thumb));

    s2.app_mut().disable_ancestor = true;
    s2.app_mut().rev += 1;
    s2.render_and_rasterize().unwrap();
    assert_eq!(
        s2.backend().captured_node(),
        None,
        "disabling an ancestor mid-drag must clear active pointer capture"
    );
    s2.app_mut().events.clear();
    s2.handle_pointer_move_logical(150.0, 90.0).unwrap();
    assert!(
        !s2.app().events.iter().any(|&(_, _, cap)| cap),
        "no captured PointerMove may fire after ancestor disabled"
    );
}

#[test]
fn unhandled_tab_falls_through_to_keydown_when_no_focusable_nodes() {
    struct NoFocusableApp {
        store: NodeStore,
        encoder: WireEncoder,
        changes: ChangeSet,
        init: bool,
        buf: Vec<u8>,
        keys: Vec<String>,
    }
    impl DesktopApp for NoFocusableApp {
        fn generation(&self) -> u64 {
            1
        }
        fn render(&mut self, _: FrameId) -> &[u8] {
            let mut tx = self.store.tx();
            if !self.init {
                tx.edit::<Interaction>(NodeId::ROOT)
                    .listeners(EventSet::one(InteractionEvent::KeyDown));
                self.init = true;
            }
            tx.commit_into(&mut self.changes);
            self.buf.clear();
            self.encoder.encode(&self.store, &self.changes, &mut self.buf);
            &self.buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut any = false;
            for ev in events.iter() {
                if ev.interaction() == Some(InteractionEvent::KeyDown) {
                    self.keys.push(ev.key().to_owned());
                    any = true;
                }
            }
            any
        }
        fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
            false
        }
        fn reload(&mut self, _: &Path, _: SurfaceId) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
    }

    register_core_tables();
    let app = NoFocusableApp {
        store: NodeStore::new(),
        encoder: WireEncoder::default(),
        changes: ChangeSet::default(),
        init: false,
        buf: Vec::new(),
        keys: Vec::new(),
    };
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();
    let handled = session
        .handle_keyboard_input(&Key::Named(NamedKey::Tab), None, ModifiersState::empty())
        .unwrap();
    assert!(handled, "Tab with zero focusable nodes must fall through to KeyDown");
    assert_eq!(session.app().keys.as_slice(), &["Tab"]);
}

#[test]
fn top_layer_modal_backdrop_and_popover_outside_click_emit_close_events() {
    use nve_tables::tables::{DebugId, Overlay, OverlayFlags, OverlayLayer, Position};

    struct OverlayDismissApp {
        store: NodeStore,
        encoder: WireEncoder,
        changes: ChangeSet,
        init: bool,
        modal_open: bool,
        popover_open: bool,
        buf: Vec<u8>,
        closed_nodes: Vec<(NodeId, bool)>,
    }
    impl DesktopApp for OverlayDismissApp {
        fn generation(&self) -> u64 {
            1
        }
        fn render(&mut self, _: FrameId) -> &[u8] {
            let mut tx = self.store.tx();
            let trig = NodeId::new(20, 0);
            let pop = NodeId::new(21, 0);
            let dlg = NodeId::new(22, 0);
            if !self.init {
                for id in [trig, pop, dlg] {
                    let _ = tx.create_at(id);
                }
                tx.edit::<Layout>(trig)
                    .position(Position::Absolute)
                    .inset_left(Length::points(20.0))
                    .inset_top(Length::points(20.0))
                    .width(Length::points(80.0))
                    .height(Length::points(30.0));
                tx.edit::<DebugId>(trig).id("pop-trig");
                tx.edit::<Interaction>(trig)
                    .listeners(EventSet::one(InteractionEvent::Press));
                tx.edit::<Layout>(pop)
                    .position(Position::Fixed)
                    .width(Length::points(100.0))
                    .height(Length::points(60.0));
                tx.edit::<Layout>(dlg)
                    .position(Position::Fixed)
                    .width(Length::points(120.0))
                    .height(Length::points(80.0));
                tx.set_children(NodeId::ROOT, &[trig, pop, dlg]);
                self.init = true;
            }
            tx.edit::<Overlay>(pop)
                .layer(OverlayLayer::Popover)
                .anchor_id("pop-trig")
                .options(if self.popover_open {
                    OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT
                } else {
                    OverlayFlags::NONE
                });
            tx.edit::<Overlay>(dlg)
                .layer(OverlayLayer::Modal)
                .options(if self.modal_open {
                    OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS
                } else {
                    OverlayFlags::NONE
                });
            tx.commit_into(&mut self.changes);
            self.buf.clear();
            self.encoder.encode(&self.store, &self.changes, &mut self.buf);
            &self.buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut any = false;
            for ev in events.iter() {
                if ev.is_custom() && ev.custom_name() == "close" {
                    self.closed_nodes.push((ev.node(), ev.bubbles()));
                    if ev.node() == NodeId::new(22, 0) {
                        self.modal_open = false;
                    }
                    if ev.node() == NodeId::new(21, 0) {
                        self.popover_open = false;
                    }
                    any = true;
                }
            }
            any
        }
        fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
            false
        }
        fn reload(&mut self, _: &Path, _: SurfaceId) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
    }

    register_core_tables();
    let mut session = DesktopSession::new(
        OverlayDismissApp {
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            init: false,
            modal_open: true,
            popover_open: true,
            buf: Vec::new(),
            closed_nodes: Vec::new(),
        },
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("initial rasterize");

    // 1. Click outside centered modal (400x300, modal 120x80 at 140..260, 110..190) -> closes modal only!
    session
        .handle_pointer_down_logical(5.0, 5.0, 0, ModifiersState::empty())
        .expect("modal backdrop pointer down");
    assert_eq!(session.app().closed_nodes, vec![(NodeId::new(22, 0), false)]);
    assert!(!session.app().modal_open);
    assert!(session.app().popover_open);

    // 2. Click on popover's own anchor trigger (20..100, 20..50) -> does NOT light-dismiss on down.
    //    The exclusion reads the runtime-resolved anchor node (ABI v11 `anchor_node_id`), and its
    //    geometric fallback matches that node, not `DebugId` strings.
    let trig = NodeId::new(20, 0);
    {
        let store = session.replica.store();
        let backend = session.backend();
        let scene = backend.layout_tree().scene();
        let pop = scene.open_overlays().iter().find(|ro| ro.node == NodeId::new(21, 0));
        assert_eq!(pop.map(|ro| ro.anchor), Some(trig));
        assert!(backend.anchor_contains_point(store, trig, 40.0, 30.0));
        assert!(!backend.anchor_contains_point(store, trig, 350.0, 250.0));
        assert!(!backend.anchor_contains_point(store, NodeId::NULL, 40.0, 30.0));
        assert!(!backend.anchor_contains_point(store, NodeId::new(20, 1), 40.0, 30.0)); // stale generation
    }
    session
        .handle_pointer_down_logical(40.0, 30.0, 0, ModifiersState::empty())
        .expect("popover anchor pointer down");
    assert!(session.app().popover_open);

    // 3. Click outside popover and outside anchor -> light-dismisses popover!
    session
        .handle_pointer_down_logical(350.0, 250.0, 0, ModifiersState::empty())
        .expect("popover outside pointer down");
    assert_eq!(
        session.app().closed_nodes,
        vec![(NodeId::new(22, 0), false), (NodeId::new(21, 0), false)]
    );
    assert!(!session.app().popover_open);
}

#[test]
fn top_layer_non_interactive_interior_click_keeps_overlay_open_and_nested_popover_dismisses_alone() {
    use nve_tables::tables::{DebugId, Overlay, OverlayFlags, OverlayLayer, Position};

    struct NestedOverlayApp {
        store: NodeStore,
        encoder: WireEncoder,
        changes: ChangeSet,
        init: bool,
        modal_open: bool,
        popover_open: bool,
        buf: Vec<u8>,
        closed_nodes: Vec<NodeId>,
    }
    impl DesktopApp for NestedOverlayApp {
        fn generation(&self) -> u64 {
            1
        }
        fn render(&mut self, _: FrameId) -> &[u8] {
            let mut tx = self.store.tx();
            let dlg = NodeId::new(30, 0);
            let trig = NodeId::new(31, 0);
            let pop = NodeId::new(32, 0);
            if !self.init {
                for id in [dlg, trig, pop] {
                    let _ = tx.create_at(id);
                }
                // Modal (NO Interaction listeners on modal itself — tests geometric containment!)
                tx.edit::<Layout>(dlg)
                    .position(Position::Fixed)
                    .width(Length::points(220.0))
                    .height(Length::points(180.0));
                tx.edit::<Layout>(trig)
                    .width(Length::points(80.0))
                    .height(Length::points(28.0));
                tx.edit::<DebugId>(trig).id("nested-pop-trig");
                // Nested Popover (also NO Interaction listeners on root — tests Combobox/Popover padding!)
                tx.edit::<Layout>(pop)
                    .position(Position::Fixed)
                    .width(Length::points(120.0))
                    .height(Length::points(60.0));
                tx.set_children(dlg, &[trig, pop]);
                tx.set_children(NodeId::ROOT, &[dlg]);
                self.init = true;
            }
            tx.edit::<Overlay>(dlg)
                .layer(OverlayLayer::Modal)
                .options(if self.modal_open {
                    OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS
                } else {
                    OverlayFlags::NONE
                });
            tx.edit::<Overlay>(pop)
                .layer(OverlayLayer::Popover)
                .anchor_id("nested-pop-trig")
                .options(if self.popover_open {
                    OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT
                } else {
                    OverlayFlags::NONE
                });
            tx.commit_into(&mut self.changes);
            self.buf.clear();
            self.encoder.encode(&self.store, &self.changes, &mut self.buf);
            &self.buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut any = false;
            for ev in events.iter() {
                if ev.is_custom() && ev.custom_name() == "close" {
                    self.closed_nodes.push(ev.node());
                    if ev.node() == NodeId::new(30, 0) {
                        self.modal_open = false;
                    }
                    if ev.node() == NodeId::new(32, 0) {
                        self.popover_open = false;
                    }
                    any = true;
                }
            }
            any
        }
        fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
            false
        }
        fn reload(&mut self, _: &Path, _: SurfaceId) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
    }

    register_core_tables();
    let mut session = DesktopSession::new(
        NestedOverlayApp {
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            init: false,
            modal_open: true,
            popover_open: true,
            buf: Vec::new(),
            closed_nodes: Vec::new(),
        },
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("initial rasterize");

    let ro_pop = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(NodeId::new(32, 0))
        .expect("popover resolved");
    let ro_dlg = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(NodeId::new(30, 0))
        .expect("modal resolved");

    // 1. Clicking non-interactive padding inside Popover must NOT dismiss Popover or Modal!
    session
        .handle_pointer_down_logical(
            ro_pop.origin_x + 10.0,
            ro_pop.origin_y + 10.0,
            0,
            ModifiersState::empty(),
        )
        .expect("popover interior down");
    assert!(session.app().closed_nodes.is_empty());
    assert!(session.app().popover_open && session.app().modal_open);

    // 2. Clicking outside Popover (even on backdrop at 5,5) must dismiss ONLY Popover, NOT Modal!
    session
        .handle_pointer_down_logical(5.0, 5.0, 0, ModifiersState::empty())
        .expect("nested popover outside down");
    assert_eq!(session.app().closed_nodes, vec![NodeId::new(32, 0)]);
    assert!(!session.app().popover_open);
    assert!(session.app().modal_open, "enclosing Modal must stay open when nested Popover dismisses");

    // 3. Clicking non-interactive interior of Modal must NOT dismiss Modal!
    session
        .handle_pointer_down_logical(
            ro_dlg.origin_x + ro_dlg.width - 10.0,
            ro_dlg.origin_y + ro_dlg.height - 10.0,
            0,
            ModifiersState::empty(),
        )
        .expect("modal non-interactive interior down");
    assert!(session.app().modal_open);
    assert_eq!(session.app().closed_nodes, vec![NodeId::new(32, 0)]);

    // 4. Clicking Modal backdrop (5, 5) now dismisses Modal cleanly!
    session
        .handle_pointer_down_logical(5.0, 5.0, 0, ModifiersState::empty())
        .expect("modal backdrop down");
    assert!(!session.app().modal_open);
    assert_eq!(
        session.app().closed_nodes,
        vec![NodeId::new(32, 0), NodeId::new(30, 0)]
    );
}

#[test]
fn alert_modal_blocks_backdrop_without_closing_and_manual_toast_never_light_dismisses() {
    use nve_tables::tables::{Overlay, OverlayFlags, OverlayLayer, Position};

    struct AlertAndToastApp {
        store: NodeStore,
        encoder: WireEncoder,
        changes: ChangeSet,
        init: bool,
        alert_open: bool,
        toast_open: bool,
        buf: Vec<u8>,
        closed_nodes: Vec<NodeId>,
        bg_presses: usize,
        toast_presses: usize,
    }
    impl DesktopApp for AlertAndToastApp {
        fn generation(&self) -> u64 {
            1
        }
        fn render(&mut self, _: FrameId) -> &[u8] {
            let mut tx = self.store.tx();
            let bg = NodeId::new(40, 0);
            let alert = NodeId::new(41, 0);
            let toast = NodeId::new(42, 0);
            if !self.init {
                for id in [bg, alert, toast] {
                    let _ = tx.create_at(id);
                }
                tx.edit::<Layout>(bg)
                    .width(Length::points(120.0))
                    .height(Length::points(60.0));
                tx.edit::<Interaction>(bg)
                    .listeners(EventSet::one(InteractionEvent::Press));
                tx.edit::<Layout>(alert)
                    .position(Position::Fixed)
                    .width(Length::points(200.0))
                    .height(Length::points(120.0));
                tx.edit::<Layout>(toast)
                    .position(Position::Fixed)
                    .inset_left(Length::points(300.0))
                    .inset_top(Length::points(280.0))
                    .width(Length::points(160.0))
                    .height(Length::points(48.0));
                tx.edit::<Interaction>(toast)
                    .listeners(EventSet::one(InteractionEvent::Press));
                tx.set_children(NodeId::ROOT, &[bg, alert, toast]);
                self.init = true;
            }
            // AlertDialog: Modal + BACKDROP_SCRIM, explicitly NO LIGHT_DISMISS!
            tx.edit::<Overlay>(alert)
                .layer(OverlayLayer::Modal)
                .options(if self.alert_open {
                    OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM
                } else {
                    OverlayFlags::NONE
                });
            // ToastViewport: Tooltip/Popover with MANUAL flag (never light-dismisses on outside click)
            tx.edit::<Overlay>(toast)
                .layer(OverlayLayer::Popover)
                .options(if self.toast_open {
                    OverlayFlags::OPEN | OverlayFlags::MANUAL
                } else {
                    OverlayFlags::NONE
                });
            tx.commit_into(&mut self.changes);
            self.buf.clear();
            self.encoder.encode(&self.store, &self.changes, &mut self.buf);
            &self.buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() {
                if ev.is_custom() && ev.custom_name() == "close" {
                    self.closed_nodes.push(ev.node());
                } else if ev.interaction() == Some(InteractionEvent::Press) {
                    if ev.node() == NodeId::new(40, 0) {
                        self.bg_presses += 1;
                    } else if ev.node() == NodeId::new(42, 0) {
                        self.toast_presses += 1;
                    }
                }
            }
            false
        }
        fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
            false
        }
        fn reload(&mut self, _: &Path, _: SurfaceId) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
    }

    register_core_tables();
    let app = AlertAndToastApp {
        store: NodeStore::new(),
        encoder: WireEncoder::default(),
        changes: ChangeSet::default(),
        init: false,
        alert_open: true,
        toast_open: false,
        buf: Vec::new(),
        closed_nodes: Vec::new(),
        bg_presses: 0,
        toast_presses: 0,
    };
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 480.0,
            height: 360.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("initial rasterize");

    // 1. Click over background button (20, 20) while AlertDialog is open:
    //    backdrop blocks the click AND does NOT emit `close` (no LIGHT_DISMISS).
    session
        .handle_pointer_down_logical(20.0, 20.0, 0, ModifiersState::empty())
        .expect("alert backdrop down");
    session
        .handle_pointer_up_logical_ex(20.0, 20.0, 0, ModifiersState::empty())
        .expect("alert backdrop up");
    assert_eq!(session.app().bg_presses, 0, "modal backdrop must block background clicks");
    assert!(session.app().closed_nodes.is_empty(), "alert modal without LIGHT_DISMISS must not close");

    // 2. Close alert, open MANUAL toast at (300, 280): outside click at (20, 20) hits background
    //    AND never light-dismisses toast; clicking inside toast fires toast Press!
    session.app_mut().alert_open = false;
    session.app_mut().toast_open = true;
    session.render_and_rasterize().expect("switch to toast");
    session
        .handle_pointer_down_logical(20.0, 20.0, 0, ModifiersState::empty())
        .expect("outside toast down");
    session
        .handle_pointer_up_logical_ex(20.0, 20.0, 0, ModifiersState::empty())
        .expect("outside toast up");
    assert_eq!(session.app().bg_presses, 1, "non-modal MANUAL toast must let background clicks pass through");
    assert!(session.app().closed_nodes.is_empty(), "MANUAL toast must never light-dismiss on outside click");

    let ro_toast = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(NodeId::new(42, 0))
        .expect("toast resolved");
    session
        .handle_pointer_down_logical(ro_toast.origin_x + 20.0, ro_toast.origin_y + 20.0, 0, ModifiersState::empty())
        .expect("toast interior down");
    session
        .handle_pointer_up_logical_ex(ro_toast.origin_x + 20.0, ro_toast.origin_y + 20.0, 0, ModifiersState::empty())
        .expect("toast interior up");
    assert_eq!(session.app().toast_presses, 1, "click inside MANUAL toast must reach toast actions");
}
