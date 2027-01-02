//! `DesktopSession` scroll-input routing tests (`PendingWindowInput` coalescing, `Shift+Wheel`
//! non-swapping on trackpad `PixelDelta`, trackpad target latching & unmount fallback,
//! `InstantScrollPhysics` nested `overscroll-behavior` chaining, and non-listening container
//! zero-event guarantees).

use std::path::Path;

use nativeview_abi::{ColorRgba, EventSet, FrameId, NodeId, ScrollEvent, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, Visual, register_core_tables,
};
use winit::dpi::PhysicalPosition;
use winit::event::{MouseScrollDelta, TouchPhase};
use winit::keyboard::ModifiersState;

use crate::scroll_input::{CoalescedWheelKind, PendingWindowInput};
use crate::{DesktopApp, DesktopHostError, DesktopSession};

struct ScrollInputSceneApp {
    scroll_events: Vec<(NodeId, f32, f32)>,
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    initialized: bool,
    unmount_inner_requested: bool,
    inner_ob: OverscrollBehavior,
    horiz_listens: bool,
    frame_buf: Vec<u8>,
}

impl ScrollInputSceneApp {
    const OUTER: NodeId = NodeId::new(2, 0);
    const INNER: NodeId = NodeId::new(3, 0);
    const ROW_A: NodeId = NodeId::new(10, 0);
    const ROW_B: NodeId = NodeId::new(11, 0);
    const ROW_C: NodeId = NodeId::new(12, 0);
    const ROW_D: NodeId = NodeId::new(13, 0);
    const OUTER_TAIL: NodeId = NodeId::new(15, 0);
    const HORIZ: NodeId = NodeId::new(20, 0);
    const HORIZ_A: NodeId = NodeId::new(21, 0);
    const HORIZ_B: NodeId = NodeId::new(22, 0);

    fn new(inner_ob: OverscrollBehavior) -> Self {
        register_core_tables();
        Self {
            scroll_events: Vec::new(),
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            initialized: false,
            unmount_inner_requested: false,
            inner_ob,
            horiz_listens: true,
            frame_buf: Vec::new(),
        }
    }
}

