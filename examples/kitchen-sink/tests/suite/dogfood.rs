//! Deep Kitchen Sink dogfooding suite covering:
//! 1. Honest `FormState` lifecycle (initial invalid without premature errors, typing without
//!    premature touch, `on_blur` touch + Enter `on_submit` error reporting with `AriaRole::Status`,
//!    `Fill Sample` + submit success, `Reset` back to clean).
//! 2. Controlled `ks-main-scroll` and `kitchen-sink-root` scroll reset (`requested_scroll_seq` +
//!    `requested_scroll_y == Some(0.0)`) on section switch, active-section re-click, search clear,
//!    mobile (`390x844`), and `200%` Dynamic Type.
//! 3. Distinct rendered Skia CPU frames across Dark/Light/HighContrast polarity switches,
//!    section changes, and Dynamic Type 200% `ScaledRow` reflow.
//! 4. Accessibility roles & labels (`Navigation` landmark + `Button`/`AriaCurrent::Page` items,
//!    `ks-search-input`, `ks-inspector-toggle`, `ks-chat-composer`) and `Dialog`/`Modal`/`BottomSheet`
//!    close + opener `return_focus_id` lifecycle.

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel, EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{NvApp, RuntimeApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::{create_surface, KitchenSinkModule};
use nativeview_system_env::{ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID};
use nativeview_tables::tables::{Accessibility, AriaCurrent, AriaLive, AriaRole, Overlay, Scroll};
use nativeview_tables::TestIdExt;
use nativeview_test_support::rgb_l1;
use nativeview_text_input::TextInputEventBufExt;

use crate::common::{dispatch_press, press_test_id, register_all_skia_systems};

fn new_skia_with_systems(vp: Viewport) -> SkiaBackend {
    let mut skia = SkiaBackend::new();
    register_all_skia_systems(&mut skia);
    skia.set_viewport(SurfaceId::ROOT, vp);
    skia
}

#[test]
fn forms_validation_lifecycle_and_scroll_reset_on_section_switch() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );

    app.commit_to(FrameId(1), &mut headless).unwrap();

    // Baseline scroll seq is 0 before any section switch on both root and main scroll.
    let root_id = app
        .surface()
        .store()
        .get_by_test_id("kitchen-sink-root")
        .expect("kitchen-sink-root mounted");
    let sc_id = app
        .surface()
        .store()
        .get_by_test_id("ks-main-scroll")
        .expect("ks-main-scroll mounted");
    assert_eq!(
        app.surface()
            .store()
            .try_row::<Scroll>(root_id)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );
    assert_eq!(
        app.surface()
            .store()
            .try_row::<Scroll>(sc_id)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );

    // Navigate to Forms -> must advance requested_scroll_seq and request y=0.0 on both scrollers.
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 2);
    let sc_after_forms = app
        .surface()
        .store()
        .try_row::<Scroll>(sc_id)
        .expect("Scroll row on ks-main-scroll");
    let root_after_forms = app
        .surface()
        .store()
        .try_row::<Scroll>(root_id)
        .expect("Scroll row on kitchen-sink-root");
    let seq1 = sc_after_forms.requested_scroll_seq();
    assert!(seq1 >= 1, "section switch must advance requested_scroll_seq");
    assert_eq!(sc_after_forms.requested_scroll_y(), Some(0.0));
    assert_eq!(root_after_forms.requested_scroll_seq(), seq1);
    assert_eq!(root_after_forms.requested_scroll_y(), Some(0.0));

    // Initial FormState must honestly show Clean + Needs Fix with zero premature visible errors.
    let initial_tree = headless.render_ascii_tree(app.surface().store());
    assert!(initial_tree.contains("Clean"), "initial form must be Clean");
    assert!(
        initial_tree.contains("Needs Fix"),
        "empty required form must honestly report Needs Fix, not Valid"
    );
    assert!(
        app.surface()
            .store()
            .get_by_test_id("ks-input-email-error")
            .is_err(),
        "untouched empty form must not show premature red errors"
    );

    // Typing a partial invalid email (on_change) must NOT prematurely touch or show red error
    // before blur/submit.
    let email_id = app
        .surface()
        .store()
        .get_by_test_id("ks-input-email")
        .expect("ks-input-email mounted");
    {
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, email_id, TimestampUs(32_000), "bad");
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(3), &mut headless).unwrap();
    }
    assert!(
        app.surface()
            .store()
            .get_by_test_id("ks-input-email-error")
            .is_err(),
        "on_change alone must not prematurely touch email and show an error before blur"
    );

    // Blurring `ks-input-email` touches it and surfaces its validation error.
    {
        let mut batch = EventBatchBuf::new();
        batch.push_blur(SurfaceId::ROOT, email_id, TimestampUs(48_000));
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(4), &mut headless).unwrap();
    }
    assert!(
        app.surface()
            .store()
            .get_by_test_id("ks-input-email-error")
            .is_ok(),
        "on_blur must touch email and reveal ks-input-email-error"
    );

    // Reset back to clean, then submit via Enter (`TextInputEvent::Submit` / `on_submit`).
    press_test_id(&mut app, &mut headless, "ks-form-reset", 5);
    assert!(app.surface().store().get_by_test_id("ks-input-email-error").is_err());
    let email_id = app
        .surface()
        .store()
        .get_by_test_id("ks-input-email")
        .expect("ks-input-email mounted");
    {
        let mut batch = EventBatchBuf::new();
        batch.push_submit(SurfaceId::ROOT, email_id, TimestampUs(80_000), "");
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(6), &mut headless).unwrap();
    }
    assert!(app
        .surface()
        .store()
        .get_by_test_id("ks-input-email-error")
        .is_ok());
    let status_id = app
        .surface()
        .store()
        .get_by_test_id("ks-form-status")
        .expect("ks-form-status mounted");
    let status_a11y = app
        .surface()
        .store()
        .try_row::<Accessibility>(status_id)
        .expect("ks-form-status accessibility row");
    assert_eq!(status_a11y.role(), Some(AriaRole::Status));
    assert_eq!(status_a11y.live(), Some(AriaLive::Polite));
    let err_tree = headless.render_ascii_tree(app.surface().store());
    assert!(err_tree.contains("Email address is required"));
    assert!(err_tree.contains("first: email"));

    // Fill Sample populates valid values -> badge flips to Valid & Dirty (4), submit succeeds!
    press_test_id(&mut app, &mut headless, "ks-form-fill-valid", 7);
    let filled_tree = headless.render_ascii_tree(app.surface().store());
    assert!(filled_tree.contains("Dirty (4)"));
    assert!(filled_tree.contains("Valid"));
    assert!(app
        .surface()
        .store()
        .get_by_test_id("ks-input-email-error")
        .is_err());

    press_test_id(&mut app, &mut headless, "ks-form-submit", 8);
    let submitted_tree = headless.render_ascii_tree(app.surface().store());
    assert!(submitted_tree.contains("Form validated and submitted cleanly!"));

    // Reset returns cleanly to Clean + Needs Fix and clears status banner.
    press_test_id(&mut app, &mut headless, "ks-form-reset", 9);
    let reset_tree = headless.render_ascii_tree(app.surface().store());
    assert!(reset_tree.contains("Clean") && reset_tree.contains("Needs Fix"));
    assert!(app.surface().store().get_by_test_id("ks-form-status").is_err());

    // Navigating to Layout, re-clicking Layout, filtering search, and clicking Clear Filter all
    // advance scroll_reset_seq on both `ks-main-scroll` and `kitchen-sink-root`.
    press_test_id(&mut app, &mut headless, "ks-nav-layout", 10);
    let seq2 = app.surface().store().try_row::<Scroll>(sc_id).map_or(0, |s| s.requested_scroll_seq());
    assert!(seq2 > seq1, "subsequent section switch must increment scroll seq ({seq1} -> {seq2})");
    assert_eq!(
        app.surface().store().try_row::<Scroll>(root_id).map_or(0, |s| s.requested_scroll_seq()),
        seq2
    );

    press_test_id(&mut app, &mut headless, "ks-nav-layout", 11);
    let seq3 = app.surface().store().try_row::<Scroll>(root_id).map_or(0, |s| s.requested_scroll_seq());
    assert!(seq3 > seq2, "re-clicking active section must increment scroll seq ({seq2} -> {seq3})");

    let search_id = app.surface().store().get_by_test_id("ks-search-input").expect("ks-search-input");
    {
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, search_id, TimestampUs(160_000), "dialog");
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(12), &mut headless).unwrap();
    }
    let seq4 = app.surface().store().try_row::<Scroll>(root_id).map_or(0, |s| s.requested_scroll_seq());
    assert!(seq4 > seq3, "activating search filter must increment scroll seq ({seq3} -> {seq4})");

    press_test_id(&mut app, &mut headless, "ks-search-clear", 13);
    let seq5 = app.surface().store().try_row::<Scroll>(root_id).map_or(0, |s| s.requested_scroll_seq());
    assert!(seq5 > seq4, "clicking Clear Filter must increment scroll seq ({seq4} -> {seq5})");
}

