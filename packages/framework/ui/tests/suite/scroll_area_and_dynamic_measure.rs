//! Integration tests for `ScrollArea` (thin overlay thumbs, transparent track, fading-edge
//! clearance, RTL side placement & corner gap, fine vs coarse `CanHover`, hit-test + 1:1 thumb
//! drag + secondary pointer isolation + touch pass-through, zero-alloc scroll dispatch +
//! reconciliation, overscroll containment) and dynamic container/viewport measurement in
//! `SplitPane` and `BottomSheet`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, PointerEventInput, RawPointerInput,
    ScrollEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::StoreBackend;
use nativeview_interop::traits::{CanHover, ContainerSize};
use nativeview_primitives::sheet::{SheetDetent, SheetEdge, SheetState};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Interaction, OverflowAnchor, OverscrollBehavior, PointerCaptureMode, PointerEvents, Scroll,
    ScrollAxes, Scrollbars, UserSelect,
};
use nativeview_tables::{LayoutDirection, TouchAction};
use nativeview_test_support::measure_allocs;
use nativeview_ui::components::{THIN_TRACK_HIT_PX, THIN_TRACK_INSET_PX};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, Text, TraitValueScope};

use crate::common::UiHarness;

#[test]
fn scroll_area_state_thin_overlay_rtl_corner_gap_hover_drag_idle_and_touch_parity() {
    let mut st = ScrollAreaState::new(ScrollAxes::Both, ScrollAreaScrollbar::ThinOverlay);
    st.set_viewport(200.0, 100.0);
    st.on_scroll(0.0, 50.0, 600.0, 400.0);

    let v = st.vertical_thumb();
    assert!(v.visible);
    assert_eq!(v.thickness_px, 4.0);
    assert!((v.opacity - 0.55).abs() < 1e-3);
    assert!(!st.vertical_on_left());

    st.v_hovered = true;
    let vh = st.vertical_thumb();
    assert_eq!(vh.thickness_px, 7.0);
    assert!((vh.opacity - 0.85).abs() < 1e-3);
    st.v_dragging = true;
    assert_eq!(st.vertical_thumb().opacity, 1.0);
    let dragged = st.drag_offset(true, 50.0, 20.0);
    assert!(dragged > 50.0 && dragged <= 300.0);

    st.v_dragging = false;
    st.v_hovered = false;
    st.on_idle_timeout();
    assert_eq!(st.vertical_thumb().opacity, 0.0);

    st.coarse_touch = true;
    st.v_hovered = true;
    st.scroll_active = true;
    let vt = st.vertical_thumb();
    assert_eq!(vt.thickness_px, 4.0);
    assert!((vt.opacity - 0.55).abs() < 1e-3);

    st.coarse_touch = false;
    st.is_rtl = true;
    assert!(st.vertical_on_left());
    st.on_scroll(0.0, 0.0, 600.0, 400.0);
    let h_start = st.horizontal_thumb();
    st.on_scroll(-400.0, 0.0, 600.0, 400.0);
    let h_end = st.horizontal_thumb();
    assert!(h_start.offset_px > h_end.offset_px + 80.0);
    assert!(h_end.offset_px >= THIN_TRACK_HIT_PX + THIN_TRACK_INSET_PX - 1e-3);
    let rtl_drag = st.drag_offset(false, 0.0, -30.0);
    assert!(rtl_drag < 0.0 && rtl_drag >= -400.0);
}

