//! Additional Skia `DesktopSession` dogfooding E2E on the real `KitchenSinkApp`:
//! - Live Visual Layout Inspector (`F12` toggle, pinning `ks-counter-card`, real RGBA overlay
//!   pixel diff in `PixelBuffer`, `Escape` unpin, `F12` off).
//! - Forms validation -> `Fill Sample` -> `Submit Form` -> `Reset` end-to-end via pointer clicks.
//! - Live Theme polarity toggle (`Auto` -> `Light` -> `Dark`) producing distinct Skia frames.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::Viewport;
use nativeview_inspector_skia::InspectorFlags;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_test_support::rgb_l1;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::e2e::{click_test_id, ensure_visible_in_viewport};
use crate::window::{DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge};

#[test]
fn kitchen_sink_skia_inspector_forms_and_theme_dogfood_e2e() {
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

    // 1. Live Layout Inspector on real KitchenSinkApp: F12 -> pin ks-counter-card -> pixel diff -> off.
    let (card_id, card_rect) = ensure_visible_in_viewport(&mut session, "ks-counter-card");
    let pad_x = (card_rect.x + 8.0).round() as u32;
    let pad_y = (card_rect.y + 8.0).round() as u32;
    let base_px = session
        .pixel_buffer()
        .get_rgb(pad_x, pad_y)
        .expect("card padding pixel in bounds");

    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::F12), None, none)
        .expect("F12 enable inspector"));
    assert_eq!(session.inspector_flags(), InspectorFlags::ALL);
    // Real PICKER_MODE click on ks-counter-card padding edge pins it and exits PICKER_MODE.
    assert!(session
        .handle_click_logical(card_rect.x + 8.0, card_rect.y + 8.0)
        .expect("PICKER_MODE click on ks-counter-card"));
    assert_eq!(session.inspector_state().unwrap().pinned_node, Some(card_id));
    assert!(!session.inspector_flags().contains(InspectorFlags::PICKER_MODE));
    let snap = session
        .inspector_snapshot_of(card_id)
        .expect("inspector snapshot for ks-counter-card");
    assert_eq!(snap.edges.padding, [20.0, 20.0, 20.0, 20.0]);

    let insp_px = session
        .pixel_buffer()
        .get_rgb(pad_x, pad_y)
        .expect("inspector overlay pixel in bounds");
    assert!(
        rgb_l1(base_px, insp_px) > 20,
        "Inspector padding overlay must visibly tint ks-counter-card ({base_px:?} -> {insp_px:?})"
    );

    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .expect("Escape unpin"));
    assert_eq!(session.inspector_state().unwrap().pinned_node, None);
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::F12), None, none)
        .expect("F12 disable inspector"));
    assert_eq!(session.inspector_flags(), InspectorFlags::NONE);

    // 2. Theme toggle inside Workbench (Auto/Dark -> Light -> Dark) renders distinct Skia root background pixels.
    let dark_bg = session.pixel_buffer().get_rgb(1240, 860).unwrap();
    click_test_id(&mut session, "ks-workbench-toggle");
    click_test_id(&mut session, "ks-theme-toggle");
    click_test_id(&mut session, "ks-workbench-toggle");
    let light_bg = session.pixel_buffer().get_rgb(1240, 860).unwrap();
    assert!(
        rgb_l1(dark_bg, light_bg) > 150,
        "Theme toggle Auto->Light must change rendered Skia background ({dark_bg:?} -> {light_bg:?})"
    );
    click_test_id(&mut session, "ks-workbench-toggle");
    click_test_id(&mut session, "ks-theme-toggle");
    click_test_id(&mut session, "ks-workbench-toggle");
    let pinned_dark_bg = session.pixel_buffer().get_rgb(1240, 860).unwrap();
    assert_eq!(
        pinned_dark_bg, dark_bg,
        "Theme toggle Light->Dark must restore dark background"
    );

    // 3. Forms section E2E: empty submit -> error -> Fill Sample -> Submit -> Reset.
    click_test_id(&mut session, "ks-nav-forms");
    assert!(session.store().find_by_test_id("ks-input-email-error").is_none());
    click_test_id(&mut session, "ks-form-submit");
    assert!(
        session.store().find_by_test_id("ks-input-email-error").is_some(),
        "empty form submit must reveal ks-input-email-error"
    );
    click_test_id(&mut session, "ks-form-fill-valid");
    assert!(
        session.store().find_by_test_id("ks-input-email-error").is_none(),
        "Fill Sample must clear ks-input-email-error"
    );
    click_test_id(&mut session, "ks-form-submit");
    let status_id = session
        .store()
        .find_by_test_id("ks-form-status")
        .expect("ks-form-status mounted after valid submit");
    assert_eq!(
        session
            .store()
            .try_row::<TextContent>(status_id)
            .map(|t| t.text()),
        Some("Form validated and submitted cleanly!")
    );
    click_test_id(&mut session, "ks-form-reset");
    assert!(session.store().find_by_test_id("ks-form-status").is_none());
}

