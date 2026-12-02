//! Integration tests for the single-source `nve_wm_*` C ABI (`WindowManager`, flyout placement,
//! HiDPI snapping, and `ToggleDebounce` — `[INV:window-manager-single-source]`).

use nve_abi::SurfaceId;
use nve_interop::{AppPresence, BarEdge, FlyoutEdge, SceneState, WindowFlags, WindowState};
use nve_runtime::wm_c_api::{
    nve_wm_active_modal_blocker, nve_wm_close_window, nve_wm_compute_flyout_rect, nve_wm_create,
    nve_wm_destroy, nve_wm_drain_events, nve_wm_effective_presence, nve_wm_focus_window,
    nve_wm_focused_window, nve_wm_open_count, nve_wm_open_window, nve_wm_primary_window,
    nve_wm_set_bounds, nve_wm_set_presence, nve_wm_set_scene_state,
    nve_wm_should_exit_on_last_window_closed, nve_wm_snap_rect_to_scale,
    nve_wm_toggle_debounce_clear, nve_wm_toggle_debounce_init, nve_wm_toggle_debounce_record,
    nve_wm_toggle_debounce_should_suppress, nve_wm_visible_count, NveWmEvent, NveWmOpenDesc,
    NveWmRect, NveWmStatus, NveWmToggleDebounce, NVE_WM_ANCHOR_STATUS_ITEM,
    NVE_WM_EVENT_RESIZED, NVE_WM_PRES_ANCHORED_FLYOUT, NVE_WM_PRES_HEADLESS, NVE_WM_PRES_PRIMARY,
    NVE_WM_PRES_SECONDARY,
};

fn base_desc(presentation_kind: u8) -> NveWmOpenDesc {
    NveWmOpenDesc {
        presentation_kind,
        modal: 0,
        always_on_top: 0,
        follow_active_space: 0,
        parent_surface_id: 0,
        flags: 0,
        state: WindowState::Normal as u8,
        anchor_kind: 0,
        preferred_edge: 0,
        chrome: 1,
        sizing: 1,
        dismiss: 0,
        material: 0,
        has_anchor_rect: 0,
        anchor_id: 0,
        bounds: NveWmRect::default(),
        anchor_rect: NveWmRect::default(),
        has_min_size: 0,
        has_max_size: 0,
        _reserved: [0; 2],
        min_width: 0.0,
        min_height: 0.0,
        max_width: 0.0,
        max_height: 0.0,
    }
}