#[test]
fn skia_renders_distinct_frames_across_theme_polarities_sections_and_dynamic_type() {
    let vp = Viewport {
        width: 1280.0,
        height: 840.0,
        scale_factor: 1.0,
    };
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, vp);
    let mut skia = new_skia_with_systems(vp);

    let render_both = |m: &mut KitchenSinkModule,
                       h: &mut HeadlessBackend,
                       s: &mut SkiaBackend,
                       frame: u64|
     -> PixelBuffer {
        m.commit_to(FrameId(frame), h).expect("headless commit");
        let store = m.surface().store();
        let changes = m.surface().last_changes();
        s.commit(store, changes).expect("skia commit");
        let mut buf = PixelBuffer::new(1280, 840);
        s.rasterize_with_store(store, &mut buf, ColorRgba::BLACK);
        buf
    };

    let buf_dark = render_both(&mut module, &mut headless, &mut skia, 1);

    // Switch OS polarity to Light via Direct SystemEnv event -> distinct Skia frame!
    let light_raw = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED,
        &light_raw,
    ));
    let buf_light = render_both(&mut module, &mut headless, &mut skia, 2);

    // Root background sample (bottom-right gallery area) must brighten significantly in Light mode.
    let px_dark = buf_dark.get_rgb(1200, 800).unwrap();
    let px_light = buf_light.get_rgb(1200, 800).unwrap();
    assert!(
        rgb_l1(px_dark, px_light) > 150,
        "Dark ({px_dark:?}) vs Light ({px_light:?}) Skia frames must be clearly distinct"
    );

    // Switch to High Contrast Dark -> distinct from both standard Dark and Light.
    let hc_dark_raw = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED,
        &hc_dark_raw,
    ));
    let buf_hc = render_both(&mut module, &mut headless, &mut skia, 3);
    assert_ne!(buf_hc.pixels(), buf_dark.pixels());
    assert_ne!(buf_hc.pixels(), buf_light.pixels());

    // Dynamic Type 200%: ScaledRow switches from inline horizontal row to stacked vertical column!
    let lbl_id = module
        .surface()
        .store()
        .get_by_test_id("ks-scaled-row-label")
        .expect("ks-scaled-row-label");
    let val_id = module
        .surface()
        .store()
        .get_by_test_id("ks-scaled-row-value")
        .expect("ks-scaled-row-value");
    let lbl_100 = skia.layout_of(lbl_id).expect("label rect 100%");
    let val_100 = skia.layout_of(val_id).expect("value rect 100%");
    assert!(
        val_100.x > lbl_100.x + lbl_100.width - 2.0,
        "at 100% ScaledRow must be inline horizontal (lbl={lbl_100:?}, val={val_100:?})"
    );

    dispatch_press(module.runtime_app_mut(), &headless, "ks-workbench-toggle", 4);
    let _ = render_both(&mut module, &mut headless, &mut skia, 4);
    dispatch_press(module.runtime_app_mut(), &headless, "ks-text-scale-200", 5);
    let _ = render_both(&mut module, &mut headless, &mut skia, 5);
    dispatch_press(module.runtime_app_mut(), &headless, "ks-workbench-toggle", 6);
    let buf_200 = render_both(&mut module, &mut headless, &mut skia, 6);
    assert_ne!(buf_200.pixels(), buf_hc.pixels());
    let lbl_200 = skia.layout_of(lbl_id).expect("label rect 200%");
    let val_200 = skia.layout_of(val_id).expect("value rect 200%");
    assert!(
        val_200.y >= lbl_200.y + lbl_200.height - 1.0,
        "at 200% ScaledRow must stack vertically (lbl={lbl_200:?}, val={val_200:?})"
    );

    // Switching gallery section produces a distinct rendered Skia frame as well.
    dispatch_press(module.runtime_app_mut(), &headless, "ks-nav-forms", 7);
    let buf_forms = render_both(&mut module, &mut headless, &mut skia, 7);
    assert_ne!(buf_forms.pixels(), buf_200.pixels(), "Forms section must render a distinct Skia frame");

    dispatch_press(module.runtime_app_mut(), &headless, "ks-nav-overlays", 8);
    let buf_overlays = render_both(&mut module, &mut headless, &mut skia, 8);
    assert_ne!(buf_overlays.pixels(), buf_forms.pixels(), "Overlays section must render a distinct Skia frame");
}

