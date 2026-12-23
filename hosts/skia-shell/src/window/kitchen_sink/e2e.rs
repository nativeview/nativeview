//! End-to-end behavioral Skia `DesktopSession` suite driving the real `KitchenSinkApp`
//! across:
//! 1. Hover pixel-color change + `CursorKind::Pointer` / `CursorKind::NotAllowed`.
//! 2. `Tab` (`FocusModality::Keyboard` / `:focus-visible`) vs pointer click (`FocusModality::Pointer`).
//! 3. `SplitPane` pointer-captured drag outside its hit strip (`CursorKind::ColResize`) with no
//!    collapse on release.
//! 4. Top-layer `Popover` anchoring + outside-click light-dismiss and `Dialog` modal backdrop
//!    hit-blocking + dismissal.
//! 5. `VirtualList` controlled `scroll_seq` ("Jump #500" -> wheel scroll -> "Jump #0" -> wheel ->
//!    repeat "Jump #0") syncing `LaidOutScene` scroll offsets cleanly without lock-in.

use nativeview_tables::TestIdExt;
use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::{CursorKind, FocusModality, InteractionState};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::tables::{Scroll, ScrollAxes};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::window::{DesktopSession, RuntimeAppDesktopBridge};

type KitchenSinkSession = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

fn visual_rect(session: &KitchenSinkSession, tid: &str) -> (NodeId, LayoutRect) {
    let id = session.store().find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}' in KitchenSinkApp"));
    (id, visual_rect_of_id(session, id))
}

/// One axis of the area in which a node is visible.
#[derive(Clone, Copy, Debug)]
struct VisibleSpan {
    start: f32,
    end: f32,
    /// Innermost ancestor that scrolls along this axis.
    scroll: Option<NodeId>,
}

impl VisibleSpan {
    fn new(end: f32) -> Self { Self { start: 0.0, end, scroll: None } }

    fn clip(&mut self, scroll: NodeId, start: f32, len: f32) {
        self.start = self.start.max(start);
        self.end = self.end.min(start + len);
        self.scroll.get_or_insert(scroll);
    }

    /// The scroll ancestor and the wheel delta that bring a node at `start..start + len` closer to
    /// the middle of the span, or `None` when its center is already comfortably inside.
    fn scroll_step(&self, start: f32, len: f32) -> Option<(NodeId, f32)> {
        let (center, size) = (start + len * 0.5, self.end - self.start);
        let margin = (len * 0.5 + 8.0).min(size * 0.25);
        if center >= self.start + margin && center <= self.end - margin {
            return None;
        }
        let max_step = (size * 0.8).max(1.0);
        Some((self.scroll?, (center - self.middle()).clamp(-max_step, max_step)))
    }

    fn middle(&self) -> f32 { (self.start + self.end) * 0.5 }
}

/// Visible `(horizontal, vertical)` area of `id`: the viewport cut by every `Scroll` ancestor along
/// the axes it scrolls, stopping at the first open top-layer overlay (hoisted overlays escape
/// in-flow clips).
fn visible_area(session: &KitchenSinkSession, id: NodeId) -> (VisibleSpan, VisibleSpan) {
    let (store, scene) = (session.store(), session.backend().layout_tree().scene());
    let viewport = session.viewport();
    let (mut h, mut v) = (VisibleSpan::new(viewport.width), VisibleSpan::new(viewport.height));
    let mut cur = id;
    while scene.resolved_overlay(cur).is_none()
        && let Some(p) = store.parent(cur).filter(|&p| p != cur)
    {
        if let Some(scroll) = store.try_row::<Scroll>(p)
            && let Some(r) = scene.visual_rect_of(store, p)
        {
            if matches!(scroll.axes(), ScrollAxes::Horizontal | ScrollAxes::Both) {
                h.clip(p, r.x, r.width);
            }
            if matches!(scroll.axes(), ScrollAxes::Vertical | ScrollAxes::Both) {
                v.clip(p, r.y, r.height);
            }
        }
        cur = p;
    }
    (h, v)
}