#[test]
fn scroll_area_hit_test_drag_ownership_touch_passthrough_and_zero_alloc_reconcile() {
    let presses = Rc::new(Cell::new(0u32));
    let presses_cb = Rc::clone(&presses);
    let mut h = UiHarness::new(move || {
        let p_cb = Rc::clone(&presses_cb);
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                ScrollArea::builder()
                    .test_id("sa")
                    .axes(ScrollAxes::Both)
                    .scrollbars(ScrollAreaScrollbar::ThinOverlay)
                    .fading_edge_length(24.0)
                    .nv_style(TypedStyle::new().width_px(300.0).height_px(120.0))
                    .children(AnyView::new(
                        Node::new()
                            .test_id("sa-under-btn")
                            .style(TypedStyle::new().width_px(900.0).height_px(600.0))
                            .on_press(move |_| { p_cb.set(p_cb.get() + 1); })
                            .child(
                                Node::new()
                                    .test_id("sa-under-child")
                                    .style(TypedStyle::new().width_px(900.0).height_px(600.0))
                                    .child(Text("Wide and tall scrollable content")),
                            ),
                    ))
                    .build(),
            ))
            .build()
    });
    let traits_fine = h.traits.clone();
    h.surface.in_root_scope(|| traits_fine.set::<CanHover>(true));
    h.render();
    // Drain real backend layout/resize/scroll metrics from HeadlessBackend so viewport has live
    // measured dimensions (300x120) and content size (900x600).
    let mut init_batch = EventBatchBuf::with_capacity(32, 0);
    h.backend.drain_events(&mut init_batch);
    let _ = h.surface.dispatch_events(init_batch.as_validated());
    h.render();

    let root = h.find("sa");
    let vp = h.find("sa-viewport");
    let v_track = h.find("sa-v-track");
    let v_thumb = h.find("sa-v-thumb");
    let h_track = h.find("sa-h-track");

    assert_eq!(h.surface.store().parent(vp), Some(root));
    assert_eq!(h.surface.store().parent(v_track), Some(root));
    assert_eq!(h.surface.store().parent(h_track), Some(root));

    let sc = h.surface.store().row::<Scroll>(vp);
    assert_eq!(sc.scrollbars(), Scrollbars::Never);
    assert_eq!(sc.fading_edge_length(), 24.0);
    assert_eq!(sc.overscroll_behavior_x(), OverscrollBehavior::Contain);
    assert_eq!(h.surface.store().row::<Interaction>(v_thumb).capture_mode(), PointerCaptureMode::None);
    // Tracks and thumbs are ALWAYS `PointerEvents::None` so every touch gesture routes natively
    // through `viewport`'s engine scroll-drag arena without interception!
    assert_eq!(h.surface.store().row::<Interaction>(v_track).pointer_events(), Some(PointerEvents::None));
    assert_eq!(h.surface.store().row::<Interaction>(v_thumb).pointer_events(), Some(PointerEvents::None));
    assert_eq!(h.surface.store().row::<Interaction>(h_track).pointer_events(), Some(PointerEvents::None));

    // Activate scroll -> thumb becomes visible; real mouse move over the 12px right track strip
    // expands thumb (4px -> 7px) and real hit-tested primary mouse drag scrubs scroll_y 1:1!
    let mut act = EventBatchBuf::with_capacity(4, 0);
    act.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: vp, timestamp: TimestampUs(10),
        x: 0.0, y: 40.0, content_width: 900.0, content_height: 600.0,
    });
    let _ = h.surface.dispatch_events(act.as_validated());
    h.render();
    let thumb_rect = h.backend.layout_of(v_thumb).expect("v_thumb rect");
    assert!(thumb_rect.width >= 3.5 && thumb_rect.height >= 20.0, "expected live thumb geometry, got {thumb_rect:?}");
    let tx = thumb_rect.x + thumb_rect.width * 0.5;
    let ty = thumb_rect.y + thumb_rect.height * 0.5;

    // Real mouse move over the thumb strip -> thumb expands to hover width (~7px)!
    let (_, move_ev) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerMove, tx, ty);
    assert!(!move_ev.is_empty(), "root listener interest must emit PointerMove to interceptor");
    let _ = h.surface.dispatch_events(move_ev.as_validated());
    h.render();
    let hovered_rect = h.backend.layout_of(v_thumb).expect("hovered v_thumb rect");
    assert!(hovered_rect.width >= 6.5, "mouse hover over track strip must expand thumb to ~7px, got {}", hovered_rect.width);

    // Secondary mouse button on track strip must NOT jump scroll.
    let mut rclick = EventBatchBuf::with_capacity(4, 0);
    let mut rb = PointerEventInput::at(SurfaceId::ROOT, root, TimestampUs(12), InteractionEvent::PointerDown, tx, 95.0);
    rb.pointer_id = 1; rb.pointer_type = NV_POINTER_TYPE_MOUSE;
    rb.flags = EventFlags::EMPTY.with_pointer_button(2);
    rclick.push_pointer(rb);
    let _ = h.surface.dispatch_events(rclick.as_validated());
    h.render();
    assert_eq!(h.surface.store().row::<Scroll>(vp).requested_scroll_seq(), 0);

    // Real hit-tested primary mouse drag on thumb (sending raw mouse move with `buttons = 1`,
    // draining & applying the view's W3C pointer-capture request to the backend, and moving
    // OUTSIDE the ScrollArea bounds to prove capture routes the drag!) moves scroll_y and
    // ignores unrelated touch contact / capture loss!
    let dispatch_mouse_raw = |h: &mut UiHarness, kind: InteractionEvent, buttons: u16, x: f32, y: f32, ts: u64| -> EventBatchBuf {
        let mut raw = EventBatchBuf::with_capacity(2, 0);
        let at = RawPointerInput::at(SurfaceId::ROOT, TimestampUs(ts), kind, x, y);
        raw.push_pointer_raw(RawPointerInput { pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, ..at });
        let mut out = EventBatchBuf::new();
        if let Some(ev) = raw.as_validated().get(0) {
            let _ = h.backend.dispatch_pointer(h.surface.store(), &ev, &mut out);
        }
        out
    };
    let apply_captures = |h: &mut UiHarness| {
        let mut reqs = Vec::new();
        h.surface.drain_pointer_capture_requests(&mut |req| reqs.push(req));
        for req in reqs {
            let _ = h.backend.request_pointer_capture(h.surface.store(), req);
        }
    };

    let md_ev = dispatch_mouse_raw(&mut h, InteractionEvent::PointerDown, 1, tx, ty, 15_000);
    assert!(!md_ev.is_empty());
    let _ = h.surface.dispatch_events(md_ev.as_validated());
    apply_captures(&mut h);
    h.render();

    let mut other = EventBatchBuf::with_capacity(4, 0);
    let mut td2 = PointerEventInput::at(SurfaceId::ROOT, root, TimestampUs(16), InteractionEvent::PointerDown, tx, ty + 2.0);
    td2.pointer_id = 99; td2.pointer_type = NV_POINTER_TYPE_TOUCH;
    other.push_pointer(td2);
    let mut lost2 = PointerEventInput::at(SurfaceId::ROOT, root, TimestampUs(17), InteractionEvent::LostPointerCapture, tx, ty + 2.0);
    lost2.pointer_id = 99;
    other.push_pointer(lost2);
    let _ = h.surface.dispatch_events(other.as_validated());
    h.render();

    // Move OUTSIDE ScrollArea root horizontally (x = tx + 150) with `buttons = 1`, after a chorded
    // secondary button down+up while primary button 1 remains held: chorded secondary release MUST
    // NOT prematurely end the primary thumb drag!
    let mut chord = EventBatchBuf::with_capacity(4, 0);
    let mut sd = PointerEventInput::at(SurfaceId::ROOT, root, TimestampUs(17_200), InteractionEvent::PointerDown, tx + 10.0, ty + 2.0);
    sd.pointer_id = 1; sd.buttons = 3; sd.pointer_type = NV_POINTER_TYPE_MOUSE; sd.flags = EventFlags::EMPTY.with_pointer_button(2);
    let mut su = PointerEventInput::at(SurfaceId::ROOT, root, TimestampUs(17_400), InteractionEvent::PointerUp, tx + 10.0, ty + 2.0);
    su.pointer_id = 1; su.buttons = 1; su.pointer_type = NV_POINTER_TYPE_MOUSE; su.flags = EventFlags::EMPTY.with_pointer_button(2);
    chord.push_pointer(sd); chord.push_pointer(su);
    let _ = h.surface.dispatch_events(chord.as_validated());
    let mm_ev = dispatch_mouse_raw(&mut h, InteractionEvent::PointerMove, 1, tx + 150.0, ty + 25.0, 18_000);
    assert!(!mm_ev.is_empty(), "captured PointerMove outside root must still deliver");
    let _ = h.surface.dispatch_events(mm_ev.as_validated());
    h.render();
    let mu_ev = dispatch_mouse_raw(&mut h, InteractionEvent::PointerUp, 0, tx + 150.0, ty + 25.0, 19_000);
    assert!(!mu_ev.is_empty());
    let _ = h.surface.dispatch_events(mu_ev.as_validated());
    apply_captures(&mut h);
    h.render();
    let dragged_y = h.surface.store().row::<Scroll>(vp).requested_scroll_y().expect("dragged scroll_y");
    assert!(dragged_y > 40.0, "1:1 captured mouse thumb drag must advance viewport scroll_y > 40, got {dragged_y}");
    assert_eq!(presses.get(), 0, "dragging the thumb strip must NOT activate underlying clickable content");

    // Captured thumb click (down + capture + unrelated touch contact + up directly over the SAME
    // thumb/button without moving outside): unrelated touch MUST NOT wipe the mouse drag's press
    // suppression, and post-release `LostPointerCapture` MUST preserve press suppression!
    let thumb_click = h.backend.layout_of(v_thumb).expect("thumb_click");
    let (tcx, tcy) = (thumb_click.x + thumb_click.width * 0.5, thumb_click.y + thumb_click.height * 0.5);
    let cd_ev = dispatch_mouse_raw(&mut h, InteractionEvent::PointerDown, 1, tcx, tcy, 19_500);
    let _ = h.surface.dispatch_events(cd_ev.as_validated());
    apply_captures(&mut h);
    h.render();
    // Unrelated touch down + cancel while mouse thumb drag is active must NOT clear press suppression!
    let mut stray_touch = EventBatchBuf::with_capacity(4, 0);
    let mut std_down = PointerEventInput::at(SurfaceId::ROOT, root, TimestampUs(19_600), InteractionEvent::PointerDown, 50.0, 50.0);
    std_down.pointer_id = 88; std_down.pointer_type = NV_POINTER_TYPE_TOUCH;
    let mut std_cancel = PointerEventInput::at(SurfaceId::ROOT, root, TimestampUs(19_650), InteractionEvent::PointerCancel, 50.0, 50.0);
    std_cancel.pointer_id = 88; std_cancel.pointer_type = NV_POINTER_TYPE_TOUCH;
    stray_touch.push_pointer(std_down); stray_touch.push_pointer(std_cancel);
    let _ = h.surface.dispatch_events(stray_touch.as_validated());
    let cu_ev = dispatch_mouse_raw(&mut h, InteractionEvent::PointerUp, 0, tcx, tcy, 19_800);
    assert!(cu_ev.as_validated().iter().any(|e| e.interaction() == Some(InteractionEvent::LostPointerCapture)), "captured up must emit LostPointerCapture");
    assert!(cu_ev.as_validated().iter().any(|e| e.interaction() == Some(InteractionEvent::Press)), "same-target up must synthesize Press");
    let _ = h.surface.dispatch_events(cu_ev.as_validated());
    apply_captures(&mut h);
    h.render();
    assert_eq!(presses.get(), 0, "captured thumb click over underlying button must suppress Press across touch + LostPointerCapture");

    // Web-style ancestor Press correlation: `PointerDown` hits non-listening child `sa-under-child`
    // while `Press` targets nearest enabled listener ancestor `sa-under-btn` -> still suppressed!
    let under_btn = h.find("sa-under-btn");
    let under_child = h.find("sa-under-child");
    let mut web_track = EventBatchBuf::with_capacity(4, 0);
    let mut wpd = PointerEventInput::at(SurfaceId::ROOT, under_child, TimestampUs(19_900), InteractionEvent::PointerDown, tx, 100.0);
    wpd.pointer_id = 1; wpd.buttons = 1; wpd.pointer_type = NV_POINTER_TYPE_MOUSE;
    web_track.push_pointer(wpd);
    web_track.push_press(SurfaceId::ROOT, under_btn, TimestampUs(19_950), tx, 100.0);
    let _ = h.surface.dispatch_events(web_track.as_validated());
    h.render();
    assert_eq!(presses.get(), 0, "track click over non-listening child must suppress parent row's Press");

    // Zero-button (`buttons = 0`) move during active drag must cancel drag cleanly without moving!
    let thumb2 = h.backend.layout_of(v_thumb).expect("thumb2");
    let (tx2, ty2) = (thumb2.x + thumb2.width * 0.5, thumb2.y + thumb2.height * 0.5);
    let seq_before_lost_btn = h.surface.store().row::<Scroll>(vp).requested_scroll_seq();
    let md2 = dispatch_mouse_raw(&mut h, InteractionEvent::PointerDown, 1, tx2, ty2, 20_000);
    let _ = h.surface.dispatch_events(md2.as_validated());
    apply_captures(&mut h);
    h.render();
    let mm_zero = dispatch_mouse_raw(&mut h, InteractionEvent::PointerMove, 0, tx2, ty2 + 25.0, 21_000);
    let _ = h.surface.dispatch_events(mm_zero.as_validated());
    apply_captures(&mut h);
    h.render();
    assert_eq!(h.surface.store().row::<Scroll>(vp).requested_scroll_seq(), seq_before_lost_btn, "zero-button PointerMove must cancel active thumb drag");

    // Restore an interior scroll offset (40px) so the thumb returns near the top before clicking
    // the track strip outside the thumb at y=100!
    let mut reset_interior = EventBatchBuf::with_capacity(2, 0);
    reset_interior.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: vp, timestamp: TimestampUs(21_500),
        x: 0.0, y: 40.0, content_width: 900.0, content_height: 600.0,
    });
    let _ = h.surface.dispatch_events(reset_interior.as_validated());
    h.render();

    // Clicking track strip outside thumb jumps scroll AND suppresses underlying button's `Press`!
    let seq_before_jump = h.surface.store().row::<Scroll>(vp).requested_scroll_seq();
    let (_, jd_ev) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerDown, tx, 100.0);
    assert!(!jd_ev.is_empty());
    let _ = h.surface.dispatch_events(jd_ev.as_validated());
    h.render();
    let (_, ju_ev) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerUp, tx, 100.0);
    assert!(!ju_ev.is_empty());
    let _ = h.surface.dispatch_events(ju_ev.as_validated());
    h.render();
    assert!(h.surface.store().row::<Scroll>(vp).requested_scroll_seq() > seq_before_jump);
    assert_eq!(presses.get(), 0, "clicking scrollbar track strip must NOT press underlying button");

    // Clicking content OUTSIDE the 12px scrollbar strip activates underlying button normally!
    let (_, bd_ev) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerDown, 100.0, 60.0);
    let _ = h.surface.dispatch_events(bd_ev.as_validated());
    h.render();
    let (_, bu_ev) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerUp, 100.0, 60.0);
    let _ = h.surface.dispatch_events(bu_ev.as_validated());
    h.render();
    assert_eq!(presses.get(), 1, "clicking content outside the scrollbar strip must activate underlying button");

    // Reset viewport to an interior scroll offset (20px) before exercising real hit-tested touch
    // drag over the right 12px track edge so downward touch scrolling has full travel headroom!
    h.backend.set_scroll_offset(vp, 0.0, 20.0);
    let touch_hit = h.backend.hit_test(h.surface.store(), tx, 80.0);
    assert!(touch_hit != Some(v_track) && touch_hit != Some(v_thumb), "edge hit-test must hit viewport/content, got {touch_hit:?}");
    let scroll_y_before_touch = h.backend.scroll_offset(vp).1;
    let (_, td_ev) = h.backend.dispatch_touch(h.surface.store(), InteractionEvent::PointerDown, 7, tx, 95.0, 25_000);
    let _ = h.surface.dispatch_events(td_ev.as_validated());
    h.render();
    let (_, tm1_ev) = h.backend.dispatch_touch(h.surface.store(), InteractionEvent::PointerMove, 7, tx, 75.0, 35_000);
    let _ = h.surface.dispatch_events(tm1_ev.as_validated());
    h.render();
    let (_, tm2_ev) = h.backend.dispatch_touch(h.surface.store(), InteractionEvent::PointerMove, 7, tx, 30.0, 45_000);
    let _ = h.surface.dispatch_events(tm2_ev.as_validated());
    h.render();
    let (_, tu_ev) = h.backend.dispatch_touch(h.surface.store(), InteractionEvent::PointerUp, 7, tx, 30.0, 55_000);
    let _ = h.surface.dispatch_events(tu_ev.as_validated());
    h.render();
    let scroll_y_after_touch = h.backend.scroll_offset(vp).1;
    assert!(
        scroll_y_after_touch > scroll_y_before_touch + 10.0,
        "real hit-tested touch drag over track edge must scroll viewport via engine gesture path: before={scroll_y_before_touch}, after={scroll_y_after_touch}"
    );

    // `CanHover = false -> true` clears `coarse_touch` so fine mouse hover expands thumb again.
    let traits_coarse = h.traits.clone();
    h.surface.in_root_scope(|| traits_coarse.set::<CanHover>(false));
    h.render();
    assert!(h.backend.layout_of(v_thumb).expect("coarse thumb").width <= 4.5);
    let traits_fine2 = h.traits.clone();
    h.surface.in_root_scope(|| traits_fine2.set::<CanHover>(true));
    h.render();
    let (_, re_move) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerMove, tx, ty);
    let _ = h.surface.dispatch_events(re_move.as_validated());
    h.render();
    assert!(h.backend.layout_of(v_thumb).expect("restored fine thumb").width >= 6.5);
    let mut warm = EventBatchBuf::with_capacity(4, 0);
    warm.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: vp, timestamp: TimestampUs(40),
        x: 0.0, y: 60.0, content_width: 900.0, content_height: 600.0,
    });
    let _ = h.surface.dispatch_events(warm.as_validated());
    let _ = h.surface.reconcile(FrameId(90));

    let mut steady = EventBatchBuf::with_capacity(4, 0);
    steady.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: vp, timestamp: TimestampUs(50),
        x: 0.0, y: 80.0, content_width: 900.0, content_height: 600.0,
    });
    let (_, stats) = measure_allocs(|| {
        let _ = h.surface.dispatch_events(steady.as_validated());
        let _ = h.surface.reconcile(FrameId(91));
    });
    assert_eq!(stats.allocs, 0, "steady-state ScrollArea scroll + reconcile must be 0-alloc, got {}", stats.allocs);
}