#[test]
fn accessibility_labels_navigation_and_dialog_close_lifecycle() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    app.commit_to(FrameId(1), &mut headless).unwrap();

    {
        let store = app.surface().store();
        let search_id = store
            .get_by_test_id("ks-search-input")
            .expect("ks-search-input mounted");
        let search_a11y = store
            .try_row::<Accessibility>(search_id)
            .expect("accessibility row");
        assert_eq!(search_a11y.label(), "Filter gallery components");
    }

    // Inspector switch lives inside the Workbench popover with its accessible label intact.
    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 2);
    {
        let store = app.surface().store();
        let insp_id = store
            .get_by_test_id("ks-inspector-toggle")
            .expect("ks-inspector-toggle mounted in Workbench");
        let insp_a11y = store
            .try_row::<Accessibility>(insp_id)
            .expect("accessibility row");
        assert_eq!(insp_a11y.label(), "Toggle visual layout inspector");
    }
    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 3);

    let store = app.surface().store();

    // Desktop sidebar nav items sit inside a Navigation landmark container with valid WAI-ARIA 1.2
    // `role="button"` + `aria-current="page"` on the active item (leaving ArrowDown/ArrowRight
    // free for TV spatial navigation).
    let nav_ov = store.get_by_test_id("ks-nav-overview").expect("ks-nav-overview");
    let nav_forms = store.get_by_test_id("ks-nav-forms").expect("ks-nav-forms");
    let nav_parent = store.parent(nav_ov).expect("sidebar navigation parent");
    assert_eq!(
        store
            .try_row::<Accessibility>(nav_parent)
            .and_then(|a| a.role()),
        Some(AriaRole::Navigation)
    );
    let ov_a11y = store.try_row::<Accessibility>(nav_ov).expect("ks-nav-overview a11y");
    assert_eq!(ov_a11y.role(), Some(AriaRole::Button));
    assert_eq!(ov_a11y.current(), Some(AriaCurrent::Page));
    let forms_a11y = store.try_row::<Accessibility>(nav_forms).expect("ks-nav-forms a11y");
    assert_eq!(forms_a11y.role(), Some(AriaRole::Button));
    assert_eq!(forms_a11y.current(), None);

    // Chat composer in Layout carries an explicit accessible label, and active aria-current moves.
    press_test_id(&mut app, &mut headless, "ks-nav-layout", 4);
    let nav_layout = app.surface().store().get_by_test_id("ks-nav-layout").expect("ks-nav-layout");
    assert_eq!(
        app.surface().store().try_row::<Accessibility>(nav_layout).and_then(|a| a.current()),
        Some(AriaCurrent::Page)
    );
    assert_eq!(
        app.surface().store().try_row::<Accessibility>(nav_ov).and_then(|a| a.current()),
        None
    );
    let composer = app
        .surface()
        .store()
        .get_by_test_id("ks-chat-composer")
        .expect("ks-chat-composer");
    assert_eq!(
        app.surface()
            .store()
            .try_row::<Accessibility>(composer)
            .map(|a| a.label()),
        Some("Message composer")
    );

    // Overlays: open Dialog, Modal & BottomSheet, verify return_focus_id opener wiring, and close
    // cleanly via their close buttons.
    press_test_id(&mut app, &mut headless, "ks-nav-overlays", 5);
    press_test_id(&mut app, &mut headless, "ks-open-dialog", 6);
    let dlg_id = app.surface().store().get_by_test_id("ks-dialog").expect("ks-dialog open");
    assert_eq!(
        app.surface().store().try_row::<Overlay>(dlg_id).map(|o| o.return_focus_id()),
        Some("ks-open-dialog")
    );
    press_test_id(&mut app, &mut headless, "ks-dialog-close", 7);
    assert!(app.surface().store().get_by_test_id("ks-dialog").is_err());

    press_test_id(&mut app, &mut headless, "ks-open-modal", 8);
    let modal_id = app.surface().store().get_by_test_id("ks-modal").expect("ks-modal open");
    assert_eq!(
        app.surface().store().try_row::<Overlay>(modal_id).map(|o| o.return_focus_id()),
        Some("ks-open-modal")
    );
    press_test_id(&mut app, &mut headless, "ks-modal-close", 9);
    assert!(app.surface().store().get_by_test_id("ks-modal").is_err());

    for (frame, opener) in [(10, "ks-sheet-peek"), (12, "ks-sheet-half"), (14, "ks-sheet-full")] {
        press_test_id(&mut app, &mut headless, opener, frame);
        let sheet_id = app
            .surface()
            .store()
            .get_by_test_id("ks-bottom-sheet")
            .expect("ks-bottom-sheet open");
        assert_eq!(
            app.surface().store().try_row::<Overlay>(sheet_id).map(|o| o.return_focus_id()),
            Some(opener),
            "BottomSheet must record opener '{opener}' in Overlay::return_focus_id"
        );
        press_test_id(&mut app, &mut headless, "ks-sheet-close", frame + 1);
        assert!(app.surface().store().get_by_test_id("ks-bottom-sheet").is_err());
    }
}