/// Wheel-scrolls `tid`'s innermost scroll ancestor of each axis until `tid`'s center lies inside
/// its visible area (not merely the window), so clicks never land on chrome occluding a clipped
/// node. A node at the end of its scroll range stops moving and is returned where it is.
pub(in crate::window) fn ensure_visible_in_viewport(session: &mut KitchenSinkSession, tid: &str) -> (NodeId, LayoutRect) {
    for _ in 0..12 {
        let (id, r) = visual_rect(session, tid);
        let (h, v) = visible_area(session, id);
        let (dx, dy) = (h.scroll_step(r.x, r.width), v.scroll_step(r.y, r.height));
        if dx.is_none() && dy.is_none() {
            return (id, r);
        }
        if let Some((scroll, delta)) = dx {
            let sr = visual_rect_of_id(session, scroll);
            let _ = session
                .handle_scroll_logical(h.middle(), sr.y + sr.height * 0.5, delta, 0.0)
                .expect("scroll horizontally");
        }
        if let Some((scroll, delta)) = dy {
            let sr = visual_rect_of_id(session, scroll);
            let _ = session
                .handle_scroll_logical(sr.x + sr.width * 0.5, v.middle(), 0.0, delta)
                .expect("scroll vertically");
        }
    }
    visual_rect(session, tid)
}

fn visual_rect_of_id(session: &KitchenSinkSession, id: NodeId) -> LayoutRect {
    session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), id)
        .unwrap_or_else(|| panic!("expected visual rect for {id:?}"))
}

/// Clicks `tid`'s center after asserting the topmost hit box there is `tid` or a descendant: a
/// click landing on occluding chrome fails here with a precise message instead of a downstream
/// symptom (regression guard for clicks on nodes clipped by their scroll container).
pub(in crate::window) fn click_test_id(session: &mut KitchenSinkSession, tid: &str) {
    let (id, r) = ensure_visible_in_viewport(session, tid);
    let (cx, cy) = (r.x + r.width * 0.5, r.y + r.height * 0.5);
    let store = session.store();
    let hit = session
        .backend()
        .layout_tree()
        .scene()
        .hit_test_where(store, cx, cy, |_| true);
    let hits_target = core::iter::successors(hit, |&n| store.parent(n).filter(|&p| p != n))
        .any(|n| n == id);
    assert!(
        hits_target,
        "click at ({cx}, {cy}) on '{tid}' {r:?} must hit it, got {hit:?} (visible={:?})",
        visible_area(session, id)
    );
    session
        .handle_click_logical(cx, cy)
        .expect("click test_id");
}

