//! Comprehensive unit, interaction, RTL, boundary chaining, and zero-allocation tests for
//! [`ScrollAffordance`].

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, PointerEventInput,
    ScrollEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::{ScrollAffordance, DEFAULT_SCROLL_DRAG_SLOP_PX};
use nativeview_store::Length;
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    Interaction, Layout, Overflow, OverscrollBehavior, Scroll, ScrollAxes, Scrollbars,
};
use nativeview_test_support::measure_allocs;
use nativeview_view::{Node, ReactiveSurface, ScrollProps};

nativeview_test_support::install_counting_allocator!();

/// What a host sends to the node that captured the pointer.
const CAPTURED: EventFlags = EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE);

/// A pointer and the button it presses.
#[derive(Clone, Copy)]
struct Contact {
    id: u32,
    button: u8,
    pointer_type: u8,
}

impl Contact {
    const fn mouse(id: u32) -> Self {
        Self { id, button: 0, pointer_type: NV_POINTER_TYPE_MOUSE }
    }

    const fn touch(id: u32) -> Self {
        Self { id, button: 0, pointer_type: NV_POINTER_TYPE_TOUCH }
    }

    const fn pen(id: u32) -> Self {
        Self { id, button: 0, pointer_type: NV_POINTER_TYPE_PEN }
    }

    /// The bit mask of pressed buttons, which is empty once the contact has ended.
    const fn buttons_during(self, event: InteractionEvent) -> u16 {
        match event {
            InteractionEvent::PointerUp
            | InteractionEvent::PointerCancel
            | InteractionEvent::LostPointerCapture => 0,
            // The right button is number 2 but bit 1, the middle one the other way round.
            _ => match self.button {
                1 => 1 << 2,
                2 => 1 << 1,
                button => 1 << button,
            },
        }
    }
}

struct StripHarness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame: u64,
    strip: NodeId,
    pill: NodeId,
    pill_presses: Rc<Cell<u32>>,
    outer_wheels: Rc<Cell<u32>>,
}

struct StripConfig {
    affordance: ScrollAffordance,
    axes: ScrollAxes,
    overscroll_x: OverscrollBehavior,
    rtl: bool,
    css_only_overflow: bool,
}

impl Default for StripConfig {
    fn default() -> Self {
        Self {
            affordance: ScrollAffordance::horizontal(),
            axes: ScrollAxes::Horizontal,
            overscroll_x: OverscrollBehavior::Auto,
            rtl: false,
            css_only_overflow: false,
        }
    }
}