#[test]
fn scroll_area_transformed_and_scrolled_ancestor_surface_to_local_hit_testing() {
    use nativeview_reactive::LocalSignal;
    use nativeview_view::{table_effect, Prop, ScrollProps, Show};
    let mount_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let mount_cb = Rc::clone(&mount_slot);
    let user_scroll_y = Rc::new(Cell::new(-1.0f32));
    let user_scroll_cb = Rc::clone(&user_scroll_y);
    let outer_seek: Rc<Cell<Option<LocalSignal<Option<f32>>>>> = Rc::new(Cell::new(None));
    let outer_seek_cb = Rc::clone(&outer_seek);
    let mut h = UiHarness::new(move || {
        let mount_inner = LocalSignal::new(false);
        mount_cb.set(Some(mount_inner));
        let seek_sig = LocalSignal::new(Option::<f32>::None);
        outer_seek_cb.set(Some(seek_sig));
        let u_cb = Rc::clone(&user_scroll_cb);
        let seek_mod = table_effect(
            Prop::Derived(Box::new(move || seek_sig.get())),
            |tx, node, &target| {
                if let Some(y) = target {
                    let seq = tx.store().try_row::<Scroll>(node).map_or(0, |s| s.requested_scroll_seq()).wrapping_add(1).max(1);
                    tx.edit::<Scroll>(node).requested_scroll_y(Some(y)).requested_scroll_seq(seq);
                }
            },
        );
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                // Plain non-ScrollArea outer scroller that ALREADY has a user `.on_scroll(...)`
                // listener AND is scrolled to y=40 BEFORE ScrollArea mounts inside it!
                Node::new()
                    .test_id("outer-plain-scroll")
                    .style(TypedStyle::col().width_px(360.0).height_px(180.0))
                    .with(
                        ScrollProps::new()
                            .axes(ScrollAxes::Vertical)
                            .overflow_anchor(OverflowAnchor::None),
                    )
                    .with(seek_mod)
                    .on_scroll(move |cx| { u_cb.set(cx.event().y()); })
                    .child(Node::new().style(TypedStyle::new().width_px(360.0).height_px(40.0).flex_shrink(0.0)))
                    .child(Show::new(move || mount_inner.get(), move || {
                        ScrollArea::builder()
                            .test_id("tsa")
                            .axes(ScrollAxes::Vertical)
                            .scrollbars(ScrollAreaScrollbar::ThinOverlay)
                            .nv_style(TypedStyle::new().width_px(200.0).height_px(100.0).translate_x(40.0).translate_y(20.0).scale(1.2).flex_shrink(0.0))
                            .children(AnyView::new(
                                Node::new()
                                    .style(TypedStyle::new().width_px(200.0).height_px(500.0))
                                    .child(Text("Transformed scroll content")),
                            ))
                            .build()
                    }))
                    .child(Node::new().style(TypedStyle::new().width_px(360.0).height_px(280.0).flex_shrink(0.0))),
            ))
            .build()
    });
    let traits_fine = h.traits.clone();
    h.surface.in_root_scope(|| traits_fine.set::<CanHover>(true));
    // Initial mount drains initial `outer` scroll seed (y=0) so `outer`'s `ScrollEvent::Scroll`
    // bit & `scroll_seeded_gen` are ALREADY set before `ScrollArea` ever mounts!
    for _ in 0..2 {
        h.render();
        let mut init_b = EventBatchBuf::with_capacity(16, 0);
        h.backend.drain_events(&mut init_b);
        if !init_b.is_empty() { let _ = h.surface.dispatch_events(init_b.as_validated()); }
    }
    let outer = h.find("outer-plain-scroll");
    // Scroll the already-listening outer plain scroller to y=40 BEFORE mounting ScrollArea.
    h.backend.set_scroll_offset(outer, 0.0, 40.0);
    { let _enter = h.surface.runtime().enter(); mount_slot.get().unwrap().set(true); }
    for _ in 0..3 {
        h.render();
        let mut batch = EventBatchBuf::with_capacity(32, 0);
        h.backend.drain_events(&mut batch);
        if batch.is_empty() { break; }
        let _ = h.surface.dispatch_events(batch.as_validated());
    }
    h.render();
    assert!((user_scroll_y.get() - 40.0).abs() < 1.0, "late-mounted ScrollArea must refresh already-subscribed outer scroll offset (40), got {}", user_scroll_y.get());

    let vp = h.find("tsa-viewport");
    let mut act = EventBatchBuf::with_capacity(2, 0);
    act.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: vp, timestamp: TimestampUs(10),
        x: 0.0, y: 20.0, content_width: 200.0, content_height: 500.0,
    });
    let _ = h.surface.dispatch_events(act.as_validated());
    h.render();

    // Inner layout rect is (x=0, y=40, w=200, h=100), scrolled up 40px -> (0, 0), translated
    // (+40, +20) & scaled 1.2x around center (100, 50) -> right edge local (194, 90) maps to
    // surface x = 40 + 100 + (194 - 100)*1.2 = 252.8, y = 20 + 50 + (90 - 50)*1.2 = 118.0!
    // Assert the exact target scroll offset matches `track_jump_offset(true, 90.0)` (distinguishing
    // local y=90 from buggy y=56.67 when outer's 40px scroll offset is omitted).
    let mut expected_st = ScrollAreaState::new(ScrollAxes::Vertical, ScrollAreaScrollbar::ThinOverlay);
    expected_st.set_viewport(200.0, 100.0);
    expected_st.on_scroll(0.0, 20.0, 200.0, 500.0);
    let expected_y = expected_st.track_jump_offset(true, 90.0);

    let seq_before = h.surface.store().row::<Scroll>(vp).requested_scroll_seq();
    let (_, jd) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerDown, 252.8, 118.0);
    assert!(!jd.is_empty());
    let _ = h.surface.dispatch_events(jd.as_validated());
    h.render();
    let (_, ju) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerUp, 252.8, 118.0);
    let _ = h.surface.dispatch_events(ju.as_validated());
    h.render();
    assert!(h.surface.store().row::<Scroll>(vp).requested_scroll_seq() > seq_before);
    let actual_y = h.surface.store().row::<Scroll>(vp).requested_scroll_y().expect("requested_scroll_y");
    assert!(
        (actual_y - expected_y).abs() < 1.5,
        "transformed+scrolled track jump at local y=90 must target {expected_y}, got {actual_y}"
    );

    // Second programmatic ancestor seek AFTER ScrollArea mounted (outer 40 -> 90, shifting inner
    // up by 50px so local (194, 90) now sits at surface (252.8, 68.0)): core MUST NOT echo the
    // programmatic seek back to `outer`'s user `.on_scroll` listener, while `ScrollArea` overlays
    // `Scroll::requested_scroll_y` directly from `&NodeStore` so hit-testing stays exact!
    { let _enter = h.surface.runtime().enter(); outer_seek.get().unwrap().set(Some(90.0)); }
    for _ in 0..3 {
        h.render();
        let mut batch = EventBatchBuf::with_capacity(32, 0);
        h.backend.drain_events(&mut batch);
        if batch.is_empty() { break; }
        let _ = h.surface.dispatch_events(batch.as_validated());
    }
    h.render();
    assert!((user_scroll_y.get() - 40.0).abs() < 1.0, "programmatic outer seek must NOT echo to user .on_scroll (still 40), got {}", user_scroll_y.get());
    let mut act2 = EventBatchBuf::with_capacity(2, 0);
    act2.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: vp, timestamp: TimestampUs(20),
        x: 0.0, y: 20.0, content_width: 200.0, content_height: 500.0,
    });
    let _ = h.surface.dispatch_events(act2.as_validated());
    h.render();
    let seq_before2 = h.surface.store().row::<Scroll>(vp).requested_scroll_seq();
    let (_, jd2) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerDown, 252.8, 68.0);
    assert!(!jd2.is_empty());
    let _ = h.surface.dispatch_events(jd2.as_validated());
    h.render();
    let (_, ju2) = h.backend.dispatch_mouse(h.surface.store(), InteractionEvent::PointerUp, 252.8, 68.0);
    let _ = h.surface.dispatch_events(ju2.as_validated());
    h.render();
    assert!(h.surface.store().row::<Scroll>(vp).requested_scroll_seq() > seq_before2);
    let actual_y2 = h.surface.store().row::<Scroll>(vp).requested_scroll_y().expect("requested_scroll_y 2");
    assert!(
        (actual_y2 - expected_y).abs() < 1.5,
        "post-mount programmatic outer seek to y=90 must map surface (252.8,68) -> local y=90 ({expected_y}), got {actual_y2}"
    );
}

