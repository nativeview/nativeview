//! Real `DesktopSession` E2E tests for Tier-1 scroll physics, smooth-wheel easing & reduced
//! motion, trackpad rubber-band stretch + scrollbar compression + zero-redraw settle,
//! `Shift+Wheel` horizontal routing (zero macOS double-swap), nested `overscroll-behavior`
//! containment, and Layer-1 prepend pixel stability.

use std::path::Path;

use nativeview_abi::{ColorRgba, EventSet, FrameId, NodeId, ScrollEvent, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_layout::ScrollPhysicsProfile;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, Visual, register_core_tables,
};
use winit::dpi::PhysicalPosition;
use winit::event::{MouseScrollDelta, TouchPhase};
use winit::keyboard::ModifiersState;

use crate::{DesktopApp, DesktopHostError, DesktopSession};

struct PhysicsSceneApp {
    scroll_events: Vec<(NodeId, f32, f32)>,
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    initialized: bool,
    prepend_requested: bool,
    prepended: bool,
    unmount_inner_requested: bool,
    inner_ob: OverscrollBehavior,
    horiz_listens: bool,
    frame_buf: Vec<u8>,
}

impl PhysicsSceneApp {
    const OUTER: NodeId = NodeId::new(2, 0);
    const INNER: NodeId = NodeId::new(3, 0);
    const ROW_A: NodeId = NodeId::new(10, 0);
    const ROW_B: NodeId = NodeId::new(11, 0);
    const ROW_C: NodeId = NodeId::new(12, 0);
    const ROW_D: NodeId = NodeId::new(13, 0);
    const PREPENDED: NodeId = NodeId::new(14, 0);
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
            prepend_requested: false,
            prepended: false,
            unmount_inner_requested: false,
            inner_ob,
            horiz_listens: true,
            frame_buf: Vec::new(),
        }
    }
}

impl DesktopApp for PhysicsSceneApp {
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
                .bounce(true)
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
                .bounce(true)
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
            tx.set_children(Self::INNER, &[Self::ROW_A, Self::ROW_B, Self::ROW_C, Self::ROW_D]);

            let _ = tx.create_at(Self::OUTER_TAIL);
            tx.edit::<Layout>(Self::OUTER_TAIL)
                .width(Length::points(240.0))
                .height(Length::points(260.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(Self::OUTER_TAIL)
                .background(Rgba::rgb(100, 116, 139));
            tx.set_children(Self::OUTER, &[Self::INNER, Self::OUTER_TAIL]);

            // Horizontal carousel below `OUTER` for `Shift+Wheel`.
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
        } else if self.prepend_requested && !self.prepended {
            let _ = tx.create_at(Self::PREPENDED);
            tx.edit::<Layout>(Self::PREPENDED)
                .width(Length::points(240.0))
                .height(Length::points(60.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(Self::PREPENDED)
                .background(Rgba::rgb(255, 255, 255));
            tx.set_children(
                Self::INNER,
                &[
                    Self::PREPENDED,
                    Self::ROW_A,
                    Self::ROW_B,
                    Self::ROW_C,
                    Self::ROW_D,
                ],
            );
            self.prepended = true;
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
    ) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn skia_desktop_session_smooth_wheel_rubber_band_shift_wheel_chaining_and_prepend_anchor() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PhysicsSceneApp::new(OverscrollBehavior::Contain),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();
    session
        .replica
        .backend_mut()
        .set_scroll_physics_profile(ScrollPhysicsProfile::Apple);

    // 1. Trackpad drag past top edge of INNER (overscroll-behavior-y: contain) stretches rubber-band
    //    WITHOUT emitting ScrollEvent::Scroll and WITHOUT chaining to OUTER.
    assert_eq!(session.pixel_buffer().get_rgb(50, 20), Some((239, 68, 68)));
    assert!(session
        .handle_wheel_logical(
            50.0,
            50.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 90.0)),
            TouchPhase::Started,
            ModifiersState::empty(),
        )
        .unwrap());
    assert!(session.backend().scroll_overscroll(PhysicsSceneApp::INNER).1 < -15.0);
    assert_eq!(session.backend().scroll_offset(PhysicsSceneApp::OUTER).1, 0.0);
    assert!(
        session.app().scroll_events.is_empty(),
        "rubber-band overscroll must not emit spurious ScrollEvent::Scroll"
    );
    // Release -> critically-damped return spring settles to exact 0 and 0 idle redraws.
    let _ = session
        .handle_wheel_logical(
            50.0,
            50.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)),
            TouchPhase::Ended,
            ModifiersState::empty(),
        )
        .unwrap();
    assert!(session.backend().needs_next_frame());
    let mut settled = false;
    for _ in 0..300 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            settled = true;
            break;
        }
    }
    assert!(settled && !session.backend().needs_next_frame());
    assert_eq!(session.backend().scroll_overscroll(PhysicsSceneApp::INNER).1, 0.0);

    // 2. Discrete LineDelta wheel triggers smooth easing and settles to exact target.
    assert!(session
        .handle_wheel_logical(
            50.0,
            50.0,
            MouseScrollDelta::LineDelta(0.0, -2.0),
            TouchPhase::Moved,
            ModifiersState::empty(),
        )
        .unwrap());
    assert!(session.backend().needs_next_frame());
    for _ in 0..120 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert!(!session.backend().needs_next_frame());
    assert!((session.backend().scroll_offset(PhysicsSceneApp::INNER).1 - 80.0).abs() < 0.5);
    // At y = 80, ROW_B (green: 16, 185, 129) is at the top of INNER!
    assert_eq!(session.pixel_buffer().get_rgb(50, 20), Some((16, 185, 129)));

    // 3. Prepend 60px white row above ROW_A -> Layer-1 anchoring shifts scroll_y 80 -> 140
    //    so ROW_B (green) remains pinned at pixel (50, 20) with zero visual jump!
    session.app_mut().prepend_requested = true;
    session.render_and_rasterize().unwrap();
    assert!((session.backend().scroll_offset(PhysicsSceneApp::INNER).1 - 140.0).abs() <= 1.0);
    assert_eq!(
        session.pixel_buffer().get_rgb(50, 20),
        Some((16, 185, 129)),
        "anchor row pixel must stay pinned after prepend"
    );

    // 4. Shift+Wheel over horizontal carousel (y = 210) scrolls horizontally (and zero double-swap).
    let shift = ModifiersState::SHIFT;
    assert!(session
        .handle_wheel_logical(
            50.0,
            210.0,
            MouseScrollDelta::LineDelta(0.0, -3.0),
            TouchPhase::Moved,
            shift,
        )
        .unwrap());
    for _ in 0..120 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert!((session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0 - 120.0).abs() < 0.5);
    // macOS pre-swapped horizontal LineDelta with Shift held must NOT double-swap back to vertical!
    assert!(session
        .handle_wheel_logical(
            50.0,
            210.0,
            MouseScrollDelta::LineDelta(-1.0, 0.0),
            TouchPhase::Moved,
            shift,
        )
        .unwrap());
    for _ in 0..120 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert!((session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0 - 160.0).abs() < 0.5);
}

