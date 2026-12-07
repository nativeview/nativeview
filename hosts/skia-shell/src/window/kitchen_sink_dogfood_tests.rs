//! Additional Skia `DesktopSession` dogfooding E2E on the real `KitchenSinkApp`:
//! - Live Visual Layout Inspector (`F12` toggle, pinning `ks-counter-card`, real RGBA overlay
//!   pixel diff in `PixelBuffer`, `Escape` unpin, `F12` off).
//! - Forms validation -> `Fill Sample` -> `Submit Form` -> `Reset` end-to-end via pointer clicks.
//! - Live Theme polarity toggle (`Auto` -> `Light` -> `Dark`) producing distinct Skia frames.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::Viewport;
use nativeview_inspector_skia::InspectorFlags;
use nativeview_tables::TestIdExt;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::kitchen_sink_e2e_tests::{click_test_id, ensure_visible_in_viewport};
use super::{DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge};

fn rgb_l1(a: (u8, u8, u8), b: (u8, u8, u8)) -> i32 {
    (a.0 as i32 - b.0 as i32).abs()
        + (a.1 as i32 - b.1 as i32).abs()
        + (a.2 as i32 - b.2 as i32).abs()
}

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
    assert_eq!(snap.edges.padding, [16.0, 16.0, 16.0, 16.0]);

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

    // 2. Theme toggle (Auto/Dark -> Light -> Dark) renders distinct Skia root background pixels.
    let dark_bg = session.pixel_buffer().get_rgb(1240, 860).unwrap();
    click_test_id(&mut session, "ks-theme-toggle");
    let light_bg = session.pixel_buffer().get_rgb(1240, 860).unwrap();
    assert!(
        rgb_l1(dark_bg, light_bg) > 150,
        "Theme toggle Auto->Light must change rendered Skia background ({dark_bg:?} -> {light_bg:?})"
    );
    click_test_id(&mut session, "ks-theme-toggle");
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
    assert!(session.store().find_by_test_id("ks-form-status").is_some());
    click_test_id(&mut session, "ks-form-reset");
    assert!(session.store().find_by_test_id("ks-form-status").is_none());
}