#[test]
fn kitchen_sink_skia_mobile_and_dynamic_type_wheel_scroll_over_chrome_and_reset() {
    let app = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 2.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("initial mobile rasterize");

    let root_id = session
        .store()
        .find_by_test_id("kitchen-sink-root")
        .expect("kitchen-sink-root mounted");
    // Wheel-scroll directly over the top toolbar chrome (y = 24) on mobile (< 900px) must scroll
    // `kitchen-sink-root` instead of returning None.
    let scrolled = session
        .handle_scroll_logical(195.0, 24.0, 0.0, 320.0)
        .expect("wheel scroll over mobile chrome");
    assert!(scrolled, "wheel scroll over mobile toolbar chrome must scroll kitchen-sink-root");
    let root_y_before = session
        .backend()
        .layout_tree()
        .scene()
        .scroll_offset(root_id)
        .1;
    assert!(
        root_y_before > 100.0,
        "expected kitchen-sink-root scroll_y > 100 on mobile after wheel over chrome, got {root_y_before}"
    );

    // Switching section via mobile tab must reset `kitchen-sink-root` scroll offset back to 0.
    // Scroll back slightly or click mobile tab directly via ensure_visible_in_viewport.
    click_test_id(&mut session, "ks-mobile-tab-forms");
    let root_y_after = session
        .backend()
        .layout_tree()
        .scene()
        .scroll_offset(root_id)
        .1;
    assert_eq!(
        root_y_after, 0.0,
        "switching section on mobile must reset kitchen-sink-root scroll offset to 0"
    );

    // Switch to 200% Dynamic Type via Workbench, wheel-scroll over top chrome, then switch section -> resets to 0.
    click_test_id(&mut session, "ks-workbench-toggle");
    click_test_id(&mut session, "ks-text-scale-200");
    click_test_id(&mut session, "ks-workbench-toggle");
    let scrolled_200 = session
        .handle_scroll_logical(195.0, 24.0, 0.0, 360.0)
        .expect("wheel scroll over 200% chrome");
    assert!(scrolled_200, "wheel scroll over 200% Dynamic Type chrome must scroll kitchen-sink-root");
    assert!(
        session
            .backend()
            .layout_tree()
            .scene()
            .scroll_offset(root_id)
            .1
            > 100.0
    );
    click_test_id(&mut session, "ks-mobile-tab-layout");
    assert_eq!(
        session
            .backend()
            .layout_tree()
            .scene()
            .scroll_offset(root_id)
            .1,
        0.0,
        "switching section at 200% Dynamic Type must reset kitchen-sink-root scroll offset to 0"
    );
}

