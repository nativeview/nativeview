//! TDD & zero-allocation tests for `desktop-menu`'s cross-surface `ScreenAnchorRect` bridge.

use std::hint::black_box;

use nativeview_desktop_menu::{
    resolve_screen_anchor, BarEdge, DesktopMenuBackend, MemoryDesktopMenu, ScreenAnchorRect,
    TrayAnchorRect, TrayIconPatch, TrayIconSpec,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn sample_tray_spec(tray_id: u32, visible: bool) -> TrayIconSpec {
    TrayIconSpec {
        tray_id,
        title: "Status".to_owned(),
        tooltip: "App status".to_owned(),
        accessible_label: "App status".to_owned(),
        icon_frames: Vec::new(),
        is_template: true,
        visible,
        menu_on_left_click: false,
        menu_items: Vec::new(),
    }
}

#[test]
fn resolve_screen_anchor_bridges_live_tray_rect_and_monitor_work_area() {
    let menu = MemoryDesktopMenu::new();
    menu.set_tray_icon(sample_tray_spec(1, true)).unwrap();
    menu.set_tray_anchor_rect(
        1,
        TrayAnchorRect {
            x: 1320.0,
            y: 0.0,
            width: 26.0,
            height: 25.0,
            scale_factor: 2.0,
            display_id: 2,
            bar_edge: BarEdge::Top,
            is_exact: true,
            reserved0: 0,
            reserved1: 0,
        },
    );

    let anchor = resolve_screen_anchor(&menu, 1, (0.0, 25.0, 1512.0, 912.0), false)
        .unwrap()
        .expect("visible tray icon resolves screen anchor");
    assert_eq!(anchor.x, 1320.0);
    assert_eq!(anchor.y, 0.0);
    assert_eq!(anchor.width, 26.0);
    assert_eq!(anchor.height, 25.0);
    assert_eq!(anchor.scale_factor, 2.0);
    assert_eq!(anchor.display_id, 2);
    assert_eq!(anchor.work_y, 25.0);
    assert_eq!(anchor.work_width, 1512.0);
    assert_eq!(anchor.bar_edge, BarEdge::Top);
    assert!(anchor.is_exact);
    assert!(!anchor.is_rtl);
    assert_eq!(anchor.center(), (1333.0, 12.5));

    // Hiding the tray icon returns Ok(None).
    menu.update_tray_icon(TrayIconPatch {
        tray_id: 1,
        title: None,
        tooltip: None,
        visible: Some(false),
    })
    .unwrap();
    assert_eq!(
        resolve_screen_anchor(&menu, 1, (0.0, 25.0, 1512.0, 912.0), false).unwrap(),
        None
    );
}

#[test]
fn screen_anchor_handles_negative_multimonitor_rtl_mirror_and_sanitization() {
    let left_monitor = ScreenAnchorRect::from_tray_anchor(
        TrayAnchorRect {
            x: -120.0,
            y: 0.0,
            width: 24.0,
            height: 24.0,
            scale_factor: 2.0,
            display_id: 3,
            bar_edge: BarEdge::Top,
            is_exact: true,
            reserved0: 0,
            reserved1: 0,
        },
        (-1920.0, 25.0, 1920.0, 1055.0),
        false,
    );
    let clamped = left_monitor.clamped_to_work_area();
    assert_eq!(clamped.x, -120.0);
    assert_eq!(clamped.y, 0.0, "top menu-bar anchor stays flush with bar edge");

    // RTL mirror reflects X symmetrically around work-area center and round-trips cleanly.
    let mirrored = clamped.mirrored_rtl();
    assert!(mirrored.is_rtl);
    // Distance from left edge after mirror equals original distance from right edge:
    // original right margin = (0.0 - (-120.0 + 24.0)) = 96.0 -> mirrored.x = -1920.0 + 96.0 = -1824.0
    assert!((mirrored.x - (-1824.0)).abs() < 1e-3);
    let back = mirrored.mirrored_rtl();
    assert!(!back.is_rtl);
    assert!((back.x - clamped.x).abs() < 1e-3);

    // Non-finite inputs sanitize safely without NaN/Inf.
    let bad = ScreenAnchorRect::from_tray_anchor(
        TrayAnchorRect {
            x: f32::NAN,
            y: f32::INFINITY,
            width: -10.0,
            height: f32::NEG_INFINITY,
            scale_factor: 0.0,
            display_id: 0,
            bar_edge: BarEdge::Unknown,
            is_exact: false,
            reserved0: 0,
            reserved1: 0,
        },
        (f32::NAN, f32::NAN, -5.0, 0.0),
        true,
    );
    assert!(bad.x.is_finite() && bad.y.is_finite());
    assert_eq!(bad.width, 0.0);
    assert_eq!(bad.height, 0.0);
    assert_eq!(bad.scale_factor, 1.0);
    assert!(bad.work_width > 0.0 && bad.work_height > 0.0);
}

#[test]
fn screen_anchor_operations_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(7u8)));
    assert!(probe >= 1);

    let raw = TrayAnchorRect {
        x: 1380.0,
        y: 0.0,
        width: 24.0,
        height: 24.0,
        scale_factor: 2.0,
        display_id: 1,
        bar_edge: BarEdge::Top,
        is_exact: true,
        reserved0: 0,
        reserved1: 0,
    };
    let (_, allocs) = count_allocs(|| {
        for _ in 0..256 {
            let a = ScreenAnchorRect::from_tray_anchor(
                black_box(raw),
                black_box((0.0, 25.0, 1440.0, 875.0)),
                false,
            );
            let m = black_box(a.clamped_to_work_area().mirrored_rtl());
            black_box(m.center());
        }
    });
    assert_eq!(allocs, 0, "ScreenAnchorRect math must allocate 0 bytes");
}