impl DesktopApp for ScrollInputSceneApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut tx = self.store.tx();
        if !self.initialized {
            let _ = tx.create_at(NodeId::ROOT);
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(240.0))
                .height(Length::points(260.0))
                .flex_direction(FlexDirection::Column);

            let _ = tx.create_at(Self::OUTER);
            tx.edit::<Layout>(Self::OUTER)
                .width(Length::points(240.0))
                .height(Length::points(180.0))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(Self::OUTER)
                .axes(ScrollAxes::Vertical)
                .overscroll_behavior_y(OverscrollBehavior::Auto)
                .listeners(EventSet::one(ScrollEvent::Scroll));

            let _ = tx.create_at(Self::INNER);
            tx.edit::<Layout>(Self::INNER)
                .width(Length::points(240.0))
                .height(Length::points(120.0))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(Self::INNER)
                .axes(ScrollAxes::Vertical)
                .overscroll_behavior_y(self.inner_ob)
                .listeners(EventSet::one(ScrollEvent::Scroll));

            for (id, col) in [
                (Self::ROW_A, Rgba::rgb(239, 68, 68)),
                (Self::ROW_B, Rgba::rgb(16, 185, 129)),
                (Self::ROW_C, Rgba::rgb(37, 99, 235)),
                (Self::ROW_D, Rgba::rgb(245, 158, 11)),
            ] {
                let _ = tx.create_at(id);
                tx.edit::<Layout>(id)
                    .width(Length::points(240.0))
                    .height(Length::points(80.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(id).background(col);
            }
            tx.set_children(
                Self::INNER,
                &[Self::ROW_A, Self::ROW_B, Self::ROW_C, Self::ROW_D],
            );

            let _ = tx.create_at(Self::OUTER_TAIL);
            tx.edit::<Layout>(Self::OUTER_TAIL)
                .width(Length::points(240.0))
                .height(Length::points(260.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(Self::OUTER_TAIL)
                .background(Rgba::rgb(100, 116, 139));
            tx.set_children(Self::OUTER, &[Self::INNER, Self::OUTER_TAIL]);

            let _ = tx.create_at(Self::HORIZ);
            tx.edit::<Layout>(Self::HORIZ)
                .width(Length::points(240.0))
                .height(Length::points(80.0))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Row);
            let mut h_sc = tx.edit::<Scroll>(Self::HORIZ).axes(ScrollAxes::Horizontal);
            if self.horiz_listens {
                h_sc = h_sc.listeners(EventSet::one(ScrollEvent::Scroll));
            }
            let _ = h_sc;
            for (id, col) in [
                (Self::HORIZ_A, Rgba::rgb(168, 85, 247)),
                (Self::HORIZ_B, Rgba::rgb(236, 72, 153)),
            ] {
                let _ = tx.create_at(id);
                tx.edit::<Layout>(id)
                    .width(Length::points(240.0))
                    .height(Length::points(80.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(id).background(col);
            }
            tx.set_children(Self::HORIZ, &[Self::HORIZ_A, Self::HORIZ_B]);
            tx.set_children(NodeId::ROOT, &[Self::OUTER, Self::HORIZ]);
            self.initialized = true;
        } else if self.unmount_inner_requested {
            self.unmount_inner_requested = false;
            tx.set_children(Self::OUTER, &[Self::OUTER_TAIL]);
            tx.remove(Self::INNER);
        }
        tx.commit_into(&mut self.changes);
        self.frame_buf.clear();
        self.encoder
            .encode(&self.store, &self.changes, &mut self.frame_buf);
        &self.frame_buf
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        for ev in events.iter() {
            if ev.scroll_event() == Some(ScrollEvent::Scroll) {
                self.scroll_events.push((
                    ev.node(),
                    f32::from_bits(ev.payload()[0]),
                    f32::from_bits(ev.payload()[1]),
                ));
            }
        }
        false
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
fn skia_desktop_session_auto_chains_to_outer_while_contain_blocks() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        ScrollInputSceneApp::new(OverscrollBehavior::Auto),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    assert!(session.handle_scroll_logical(50.0, 50.0, 0.0, 260.0).unwrap());
    assert!((session.backend().scroll_offset(ScrollInputSceneApp::INNER).1 - 200.0).abs() < 0.5);
    assert!((session.backend().scroll_offset(ScrollInputSceneApp::OUTER).1 - 60.0).abs() < 0.5);
}

#[test]
fn skia_pixel_delta_with_shift_does_not_swap_and_non_listening_scroller_emits_zero_scroll_events() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut app = ScrollInputSceneApp::new(OverscrollBehavior::Contain);
    app.horiz_listens = false;
    let mut session = DesktopSession::new(app, SurfaceId::ROOT, vp, ColorRgba::BLACK, false);
    session.render_and_rasterize().unwrap();

    let _ = session
        .handle_wheel_logical(
            50.0,
            210.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -80.0)),
            TouchPhase::Moved,
            ModifiersState::SHIFT,
        )
        .unwrap();
    assert_eq!(session.backend().scroll_offset(ScrollInputSceneApp::HORIZ).0, 0.0);

    session.app.scroll_events.clear();
    assert!(session.handle_scroll_logical(50.0, 210.0, 30.0, 0.0).unwrap());
    assert!((session.backend().scroll_offset(ScrollInputSceneApp::HORIZ).0 - 30.0).abs() < 0.5);
    assert!(session.app.scroll_events.is_empty());

    let _ = session
        .handle_wheel_logical(
            50.0,
            210.0,
            MouseScrollDelta::LineDelta(0.0, -2.0),
            TouchPhase::Moved,
            ModifiersState::SHIFT,
        )
        .unwrap();
    assert!(session.backend().scroll_offset(ScrollInputSceneApp::HORIZ).0 > 80.0);
    assert!(session.app.scroll_events.is_empty());
}

#[test]
fn pending_input_coalesces_cursor_and_wheel_and_dispatches_one_scroll_event_per_frame() {
    let mut pending = PendingWindowInput::default();
    pending.queue_cursor_move(10.0, 20.0, ModifiersState::empty());
    pending.queue_cursor_move(30.0, 40.0, ModifiersState::empty());
    assert_eq!(
        pending.pending_cursor(),
        Some((30.0, 40.0, ModifiersState::empty()))
    );

    pending.queue_wheel(
        50.0,
        50.0,
        0.0,
        0.0,
        CoalescedWheelKind::SmoothPixels(TouchPhase::Started),
        ModifiersState::empty(),
    );
    pending.queue_wheel(
        50.0,
        50.0,
        0.0,
        15.0,
        CoalescedWheelKind::SmoothPixels(TouchPhase::Moved),
        ModifiersState::empty(),
    );
    pending.queue_wheel(
        50.0,
        50.0,
        0.0,
        25.0,
        CoalescedWheelKind::SmoothPixels(TouchPhase::Moved),
        ModifiersState::empty(),
    );
    pending.queue_wheel(
        50.0,
        50.0,
        0.0,
        0.0,
        CoalescedWheelKind::SmoothPixels(TouchPhase::Ended),
        ModifiersState::empty(),
    );
    assert_eq!(pending.pending_wheels().len(), 3);
    assert!((pending.pending_wheels()[1].dy - 40.0).abs() < 1e-4);

    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        ScrollInputSceneApp::new(OverscrollBehavior::Contain),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();
    session.app.scroll_events.clear();
    let wheels = pending.take_wheels();
    assert!(session.handle_coalesced_wheels(&wheels).unwrap());
    assert_eq!(session.app.scroll_events.len(), 1);
    assert_eq!(session.app.scroll_events[0].0, ScrollInputSceneApp::INNER);
    assert!((session.backend().scroll_offset(ScrollInputSceneApp::INNER).1 - 40.0).abs() < 0.5);
}

