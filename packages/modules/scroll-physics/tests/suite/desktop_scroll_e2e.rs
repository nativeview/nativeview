//! Real `DesktopSession` E2E tests for [`PlatformScrollPhysics`] installed via
//! `DesktopSession::set_scroll_physics`: smooth-wheel easing, trackpad rubber-band stretch +
//! zero-redraw settle, `Shift+Wheel` horizontal routing (zero macOS double-swap), Layer-1 prepend
//! pixel stability, and per-container `nv.scroll_physics` overrides.

use std::path::Path;

use nativeview_abi::{ColorRgba, EventSet, FrameId, NodeId, ScrollEvent, SurfaceId, ValidatedEvents};
use nativeview_backend_skia_desktop::{DesktopApp, DesktopHostError, DesktopSession};
use nativeview_engine::Viewport;
use nativeview_scroll_physics::{
    PlatformScrollPhysics, ScrollBoundaryMode, ScrollPhysics, ScrollSnapMode,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, Visual, register_core_tables,
};
use winit::dpi::PhysicalPosition;
use winit::event::{MouseScrollDelta, TouchPhase};
use winit::keyboard::ModifiersState;

struct PhysicsSceneApp {
    scroll_events: Vec<(NodeId, f32, f32)>,
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    initialized: bool,
    prepend_requested: bool,
    prepended: bool,
    inner_ob: OverscrollBehavior,
    horiz_page_snap: bool,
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

    fn new(inner_ob: OverscrollBehavior, horiz_page_snap: bool) -> Self {
        register_core_tables();
        Self {
            scroll_events: Vec::new(),
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            initialized: false,
            prepend_requested: false,
            prepended: false,
            inner_ob,
            horiz_page_snap,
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
            tx.edit::<Scroll>(Self::HORIZ)
                .axes(ScrollAxes::Horizontal)
                .listeners(EventSet::one(ScrollEvent::Scroll));
            if self.horiz_page_snap {
                tx.edit::<ScrollPhysics>(Self::HORIZ)
                    .boundary(ScrollBoundaryMode::Clamp)
                    .snap_mode(ScrollSnapMode::Page);
            }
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
        _generation: u64,
        _base_generation: u64,
        _place_remap: &[u8],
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
        PhysicsSceneApp::new(OverscrollBehavior::Contain, false),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    session.render_and_rasterize().unwrap();
    // Initial mount emits one `(0, 0)` metrics snapshot per subscribed scroll container; clear
    // those so we verify that stretching rubber-band emits zero additional `ScrollEvent::Scroll`.
    assert!(
        session.app().scroll_events.iter().all(|&(_, x, y)| x == 0.0 && y == 0.0),
        "initial mount scroll snapshots must start at (0, 0): {:?}",
        session.app().scroll_events
    );
    session.app_mut().scroll_events.clear();

    // 1. Trackpad drag past top edge of INNER stretches rubber-band without ScrollEvent::Scroll.
    assert_eq!(session.pixel_buffer().get_rgb(50, 20), Some((239, 68, 68)));
    assert!(
        session
            .handle_wheel_logical(
                50.0,
                50.0,
                MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 90.0)),
                TouchPhase::Started,
                ModifiersState::empty(),
            )
            .unwrap()
    );
    assert!(session.backend().scroll_overscroll(PhysicsSceneApp::INNER).1 < -15.0);
    assert_eq!(session.backend().scroll_offset(PhysicsSceneApp::OUTER).1, 0.0);
    assert!(session.app().scroll_events.is_empty());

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
    assert!(
        session
            .handle_wheel_logical(
                50.0,
                50.0,
                MouseScrollDelta::LineDelta(0.0, -2.0),
                TouchPhase::Moved,
                ModifiersState::empty(),
            )
            .unwrap()
    );
    assert!(session.backend().needs_next_frame());
    for _ in 0..120 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert!(!session.backend().needs_next_frame());
    assert!((session.backend().scroll_offset(PhysicsSceneApp::INNER).1 - 80.0).abs() < 0.5);
    assert_eq!(session.pixel_buffer().get_rgb(50, 20), Some((16, 185, 129)));

    // 3. Prepend 60px white row -> Layer-1 anchoring keeps ROW_B (green) pinned at pixel (50, 20).
    session.app_mut().prepend_requested = true;
    session.render_and_rasterize().unwrap();
    assert!((session.backend().scroll_offset(PhysicsSceneApp::INNER).1 - 140.0).abs() <= 1.0);
    assert_eq!(session.pixel_buffer().get_rgb(50, 20), Some((16, 185, 129)));

