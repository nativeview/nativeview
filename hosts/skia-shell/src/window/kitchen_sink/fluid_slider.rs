//! Skia `DesktopSession` interactive & visual verification for Kitchen Sink's
//! **4b. Fluid Slider (Volume + Neutral Balance + Ticks)** row.
//!
//! Exercises both `NativeSlider(SliderStyle::Fluid)` (painted by `SliderSkiaSystem`) and
//! composite `Slider(SliderStyle::Fluid)` across press expansion (`7px -> 14px`), rubber-band
//! overscroll past `0` and `100` (with flanking speaker icon nudge), release settle
//! (`stretch=+0.0px`), bidirectional neutral balance dragging across `0`, and 5-stop tick
//! snapping.

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_backend_skia::PixelBuffer;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::tables::{Accessibility, AriaTriState, TextContent};
use nativeview_tables::TestIdExt;
use winit::keyboard::ModifiersState;

use super::e2e::{click_test_id, ensure_visible_in_viewport};
use crate::window::{
    write_pixel_buffer_png, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge,
};

type KsSession = DesktopSession<RuntimeAppDesktopBridge<nativeview_app::ReactiveRuntimeApp>>;

fn find_fluid_detail_text(session: &KsSession) -> String {
    let store = session.store();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(tc) = store.try_row::<TextContent>(id) {
            let t = tc.text();
            if t.contains("vol=") && t.contains("bal=") && t.contains("stretch=") {
                return t.to_owned();
            }
        }
        for &child in store.children(id) {
            stack.push(child);
        }
    }
    String::new()
}

/// Counts how many vertical pixels at `sample_x` inside `rect` are strongly blue (active fill),
/// verifying `7px -> 14px` fluid capsule expansion directly in the rasterized Skia buffer.
fn count_active_fill_height(session: &KsSession, rect: LayoutRect, frac_x: f32) -> u32 {
    let buf = session.pixel_buffer();
    let x = ((rect.x + rect.width * frac_x).round() as u32).min(buf.width().saturating_sub(1));
    let y0 = (rect.y.floor() as u32).min(buf.height());
    let y1 = ((rect.y + rect.height).ceil() as u32).min(buf.height());
    let mut count = 0u32;
    for y in y0..y1 {
        if let Some((r, _g, b)) = buf.get_rgb(x, y)
            && b > r.saturating_add(40)
        {
            count += 1;
        }
    }
    count
}

fn save_shot(session: &mut KsSession, filename: &str) {
    let Ok(dir) = std::env::var("NV_FLUID_SLIDER_DUMP_DIR") else {
        return;
    };
    if dir.is_empty() {
        return;
    }
    session.render_and_rasterize().expect("rasterize for shot");
    let full_path = std::path::Path::new(&dir).join(filename);
    write_pixel_buffer_png(session.pixel_buffer(), &full_path).expect("write full png");

    // Also save a tight crop around the 4b. Fluid Slider row for pixel-level inspection.
    if let (Some(n_vol), Some(s_ticks)) = (
        session.store().find_by_test_id("ks-native-fluid-volume"),
        session.store().find_by_test_id("ks-styled-fluid-ticks"),
    ) {
        let scene = session.backend().layout_tree().scene();
        if let (Some(r1), Some(r2)) = (
            scene.visual_rect_of(session.store(), n_vol),
            scene.visual_rect_of(session.store(), s_ticks),
        ) {
            let scale = session.viewport().scale_factor;
            let buf = session.pixel_buffer();
            let x0 = (((r1.x.min(r2.x) - 36.0) * scale).floor() as i32).max(0) as u32;
            let y0 = (((r1.y.min(r2.y) - 90.0) * scale).floor() as i32).max(0) as u32;
            let x1 = ((((r1.x + r1.width).max(r2.x + r2.width) + 36.0) * scale).ceil() as u32)
                .min(buf.width());
            let y1 = ((((r1.y + r1.height).max(r2.y + r2.height) + 28.0) * scale).ceil() as u32)
                .min(buf.height());
            if x1 > x0 && y1 > y0 {
                let cw = x1 - x0;
                let ch = y1 - y0;
                let mut cropped = PixelBuffer::new(cw, ch);
                let src = buf.pixels();
                let dst = cropped.pixels_mut();
                let bw = buf.width() as usize;
                let cw_u = cw as usize;
                for y in 0..ch as usize {
                    let src_off = (y0 as usize + y) * bw + x0 as usize;
                    let dst_off = y * cw_u;
                    dst[dst_off..dst_off + cw_u].copy_from_slice(&src[src_off..src_off + cw_u]);
                }
                let crop_path = std::path::Path::new(&dir).join(format!("crop-{filename}"));
                write_pixel_buffer_png(&cropped, &crop_path).expect("write cropped png");
            }
        }
    }
}