#[test]
fn skia_desktop_session_auto_chains_to_outer_while_contain_blocks() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PhysicsSceneApp::new(OverscrollBehavior::Auto),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    // Inner max_y = 320 - 120 = 200. Instant scroll +260 scrolls inner to 200 and chains +60 to outer!
    assert!(session.handle_scroll_logical(50.0, 50.0, 0.0, 260.0).unwrap());
    assert!((session.backend().scroll_offset(PhysicsSceneApp::INNER).1 - 200.0).abs() < 0.5);
    assert!((session.backend().scroll_offset(PhysicsSceneApp::OUTER).1 - 60.0).abs() < 0.5);
}

#[test]
fn skia_pixel_delta_with_shift_does_not_swap_and_non_listening_scroller_emits_zero_scroll_events() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut app = PhysicsSceneApp::new(OverscrollBehavior::Contain);
    app.horiz_listens = false;
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    // 1. PixelDelta (trackpad) with Shift held over the horizontal scroller must NOT swap dy -> dx!
    let _ = session
        .handle_wheel_logical(
            50.0,
            210.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -80.0)),
            TouchPhase::Moved,
            ModifiersState::SHIFT,
        )
        .unwrap();
    assert_eq!(
        session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0,
        0.0,
        "PixelDelta + Shift must NOT swap vertical trackpad delta into horizontal scroll"
    );

    // 2. Non-listening scroll container (`HORIZ` has no ScrollEvent::Scroll listener) moves visually
    //    under both immediate scroll_input (`Instant`) and smooth `LineDelta + Shift` without
    //    dispatching any ScrollEvent::Scroll to the app!
    session.app.scroll_events.clear();
    assert!(session.handle_scroll_logical(50.0, 210.0, 30.0, 0.0).unwrap());
    assert!((session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0 - 30.0).abs() < 0.5);
    assert!(
        session.app.scroll_events.is_empty(),
        "non-listening scroll container must emit 0 ScrollEvent::Scroll on direct input, saw {:?}",
        session.app.scroll_events
    );
    let _ = session
        .handle_wheel_logical(
            50.0,
            210.0,
            MouseScrollDelta::LineDelta(0.0, -2.0),
            TouchPhase::Moved,
            ModifiersState::SHIFT,
        )
        .unwrap();
    for _ in 0..120 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert!(
        session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0 > 80.0,
        "LineDelta + Shift must scroll horizontal container"
    );
    assert!(
        session.app.scroll_events.is_empty(),
        "non-listening scroll container must emit 0 ScrollEvent::Scroll app events, saw {:?}",
        session.app.scroll_events
    );
}