#[test]
fn window_manager_c_abi_lifecycle_modal_hibernation_partial_drain_and_flyout() {
    let wm = nve_wm_create();
    assert!(!wm.is_null());

    // SAFETY: `wm` is live until `nve_wm_destroy` at the end of this test.
    unsafe {
        assert_eq!(
            nve_wm_set_presence(wm, AppPresence::Adaptive as u8),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Accessory as u8);
        assert_eq!(nve_wm_should_exit_on_last_window_closed(wm), 0);

        let headless = base_desc(NVE_WM_PRES_HEADLESS);
        assert_eq!(
            nve_wm_open_window(
                wm,
                SurfaceId::new(1, 0),
                &raw const headless,
                std::ptr::null(),
                0
            ),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_open_count(wm), 1);
        assert_eq!(nve_wm_visible_count(wm), 0);
        assert_eq!(nve_wm_primary_window(wm), 0);
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Accessory as u8);

        let flyout = NveWmOpenDesc {
            always_on_top: 1,
            follow_active_space: 1,
            flags: WindowFlags::ALWAYS_ON_TOP.bits(),
            anchor_kind: NVE_WM_ANCHOR_STATUS_ITEM,
            preferred_edge: FlyoutEdge::Auto as u8,
            sizing: 2,
            dismiss: 1,
            material: 2,
            has_anchor_rect: 1,
            anchor_id: 1,
            bounds: NveWmRect {
                x: 0.0,
                y: 0.0,
                width: 340.0,
                height: 480.0,
            },
            anchor_rect: NveWmRect {
                x: 1380.0,
                y: 0.0,
                width: 28.0,
                height: 25.0,
            },
            ..base_desc(NVE_WM_PRES_ANCHORED_FLYOUT)
        };
        assert_eq!(
            nve_wm_open_window(
                wm,
                SurfaceId::new(2, 0),
                &raw const flyout,
                std::ptr::null(),
                0
            ),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_visible_count(wm), 1);
        assert_eq!(nve_wm_primary_window(wm), 0, "flyout must not become primary_window");
        assert_eq!(nve_wm_focused_window(wm), 2);
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Accessory as u8);

        // Hibernating releases focus and forbids re-focusing while hibernated.
        assert_eq!(
            nve_wm_set_scene_state(wm, SurfaceId::new(2, 0), SceneState::Hibernated as u8),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_visible_count(wm), 0);
        assert_eq!(nve_wm_focused_window(wm), 0);
        assert_eq!(
            nve_wm_focus_window(wm, SurfaceId::new(2, 0), std::ptr::null_mut()),
            NveWmStatus::InvalidArg as i32
        );

        // Open primary window SurfaceId(3) with min/max size constraints -> Adaptive promotes to Standard.
        let primary = NveWmOpenDesc {
            flags: WindowFlags::default().bits(),
            bounds: NveWmRect {
                x: 100.0,
                y: 100.0,
                width: 800.0,
                height: 600.0,
            },
            has_min_size: 1,
            has_max_size: 1,
            min_width: 320.0,
            min_height: 240.0,
            max_width: 1200.0,
            max_height: 900.0,
            ..base_desc(NVE_WM_PRES_PRIMARY)
        };
        let title = b"Main";
        assert_eq!(
            nve_wm_open_window(
                wm,
                SurfaceId::new(3, 0),
                &raw const primary,
                title.as_ptr(),
                title.len()
            ),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_primary_window(wm), 3);
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Standard as u8);

        // Bounds below min_size clamp to (320, 240).
        assert_eq!(
            nve_wm_set_bounds(
                wm,
                SurfaceId::new(3, 0),
                NveWmRect {
                    x: 100.0,
                    y: 100.0,
                    width: 100.0,
                    height: 80.0,
                },
                1.0
            ),
            NveWmStatus::Ok as i32
        );

        let modal_child = NveWmOpenDesc {
            presentation_kind: NVE_WM_PRES_SECONDARY,
            modal: 1,
            parent_surface_id: 3,
            flags: WindowFlags::MODAL.bits(),
            has_min_size: 0,
            has_max_size: 0,
            ..primary
        };
        assert_eq!(
            nve_wm_open_window(
                wm,
                SurfaceId::new(4, 0),
                &raw const modal_child,
                title.as_ptr(),
                title.len()
            ),
            NveWmStatus::Ok as i32
        );
        let mut blocker = 0u32;
        assert_eq!(
            nve_wm_focus_window(wm, SurfaceId::new(3, 0), &raw mut blocker),
            NveWmStatus::BlockedByModal as i32
        );
        assert_eq!(blocker, 4);
        assert_eq!(nve_wm_active_modal_blocker(wm, SurfaceId::new(3, 0)), 4);

        let mut closed = [0u32; 4];
        let mut closed_count = 0usize;
        assert_eq!(
            nve_wm_close_window(
                wm,
                SurfaceId::new(3, 0),
                closed.as_mut_ptr(),
                4,
                &raw mut closed_count
            ),
            NveWmStatus::Ok as i32
        );
        assert_eq!(closed_count, 2);
        assert_eq!(&closed[..2], &[4, 3]);
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Accessory as u8);

        // Query pending count via `(NULL, 0)` without draining, then drain in partial chunks!
        let mut pending_total = 0usize;
        assert_eq!(
            nve_wm_drain_events(wm, std::ptr::null_mut(), 0, &raw mut pending_total),
            NveWmStatus::Ok as i32
        );
        assert!(pending_total >= 4);

        let mut partial = [NveWmEvent::default(); 2];
        let mut got = 0usize;
        assert_eq!(
            nve_wm_drain_events(wm, partial.as_mut_ptr(), 2, &raw mut got),
            NveWmStatus::Ok as i32
        );
        assert_eq!(got, 2);

        let mut remaining = 0usize;
        assert_eq!(
            nve_wm_drain_events(wm, std::ptr::null_mut(), 0, &raw mut remaining),
            NveWmStatus::Ok as i32
        );
        assert_eq!(remaining, pending_total - 2, "partial drain must not drop excess events");

        let mut rest = vec![NveWmEvent::default(); remaining];
        let mut got_rest = 0usize;
        assert_eq!(
            nve_wm_drain_events(wm, rest.as_mut_ptr(), rest.len(), &raw mut got_rest),
            NveWmStatus::Ok as i32
        );
        assert_eq!(got_rest, remaining);
        assert!(
            rest.iter()
                .chain(partial.iter())
                .any(|e| e.kind == NVE_WM_EVENT_RESIZED && e.width == 320.0 && e.height == 240.0),
            "min_size clamp from NveWmOpenDesc must take effect"
        );

        // Flyout placement + `nve_wm_snap_rect_to_scale` + sub-ms `ToggleDebounce::from_raw_ns`.
        let work = NveWmRect {
            x: 0.0,
            y: 25.0,
            width: 1440.0,
            height: 875.0,
        };
        let mut out_rect = NveWmRect::default();
        let mut out_edge = 0u8;
        let mut out_flipped = 0u8;
        assert_eq!(
            nve_wm_compute_flyout_rect(
                flyout.anchor_rect,
                340.0,
                480.0,
                work,
                FlyoutEdge::Auto as u8,
                BarEdge::Top as u8,
                6.0,
                8.0,
                &raw mut out_rect,
                &raw mut out_edge,
                &raw mut out_flipped,
            ),
            1
        );
        assert_eq!(out_edge, FlyoutEdge::Bottom as u8);
        assert_eq!(out_flipped, 0);
        assert_eq!(out_rect.x, 1440.0 - 8.0 - 340.0);

        let mut snapped = NveWmRect::default();
        assert_eq!(
            nve_wm_snap_rect_to_scale(out_rect, work, 1.3, &raw mut snapped),
            1
        );
        assert!(snapped.x >= work.x && snapped.x + snapped.width <= work.x + work.width);
        assert!(snapped.y >= work.y && snapped.y + snapped.height <= work.y + work.height);

        let mut td = NveWmToggleDebounce::default();
        nve_wm_toggle_debounce_init(&raw mut td, 0);
        assert_eq!(td.window_ns, 200_000_000);
        // Verify sub-millisecond `window_ns` (500_000 ns = 0.5 ms) is preserved without truncation!
        td.window_ns = 500_000;
        nve_wm_toggle_debounce_record(&raw mut td, 1_000_000_000, 1, flyout.anchor_rect);
        assert_eq!(
            nve_wm_toggle_debounce_should_suppress(&raw mut td, 1_000_250_000, 1, 1390.0, 12.0, 1),
            1
        );
        assert_eq!(
            nve_wm_toggle_debounce_should_suppress(&raw mut td, 1_000_250_001, 1, 1390.0, 12.0, 1),
            0
        );
        nve_wm_toggle_debounce_clear(&raw mut td);

        nve_wm_destroy(wm);
    }
}