    // 4. Shift+Wheel over horizontal carousel (y = 210) scrolls horizontally (zero double-swap).
    let shift = ModifiersState::SHIFT;
    assert!(
        session
            .handle_wheel_logical(
                50.0,
                210.0,
                MouseScrollDelta::LineDelta(0.0, -3.0),
                TouchPhase::Moved,
                shift,
            )
            .unwrap()
    );
    for _ in 0..120 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert!((session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0 - 120.0).abs() < 0.5);
    assert!(
        session
            .handle_wheel_logical(
                50.0,
                210.0,
                MouseScrollDelta::LineDelta(-1.0, 0.0),
                TouchPhase::Moved,
                shift,
            )
            .unwrap()
    );
    for _ in 0..120 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert!((session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0 - 160.0).abs() < 0.5);
}

#[test]
fn skia_desktop_session_honors_per_container_page_snap_override() {
    let vp = Viewport {
        width: 240.0,
        height: 260.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new(
        PhysicsSceneApp::new(OverscrollBehavior::Contain, true),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    session.render_and_rasterize().unwrap();

    // Drag HORIZ carousel past halfway (150px out of 240px viewport) and release -> snaps to 240px!
    let _ = session
        .handle_wheel_logical(
            50.0,
            210.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(-150.0, 0.0)),
            TouchPhase::Started,
            ModifiersState::empty(),
        )
        .unwrap();
    let _ = session
        .handle_wheel_logical(
            50.0,
            210.0,
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)),
            TouchPhase::Ended,
            ModifiersState::empty(),
        )
        .unwrap();
    for _ in 0..300 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert!(!session.backend().needs_next_frame());
    assert!((session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0 - 240.0).abs() < 0.5);
    // Page 1 (`HORIZ_B`, pink 236, 72, 153) is now filling the horizontal carousel!
    assert_eq!(session.pixel_buffer().get_rgb(50, 210), Some((236, 72, 153)));
}

/// Touch through the core gesture arena (Rank 5 P5b) on the real desktop session: a vertical
/// drag on INNER scrolls it from the slop on and reports `ScrollEvent::Scroll`, the release hands
/// the gesture to the physics engine (which settles, never scrolling back), and a horizontal swipe
/// past half a page on the paged HORIZ carousel snaps to the next page. The session stamps samples
/// with the wall clock, so the fling distance itself is covered deterministically by
/// `arena_fling.rs`.
#[test]
fn skia_desktop_session_touch_drag_scrolls_flings_and_pages_through_the_core_arena() {
    use nativeview_backend_skia_desktop::pointer::TouchPhase as T;

    let vp = Viewport { width: 240.0, height: 260.0, scale_factor: 1.0 };
    let mut session = DesktopSession::new(
        PhysicsSceneApp::new(OverscrollBehavior::Contain, true),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    session.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    session.render_and_rasterize().unwrap();
    session.app_mut().scroll_events.clear();

    session.handle_touch_logical(T::Started, 1, 100.0, 110.0, None).unwrap();
    for (i, y) in [100.0, 85.0, 70.0, 55.0].into_iter().enumerate() {
        assert!(session.handle_touch_logical(T::Moved, 1, 100.0, y, None).unwrap(), "move {i} redraws");
    }
    let dragged = session.backend().scroll_offset(PhysicsSceneApp::INNER).1;
    assert!(dragged > 30.0, "the drag scrolled INNER from the slop on: {dragged}");
    assert!(session.app().scroll_events.iter().any(|e| e.0 == PhysicsSceneApp::INNER));
    assert_eq!(session.backend().scroll_offset(PhysicsSceneApp::OUTER).1, 0.0);
    session.handle_touch_logical(T::Ended, 1, 100.0, 55.0, None).unwrap();
    let mut settled = false;
    for _ in 0..600 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            settled = true;
            break;
        }
    }
    assert!(settled, "the release settles");
    let released = session.backend().scroll_offset(PhysicsSceneApp::INNER).1;
    assert!(released >= dragged, "the release never scrolls back: {dragged} -> {released}");

    session.handle_touch_logical(T::Started, 2, 220.0, 220.0, None).unwrap();
    for x in [200.0, 140.0, 60.0] {
        session.handle_touch_logical(T::Moved, 2, x, 222.0, None).unwrap();
    }
    session.handle_touch_logical(T::Ended, 2, 60.0, 222.0, None).unwrap();
    for _ in 0..600 {
        if !session.tick_animations_dt(1.0 / 120.0) {
            break;
        }
    }
    assert_eq!(session.backend().scroll_offset(PhysicsSceneApp::HORIZ).0, 240.0, "paged to the second slide");
}