#[test]
fn pending_input_coalesces_cursor_and_wheel_and_dispatches_one_scroll_event_per_frame() {
    use crate::scroll_input::{CoalescedWheelKind, PendingWindowInput};

    let mut pending = PendingWindowInput::default();
    pending.queue_cursor_move(10.0, 20.0, ModifiersState::empty());
    pending.queue_cursor_move(30.0, 40.0, ModifiersState::empty());
    assert_eq!(
        pending.pending_cursor(),
        Some((30.0, 40.0, ModifiersState::empty()))
    );

    // Consecutive SmoothPixels(Moved) coalesce into one delta; Started & Ended stay distinct.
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

    // Flushing all 3 wheel phases in one frame dispatches at most ONE ScrollEvent::Scroll per container.
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PhysicsSceneApp::new(OverscrollBehavior::Contain),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();
    session.app.scroll_events.clear();
    let wheels = pending.take_wheels();
    assert!(session.handle_coalesced_wheels(&wheels).unwrap());
    assert_eq!(
        session.app.scroll_events.len(),
        1,
        "multiple coalesced wheel phases in one frame must emit at most 1 ScrollEvent::Scroll per container"
    );
    assert_eq!(session.app.scroll_events[0].0, PhysicsSceneApp::INNER);
    assert!((session.backend().scroll_offset(PhysicsSceneApp::INNER).1 - 40.0).abs() < 0.5);
}

#[test]
fn trackpad_smooth_pixels_latches_scroll_target_across_gesture_phases() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PhysicsSceneApp::new(OverscrollBehavior::Contain),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    // Start gesture over INNER (y=50), then move cursor over OUTER-only area (y=150) during Moved:
    // the latched target must remain INNER until Ended/Cancelled clears the latch.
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
    assert!(
        (session.backend().scroll_offset(PhysicsSceneApp::INNER).1 - 35.0).abs() < 0.5,
        "latched SmoothPixels gesture must keep scrolling INNER even after pointer moves over OUTER"
    );
    assert_eq!(session.backend().scroll_offset(PhysicsSceneApp::OUTER).1, 0.0);

    // End gesture -> latch clears; subsequent Started over OUTER scrolls OUTER.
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
    assert!(
        (session.backend().scroll_offset(PhysicsSceneApp::OUTER).1 - 20.0).abs() < 0.5,
        "after Ended clears latch, new gesture over OUTER must scroll OUTER"
    );
}

#[test]
fn coalesced_wheels_preserve_latest_cursor_and_split_discrete_lines_by_position() {
    use crate::scroll_input::{CoalescedWheelKind, PendingWindowInput};

    let mut pending = PendingWindowInput::default();
    // DiscreteLines at the same position merge; at a different position they stay distinct.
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

    // Interleaved CursorMoved -> newer cursor position must NOT be clobbered by earlier wheel coords.
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PhysicsSceneApp::new(OverscrollBehavior::Contain),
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
    assert_eq!(
        session.cursor_logical(),
        (200.0, 220.0),
        "handle_coalesced_wheels must not clobber newer cursor_logical"
    );
}

#[test]
fn trackpad_latch_falls_back_cleanly_when_latched_scroll_node_unmounts_mid_gesture() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PhysicsSceneApp::new(OverscrollBehavior::Contain),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().unwrap();

    // Start gesture over INNER (y=50) -> latches INNER.
    let _ = session
        .handle_wheel_logical(
            50.0,
            50.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)),
            TouchPhase::Started,
            ModifiersState::empty(),
        )
        .unwrap();

    // Unmount INNER mid-gesture via a live incremental wire delta.
    session.app.unmount_inner_requested = true;
    session.render_and_rasterize().unwrap();
    assert!(!session.store().is_live(PhysicsSceneApp::INNER));

    // Continuing the gesture with Moved must detect INNER is dead and fall back cleanly to OUTER.
    let _ = session
        .handle_wheel_logical(
            50.0,
            50.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -30.0)),
            TouchPhase::Moved,
            ModifiersState::empty(),
        )
        .unwrap();
    assert!(
        (session.backend().scroll_offset(PhysicsSceneApp::OUTER).1 - 30.0).abs() < 0.5,
        "after latched INNER unmounts mid-gesture, Moved must fall back to live OUTER"
    );
}