/// Drives async work the way a woken host loop does (poll + render) until `done` holds; real
/// `nativeview-timer` delays (tooltip open/close) elapse in wall-clock time. Fails after 5 s without
/// a frame, so an animation is not cut off when debug-build frames are slow, or after 60 s in all.
pub(in crate::window) fn pump_async_until(session: &mut KitchenSinkSession, what: &str, done: impl Fn(&KitchenSinkSession) -> bool) {
    let start = std::time::Instant::now();
    let mut last_frame = start;
    while !done(session) {
        assert!(last_frame.elapsed().as_secs() < 5, "no frame for 5 s while waiting for {what}");
        assert!(start.elapsed().as_secs() < 60, "timed out waiting for {what}");
        if crate::window::DesktopApp::poll_async_work(session.app_mut()) {
            session.render_and_rasterize().expect("async frame");
            last_frame = std::time::Instant::now();
        } else {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[test]
fn kitchen_sink_desktop_session_behavioral_e2e() {
    let app = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 900.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("initial rasterize");
    let none = ModifiersState::empty();

    // -------------------------------------------------------------------------
    // 1. Hover over Button changes rendered pixel color & switches cursor to Pointer;
    //    disabled Button switches cursor to NotAllowed.
    // -------------------------------------------------------------------------
    let (_, prim_rect) = ensure_visible_in_viewport(&mut session, "ks-btn-primary");
    let sample_x = (prim_rect.x + 5.0).round() as u32;
    let sample_y = (prim_rect.y + 5.0).round() as u32;
    let px_rest = session
        .pixel_buffer()
        .get_rgb(sample_x, sample_y)
        .expect("primary button pixel in bounds");

    session
        .handle_pointer_move_logical(
            prim_rect.x + prim_rect.width * 0.5,
            prim_rect.y + prim_rect.height * 0.5,
        )
        .expect("hover primary button");
    assert_eq!(
        session.active_cursor(),
        CursorKind::Pointer,
        "hovering Primary button must switch cursor to Pointer"
    );
    let px_hover = session
        .pixel_buffer()
        .get_rgb(sample_x, sample_y)
        .expect("hovered primary button pixel in bounds");
    assert_ne!(
        px_hover, px_rest,
        "hovering Primary button must visually change rendered Skia pixel color ({px_rest:?} vs {px_hover:?})"
    );

    let (_, dis_rect) = ensure_visible_in_viewport(&mut session, "ks-btn-disabled");
    session
        .handle_pointer_move_logical(
            dis_rect.x + dis_rect.width * 0.5,
            dis_rect.y + dis_rect.height * 0.5,
        )
        .expect("hover disabled button");
    assert_eq!(
        session.active_cursor(),
        CursorKind::NotAllowed,
        "hovering Disabled button must switch cursor to NotAllowed"
    );

    // -------------------------------------------------------------------------
    // 2. Tab sets FocusModality::Keyboard (FOCUS_VISIBLE); pointer click sets
    //    FocusModality::Pointer (FOCUS without FOCUS_VISIBLE).
    // -------------------------------------------------------------------------
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Tab), None, none)
        .expect("press Tab");
    let tabbed = session
        .backend()
        .focused_node()
        .expect("Tab must focus a focusable node");
    assert_eq!(
        session.backend().interaction_tracker().focus_modality(),
        FocusModality::Keyboard
    );
    assert!(
        session
            .backend()
            .interaction_state(tabbed)
            .contains(InteractionState::FOCUS_VISIBLE),
        "Tab focus must activate FOCUS_VISIBLE"
    );

    click_test_id(&mut session, "ks-counter-inc");
    let inc_id = session.store().find_by_test_id("ks-counter-inc").expect("ks-counter-inc");
    assert_eq!(
        session.backend().interaction_tracker().focus_modality(),
        FocusModality::Pointer
    );
    let inc_state = session.backend().interaction_state(inc_id);
    assert!(
        inc_state.contains(InteractionState::FOCUS)
            && !inc_state.contains(InteractionState::FOCUS_VISIBLE),
        "pointer click must set FOCUS without FOCUS_VISIBLE, got {inc_state:?}"
    );

    // -------------------------------------------------------------------------
    // 3. SplitPane pointer-captured drag outside its hit strip with ColResize
    //    cursor locked, updating pane widths and NOT collapsing on release.
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-nav-layout");
    let (div_id, div_rect) = ensure_visible_in_viewport(&mut session, "ks-split-pane-divider");
    let (_, pri_before) = visual_rect(&session, "ks-split-pane-primary");
    let div_cx = div_rect.x + div_rect.width * 0.5;
    let div_cy = div_rect.y + div_rect.height * 0.5;

    session
        .handle_pointer_down_logical(div_cx, div_cy, 0, none)
        .expect("divider pointer down");
    assert_eq!(session.backend().captured_node(), Some(div_id));
    assert_eq!(session.active_cursor(), CursorKind::ColResize);

    // Drag far outside the 6px divider strip (+95px X, +140px Y).
    session
        .handle_pointer_move_logical(div_cx + 95.0, div_cy + 140.0)
        .expect("divider pointer move");
    assert_eq!(
        session.active_cursor(),
        CursorKind::ColResize,
        "ColResize cursor must remain locked while pointer capture is active off-strip"
    );
    session
        .handle_pointer_up_logical_ex(div_cx + 95.0, div_cy + 140.0, 0, none)
        .expect("divider pointer up");
    assert_eq!(session.backend().captured_node(), None);

    let (_, pri_after) = visual_rect(&session, "ks-split-pane-primary");
    assert!(
        pri_after.width > pri_before.width + 60.0,
        "dragging SplitPane divider +95px must widen primary pane without collapsing on release ({} -> {})",
        pri_before.width,
        pri_after.width
    );

    // -------------------------------------------------------------------------
    // 4. VirtualList "Jump #500" -> wheel scroll -> "Jump #0" -> wheel ->
    //    repeat "Jump #0" syncs LaidOutScene scroll offsets cleanly.
    // -------------------------------------------------------------------------
    let (vl_id, vl_rect) = ensure_visible_in_viewport(&mut session, "ks-virtual-list");
    let _ = vl_rect;
    click_test_id(&mut session, "ks-vl-jump-500");
    assert!(
        session.store().find_by_test_id("ks-virtual-list-row-500").is_some(),
        "Jump #500 must render Row #500"
    );
    let y_after_500 = session.backend().layout_tree().scene().scroll_offset(vl_id).1;
    assert!(
        y_after_500 > 10_000.0,
        "Jump #500 must advance LaidOutScene scroll_y > 10_000, got {y_after_500}"
    );
    let seq_after_500 = session
        .store()
        .try_row::<Scroll>(vl_id)
        .map_or(0, |s| s.requested_scroll_seq());
    assert!(seq_after_500 >= 1);

    // Real wheel scroll over VirtualList moves freely without fighting requested_scroll_seq.
    let (_, vl_rect) = ensure_visible_in_viewport(&mut session, "ks-virtual-list");
    session
        .handle_scroll_logical(
            vl_rect.x + vl_rect.width * 0.5,
            vl_rect.y + vl_rect.height * 0.5,
            0.0,
            180.0,
        )
        .expect("virtual list wheel 1");
    let y_after_wheel1 = session.backend().layout_tree().scene().scroll_offset(vl_id).1;
    assert!(
        y_after_wheel1 > y_after_500 + 100.0,
        "wheel scroll must move VirtualList freely ({y_after_500} -> {y_after_wheel1})"
    );

    // Jump #0 -> wheel down -> repeat Jump #0 returns to y == 0 cleanly!
    click_test_id(&mut session, "ks-vl-jump-0");
    let y_jump0_first = session.backend().layout_tree().scene().scroll_offset(vl_id).1;
    assert!(
        y_jump0_first < 1.0,
        "Jump #0 must return scroll_y to 0, got {y_jump0_first}"
    );
    let (_, vl_rect) = ensure_visible_in_viewport(&mut session, "ks-virtual-list");
    session
        .handle_scroll_logical(
            vl_rect.x + vl_rect.width * 0.5,
            vl_rect.y + vl_rect.height * 0.5,
            0.0,
            240.0,
        )
        .expect("virtual list wheel 2");
    assert!(session.backend().layout_tree().scene().scroll_offset(vl_id).1 > 100.0);
    click_test_id(&mut session, "ks-vl-jump-0");
    let y_jump0_second = session.backend().layout_tree().scene().scroll_offset(vl_id).1;
    assert!(
        y_jump0_second < 1.0,
        "repeated Jump #0 after wheel scroll must return scroll_y to 0, got {y_jump0_second}"
    );

    // -------------------------------------------------------------------------
    // 5. Overlays: Popover anchored proximity & light-dismiss, Tooltip hover,
    //    Dialog backdrop blocking underlying clicks & dismissal, and BottomSheet
    //    viewport docking & pointer-captured drag.
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-nav-overlays");
    let (_, pop_trig_rect) = ensure_visible_in_viewport(&mut session, "ks-popover-trigger");
    click_test_id(&mut session, "ks-popover-trigger");
    let pop_id = session.store().find_by_test_id("ks-popover-content")
        .expect("clicking Popover trigger must open ks-popover-content");
    let ro_pop = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(pop_id)
        .expect("Popover must be promoted to top-layer overlays");
    assert!(
        ro_pop.origin_x >= 0.0
            && ro_pop.origin_y >= 0.0
            && ro_pop.origin_x + ro_pop.width <= 1280.0 + 1.0
            && ro_pop.origin_y + ro_pop.height <= 900.0 + 1.0,
        "anchored Popover must sit within viewport: {ro_pop:?}"
    );
    let pop_vertical_gap = (ro_pop.origin_y - (pop_trig_rect.y + pop_trig_rect.height))
        .abs()
        .min((pop_trig_rect.y - (ro_pop.origin_y + ro_pop.height)).abs());
    assert!(
        pop_vertical_gap < 40.0 && (ro_pop.origin_x - pop_trig_rect.x).abs() < 40.0,
        "BottomStart Popover must anchor close to its trigger (trig={pop_trig_rect:?}, ro={ro_pop:?})"
    );
    // Outside click light-dismisses Popover cleanly.
    session
        .handle_click_logical(8.0, 8.0)
        .expect("popover outside click");
    assert!(
        session.store().find_by_test_id("ks-popover-content").is_none(),
        "outside click must light-dismiss Popover"
    );

    // Tooltip hover opens top-layer bubble near trigger and pointer leave dismisses it.
    let (_, tip_rect) = ensure_visible_in_viewport(&mut session, "ks-tooltip-trigger");
    session
        .handle_pointer_move_logical(
            tip_rect.x + tip_rect.width * 0.5,
            tip_rect.y + tip_rect.height * 0.5,
        )
        .expect("hover tooltip trigger");
    pump_async_until(&mut session, "the delayed tooltip open", |s| {
        s.store().find_by_test_id("ks-tooltip-bubble").is_some()
    });
    let tip_id = session.store().find_by_test_id("ks-tooltip-bubble")
        .expect("hovering Tooltip trigger must open ks-tooltip-bubble");
    let ro_tip = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(tip_id)
        .expect("Tooltip bubble must resolve in top-layer overlays");
    assert_eq!(ro_tip.layer, nativeview_tables::tables::OverlayLayer::Hint);
    session
        .handle_pointer_move_logical(8.0, 8.0)
        .expect("leave tooltip trigger");
    pump_async_until(&mut session, "leaving Tooltip trigger to dismiss ks-tooltip-bubble", |s| {
        s.store().find_by_test_id("ks-tooltip-bubble").is_none()
    });

    // Open Dialog -> centered modal overlay with backdrop scrim:
    // 1. Clicking non-interactive interior padding keeps Dialog open.
    // 2. Clicking directly over underlying sidebar button `ks-nav-overview` (strictly outside
    //    Dialog box) dismisses Dialog AND blocks sidebar navigation!
    let (_, nav_ov_rect) = visual_rect(&session, "ks-nav-overview");
    click_test_id(&mut session, "ks-open-dialog");
    let dlg_id = session.store().find_by_test_id("ks-dialog")
        .expect("clicking ks-open-dialog must open ks-dialog");
    let ro_dlg = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(dlg_id)
        .expect("Dialog must be promoted to top-layer modal overlay");
    assert!(ro_dlg.is_modal && ro_dlg.has_backdrop_scrim);
    assert!(
        ro_dlg.origin_x > 100.0 && ro_dlg.origin_y > 50.0,
        "unanchored modal Dialog must be viewport-centered, got {ro_dlg:?}"
    );
    // Clicking non-interactive padding inside Dialog panel must NOT dismiss Dialog.
    session
        .handle_click_logical(ro_dlg.origin_x + 4.0, ro_dlg.origin_y + 4.0)
        .expect("dialog interior padding click");
    assert!(
        session.store().find_by_test_id("ks-dialog").is_some(),
        "clicking interior padding of Dialog must keep it open"
    );
    // Click on underlying `ks-nav-overview` sidebar button (strictly outside centered Dialog) ->
    // must dismiss Dialog WITHOUT navigating away from `section-overlays`!
    let nav_cx = nav_ov_rect.x + nav_ov_rect.width * 0.5;
    let nav_cy = nav_ov_rect.y + nav_ov_rect.height * 0.5;
    assert!(
        !session
            .backend()
            .layout_tree()
            .scene()
            .overlay_contains_point(session.store(), ro_dlg, nav_cx, nav_cy),
        "ks-nav-overview ({nav_cx}, {nav_cy}) must lie outside centered Dialog {ro_dlg:?}"
    );
    session
        .handle_click_logical(nav_cx, nav_cy)
        .expect("dialog backdrop click over ks-nav-overview");
    assert!(
        session.store().find_by_test_id("ks-dialog").is_none(),
        "backdrop click must dismiss modal Dialog cleanly"
    );
    assert!(
        session.store().find_by_test_id("section-overlays").is_some(),
        "Dialog backdrop must block clicks from activating underlying ks-nav-overview button"
    );

    // BottomSheet: docks at bottom of full viewport and pointer-captured drag downward dismisses/snaps.
    click_test_id(&mut session, "ks-sheet-half");
    let sheet_id = session.store().find_by_test_id("ks-bottom-sheet")
        .expect("clicking ks-sheet-half must open ks-bottom-sheet");
    pump_async_until(&mut session, "BottomSheet open spring to settle", |s| {
        s.store()
            .try_row::<nativeview_tables::tables::Transform>(sheet_id)
            .is_none_or(|t| t.translate_y().abs() < 2.0)
    });
    let ro_sheet = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(sheet_id)
        .expect("BottomSheet must resolve in top-layer overlays");
    assert!(
        (ro_sheet.origin_y + ro_sheet.height - 900.0).abs() < 2.0 && ro_sheet.width >= 1278.0,
        "BottomSheet must dock flush at full viewport bottom, got {ro_sheet:?}"
    );
    let (handle_id, handle_rect) = visual_rect(&session, "ks-bottom-sheet-handle");
    let hx = handle_rect.x + handle_rect.width * 0.5;
    let hy = handle_rect.y + handle_rect.height * 0.5;
    session
        .handle_pointer_down_logical(hx, hy, 0, none)
        .expect("sheet handle down");
    assert_eq!(session.backend().captured_node(), Some(handle_id));
    session
        .handle_pointer_move_logical(hx, hy + 360.0)
        .expect("sheet handle drag down");
    session
        .handle_pointer_up_logical_ex(hx, hy + 360.0, 0, none)
        .expect("sheet handle up");
    pump_async_until(&mut session, "BottomSheet close spring to unmount", |s| {
        s.store().find_by_test_id("ks-bottom-sheet").is_none()
    });

    // -------------------------------------------------------------------------
    // 6. Top-Layer Portal Reparenting out of `overflow: hidden` (`ks-portal-clip-box`):
    //    - Anchored Popover escapes clip bounds (geometry, pixels & hit-testing) and light-dismisses.
    //    - Modal Dialog declared inside clip box escapes clip bounds, locks background scroll, and
    //      closes cleanly on Escape.
    //    - MANUAL Toast stays open on outside click and Escape while leaving background interactive.
    // -------------------------------------------------------------------------
    let (_, clip_rect) = ensure_visible_in_viewport(&mut session, "ks-portal-clip-box");
    click_test_id(&mut session, "ks-portal-clipped-popover-trigger");
    let cpop_id = session.store().find_by_test_id("ks-portal-clipped-popover-content")
        .expect("clicking ks-portal-clipped-popover-trigger must open clipped popover");
    let ro_cpop = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(cpop_id)
        .expect("clipped Popover must resolve in top-layer overlays");
    let escapes_clip = ro_cpop.origin_y + ro_cpop.height > clip_rect.y + clip_rect.height + 10.0
        || ro_cpop.origin_y < clip_rect.y - 10.0
        || ro_cpop.origin_x + ro_cpop.width > clip_rect.x + clip_rect.width + 10.0;
    assert!(
        escapes_clip,
        "clipped Popover must escape ks-portal-clip-box bounds (clip={clip_rect:?}, pop={ro_cpop:?})"
    );
    // Hit-test & click the close button inside the escaped popover region.
    let (_, cpop_close_rect) = visual_rect(&session, "ks-portal-clipped-popover-close");
    session
        .handle_click_logical(
            cpop_close_rect.x + cpop_close_rect.width * 0.5,
            cpop_close_rect.y + cpop_close_rect.height * 0.5,
        )
        .expect("click escaped popover close button");
    assert!(
        session.store().find_by_test_id("ks-portal-clipped-popover-content").is_none(),
        "clicking button inside escaped popover outside parent clip box must work"
    );

    // Modal Dialog declared inside `ks-portal-clip-box` escapes clip bounds & locks background scroll.
    let gallery_scroll_id =
        session.store().find_by_test_id("ks-main-scroll").unwrap_or_else(|| {
            // Find any scrollable ancestor of `ks-portal-clip-box`
            let mut cur = session.store().find_by_test_id("ks-portal-clip-box").unwrap();
            while let Some(p) = session.store().parent(cur) {
                if session.store().try_row::<Scroll>(p).is_some() {
                    return p;
                }
                cur = p;
            }
            NodeId::ROOT
        });
    let scroll_y_before = session
        .backend()
        .layout_tree()
        .scene()
        .scroll_offset(gallery_scroll_id)
        .1;
    click_test_id(&mut session, "ks-portal-clipped-dialog-trigger");
    let cdlg_id = session.store().find_by_test_id("ks-portal-clipped-dialog")
        .expect("clipped Dialog must open");
    let ro_cdlg = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(cdlg_id)
        .expect("clipped Dialog must resolve in top-layer overlays");
    assert!(ro_cdlg.is_modal && ro_cdlg.has_backdrop_scrim);
    assert!(
        ro_cdlg.origin_x > clip_rect.x + 20.0 || ro_cdlg.origin_y + ro_cdlg.height > clip_rect.y + clip_rect.height + 20.0,
        "clipped modal Dialog must escape ks-portal-clip-box (clip={clip_rect:?}, dlg={ro_cdlg:?})"
    );
    // Wheel scrolling over the modal backdrop must NOT move the underlying gallery scroll container!
    let _ = session
        .handle_scroll_logical(20.0, 20.0, 0.0, 240.0)
        .expect("scroll on modal backdrop");
    let scroll_y_during_modal = session
        .backend()
        .layout_tree()
        .scene()
        .scroll_offset(gallery_scroll_id)
        .1;
    assert!(
        (scroll_y_during_modal - scroll_y_before).abs() < 0.5,
        "modal backdrop must lock background scroll ({scroll_y_before} -> {scroll_y_during_modal})"
    );
    // Escape closes the modal Dialog cleanly.
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .expect("Escape closes clipped modal Dialog");
    assert!(
        session.store().find_by_test_id("ks-portal-clipped-dialog").is_none(),
        "Escape must close clipped modal Dialog"
    );

    // MANUAL Toast: non-blocking, stays open on outside click and Escape.
    click_test_id(&mut session, "ks-portal-clipped-toast-trigger");
    let toast_vp = session.store().find_by_test_id("nv-toast-viewport")
        .expect("MANUAL toast viewport must open");
    let ro_toast = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(toast_vp)
        .expect("ToastViewport must resolve in top-layer overlays");
    assert!(
        !ro_toast.is_modal && !ro_toast.light_dismiss,
        "ToastViewport must be non-modal and non-light-dismiss (MANUAL): {ro_toast:?}"
    );
    session
        .handle_click_logical(12.0, 12.0)
        .expect("outside click with MANUAL toast open");
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .expect("Escape with MANUAL toast open");
    assert!(
        session.store().find_by_test_id("nv-toast-viewport").is_some(),
        "MANUAL toast must stay open across outside clicks and Escape"
    );
    click_test_id(&mut session, "ks-toast-clear");
}