impl StripHarness {
    fn mount(cfg: StripConfig) -> Self {
        let pill_presses = Rc::new(Cell::new(0u32));
        let outer_wheels = Rc::new(Cell::new(0u32));
        let pill_presses_cb = Rc::clone(&pill_presses);
        let outer_wheels_cb = Rc::clone(&outer_wheels);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let pill = Node::new()
                .test_id("pill-0")
                .on_press(move |_| {
                    pill_presses_cb.set(pill_presses_cb.get() + 1);
                });

            let mut strip_style = TypedStyle::new().width_px(300.0).height_px(40.0);
            if cfg.rtl {
                strip_style = strip_style.direction(LayoutDirection::Rtl);
            }
            if cfg.css_only_overflow {
                strip_style = strip_style.overflow_x(Overflow::Auto);
            }

            let mut strip = Node::new()
                .test_id("strip")
                .style(strip_style)
                .with(cfg.affordance)
                .child(pill);
            if !cfg.css_only_overflow {
                strip = strip.with(
                    ScrollProps::new()
                        .axes(cfg.axes)
                        .scrollbars(Scrollbars::Never)
                        .overscroll_behavior_x(cfg.overscroll_x),
                );
            }

            Node::new()
                .test_id("outer")
                .on_pointer(InteractionEvent::Wheel, move |_| {
                    outer_wheels_cb.set(outer_wheels_cb.get() + 1);
                })
                .child(strip)
        });

        let mut backend = HeadlessBackend::new();
        surface
            .commit_to(FrameId(1), &mut backend)
            .expect("initial commit");

        let strip = surface.store().find_by_test_id("strip").expect("strip node");
        let pill = surface.store().find_by_test_id("pill-0").expect("pill node");

        Self {
            surface,
            backend,
            frame: 1,
            strip,
            pill,
            pill_presses,
            outer_wheels,
        }
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("commit");
    }

    fn set_metrics(&mut self, scroll_x: f32, viewport_w: f32, content_w: f32) {
        let mut batch = EventBatchBuf::new();
        batch.push_resize(SurfaceId::ROOT, self.strip, TimestampUs(1_000), viewport_w, 40.0);
        batch.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node: self.strip,
            timestamp: TimestampUs(1_000),
            x: scroll_x,
            y: 0.0,
            content_width: content_w,
            content_height: 40.0,
        });
        let _ = self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn wheel(&mut self, dx: f32, dy: f32, flags: EventFlags) -> bool {
        let mut batch = EventBatchBuf::new();
        batch.push_wheel(
            SurfaceId::ROOT,
            self.pill,
            TimestampUs(10_000),
            dx,
            dy,
            flags,
        );
        let _ = self.surface.dispatch_events(batch.as_validated());
        let prevented = self.surface.take_default_prevented();
        self.commit();
        prevented
    }

    fn pointer(
        &mut self,
        contact: Contact,
        node: NodeId,
        event: InteractionEvent,
        [x, y]: [f32; 2],
        flags: EventFlags,
        ts_us: u64,
    ) {
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(ts_us),
            event,
            x,
            y,
            pointer_id: contact.id,
            buttons: contact.buttons_during(event),
            pointer_type: contact.pointer_type,
            primary: true,
            flags: flags.with_pointer_button(contact.button),
            norm: None,
        });
        let _ = self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn press_pill(&mut self, ts_us: u64) {
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, self.pill, TimestampUs(ts_us), 50.0, 20.0);
        let _ = self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn requested_x(&self) -> Option<f32> {
        self.surface
            .store()
            .try_row::<Scroll>(self.strip)
            .and_then(|s| s.requested_scroll_x())
    }

    fn requested_seq(&self) -> u32 {
        self.surface
            .store()
            .try_row::<Scroll>(self.strip)
            .map_or(0, |s| s.requested_scroll_seq())
    }

    fn cursor(&self) -> CursorKind {
        self.surface
            .store()
            .try_row::<Interaction>(self.strip)
            .map_or(CursorKind::Auto, |i| i.cursor())
    }

    fn drain_captures(&mut self) -> Vec<(NodeId, bool)> {
        let mut out = Vec::new();
        self.surface
            .drain_pointer_capture_requests(&mut |req| out.push((req.node, req.capture)));
        out
    }
}

#[test]
fn builder_defaults_and_clamping() {
    let d = ScrollAffordance::horizontal();
    assert!(d.is_wheel_redirect());
    assert!(d.is_pointer_drag());
    assert_eq!(d.drag_slop_px(), DEFAULT_SCROLL_DRAG_SLOP_PX);
    assert!(d.is_drag_cursor());

    assert_eq!(d.drag_slop(-5.0).drag_slop_px(), 0.0);
    assert_eq!(d.drag_slop(f32::NAN).drag_slop_px(), DEFAULT_SCROLL_DRAG_SLOP_PX);
    assert_eq!(d.drag_slop(f32::INFINITY).drag_slop_px(), DEFAULT_SCROLL_DRAG_SLOP_PX);
    assert_eq!(d.drag_slop(8.5).drag_slop_px(), 8.5);
}

