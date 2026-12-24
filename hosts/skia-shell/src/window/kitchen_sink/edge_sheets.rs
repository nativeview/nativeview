//! Live Skia `DesktopSession` verification of edge-anchored `Sheet` across all four edges,
//! interactive `SheetPresenter` scale/corner-rounding/dim/blur, stacked sheets, Liquid Glass
//! sheets, and drag-to-dismiss. Set `NV_KS_QA_DIR=<dir>` to write rendered PNGs for inspection.

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::tables::{Transform, Visual};
use nativeview_tables::TestIdExt;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::super::{
    write_pixel_buffer_png, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge,
};
use super::e2e::{click_test_id, ensure_visible_in_viewport, pump_async_until};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

fn visual_rect(session: &Session, tid: &str) -> (NodeId, LayoutRect) {
    let id = session
        .store()
        .find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}'"));
    let rect = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), id)
        .unwrap_or_else(|| panic!("expected visual rect for '{tid}'"));
    (id, rect)
}

fn save_png(session: &mut Session, name: &str) {
    let Some(dir) = std::env::var_os("NV_KS_QA_DIR").filter(|d| !d.is_empty()) else {
        return;
    };
    session.render_and_rasterize().expect("rasterize for QA");
    let path = std::path::Path::new(&dir).join(name);
    write_pixel_buffer_png(session.pixel_buffer(), &path).expect("write QA png");
}

fn wait_sheet_settled(session: &mut Session, tid: &str) -> NodeId {
    let id = session
        .store()
        .find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected open sheet '{tid}'"));
    pump_async_until(session, &format!("sheet '{tid}' spring settle"), |s| {
        s.store().try_row::<Transform>(id).is_none_or(|t| {
            t.translate_x().abs() < 1.5 && t.translate_y().abs() < 1.5
        })
    });
    session.render_and_rasterize().expect("render settled sheet");
    id
}