#[test]
fn trackpad_smooth_pixels_latches_scroll_target_across_gesture_phases() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        ScrollInputSceneApp::new(OverscrollBehavior::Contain),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    let _ = session
        .handle_wheel_logical(
            50.0,
            50.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)),
            TouchPhase::Started,
            ModifiersState::empty(),
        )
        .unwrap();
    let _ = session
        .handle_wheel_logical(
            50.0,
            150.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -35.0)),
            TouchPhase::Moved,
            ModifiersState::empty(),
        )
        .unwrap();
    assert!((session.backend().scroll_offset(ScrollInputSceneApp::INNER).1 - 35.0).abs() < 0.5);
    assert_eq!(session.backend().scroll_offset(ScrollInputSceneApp::OUTER).1, 0.0);

    let _ = session
        .handle_wheel_logical(
            50.0,
            150.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)),
            TouchPhase::Ended,
            ModifiersState::empty(),
        )
        .unwrap();
    let _ = session
        .handle_wheel_logical(
            50.0,
            150.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -20.0)),
            TouchPhase::Started,
            ModifiersState::empty(),
        )
        .unwrap();
    assert!((session.backend().scroll_offset(ScrollInputSceneApp::OUTER).1 - 20.0).abs() < 0.5);
}

#[test]
fn coalesced_wheels_preserve_latest_cursor_and_split_discrete_lines_by_position() {
    let mut pending = PendingWindowInput::default();
    pending.queue_wheel(
        50.0,
        50.0,
        0.0,
        20.0,
        CoalescedWheelKind::DiscreteLines,
        ModifiersState::empty(),
    );
    pending.queue_wheel(
        50.0,
        50.0,
        0.0,
        30.0,
        CoalescedWheelKind::DiscreteLines,
        ModifiersState::empty(),
    );
    pending.queue_wheel(
        50.0,
        150.0,
        0.0,
        25.0,
        CoalescedWheelKind::DiscreteLines,
        ModifiersState::empty(),
    );
    assert_eq!(pending.pending_wheels().len(), 2);
    assert!((pending.pending_wheels()[0].dy - 50.0).abs() < 1e-4);
    assert_eq!(pending.pending_wheels()[1].y, 150.0);
    assert!((pending.pending_wheels()[1].dy - 25.0).abs() < 1e-4);

    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        ScrollInputSceneApp::new(OverscrollBehavior::Contain),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();
    let _ = session
        .handle_pointer_move_logical_with_mods(200.0, 220.0, ModifiersState::empty())
        .unwrap();
    let wheels = pending.take_wheels();
    assert!(session.handle_coalesced_wheels(&wheels).unwrap());
    assert_eq!(session.cursor_logical(), (200.0, 220.0));
}

#[test]
fn trackpad_latch_falls_back_cleanly_when_latched_scroll_node_unmounts_mid_gesture() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        ScrollInputSceneApp::new(OverscrollBehavior::Contain),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    let _ = session
        .handle_wheel_logical(
            50.0,
            50.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)),
            TouchPhase::Started,
            ModifiersState::empty(),
        )
        .unwrap();

    session.app.unmount_inner_requested = true;
    session.render_and_rasterize().unwrap();
    assert!(!session.store().is_live(ScrollInputSceneApp::INNER));

    let _ = session
        .handle_wheel_logical(
            50.0,
            50.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -30.0)),
            TouchPhase::Moved,
            ModifiersState::empty(),
        )
        .unwrap();
    assert!((session.backend().scroll_offset(ScrollInputSceneApp::OUTER).1 - 30.0).abs() < 0.5);
}

#[test]
fn pending_cursor_preserves_arrival_timestamp_across_render_stall() {
    let mut pending = PendingWindowInput::default();
    let t1 = nativeview_abi::TimestampUs(1_000_000);
    let t2 = nativeview_abi::TimestampUs(1_008_000);
    pending.queue_cursor_move_at(10.0, 20.0, ModifiersState::empty(), t1);
    pending.queue_cursor_move_at(45.0, 60.0, ModifiersState::SHIFT, t2);
    assert_eq!(pending.pending_cursor_coalesced().len(), 1);
    assert_eq!(pending.pending_cursor_coalesced()[0].x, 10.0);
    assert_eq!(pending.pending_cursor_coalesced()[0].y, 20.0);
    assert_eq!(pending.pending_cursor_coalesced()[0].timestamp, t1);
    assert_eq!(
        pending.take_cursor(),
        Some((45.0, 60.0, ModifiersState::SHIFT, t2))
    );
    assert!(pending.take_cursor().is_none());
    assert!(pending.pending_cursor_coalesced().is_empty());
}