#[test]
fn vertical_wheel_redirects_horizontally_and_chains_at_boundaries() {
    let mut h = StripHarness::mount(StripConfig::default());
    // viewport = 300, content = 500 -> max_scroll_x = 200
    h.set_metrics(0.0, 300.0, 500.0);

    // At left boundary (x == 0), scrolling up/left (dy < 0) does NOT consume -> chains to outer!
    assert!(!h.wheel(0.0, -40.0, EventFlags::EMPTY));
    assert_eq!(h.requested_seq(), 0);
    assert_eq!(h.outer_wheels.get(), 1);

    // Scrolling down/right (dy > 0) advances horizontal scroll and prevents default + stops propagation.
    assert!(h.wheel(0.0, 80.0, EventFlags::EMPTY));
    assert_eq!(h.requested_x(), Some(80.0));
    assert_eq!(h.requested_seq(), 1);
    assert_eq!(h.outer_wheels.get(), 1, "redirected wheel must stop propagation");

    // Second wheel clamps cleanly to max_scroll_x = 200.
    assert!(h.wheel(0.0, 180.0, EventFlags::EMPTY));
    assert_eq!(h.requested_x(), Some(200.0));
    assert_eq!(h.requested_seq(), 2);

    // Now at right boundary (x == 200), further dy > 0 does NOT consume -> chains to outer!
    assert!(!h.wheel(0.0, 40.0, EventFlags::EMPTY));
    assert_eq!(h.requested_seq(), 2);
    assert_eq!(h.outer_wheels.get(), 2, "boundary wheel must chain vertically");

    // Scrolling back (dy < 0) consumes and moves left.
    assert!(h.wheel(0.0, -50.0, EventFlags::EMPTY));
    assert_eq!(h.requested_x(), Some(150.0));
    assert_eq!(h.requested_seq(), 3);
}

#[test]
fn overscroll_contain_and_none_suppress_boundary_chaining() {
    for ob in [OverscrollBehavior::Contain, OverscrollBehavior::None] {
        let mut h = StripHarness::mount(StripConfig {
            overscroll_x: ob,
            ..Default::default()
        });
        h.set_metrics(0.0, 300.0, 500.0);
        // At left boundary with Contain/None: does not move, DOES prevent default & stop propagation.
        assert!(h.wheel(0.0, -40.0, EventFlags::EMPTY));
        assert_eq!(h.requested_seq(), 0);
        assert_eq!(h.outer_wheels.get(), 0, "{ob:?} must block chaining at left edge");

        h.set_metrics(200.0, 300.0, 500.0);
        assert!(h.wheel(0.0, 40.0, EventFlags::EMPTY));
        assert_eq!(h.outer_wheels.get(), 0, "{ob:?} must block chaining at right edge");
    }
}

#[test]
fn trackpad_2d_shift_and_pinch_zoom_pass_through_untouched() {
    let mut h = StripHarness::mount(StripConfig::default());
    h.set_metrics(50.0, 300.0, 500.0);

    // 2-axis trackpad (non-zero dx): must pass through untouched!
    assert!(!h.wheel(12.0, 40.0, EventFlags::EMPTY));
    assert!(!h.wheel(-10.0, 0.0, EventFlags::EMPTY));
    // Shift+Wheel: handled natively / normalize_shift_wheel -> untouched!
    assert!(!h.wheel(0.0, 40.0, EventFlags::MOD_SHIFT));
    // Ctrl/Meta/Alt wheel (browser/OS pinch-zoom / zoom): untouched!
    assert!(!h.wheel(0.0, -40.0, EventFlags::MOD_CTRL));
    assert!(!h.wheel(0.0, -40.0, EventFlags::MOD_META));
    assert!(!h.wheel(0.0, -40.0, EventFlags::MOD_ALT));
    // Non-finite deltas: untouched!
    assert!(!h.wheel(0.0, f32::NAN, EventFlags::EMPTY));
    assert!(!h.wheel(0.0, f32::INFINITY, EventFlags::EMPTY));

    assert_eq!(h.requested_seq(), 0);
    assert_eq!(h.outer_wheels.get(), 8);
}