fn drag_slider(
    session: &mut KsSession,
    rect: LayoutRect,
    start_frac: f32,
    end_frac: f32,
    steps: usize,
    release: bool,
) {
    let y = rect.y + rect.height * 0.5;
    let x0 = rect.x + rect.width * start_frac;
    let x1 = rect.x + rect.width * end_frac;
    session
        .handle_pointer_down_logical(x0, y, 0, ModifiersState::empty())
        .expect("pointer down");
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let x = x0 + (x1 - x0) * t;
        session
            .handle_pointer_move_logical(x, y)
            .expect("pointer move");
    }
    if release {
        session.handle_pointer_up_with_redraw();
    }
}

#[test]
fn kitchen_sink_fluid_slider_skia_desktop_e2e() {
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

    // Navigate to Inputs & Forms and scroll 4b. Fluid Slider cleanly into view.
    click_test_id(&mut session, "ks-nav-forms");
    let (_, _) = ensure_visible_in_viewport(&mut session, "ks-native-fluid-ticks");
    let (_, _) = ensure_visible_in_viewport(&mut session, "ks-native-fluid-volume");

    assert_eq!(
        find_fluid_detail_text(&session),
        "vol=65 · bal=+15 · ticks=50 · stretch=+0.0px"
    );
    save_shot(&mut session, "skia-desktop-rest-dark.png");

    // Switch to Light mode for light-mode rest capture.
    click_test_id(&mut session, "ks-workbench-toggle");
    click_test_id(&mut session, "ks-theme-toggle");
    click_test_id(&mut session, "ks-workbench-toggle");
    let (_, _) = ensure_visible_in_viewport(&mut session, "ks-native-fluid-ticks");
    let (n_vol_id, n_vol_rect) = ensure_visible_in_viewport(&mut session, "ks-native-fluid-volume");
    session.render_and_rasterize().expect("rasterize light rest");
    let rest_fill_h = count_active_fill_height(&session, n_vol_rect, 0.3);
    assert!(
        (6..=9).contains(&rest_fill_h),
        "NativeSlider(Fluid) rest capsule height must be ~7px, got {rest_fill_h}px"
    );
    save_shot(&mut session, "skia-desktop-rest.png");

    // 1. NativeSlider(Fluid) volume: press & drag past 100% -> 7px -> 14px expansion + positive stretch.
    drag_slider(&mut session, n_vol_rect, 0.65, 1.5, 10, false);
    session.render_and_rasterize().expect("rasterize native mid-drag");
    let native_over_max = find_fluid_detail_text(&session);
    assert!(
        native_over_max.starts_with("vol=100 ") && native_over_max.contains("stretch=+"),
        "expected vol=100 and positive stretch on native overscroll, got: {native_over_max}"
    );
    assert_eq!(
        session
            .store()
            .try_row::<Accessibility>(n_vol_id)
            .and_then(|a| a.pressed()),
        Some(AriaTriState::True),
        "NativeSlider(Fluid) must set Accessibility::pressed during drag so SliderSkiaSystem expands"
    );
    let expanded_fill_h = count_active_fill_height(&session, n_vol_rect, 0.3);
    assert!(
        expanded_fill_h >= rest_fill_h + 5,
        "NativeSlider(Fluid) must expand from ~7px to ~14px on press (rest={rest_fill_h}px, pressed={expanded_fill_h}px)"
    );
    save_shot(&mut session, "skia-desktop-native-mid-drag-max.png");

    session.handle_pointer_up_with_redraw();
    let native_released = find_fluid_detail_text(&session);
    assert!(
        native_released.ends_with("stretch=+0.0px"),
        "expected stretch settle to +0.0px on release, got: {native_released}"
    );
    assert_ne!(
        session
            .store()
            .try_row::<Accessibility>(n_vol_id)
            .and_then(|a| a.pressed()),
        Some(AriaTriState::True),
        "NativeSlider(Fluid) must clear Accessibility::pressed on release"
    );

    // 2. Styled Slider(Fluid) volume: press & drag past 0% (negative overscroll + leading icon nudge).
    let (_, s_vol_rect) = ensure_visible_in_viewport(&mut session, "ks-styled-fluid-volume-track");
    drag_slider(&mut session, s_vol_rect, 0.5, -0.5, 10, false);
    let styled_over_min = find_fluid_detail_text(&session);
    assert!(
        styled_over_min.starts_with("vol=0 ") && styled_over_min.contains("stretch=-"),
        "expected vol=0 and negative stretch on styled min overscroll, got: {styled_over_min}"
    );
    save_shot(&mut session, "skia-desktop-styled-mid-drag-min.png");
    session.handle_pointer_up_with_redraw();
    assert!(find_fluid_detail_text(&session).ends_with("stretch=+0.0px"));

    // 3. Styled Slider(Fluid) volume: press & drag past 100% (positive overscroll + trailing icon nudge).
    drag_slider(&mut session, s_vol_rect, 0.2, 1.5, 10, false);
    let styled_over_max = find_fluid_detail_text(&session);
    assert!(
        styled_over_max.starts_with("vol=100 ") && styled_over_max.contains("stretch=+"),
        "expected vol=100 and positive stretch on styled max overscroll, got: {styled_over_max}"
    );
    save_shot(&mut session, "skia-desktop-styled-mid-drag-max.png");
    session.handle_pointer_up_with_redraw();
    assert!(find_fluid_detail_text(&session).ends_with("stretch=+0.0px"));

    // 4. NativeSlider(Fluid) neutral balance: drag across 0 to negative side (-30).
    let (_, n_bal_rect) = ensure_visible_in_viewport(&mut session, "ks-native-fluid-balance");
    drag_slider(&mut session, n_bal_rect, 0.65, 0.2, 8, true);
    let after_bal = find_fluid_detail_text(&session);
    assert!(
        after_bal.contains("bal=-30 "),
        "expected bidirectional balance drag across 0 to bal=-30, got: {after_bal}"
    );

    // 5. NativeSlider(Fluid) 5-stop ticks: drag to 0.72 -> snaps to 75.
    let (_, n_ticks_rect) = ensure_visible_in_viewport(&mut session, "ks-native-fluid-ticks");
    drag_slider(&mut session, n_ticks_rect, 0.5, 0.72, 6, true);
    let after_ticks = find_fluid_detail_text(&session);
    assert!(
        after_ticks.contains("ticks=75 "),
        "expected 5-stop tick snap to 75, got: {after_ticks}"
    );

    // Set volume back to ~72% for clean post-interaction visual check.
    drag_slider(&mut session, n_vol_rect, 0.9, 0.72, 6, true);
    let post = find_fluid_detail_text(&session);
    assert_eq!(post, "vol=72 · bal=-30 · ticks=75 · stretch=+0.0px");
    save_shot(&mut session, "skia-desktop-post-interaction.png");
}