#[test]
fn split_pane_measures_dynamically_without_800px_default_and_supports_snap_points() {
    let mut h = UiHarness::new(|| {
        TraitValueScope::<ContainerSize, _>::new(
            ContainerSize::new(500.0, 320.0),
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    Node::new()
                        .style(TypedStyle::new().width_px(500.0).height_px(320.0))
                        .child(
                            SplitPane::builder()
                                .test_id("dyn-sp")
                                .orientation(Orientation::Horizontal)
                                .initial_ratio(0.5)
                                .divider_size(6.0)
                                .min_primary(SplitBound::Pixels(60.0))
                                .min_secondary(SplitBound::Pixels(60.0))
                                .primary(AnyView::new(Text("Primary")))
                                .secondary(AnyView::new(Text("Secondary")))
                                .build(),
                        ),
                ))
                .build(),
        )
    });

    let root = h.find("dyn-sp");
    let divider = h.find("dyn-sp-divider");
    let primary = h.find("dyn-sp-primary");

    assert!((h.backend.layout_of(root).expect("root").width - 500.0).abs() < 1.0);
    assert!((h.backend.layout_of(primary).expect("primary").width - 247.0).abs() < 1.5);
    assert_eq!(h.raw_str(divider, "ariaValueMin"), Some("0"));
    assert_eq!(h.surface.store().row::<nativeview_tables::tables::Typography>(divider).user_select(), UserSelect::None);
    assert_eq!(h.surface.store().row::<Interaction>(divider).touch_action(), TouchAction::NONE);
    assert!(h.surface.store().try_row::<Scroll>(root).is_none());

    h.keydown("dyn-sp-divider", "ArrowRight", true);
    assert_eq!(h.raw_str(h.find("dyn-sp-divider"), "ariaValueNow"), Some("75"));
    h.keydown("dyn-sp-divider", "ArrowLeft", true);
    assert_eq!(h.raw_str(h.find("dyn-sp-divider"), "ariaValueNow"), Some("50"));
    h.keydown("dyn-sp-divider", "ArrowLeft", true);
    assert_eq!(h.raw_str(h.find("dyn-sp-divider"), "ariaValueNow"), Some("25"));

    let mut st = SplitPaneState::new(Orientation::Horizontal, 500.0, 0.515);
    assert!(st.snap_to_nearest_point(0.03));
    assert!((st.primary_ratio() - 0.50).abs() < 1e-3);
    assert!(!st.snap_to_nearest_point(0.03));
    let _ = LayoutDirection::Rtl;
}