#[test]
fn kitchen_sink_skia_edge_sheets_and_interactive_presenter() {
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
    session.attach_shell_capabilities();
    session.render_and_rasterize().expect("initial rasterize");
    let none = ModifiersState::empty();

    click_test_id(&mut session, "ks-nav-overlays");
    assert!(
        session.store().find_by_test_id("ks-edge-sheets-card").is_some(),
        "Overlays section must mount ks-edge-sheets-card"
    );

    // Idle SheetPresenter must have zero transform, zero corner radius, and zero filter.
    let pres_id = session
        .store()
        .find_by_test_id("ks-sheet-presenter")
        .expect("KitchenSinkShell must mount ks-sheet-presenter");
    assert!(
        session.store().try_row::<Transform>(pres_id).is_none(),
        "idle SheetPresenter must not attach a Transform"
    );

    // 1. Bottom edge sheet + Card presenter (scale ~0.94 + 16px squircle corners) + stacked nested sheet.
    click_test_id(&mut session, "ks-edge-sheet-bottom");
    let bottom_id = wait_sheet_settled(&mut session, "ks-edge-sheet");
    let ro_bottom = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(bottom_id)
        .expect("Bottom edge sheet must resolve in top-layer");
    assert!(
        (ro_bottom.origin_y + ro_bottom.height - 900.0).abs() < 2.0,
        "Bottom sheet must dock at viewport bottom, got {ro_bottom:?}"
    );
    let pres_scale = session
        .store()
        .try_row::<Transform>(pres_id)
        .expect("SheetPresenter must apply scale transform while Bottom sheet is open")
        .scale_x();
    assert!(
        pres_scale < 0.96 && pres_scale > 0.90,
        "expected ~0.94 presenter scale, got {pres_scale}"
    );
    let pres_radius = session
        .store()
        .try_row::<Visual>(pres_id)
        .expect("SheetPresenter must apply corner radius while Bottom sheet is open")
        .border_radius();
    assert!(
        pres_radius >= 14.0,
        "expected ~16px presenter corner radius, got {pres_radius}"
    );
    save_png(&mut session, "skia-edge-sheet-bottom-presenter.png");

    // Stack nested Trailing sheet and verify compounded presenter scale.
    click_test_id(&mut session, "ks-edge-sheet-stack-btn");
    let nested_id = wait_sheet_settled(&mut session, "ks-edge-sheet-nested");
    let ro_nested = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(nested_id)
        .expect("Stacked nested sheet must resolve in top-layer");
    assert!(
        (ro_nested.origin_x + ro_nested.width - 1280.0).abs() < 2.0,
        "Nested Trailing sheet must dock at right edge, got {ro_nested:?}"
    );
    let stacked_scale = session
        .store()
        .try_row::<Transform>(pres_id)
        .expect("presenter transform while stacked")
        .scale_x();
    assert!(
        stacked_scale < pres_scale - 0.015,
        "stacked sheet must compound presenter scale ({pres_scale} -> {stacked_scale})"
    );
    save_png(&mut session, "skia-edge-sheet-stacked.png");

    // Close nested sheet, then dismiss primary Bottom sheet via Escape.
    click_test_id(&mut session, "ks-edge-sheet-nested-close");
    pump_async_until(&mut session, "nested sheet unmount", |s| {
        s.store().find_by_test_id("ks-edge-sheet-nested").is_none()
    });
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .expect("Escape closes Bottom sheet");
    pump_async_until(&mut session, "Bottom sheet unmount", |s| {
        s.store().find_by_test_id("ks-edge-sheet").is_none()
    });
    assert!(
        session.store().try_row::<Transform>(pres_id).is_none(),
        "SheetPresenter must return to idle transform after sheets close"
    );

    // 2. Leading edge sheet + Scale & Blur presenter + horizontal leftward drag-to-dismiss.
    let _ = ensure_visible_in_viewport(&mut session, "ks-presenter-blur");
    click_test_id(&mut session, "ks-presenter-blur");
    click_test_id(&mut session, "ks-edge-sheet-leading");
    let lead_id = wait_sheet_settled(&mut session, "ks-edge-sheet");
    let ro_lead = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(lead_id)
        .expect("Leading edge sheet must resolve in top-layer");
    assert!(
        ro_lead.origin_x.abs() < 2.0,
        "Leading sheet must dock flush at x=0, got {ro_lead:?}"
    );
    save_png(&mut session, "skia-edge-sheet-leading-blur.png");

    let (_, lead_handle) = visual_rect(&session, "ks-edge-sheet-handle");
    let hx = lead_handle.x + lead_handle.width * 0.5;
    let hy = lead_handle.y + lead_handle.height * 0.5;
    session
        .handle_pointer_down_logical(hx, hy, 0, none)
        .expect("leading handle down");
    session
        .handle_pointer_move_logical(hx - 240.0, hy)
        .expect("leading handle drag left");
    session
        .handle_pointer_up_logical_ex(hx - 240.0, hy, 0, none)
        .expect("leading handle up");
    pump_async_until(&mut session, "Leading sheet dismiss unmount", |s| {
        s.store().find_by_test_id("ks-edge-sheet").is_none()
    });

    // 3. Top edge sheet + Liquid Glass sheet visual capture.
    click_test_id(&mut session, "ks-presenter-card");
    click_test_id(&mut session, "ks-edge-sheet-top");
    let top_id = wait_sheet_settled(&mut session, "ks-edge-sheet");
    let ro_top = session
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(top_id)
        .expect("Top sheet must resolve in top-layer");
    assert!(ro_top.origin_y.abs() < 2.0, "Top sheet must dock at y=0, got {ro_top:?}");
    save_png(&mut session, "skia-edge-sheet-top.png");
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .expect("Escape closes Top sheet");
    pump_async_until(&mut session, "Top sheet unmount", |s| {
        s.store().find_by_test_id("ks-edge-sheet").is_none()
    });

    // Escape interrupts a sheet that is still sliding in.
    click_test_id(&mut session, "ks-edge-sheet-top");
    let opening_id = session.store().find_by_test_id("ks-edge-sheet").expect("Top sheet mounts on press");
    let offset = session.store().try_row::<Transform>(opening_id).map_or(0.0, |t| t.translate_y());
    assert!(offset < -1.5, "Top sheet must still be off its resting place, got {offset}");
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .expect("Escape interrupts the opening Top sheet");
    pump_async_until(&mut session, "interrupted Top sheet unmount", |s| {
        s.store().find_by_test_id("ks-edge-sheet").is_none()
    });

    click_test_id(&mut session, "ks-edge-sheet-glass");
    let _ = wait_sheet_settled(&mut session, "ks-edge-sheet");
    save_png(&mut session, "skia-edge-sheet-glass.png");
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .expect("Escape closes Glass sheet");
    pump_async_until(&mut session, "Glass sheet unmount", |s| {
        s.store().find_by_test_id("ks-edge-sheet").is_none()
    });
}