#[test]
fn kitchen_sink_skia_native_controls_live_interaction_and_qa_screenshots() {
    use crate::window::write_pixel_buffer_png;
    use nativeview_backend_skia::PixelBuffer;

    let app = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    // Tall 1280x2200 viewport at 1.0 scale so the entire 11-row NativeControlsCard fits in one crisp frame.
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 2200.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities();
    session.render_and_rasterize().expect("initial rasterize");
    let none = ModifiersState::empty();

    // Navigate to Forms section.
    click_test_id(&mut session, "ks-nav-forms");

    // Verify all 12 native control nodes (11 controls; progress has det + indet) have non-zero measured layout rects inside skia-shell.
    let native_tids = [
        "ks-native-button",
        "ks-native-switch",
        "ks-native-checkbox",
        "ks-native-slider",
        "ks-native-progress",
        "ks-native-progress-indeterminate",
        "ks-native-select",
        "ks-native-date-picker",
        "ks-native-segmented",
        "ks-native-color-picker",
        "ks-native-time-picker",
        "ks-native-stepper",
    ];
    for tid in native_tids {
        let (id, r) = ensure_visible_in_viewport(&mut session, tid);
        let _ = id;
        assert!(
            r.width > 0.0 && r.height > 0.0,
            "native control '{tid}' must have non-zero rect in skia-shell, got {r:?}"
        );
    }

    let save_card_png = |session: &mut DesktopSession<_>, filename: &str| {
        let Ok(qa_dir) = std::env::var("NV_KS_QA_DIR") else { return };
        if qa_dir.is_empty() { return; }
        let _ = ensure_visible_in_viewport(session, "ks-native-controls-card");
        session.render_and_rasterize().expect("rasterize for QA");
        let full_path = std::path::Path::new(&qa_dir).join(filename);
        write_pixel_buffer_png(session.pixel_buffer(), &full_path).expect("write full QA png");

        // Also crop tightly around ks-native-controls-card so visual QA sees every pixel clearly.
        let card_id = session.store().find_by_test_id("ks-native-controls-card").unwrap();
        let cr = session.backend().layout_tree().scene().visual_rect_of(session.store(), card_id).unwrap();
        let buf = session.pixel_buffer();
        let x0 = (cr.x.floor() as i32 - 8).max(0) as u32;
        let y0 = (cr.y.floor() as i32 - 8).max(0) as u32;
        let x1 = ((cr.x + cr.width).ceil() as u32 + 8).min(buf.width());
        let y1 = ((cr.y + cr.height).ceil() as u32 + 8).min(buf.height());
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
            let crop_path = std::path::Path::new(&qa_dir).join(format!("crop-{filename}"));
            write_pixel_buffer_png(&cropped, &crop_path).expect("write cropped QA png");
        }
    };

    // Capture initial Dark theme (Kitchen Sink starts in Dark/Auto-Dark), then toggle to Light!
    save_card_png(&mut session, "skia-native-controls-dark.png");
    click_test_id(&mut session, "ks-workbench-toggle");
    click_test_id(&mut session, "ks-theme-toggle");
    click_test_id(&mut session, "ks-workbench-toggle");
    save_card_png(&mut session, "skia-native-controls-light.png");

    let status = |s: &DesktopSession<_>| -> String {
        let id = s.store().find_by_test_id("ks-native-controls-status").unwrap();
        s.store().try_row::<TextContent>(id).unwrap().text().to_owned()
    };
    let init_color = nativeview_ui::Theme::LIGHT.status.accent.text;
    let init_hex = nativeview_ui::ColorHex::hex(init_color);
    let emerald_color = nativeview_ui::Theme::LIGHT.status.success.text;
    let emerald_hex = nativeview_ui::ColorHex::hex(emerald_color);
    assert_eq!(
        status(&session),
        format!("presses=0 switch=on checkbox=indeterminate slider=40 commits=0 progress=40% select=none date=2026-11-25 segment=day color={init_hex} color_commits=0 time=09:30 time_24h=0 stepper=3 stepper_commits=0")
    );

    // 1. Live click NativeButton
    click_test_id(&mut session, "ks-native-button");
    assert!(status(&session).contains("presses=1"), "button click: {}", status(&session));

    // 2. Live click NativeSwitch
    click_test_id(&mut session, "ks-native-switch");
    assert!(status(&session).contains("switch=off"), "switch click: {}", status(&session));

    // 3. Live click NativeCheckbox (indeterminate -> checked -> unchecked)
    click_test_id(&mut session, "ks-native-checkbox");
    assert!(status(&session).contains("checkbox=checked"), "checkbox click 1: {}", status(&session));
    click_test_id(&mut session, "ks-native-checkbox");
    assert!(status(&session).contains("checkbox=unchecked"), "checkbox click 2: {}", status(&session));

    // 4 & 5. Live pointer drag NativeSlider -> updates slider + commits + NativeProgress!
    let (_, sl_rect) = ensure_visible_in_viewport(&mut session, "ks-native-slider");
    let start_x = sl_rect.x + sl_rect.width * 0.4;
    let end_x = sl_rect.x + sl_rect.width * 0.8;
    let mid_y = sl_rect.y + sl_rect.height * 0.5;
    session.handle_pointer_down_logical(start_x, mid_y, 0, none).expect("slider down");
    session.handle_pointer_move_logical(end_x, mid_y).expect("slider drag");
    session.handle_pointer_up_logical_ex(end_x, mid_y, 0, none).expect("slider up");
    let st_after_slider = status(&session);
    assert!(
        st_after_slider.contains("slider=80 commits=1 progress=80%"),
        "slider pointer drag must update slider, commits, and progress: {st_after_slider}"
    );

    // 6. Live focus click + ArrowDown on NativeSelect -> selects first option ("macos")
    click_test_id(&mut session, "ks-native-select");
    session.handle_keyboard_input(&Key::Named(NamedKey::ArrowDown), None, none).expect("select ArrowDown");
    assert!(
        status(&session).contains("select=macos"),
        "NativeSelect focus click + ArrowDown must select macos: {}",
        status(&session)
    );
    // ArrowDown again -> "linux" (and ArrowDown again must skip disabled "legacy" to "windows"!)
    session.handle_keyboard_input(&Key::Named(NamedKey::ArrowDown), None, none).expect("select ArrowDown 2");
    assert!(status(&session).contains("select=linux"), "{}", status(&session));
    session.handle_keyboard_input(&Key::Named(NamedKey::ArrowDown), None, none).expect("select ArrowDown 3");
    assert!(
        status(&session).contains("select=windows"),
        "NativeSelect ArrowDown must skip disabled legacy option: {}",
        status(&session)
    );

    // 7. Live focus click + ArrowUp on NativeDatePicker -> advances 2026-11-25 -> 2026-11-26
    click_test_id(&mut session, "ks-native-date-picker");
    session.handle_keyboard_input(&Key::Named(NamedKey::ArrowUp), None, none).expect("date ArrowUp");
    assert!(
        status(&session).contains("date=2026-11-26"),
        "NativeDatePicker focus click + ArrowUp must advance date: {}",
        status(&session)
    );

    // 8. Live pointer click + disabled rejection + ArrowRight wrap on NativeSegmentedControl
    let (_, seg_rect) = ensure_visible_in_viewport(&mut session, "ks-native-segmented");
    let seg_y = seg_rect.y + seg_rect.height * 0.5;
    session
        .handle_click_logical(seg_rect.x + seg_rect.width * 0.375, seg_y)
        .expect("segmented click Week");
    assert!(
        status(&session).contains("segment=week "),
        "clicking 2nd segment must select week: {}",
        status(&session)
    );
    // Clicking disabled 4th segment ("Year (disabled)") must be rejected.
    session
        .handle_click_logical(seg_rect.x + seg_rect.width * 0.875, seg_y)
        .expect("segmented click disabled Year");
    assert!(
        status(&session).contains("segment=week "),
        "clicking disabled 4th segment must keep week: {}",
        status(&session)
    );
    // ArrowRight -> month, ArrowRight again -> skips disabled Year and wraps to day.
    session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowRight), None, none)
        .expect("segmented ArrowRight 1");
    assert!(
        status(&session).contains("segment=month "),
        "ArrowRight from week must select month: {}",
        status(&session)
    );
    session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowRight), None, none)
        .expect("segmented ArrowRight 2");
    assert!(
        status(&session).contains("segment=day "),
        "ArrowRight from month must skip disabled Year and wrap to day: {}",
        status(&session)
    );
    // Reverse sync: click styled Month segment -> updates NativeSegmentedControl row & status.
    click_test_id(&mut session, "ks-styled-segmented-month");
    assert!(
        status(&session).contains("segment=month "),
        "clicking styled Month segment must sync NativeSegmentedControl: {}",
        status(&session)
    );
    let seg_id = session.store().find_by_test_id("ks-native-segmented").unwrap();
    assert_eq!(
        session
            .store()
            .try_row::<nativeview_segmented_control::SegmentedControl>(seg_id)
            .unwrap()
            .selected_index(),
        2,
        "reverse sync must update NativeSegmentedControl store row selected_index to 2"
    );

    // 9. Live pointer click + ArrowRight hue nudge + styled preset swatch on NativeColorPicker
    click_test_id(&mut session, "ks-native-color-picker");
    let st_after_cp_click = status(&session);
    assert!(
        !st_after_cp_click.contains(&format!("color={init_hex}"))
            && st_after_cp_click.contains("color_commits=1"),
        "clicking NativeColorPicker must nudge hue & commit: {st_after_cp_click}"
    );
    session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowRight), None, none)
        .expect("color picker ArrowRight");
    let st_after_cp_key = status(&session);
    assert!(
        st_after_cp_key != st_after_cp_click && st_after_cp_key.contains("color_commits=2"),
        "ArrowRight on NativeColorPicker must nudge hue & increment commits: {st_after_cp_key}"
    );
    // Reverse sync: click styled Emerald preset swatch -> sets Theme::LIGHT.status.success.text on NativeColorPicker row & status.
    click_test_id(&mut session, "ks-styled-color-preset-emerald");
    assert!(
        status(&session).contains(&format!("color={emerald_hex} ")),
        "clicking styled Emerald swatch must sync NativeColorPicker: {}",
        status(&session)
    );
    let cp_id = session.store().find_by_test_id("ks-native-color-picker").unwrap();
    assert_eq!(
        session
            .store()
            .try_row::<nativeview_color_picker::ColorPicker>(cp_id)
            .unwrap()
            .value(),
        nativeview_store::Rgba::new(emerald_color.r, emerald_color.g, emerald_color.b, emerald_color.a),
        "reverse sync must update NativeColorPicker store row value to {emerald_hex}"
    );

    // 10. Live focus click + ArrowUp / PageUp + styled preset & 24h toggle on NativeTimePicker
    click_test_id(&mut session, "ks-native-time-picker");
    session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowUp), None, none)
        .expect("time picker ArrowUp");
    assert!(
        status(&session).contains("time=09:31 "),
        "NativeTimePicker ArrowUp must step 09:30 -> 09:31: {}",
        status(&session)
    );
    session
        .handle_keyboard_input(&Key::Named(NamedKey::PageUp), None, none)
        .expect("time picker PageUp");
    assert!(
        status(&session).contains("time=09:41 "),
        "NativeTimePicker PageUp must step 09:31 -> 09:41: {}",
        status(&session)
    );
    click_test_id(&mut session, "ks-styled-time-preset-1445");
    assert!(
        status(&session).contains("time=14:45 time_24h=0"),
        "styled 14:45 preset must sync NativeTimePicker: {}",
        status(&session)
    );
    click_test_id(&mut session, "ks-styled-time-24h-toggle");
    assert!(
        status(&session).contains("time=14:45 time_24h=1"),
        "24h toggle must update NativeTimePicker row & status: {}",
        status(&session)
    );
    let tp_id = session.store().find_by_test_id("ks-native-time-picker").unwrap();
    let tp_row = session
        .store()
        .try_row::<nativeview_time_picker::TimePicker>(tp_id)
        .unwrap();
    assert_eq!(tp_row.value(), nativeview_time_picker::pack_time(14, 45, 0).unwrap());
    assert!(tp_row.use_24h());

    // 11. Live pointer click (+/- halves) + keyboard stepping + boundary clamp + wraps on NativeStepper
    let (_, st_rect) = ensure_visible_in_viewport(&mut session, "ks-native-stepper");
    let st_y = st_rect.y + st_rect.height * 0.5;
    session
        .handle_click_logical(st_rect.x + st_rect.width * 0.75, st_y)
        .expect("stepper click +");
    assert!(
        status(&session).contains("stepper=4 stepper_commits=1"),
        "clicking right half (+) of NativeStepper must increment 3 -> 4: {}",
        status(&session)
    );
    session
        .handle_click_logical(st_rect.x + st_rect.width * 0.25, st_y)
        .expect("stepper click -");
    assert!(
        status(&session).contains("stepper=3 stepper_commits=2"),
        "clicking left half (-) of NativeStepper must decrement 4 -> 3: {}",
        status(&session)
    );
    session
        .handle_keyboard_input(&Key::Named(NamedKey::End), None, none)
        .expect("stepper End");
    assert!(
        status(&session).contains("stepper=10 "),
        "End key on NativeStepper must jump to max=10: {}",
        status(&session)
    );
    // Clamped at 10 when wraps=false.
    session
        .handle_click_logical(st_rect.x + st_rect.width * 0.75, st_y)
        .expect("stepper click + at max");
    assert!(
        status(&session).contains("stepper=10 "),
        "NativeStepper must clamp at max=10 when wraps=false: {}",
        status(&session)
    );
    // Toggle wraps=true and click + to wrap 10 -> 0.
    click_test_id(&mut session, "ks-styled-stepper-wraps-toggle");
    let (_, st_rect) = ensure_visible_in_viewport(&mut session, "ks-native-stepper");
    session
        .handle_click_logical(st_rect.x + st_rect.width * 0.75, st_rect.y + st_rect.height * 0.5)
        .expect("stepper wrap +");
    assert!(
        status(&session).contains("stepper=0 "),
        "NativeStepper with wraps=true must wrap 10 -> 0: {}",
        status(&session)
    );

    // Save interacted state PNG in light & dark mode too!
    save_card_png(&mut session, "skia-native-controls-interacted-light.png");
    click_test_id(&mut session, "ks-workbench-toggle");
    click_test_id(&mut session, "ks-theme-toggle");
    click_test_id(&mut session, "ks-workbench-toggle");
    save_card_png(&mut session, "skia-native-controls-interacted-dark.png");
}