#[test]
fn rtl_wheel_and_drag_use_negative_scroll_coordinates() {
    let mut h = StripHarness::mount(StripConfig {
        rtl: true,
        ..Default::default()
    });
    // RTL range: [-200.0, 0.0], starting at inline-start (0.0).
    h.set_metrics(0.0, 300.0, 500.0);

    // At inline-start (0.0), wheel up (dy < 0) chains out.
    assert!(!h.wheel(0.0, -40.0, EventFlags::EMPTY));
    assert_eq!(h.requested_seq(), 0);

    // Wheel down (dy > 0) advances forward in RTL -> scroll_x becomes negative (-60.0).
    assert!(h.wheel(0.0, 60.0, EventFlags::EMPTY));
    assert_eq!(h.requested_x(), Some(-60.0));

    // Advance past inline-end -> clamps to -200.0.
    assert!(h.wheel(0.0, 200.0, EventFlags::EMPTY));
    assert_eq!(h.requested_x(), Some(-200.0));

    // At inline-end (-200.0), further dy > 0 chains out!
    assert!(!h.wheel(0.0, 40.0, EventFlags::EMPTY));

    // Pointer drag RIGHT (+dx = +50) pulls content right -> more negative (already clamped at -200);
    // dragging LEFT (-dx = -80) pulls content left -> moves toward 0.0 (-120.0).
    h.pointer(Contact::mouse(1), h.pill, InteractionEvent::PointerDown, [100.0, 20.0], EventFlags::EMPTY, 20_000);
    h.pointer(Contact::mouse(1), h.pill, InteractionEvent::PointerMove, [20.0, 20.0], EventFlags::EMPTY, 25_000);
    assert_eq!(h.requested_x(), Some(-120.0));
    h.pointer(Contact::mouse(1), h.strip, InteractionEvent::PointerUp, [20.0, 20.0], CAPTURED, 30_000);
}

#[test]
fn click_under_slop_preserves_child_press_and_does_not_drag() {
    let mut h = StripHarness::mount(StripConfig::default());
    h.set_metrics(20.0, 300.0, 500.0);
    assert_eq!(h.cursor(), CursorKind::Grab);

    h.pointer(Contact::mouse(1), h.pill, InteractionEvent::PointerDown, [100.0, 20.0], EventFlags::EMPTY, 10_000);
    // Jitter within 4px slop (dx = -3.0)
    h.pointer(Contact::mouse(1), h.pill, InteractionEvent::PointerMove, [97.0, 21.0], EventFlags::EMPTY, 12_000);
    assert_eq!(h.requested_seq(), 0, "move <= slop must not scroll");
    assert_eq!(h.cursor(), CursorKind::Grab, "cursor must not switch to Grabbing under slop");
    assert!(h.drain_captures().is_empty(), "must not capture pointer under slop");

    h.pointer(Contact::mouse(1), h.pill, InteractionEvent::PointerUp, [97.0, 21.0], EventFlags::EMPTY, 14_000);
    h.press_pill(14_000);
    assert_eq!(h.pill_presses.get(), 1, "click under slop must deliver child Press");
}