#[cfg(feature = "overlays")]
#[test]
fn bottom_sheet_measures_live_viewport_height_and_preserves_semantic_detent_across_resize() {
    // Multi-detent collision `[Px(300), Half, Px(390)]`: at 800px Half=400 (index 2); at 600px
    // Half resolves to 300px (colliding with Px(300)), so active `Half` MUST resolve to 300px
    // (NOT nearest old-viewport Px(390)!), and then restore `Half` (200px) at 400px!
    let dets = [SheetDetent::Px(300.0), SheetDetent::Half, SheetDetent::Px(390.0)];
    let mut sheet_st = SheetState::new(SheetEdge::Bottom, &dets, 2, 800.0).with_open_immediate(true);
    assert_eq!(sheet_st.active_detent(), SheetDetent::Half);
    sheet_st.sync_config(SheetEdge::Bottom, &dets, 600.0, true, None);
    assert!((sheet_st.extent_px() - 300.0).abs() < 1.0, "Half at 600px must map to 300px, not 390px, got {}", sheet_st.extent_px());
    sheet_st.sync_config(SheetEdge::Bottom, &dets, 400.0, true, None);
    assert_eq!(sheet_st.active_detent(), SheetDetent::Half);
    assert!((sheet_st.extent_px() - 200.0).abs() < 1.0);
    sheet_st.sync_config(SheetEdge::Bottom, &dets, 600.0, true, None);
    assert!((sheet_st.extent_px() - 300.0).abs() < 1.0);
    sheet_st.sync_config(SheetEdge::Bottom, &dets, 800.0, true, None);
    assert_eq!(sheet_st.active_detent(), SheetDetent::Half);
    assert!((sheet_st.extent_px() - 400.0).abs() < 1.0);

    let mut h = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                BottomSheet::builder()
                    .test_id("dyn-bs")
                    .open(true)
                    .initial_detent(1)
                    .children(|| AnyView::new(Text("Sheet content")))
                    .build(),
            ))
            .build()
    });

    let traits = h.traits.clone();
    h.surface.in_root_scope(|| traits.set::<ContainerSize>(ContainerSize::new(390.0, 620.0)));
    h.render();
    let h0 = h.backend.layout_of(h.find("dyn-bs")).expect("sheet rect").height;
    assert!((h0 - 310.0).abs() < 2.0, "expected ~310px for 620px viewport, got {h0}");

    let traits_zero = h.traits.clone();
    h.surface.in_root_scope(|| traits_zero.set::<ContainerSize>(ContainerSize::new(0.0, 0.0)));
    h.render();
    let h_retained = h.backend.layout_of(h.find("dyn-bs")).expect("retained sheet rect").height;
    assert!((h_retained - 310.0).abs() < 2.0, "transient zero must retain ~310px, got {h_retained}");

    let traits2 = h.traits.clone();
    h.surface.in_root_scope(|| traits2.set::<ContainerSize>(ContainerSize::new(620.0, 96.0)));
    h.render();
    let h1 = h.backend.layout_of(h.find("dyn-bs")).expect("compact sheet rect").height;
    assert!(h1 <= 96.0, "compact 96px viewport must not snap back to 800px, got {h1}");
}
