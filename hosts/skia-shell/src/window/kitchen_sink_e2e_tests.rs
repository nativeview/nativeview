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

use nve_abi::{ColorRgba, NodeId, SurfaceId};
use nve_backend_skia::{CursorKind, FocusModality, InteractionState};
use nve_dioxus::DioxusRuntimeApp;
use nve_engine::{LayoutRect, Viewport};
use nve_store::NodeStore;
use nve_tables::tables::{DebugId, Scroll};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{DesktopSession, RuntimeAppDesktopBridge};

type KitchenSinkSession = DesktopSession<RuntimeAppDesktopBridge<DioxusRuntimeApp>>;

fn find_by_test_id(store: &NodeStore, tid: &str) -> Option<NodeId> {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if id != NodeId::ROOT
            && let Some(dbg) = store.try_row::<DebugId>(id)
            && dbg.test_id() == tid
        {
            return Some(id);
        }
        stack.extend_from_slice(store.children(id));
    }
    None
}

fn visual_rect(session: &KitchenSinkSession, tid: &str) -> (NodeId, LayoutRect) {
    let id = find_by_test_id(session.store(), tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}' in KitchenSinkApp"));
    let rect = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), id)
        .unwrap_or_else(|| panic!("expected visual rect for '{tid}'"));
    (id, rect)
}

/// Scrolls the main gallery scroll container (if `tid` lies below/above the visible viewport) so
/// pointer clicks and pixel sampling hit `tid` cleanly inside `[0..vp_w, 0..vp_h]`.
fn ensure_visible_in_viewport(session: &mut KitchenSinkSession, tid: &str) -> (NodeId, LayoutRect) {
    let vp_h = session.viewport().height;
    for _ in 0..8 {
        let (id, r) = visual_rect(session, tid);
        let cy = r.y + r.height * 0.5;
        if cy >= 80.0 && cy <= vp_h - 40.0 {
            return (id, r);
        }
        let delta = if cy > vp_h - 40.0 {
            (cy - vp_h * 0.5).max(120.0)
        } else {
            (cy - vp_h * 0.5).min(-120.0)
        };
        let _ = session
            .handle_scroll_logical(640.0, 420.0, 0.0, delta)
            .expect("scroll viewport");
    }
    visual_rect(session, tid)
}

fn click_test_id(session: &mut KitchenSinkSession, tid: &str) {
    let (_, r) = ensure_visible_in_viewport(session, tid);
    session
        .handle_click_logical(r.x + r.width * 0.5, r.y + r.height * 0.5)
        .expect("click test_id");
}

#[test]
fn kitchen_sink_desktop_session_behavioral_e2e() {
    let surface = nve_example_kitchen_sink::create_surface(SurfaceId::ROOT);
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(DioxusRuntimeApp::new(surface)),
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
    let inc_id = find_by_test_id(session.store(), "ks-counter-inc").expect("ks-counter-inc");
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
        find_by_test_id(session.store(), "ks-virtual-list-row-500").is_some(),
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
    let pop_id = find_by_test_id(session.store(), "ks-popover-content")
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
        find_by_test_id(session.store(), "ks-popover-content").is_none(),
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
    let tip_id = find_by_test_id(session.store(), "ks-tooltip-bubble")
        .expect("hovering Tooltip trigger must open ks-tooltip-bubble");
    let ro_tip = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(tip_id)
        .expect("Tooltip bubble must resolve in top-layer overlays");
    assert_eq!(ro_tip.layer, nve_tables::tables::OverlayLayer::Tooltip);
    session
        .handle_pointer_move_logical(8.0, 8.0)
        .expect("leave tooltip trigger");
    assert!(
        find_by_test_id(session.store(), "ks-tooltip-bubble").is_none(),
        "leaving Tooltip trigger must dismiss ks-tooltip-bubble"
    );

    // Open Dialog -> centered modal overlay with backdrop scrim:
    // 1. Clicking non-interactive interior padding keeps Dialog open.
    // 2. Clicking directly over underlying sidebar button `ks-nav-overview` (strictly outside
    //    Dialog box) dismisses Dialog AND blocks sidebar navigation!
    let (_, nav_ov_rect) = visual_rect(&session, "ks-nav-overview");
    click_test_id(&mut session, "ks-open-dialog");
    let dlg_id = find_by_test_id(session.store(), "ks-dialog")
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
        find_by_test_id(session.store(), "ks-dialog").is_some(),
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
        find_by_test_id(session.store(), "ks-dialog").is_none(),
        "backdrop click must dismiss modal Dialog cleanly"
    );
    assert!(
        find_by_test_id(session.store(), "section-overlays").is_some(),
        "Dialog backdrop must block clicks from activating underlying ks-nav-overview button"
    );

    // BottomSheet: docks at bottom of full viewport and pointer-captured drag downward dismisses/snaps.
    click_test_id(&mut session, "ks-sheet-half");
    let sheet_id = find_by_test_id(session.store(), "ks-bottom-sheet")
        .expect("clicking ks-sheet-half must open ks-bottom-sheet");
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
        .handle_pointer_move_logical(hx, hy + 320.0)
        .expect("sheet handle drag down");
    session
        .handle_pointer_up_logical_ex(hx, hy + 320.0, 0, none)
        .expect("sheet handle up");
    assert!(
        find_by_test_id(session.store(), "ks-bottom-sheet").is_none(),
        "dragging BottomSheet handle downward by 320px must dismiss it cleanly"
    );
}