#[test]
fn drag_past_slop_scrolls_1_to_1_clamps_captures_updates_cursor_and_suppresses_trailing_press() {
    let mut h = StripHarness::mount(StripConfig::default());
    h.set_metrics(0.0, 300.0, 500.0);
    assert_eq!(h.cursor(), CursorKind::Grab);

    // Press on pill, drag left by 60px -> scroll_x advances 1:1 to 60.0.
    h.pointer(Contact::mouse(7), h.pill, InteractionEvent::PointerDown, [200.0, 20.0], EventFlags::EMPTY, 100_000);
    h.pointer(Contact::mouse(7), h.pill, InteractionEvent::PointerMove, [140.0, 20.0], EventFlags::EMPTY, 105_000);
    assert_eq!(h.requested_x(), Some(60.0));
    assert_eq!(h.cursor(), CursorKind::Grabbing);
    assert_eq!(h.drain_captures(), vec![(h.strip, true)]);

    // Continue dragging past right bound -> clamps to max_scroll_x = 200.0.
    h.pointer(Contact::mouse(7), h.strip, InteractionEvent::PointerMove, [-50.0, 20.0], CAPTURED, 110_000);
    assert_eq!(h.requested_x(), Some(200.0));

    // Immediate reversal at boundary (drag right by 30px) responds 1:1 with zero dead zone!
    h.pointer(Contact::mouse(7), h.strip, InteractionEvent::PointerMove, [-20.0, 20.0], CAPTURED, 115_000);
    assert_eq!(h.requested_x(), Some(170.0));

    // Release -> restores Grab cursor, releases capture, suppresses trailing Press!
    h.pointer(Contact::mouse(7), h.strip, InteractionEvent::PointerUp, [-20.0, 20.0], CAPTURED, 120_000);
    assert_eq!(h.cursor(), CursorKind::Grab);
    assert_eq!(h.drain_captures(), vec![(NodeId::NULL, false)]);

    // W3C order: LostPointerCapture arrives after PointerUp and before Press.
    h.pointer(Contact::mouse(7), h.strip, InteractionEvent::LostPointerCapture, [-20.0, 20.0], EventFlags::EMPTY, 120_000);
    h.press_pill(120_000);
    assert_eq!(h.pill_presses.get(), 0, "trailing Press after drag must be suppressed");

    // Subsequent genuine click works immediately!
    h.pointer(Contact::mouse(7), h.pill, InteractionEvent::PointerDown, [50.0, 20.0], EventFlags::EMPTY, 130_000);
    h.pointer(Contact::mouse(7), h.pill, InteractionEvent::PointerUp, [50.0, 20.0], EventFlags::EMPTY, 132_000);
    h.press_pill(132_000);
    assert_eq!(h.pill_presses.get(), 1, "genuine click after drag must deliver normally");
}

#[test]
fn touch_and_secondary_buttons_are_ignored_while_pen_works() {
    let mut h = StripHarness::mount(StripConfig::default());
    h.set_metrics(0.0, 300.0, 500.0);

    // Touch pointer: completely ignored so native OS touch scroll / inertia stays untouched.
    h.pointer(Contact::touch(10), h.pill, InteractionEvent::PointerDown, [200.0, 20.0], EventFlags::EMPTY, 10_000);
    h.pointer(Contact::touch(10), h.pill, InteractionEvent::PointerMove, [100.0, 20.0], EventFlags::EMPTY, 15_000);
    h.pointer(Contact::touch(10), h.pill, InteractionEvent::PointerUp, [100.0, 20.0], EventFlags::EMPTY, 20_000);
    assert_eq!(h.requested_seq(), 0);
    assert_eq!(h.cursor(), CursorKind::Grab);

    // Right-click (button == 2): ignored so context menu stays untouched.
    h.pointer(Contact { button: 2, ..Contact::mouse(11) }, h.pill, InteractionEvent::PointerDown, [200.0, 20.0], EventFlags::EMPTY, 30_000);
    h.pointer(Contact { button: 2, ..Contact::mouse(11) }, h.pill, InteractionEvent::PointerMove, [100.0, 20.0], EventFlags::EMPTY, 35_000);
    h.pointer(Contact { button: 2, ..Contact::mouse(11) }, h.pill, InteractionEvent::PointerUp, [100.0, 20.0], EventFlags::EMPTY, 40_000);
    assert_eq!(h.requested_seq(), 0);

    // Primary pen (button == 0, NV_POINTER_TYPE_PEN): works 1:1.
    h.pointer(Contact::pen(12), h.pill, InteractionEvent::PointerDown, [200.0, 20.0], EventFlags::EMPTY, 50_000);
    h.pointer(Contact::pen(12), h.pill, InteractionEvent::PointerMove, [150.0, 20.0], EventFlags::EMPTY, 55_000);
    assert_eq!(h.requested_x(), Some(50.0));
    h.pointer(Contact::pen(12), h.strip, InteractionEvent::PointerUp, [150.0, 20.0], CAPTURED, 60_000);
}