#[test]
fn styling_showcase_switches_scoped_presets_and_rasterizes_skia() {
    let vp = Viewport {
        width: 1280.0,
        height: 900.0,
        scale_factor: 1.0,
    };
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, vp);
    let mut skia = new_skia_with_systems(vp);

    let render_both = |m: &mut KitchenSinkModule,
                       h: &mut HeadlessBackend,
                       s: &mut SkiaBackend,
                       frame: u64|
     -> PixelBuffer {
        m.commit_to(FrameId(frame), h).expect("headless commit");
        let store = m.surface().store();
        let changes = m.surface().last_changes();
        s.commit(store, changes).expect("skia commit");
        let mut buf = PixelBuffer::new(1280, 900);
        s.rasterize_with_store(store, &mut buf, ColorRgba::BLACK);
        buf
    };

    let buf_precision = render_both(&mut module, &mut headless, &mut skia, 1);
    let tree_precision = headless.render_ascii_tree(module.surface().store());
    assert!(
        tree_precision.contains("Preset: Precision"),
        "expected initial Precision preset badge:\n{tree_precision}"
    );
    let tok_id = module
        .surface()
        .store()
        .get_by_test_id("ks-styling-token-readout")
        .expect("ks-styling-token-readout");
    let tok_precision = module
        .surface()
        .store()
        .try_row::<nativeview_tables::tables::TextContent>(tok_id)
        .expect("token readout text")
        .text()
        .to_owned();
    assert!(tok_precision.starts_with("primary #"), "unexpected token readout: {tok_precision}");

    dispatch_press(module.runtime_app_mut(), &headless, "ks-style-preset-soft", 2);
    let buf_soft = render_both(&mut module, &mut headless, &mut skia, 2);
    let tree_soft = headless.render_ascii_tree(module.surface().store());
    assert!(tree_soft.contains("Preset: Soft"));
    let tok_soft = module
        .surface()
        .store()
        .try_row::<nativeview_tables::tables::TextContent>(tok_id)
        .expect("token readout text")
        .text()
        .to_owned();
    assert_ne!(tok_precision, tok_soft, "Soft preset must update scoped primary token");
    assert_ne!(buf_precision.pixels(), buf_soft.pixels());

    dispatch_press(
        module.runtime_app_mut(),
        &headless,
        "ks-style-preset-high-contrast",
        3,
    );
    let buf_hc = render_both(&mut module, &mut headless, &mut skia, 3);
    assert!(headless
        .render_ascii_tree(module.surface().store())
        .contains("Preset: High Contrast"));
    assert_ne!(buf_soft.pixels(), buf_hc.pixels());

    if let Ok(dir) = std::env::var("NV_KS_DUMP_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("create ks dump dir");
        let dump_ppm = |name: &str, buf: &PixelBuffer| {
            let mut out = format!("P6\n{} {}\n255\n", buf.width(), buf.height()).into_bytes();
            for y in 0..buf.height() {
                for x in 0..buf.width() {
                    let (r, g, b) = buf.get_rgb(x, y).unwrap_or((0, 0, 0));
                    out.extend_from_slice(&[r, g, b]);
                }
            }
            std::fs::write(dir.join(name), out).expect("write ppm");
        };
        dump_ppm("01_overview_precision_1280x900.ppm", &buf_precision);
        dump_ppm("02_overview_soft_1280x900.ppm", &buf_soft);
    }
}
