//! End-to-end `DesktopSession` tests for top-layer light dismiss on primary pointer DOWN
//! (`nativeview_layout::top_layer_press`): modal backdrops, anchored popovers, nested overlays closing
//! in one batch, non-interactive interiors, non-light-dismiss alerts, and manual toasts.

use std::path::Path;

use nativeview_abi::{ColorRgba, EventSet, FrameId, InteractionEvent, NodeId, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{register_core_tables, Interaction, Layout};
use winit::keyboard::ModifiersState;

use crate::{DesktopApp, DesktopHostError, DesktopSession};

#[test]
fn top_layer_modal_backdrop_and_popover_outside_click_emit_close_events() {
    use nativeview_tables::tables::{DebugId, Overlay, OverlayFlags, OverlayLayer, Position};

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
        fn reload(&mut self, _: &Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> {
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

    // 2. Click on popover's own anchor trigger (20..100, 20..50) -> does NOT light-dismiss on down:
    //    the hit node lies within the runtime-resolved anchor (ABI v11 `anchor_node_id`).
    let trig = NodeId::new(20, 0);
    {
        let scene = session.backend().layout_tree().scene();
        let pop = scene.open_overlays().iter().find(|ro| ro.node == NodeId::new(21, 0));
        assert_eq!(pop.map(|ro| ro.anchor), Some(trig));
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
fn top_layer_interior_clicks_keep_overlays_open_and_backdrop_closes_modal_with_nested_popover() {
    use nativeview_tables::tables::{DebugId, Overlay, OverlayFlags, OverlayLayer, Position};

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
        fn reload(&mut self, _: &Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> {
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

    // 2. Clicking the Modal's non-interactive interior (outside the Popover) dismisses ONLY the
    //    nested Popover: the walk stops at the Modal that contains the press.
    let modal_interior = (
        ro_dlg.origin_x + ro_dlg.width - 10.0,
        ro_dlg.origin_y + ro_dlg.height - 10.0,
    );
    assert!(
        !session.backend().overlay_contains_point(
            session.replica.store(),
            ro_pop,
            modal_interior.0,
            modal_interior.1
        ),
        "the probe point must lie outside the popover"
    );
    session
        .handle_pointer_down_logical(modal_interior.0, modal_interior.1, 0, ModifiersState::empty())
        .expect("modal non-interactive interior down");
    assert_eq!(session.app().closed_nodes, vec![NodeId::new(32, 0)]);
    assert!(!session.app().popover_open);
    assert!(session.app().modal_open, "the Modal containing the press stays open");

    // 3. Reopen the Popover: a backdrop press (5, 5) lies outside both, so the Modal (the backmost
    //    light-dismiss overlay outside the press) and the Popover above it close in ONE batch,
    //    front to back, exactly as HTML `closedby="any"` + `popover="auto"` do.
    session.app_mut().popover_open = true;
    session.render_and_rasterize().expect("reopen popover");
    session.app_mut().closed_nodes.clear();
    session
        .handle_pointer_down_logical(5.0, 5.0, 0, ModifiersState::empty())
        .expect("modal backdrop down");
    assert_eq!(
        session.app().closed_nodes,
        vec![NodeId::new(32, 0), NodeId::new(30, 0)]
    );
    assert!(!session.app().modal_open && !session.app().popover_open);
}

#[test]
fn alert_modal_blocks_backdrop_without_closing_and_manual_toast_never_light_dismisses() {
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, Position};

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
        fn reload(&mut self, _: &Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> {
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

#[test]
fn right_click_behind_modal_blocked_and_overlay_scrub_tracks_owning_button_and_unfocus() {
    use std::sync::{Arc, Mutex};
    use nativeview_abi::{EventBatchBuf, ScrubTarget, TimestampUs};
    use nativeview_backend_skia::PaintLayer;
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, Position};
    use crate::debug_overlay::{OverlayInputOutcome, TransientOverlayHost};

    #[derive(Default)]
    struct SpyState { open: bool, open_calls: u32, down_calls: Vec<u8> }

    struct SpyOverlay { state: Arc<Mutex<SpyState>> }
    impl PaintLayer for SpyOverlay {
        fn paint(&self, _: &skia_safe::Canvas, _: f32) {}
    }
    impl TransientOverlayHost for SpyOverlay {
        fn is_open(&self) -> bool { self.state.lock().unwrap_or_else(|e| e.into_inner()).open }
        fn try_open_at(
            &mut self, _: &NodeStore, _: NodeId, _: f32, _: f32, _: f32, _: f32,
            _: SurfaceId, _: TimestampUs, _: &mut EventBatchBuf, _: bool,
        ) -> bool {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.open_calls += 1;
            s.open = true;
            true
        }
        fn handle_pointer_move(&mut self, _: f32, _: f32) -> OverlayInputOutcome { OverlayInputOutcome::default() }
        fn handle_pointer_down(
            &mut self, _: f32, _: f32, button: u8, _: SurfaceId, _: TimestampUs, _: &mut EventBatchBuf,
        ) -> OverlayInputOutcome {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.down_calls.push(button);
            OverlayInputOutcome { consumed: true, visual_changed: false }
        }
        fn scrub_target(&self, _: f32, _: f32) -> Option<ScrubTarget> {
            self.is_open().then_some(ScrubTarget::Host(std::num::NonZeroU32::new(1).expect("nz")))
        }
        fn handle_key(&mut self, _: &str, _: SurfaceId, _: TimestampUs, _: &mut EventBatchBuf) -> OverlayInputOutcome {
            OverlayInputOutcome::default()
        }
        fn dismiss(&mut self, _: SurfaceId, _: TimestampUs, _: Option<&mut EventBatchBuf>) -> bool {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let was = s.open;
            s.open = false;
            was
        }
        fn sync_after_commit(&mut self, _: &NodeStore, _: SurfaceId, _: TimestampUs, _: &mut EventBatchBuf) -> bool { false }
        fn prepare_paint(&mut self, _: &crate::ShellSkiaBackend, _: &NodeStore, _: bool) {}
        fn paint_layer(&self) -> Option<&dyn PaintLayer> { self.is_open().then_some(self as &dyn PaintLayer) }
    }

    struct ModalBgApp { store: NodeStore, enc: WireEncoder, ch: ChangeSet, init: bool, modal: bool, buf: Vec<u8>, presses: u32 }
    impl DesktopApp for ModalBgApp {
        fn generation(&self) -> u64 { 1 }
        fn render(&mut self, _: FrameId) -> &[u8] {
            let mut tx = self.store.tx();
            let (bg, dlg) = (NodeId::new(10, 0), NodeId::new(11, 0));
            if !self.init {
                let _ = tx.create_at(bg);
                let _ = tx.create_at(dlg);
                tx.edit::<Layout>(bg).position(Position::Absolute).inset_left(Length::points(10.0)).inset_top(Length::points(10.0)).width(Length::points(80.0)).height(Length::points(40.0));
                tx.edit::<Interaction>(bg).listen(InteractionEvent::Press);
                tx.edit::<Layout>(dlg).position(Position::Fixed).inset_left(Length::points(200.0)).inset_top(Length::points(200.0)).width(Length::points(120.0)).height(Length::points(80.0));
                tx.set_children(NodeId::ROOT, &[bg, dlg]);
                self.init = true;
            }
            tx.edit::<Overlay>(dlg).layer(OverlayLayer::Modal).options(if self.modal { OverlayFlags::OPEN } else { OverlayFlags::NONE });
            tx.commit_into(&mut self.ch);
            self.buf.clear();
            self.enc.encode(&self.store, &self.ch, &mut self.buf);
            &self.buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() { if ev.interaction() == Some(InteractionEvent::Press) { self.presses += 1; } }
            false
        }
        fn apply_hot_patch(&mut self, _: &[u8]) -> bool { false }
        fn reload(&mut self, _: &Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> { Ok(1) }
    }

    register_core_tables();
    let spy_state = Arc::new(Mutex::new(SpyState::default()));
    let app = ModalBgApp { store: NodeStore::new(), enc: WireEncoder::default(), ch: ChangeSet::default(), init: false, modal: true, buf: Vec::new(), presses: 0 };
    let mut session = DesktopSession::new(app, SurfaceId::ROOT, Viewport { width: 500.0, height: 400.0, scale_factor: 1.0 }, ColorRgba::BLACK, false);
    session.set_transient_overlay(Some(Box::new(SpyOverlay { state: Arc::clone(&spy_state) })));
    session.render_and_rasterize().expect("render modal");

    // 1. Right-click behind open modal hits MODAL_BARRIER and must NOT open transient overlay.
    let _ = session.handle_pointer_down_logical(30.0, 25.0, 2, ModifiersState::empty()).expect("right behind modal");
    assert_eq!(spy_state.lock().unwrap_or_else(|e| e.into_inner()).open_calls, 0, "MODAL_BARRIER must block native context menu");
    let _ = session.handle_pointer_up_logical_ex(30.0, 25.0, 2, ModifiersState::empty()).expect("up behind modal");

    // 2. Close modal; right-click opens overlay and starts mouse scrub owned by button 2.
    session.app_mut().modal = false;
    session.render_and_rasterize().expect("close modal");
    let _ = session.handle_pointer_down_logical(30.0, 25.0, 2, ModifiersState::empty()).expect("open overlay");
    assert!(session.has_open_transient_overlay());
    assert!(session.is_scrubbing_overlay());
    // Releasing unrelated Left button (0) while holding Right (2) must NOT end/release the Right scrub!
    let _ = session.handle_pointer_up_logical_ex(60.0, 60.0, 0, ModifiersState::empty()).expect("unrelated left up");
    assert!(session.is_scrubbing_overlay(), "left button up must not release right-button overlay scrub");
    assert!(spy_state.lock().unwrap_or_else(|e| e.into_inner()).down_calls.is_empty());

    // 3. Window unfocus dismisses overlay and clears button suppression & touch state so next click works.
    let _ = session.handle_window_unfocus().expect("unfocus");
    assert!(!session.has_open_transient_overlay());
    assert!(!session.is_scrubbing_overlay());
    let _ = session.handle_click_logical(30.0, 25.0).expect("post-unfocus click");
    assert_eq!(session.app().presses, 1, "post-unfocus primary click must not be swallowed by stale suppression");
}