#[test]
fn pointer_cancel_and_lost_capture_mid_drag_reset_state_and_cursor() {
    let mut h = StripHarness::mount(StripConfig::default());
    h.set_metrics(0.0, 300.0, 500.0);

    // Abort via PointerCancel
    h.pointer(Contact::mouse(1), h.pill, InteractionEvent::PointerDown, [200.0, 20.0], EventFlags::EMPTY, 10_000);
    h.pointer(Contact::mouse(1), h.pill, InteractionEvent::PointerMove, [150.0, 20.0], EventFlags::EMPTY, 15_000);
    assert_eq!(h.cursor(), CursorKind::Grabbing);
    h.pointer(Contact::mouse(1), h.strip, InteractionEvent::PointerCancel, [150.0, 20.0], CAPTURED, 20_000);
    assert_eq!(h.cursor(), CursorKind::Grab);

    // Further stray moves for pointer 1 do nothing.
    let seq = h.requested_seq();
    h.pointer(Contact::mouse(1), h.strip, InteractionEvent::PointerMove, [100.0, 20.0], EventFlags::EMPTY, 25_000);
    assert_eq!(h.requested_seq(), seq);

    // Abort via LostPointerCapture mid-drag
    h.pointer(Contact::mouse(2), h.pill, InteractionEvent::PointerDown, [200.0, 20.0], EventFlags::EMPTY, 30_000);
    h.pointer(Contact::mouse(2), h.pill, InteractionEvent::PointerMove, [160.0, 20.0], EventFlags::EMPTY, 35_000);
    assert_eq!(h.cursor(), CursorKind::Grabbing);
    h.pointer(Contact::mouse(2), h.strip, InteractionEvent::LostPointerCapture, [160.0, 20.0], EventFlags::EMPTY, 40_000);
    assert_eq!(h.cursor(), CursorKind::Grab);
}

#[test]
fn css_only_overflow_x_auto_promotes_axes_and_vertical_containers_stay_untouched() {
    // CSS-only overflow-x: auto without explicit ScrollProps
    let mut css_h = StripHarness::mount(StripConfig {
        css_only_overflow: true,
        ..Default::default()
    });
    assert_eq!(
        css_h.surface.store().row::<Scroll>(css_h.strip).axes(),
        ScrollAxes::Horizontal,
        "CSS-only overflow-x:auto must promote materialized Scroll row to Horizontal"
    );
    css_h.set_metrics(0.0, 300.0, 500.0);
    assert!(css_h.wheel(0.0, 40.0, EventFlags::EMPTY));
    assert_eq!(css_h.requested_x(), Some(40.0));

    // Vertical-only or Both-axis scroll containers are ignored by horizontal affordance.
    for axes in [ScrollAxes::Vertical, ScrollAxes::Both, ScrollAxes::None] {
        let mut h = StripHarness::mount(StripConfig {
            axes,
            ..Default::default()
        });
        h.set_metrics(0.0, 300.0, 500.0);
        assert!(!h.wheel(0.0, 40.0, EventFlags::EMPTY), "axes={axes:?} must not redirect");
        assert_eq!(h.requested_seq(), 0);
    }

    // `drag_cursor(false)` leaves cursor untouched.
    let no_cursor = StripHarness::mount(StripConfig {
        affordance: ScrollAffordance::horizontal().drag_cursor(false),
        ..Default::default()
    });
    assert_eq!(no_cursor.cursor(), CursorKind::Auto);

    // Explicit Layout::width fallback works even without LayoutEvent::Resize.
    let mut fallback_h = StripHarness::mount(StripConfig::default());
    assert!(fallback_h
        .surface
        .store()
        .row::<Layout>(fallback_h.strip)
        .width()
        == Length::points(300.0));
    let mut batch = EventBatchBuf::new();
    batch.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: fallback_h.strip,
        timestamp: TimestampUs(1_000),
        x: 0.0,
        y: 0.0,
        content_width: 450.0,
        content_height: 40.0,
    });
    let _ = fallback_h.surface.dispatch_events(batch.as_validated());
    fallback_h.commit();
    assert!(fallback_h.wheel(0.0, 200.0, EventFlags::EMPTY));
    assert_eq!(fallback_h.requested_x(), Some(150.0), "clamped via Layout::width fallback");
}