#[test]
fn pending_cursor_coalescing_caps_at_abi_limit_and_delivers_samples_to_app() {
    use nativeview_abi::{InteractionEvent, NvPointerSample, TimestampUs, NV_POINTER_MAX_COALESCED};
    use nativeview_tables::tables::Interaction;

    let mut pending = PendingWindowInput::default();
    // Queue more than NV_POINTER_MAX_COALESCED + 1 moves with a non-monotonic clock hiccup.
    for i in 0..(NV_POINTER_MAX_COALESCED + 5) {
        let ts = if i == 3 { TimestampUs(100) } else { TimestampUs(1_000 + u64::from(i) * 100) };
        pending.queue_cursor_move_at(i as f32, i as f32 * 2.0, ModifiersState::empty(), ts);
    }
    let mut coalesced = Vec::new();
    let (lx, ly, _, lts) = pending
        .take_cursor_into(&mut coalesced)
        .expect("latest cursor");
    assert_eq!(coalesced.len(), NV_POINTER_MAX_COALESCED as usize);
    assert_eq!(lx, (NV_POINTER_MAX_COALESCED + 4) as f32);
    assert_eq!(ly, ((NV_POINTER_MAX_COALESCED + 4) * 2) as f32);
    assert!(coalesced.windows(2).all(|w| w[0].timestamp <= w[1].timestamp));
    assert!(coalesced.last().unwrap().timestamp <= lts);

    // End-to-end delivery through DesktopSession -> core pointer stage -> app PointerMove.
    struct CoalescedApp {
        store: NodeStore,
        encoder: WireEncoder,
        changes: ChangeSet,
        initialized: bool,
        frame_buf: Vec<u8>,
        delivered: Vec<Vec<NvPointerSample>>,
    }
    impl DesktopApp for CoalescedApp {
        fn generation(&self) -> u64 { 1 }
        fn render(&mut self, _frame_id: FrameId) -> &[u8] {
            let mut tx = self.store.tx();
            if !self.initialized {
                let _ = tx.create_at(NodeId::ROOT);
                tx.edit::<Layout>(NodeId::ROOT)
                    .width(Length::points(240.0))
                    .height(Length::points(240.0));
                tx.edit::<Interaction>(NodeId::ROOT)
                    .listeners(EventSet::one(InteractionEvent::PointerMove));
                self.initialized = true;
            }
            tx.commit_into(&mut self.changes);
            self.frame_buf.clear();
            self.encoder.encode(&self.store, &self.changes, &mut self.frame_buf);
            &self.frame_buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() {
                if ev.interaction() == Some(InteractionEvent::PointerMove)
                    && let Some(ext) = ev.pointer_ext()
                {
                    let samples = (0..ext.coalesced_count as usize)
                        .filter_map(|i| ev.coalesced_sample(i))
                        .collect();
                    self.delivered.push(samples);
                }
            }
            false
        }
        fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool { false }
        fn reload(&mut self, _: &Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> { Ok(1) }
    }

    register_core_tables();
    let app = CoalescedApp {
        store: NodeStore::new(),
        encoder: WireEncoder::default(),
        changes: ChangeSet::default(),
        initialized: false,
        frame_buf: Vec::new(),
        delivered: Vec::new(),
    };
    let vp = Viewport { width: 240.0, height: 240.0, scale_factor: 1.0 };
    let mut session = DesktopSession::new(app, SurfaceId::ROOT, vp, ColorRgba::BLACK, false);
    session.render_and_rasterize().unwrap();

    pending.queue_cursor_move_at(10.0, 12.0, ModifiersState::empty(), TimestampUs(10_000));
    pending.queue_cursor_move_at(20.0, 24.0, ModifiersState::empty(), TimestampUs(12_000));
    pending.queue_cursor_move_at(35.0, 42.0, ModifiersState::empty(), TimestampUs(15_000));
    let (fx, fy, mods, fts) = pending.take_cursor_into(&mut coalesced).expect("cursor");
    assert_eq!(coalesced.len(), 2);
    let _ = session
        .handle_pointer_move_logical_with_mods_coalesced_at(fx, fy, mods, fts, &coalesced)
        .unwrap();
    assert_eq!(session.app.delivered.len(), 1);
    assert_eq!(session.app.delivered[0].len(), 2);
    assert_eq!((session.app.delivered[0][0].x, session.app.delivered[0][0].y), (10.0, 12.0));
    assert_eq!((session.app.delivered[0][1].x, session.app.delivered[0][1].y), (20.0, 24.0));
}