#[test]
fn steady_state_wheel_and_pointer_move_are_zero_alloc() {
    let mut h = StripHarness::mount(StripConfig::default());
    h.set_metrics(100.0, 300.0, 1000.0);

    // Pre-allocate reusable event batch and warm up one wheel + drag cycle.
    let mut batch = EventBatchBuf::with_capacity(8, 0);
    batch.push_wheel(SurfaceId::ROOT, h.pill, TimestampUs(1_000), 0.0, 20.0, EventFlags::EMPTY);
    let _ = h.surface.dispatch_events(batch.as_validated());
    let _ = h.surface.take_default_prevented();
    h.commit();

    batch.clear();
    batch.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: h.pill,
        timestamp: TimestampUs(2_000),
        event: InteractionEvent::PointerDown,
        x: 200.0,
        y: 20.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    let _ = h.surface.dispatch_events(batch.as_validated());

    batch.clear();
    batch.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: h.pill,
        timestamp: TimestampUs(3_000),
        event: InteractionEvent::PointerMove,
        x: 180.0,
        y: 20.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    let _ = h.surface.dispatch_events(batch.as_validated());
    h.drain_captures();
    h.commit();

    // Measure steady-state Wheel and captured PointerMove dispatches: must allocate 0 bytes!
    let ((), stats) = measure_allocs(|| {
        for i in 0..200u64 {
            let dir = if i % 2 == 0 { 10.0 } else { -10.0 };
            batch.clear();
            batch.push_wheel(
                SurfaceId::ROOT,
                h.pill,
                TimestampUs(10_000 + i * 1_000),
                0.0,
                dir,
                EventFlags::EMPTY,
            );
            let _ = h.surface.dispatch_events(batch.as_validated());
            assert!(h.surface.take_default_prevented());

            batch.clear();
            batch.push_pointer(PointerEventInput {
                surface: SurfaceId::ROOT,
                node: h.strip,
                timestamp: TimestampUs(10_500 + i * 1_000),
                event: InteractionEvent::PointerMove,
                x: 180.0 + dir,
                y: 20.0,
                pointer_id: 1,
                buttons: 1,
                pointer_type: NV_POINTER_TYPE_MOUSE,
                primary: true,
                flags: EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE),
                norm: None,
            });
            let _ = h.surface.dispatch_events(batch.as_validated());
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "steady-state Wheel + PointerMove dispatch in ScrollAffordance must be strictly 0-alloc"
    );
}

#[test]
fn non_overflowing_strip_never_swallows_wheel_or_shows_grab_cursor() {
    let mut h = StripHarness::mount(StripConfig::default());
    // Before any metrics arrive, strip must not swallow wheel or claim Grab cursor.
    assert_ne!(h.cursor(), CursorKind::Grab);
    assert!(!h.wheel(0.0, 40.0, EventFlags::EMPTY));
    assert_eq!(h.requested_seq(), 0);
    assert_eq!(h.outer_wheels.get(), 1);

    // Explicitly non-overflowing metrics (content <= viewport): still passes wheel through.
    h.set_metrics(0.0, 400.0, 320.0);
    assert_eq!(h.cursor(), CursorKind::Auto);
    assert!(!h.wheel(0.0, 40.0, EventFlags::EMPTY));
    assert_eq!(h.requested_seq(), 0);
    assert_eq!(h.outer_wheels.get(), 2);

    // Expanding content past viewport enables Grab cursor and wheel redirect.
    h.set_metrics(0.0, 400.0, 640.0);
    assert_eq!(h.cursor(), CursorKind::Grab);
    assert!(h.wheel(0.0, 40.0, EventFlags::EMPTY));
    assert_eq!(h.requested_x(), Some(40.0));
}
