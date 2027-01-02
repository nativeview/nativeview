//! Deep Kitchen Sink dogfooding suite covering:
//! 1. Honest `FormState` lifecycle (initial invalid without premature errors, typing without
//!    premature touch, `on_blur` touch + Enter `on_submit` error reporting with `AriaRole::Status`,
//!    `Fill Sample` + submit success, `Reset` back to clean).
//! 2. Controlled `ks-main-scroll` scroll reset (`requested_scroll_seq` +
//!    `requested_scroll_y == Some(0.0)`) with non-scrolling `kitchen-sink-root` so pinned topbar
//!    and mobile section nav never scroll into the iOS status bar / Dynamic Island.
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

use crate::common::{dispatch_press, press_test_id, register_all_skia_systems, text_of};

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

    // `kitchen-sink-root` stays strictly non-scrolling so topbar & mobile nav stay pinned clear
    // of OS safe areas; `ks-main-scroll` is the single canonical vertical scroller.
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
    assert!(
        app.surface().store().try_row::<Scroll>(root_id).is_none(),
        "kitchen-sink-root must not be a Scroll container"
    );
    assert_eq!(
        app.surface()
            .store()
            .try_row::<Scroll>(sc_id)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );

    // Navigate to Forms -> must advance requested_scroll_seq and request y=0.0 on ks-main-scroll.
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 2);
    let sc_after_forms = app
        .surface()
        .store()
        .try_row::<Scroll>(sc_id)
        .expect("Scroll row on ks-main-scroll");
    let seq1 = sc_after_forms.requested_scroll_seq();
    assert!(seq1 >= 1, "section switch must advance requested_scroll_seq");
    assert_eq!(sc_after_forms.requested_scroll_y(), Some(0.0));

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
    // advance scroll_reset_seq on `ks-main-scroll`.
    press_test_id(&mut app, &mut headless, "ks-nav-layout", 10);
    let seq2 = app.surface().store().try_row::<Scroll>(sc_id).map_or(0, |s| s.requested_scroll_seq());
    assert!(seq2 > seq1, "subsequent section switch must increment scroll seq ({seq1} -> {seq2})");

    press_test_id(&mut app, &mut headless, "ks-nav-layout", 11);
    let seq3 = app.surface().store().try_row::<Scroll>(sc_id).map_or(0, |s| s.requested_scroll_seq());
    assert!(seq3 > seq2, "re-clicking active section must increment scroll seq ({seq2} -> {seq3})");

    let search_id = app.surface().store().get_by_test_id("ks-search-input").expect("ks-search-input");
    {
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, search_id, TimestampUs(160_000), "dialog");
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(12), &mut headless).unwrap();
    }
    let seq4 = app.surface().store().try_row::<Scroll>(sc_id).map_or(0, |s| s.requested_scroll_seq());
    assert!(seq4 > seq3, "activating search filter must increment scroll seq ({seq3} -> {seq4})");

    press_test_id(&mut app, &mut headless, "ks-search-clear", 13);
    let seq5 = app.surface().store().try_row::<Scroll>(sc_id).map_or(0, |s| s.requested_scroll_seq());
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
        tree_precision.contains("Skin: Precision"),
        "expected initial Precision skin badge:\n{tree_precision}"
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
    assert!(tree_soft.contains("Skin: Soft"));
    let tok_soft = module
        .surface()
        .store()
        .try_row::<nativeview_tables::tables::TextContent>(tok_id)
        .expect("token readout text")
        .text()
        .to_owned();
    assert_ne!(tok_precision, tok_soft, "Soft skin must update scoped primary token");
    assert_ne!(buf_precision.pixels(), buf_soft.pixels());

    dispatch_press(
        module.runtime_app_mut(),
        &headless,
        "ks-style-preset-editorial",
        3,
    );
    let buf_editorial = render_both(&mut module, &mut headless, &mut skia, 3);
    assert!(headless
        .render_ascii_tree(module.surface().store())
        .contains("Skin: Editorial"));
    assert_ne!(buf_soft.pixels(), buf_editorial.pixels());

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

#[test]
fn style_v2_showcase_skia_layout_subgrid_parity_and_interactive_states() {
    use nativeview_abi::{InteractionEvent, NvMapEntry, NvPropsRef, NvValue};

    let render_skia = |m: &mut KitchenSinkModule,
                       s: &mut SkiaBackend,
                       frame: u64,
                       w: u32,
                       h: u32,
                       clear: ColorRgba|
     -> PixelBuffer {
        m.commit_to(FrameId(frame), s).expect("skia commit");
        let store = m.surface().store();
        let mut buf = PixelBuffer::new(w, h);
        s.rasterize_with_store(store, &mut buf, clear);
        buf
    };

    let press_on_skia = |m: &mut KitchenSinkModule, s: &mut SkiaBackend, tid: &str, frame: u64| {
        let id = m
            .surface()
            .store()
            .get_by_test_id(tid)
            .unwrap_or_else(|e| panic!("missing test_id `{tid}`: {e:?}"));
        let rect = s
            .layout_of(id)
            .unwrap_or_else(|| panic!("missing layout rect for `{tid}`"));
        let cx = rect.x + rect.width * 0.5;
        let cy = rect.y + rect.height * 0.5;
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, id, TimestampUs(frame * 16_000), cx, cy);
        let handled = m.runtime_app_mut().dispatch_events(batch.as_validated());
        assert!(handled, "expected press on `{tid}` to be handled");
        m.commit_to(FrameId(frame), s).expect("skia commit after press");
    };

    let hover_on_skia = |m: &mut KitchenSinkModule, s: &mut SkiaBackend, tid: &str, frame: u64| {
        let id = m
            .surface()
            .store()
            .get_by_test_id(tid)
            .unwrap_or_else(|e| panic!("missing test_id `{tid}`: {e:?}"));
        let rect = s
            .layout_of(id)
            .unwrap_or_else(|| panic!("missing layout rect for `{tid}`"));
        let cx = rect.x + rect.width * 0.5;
        let cy = rect.y + rect.height * 0.5;
        let mut out = EventBatchBuf::new();
        let _ = s.resolve_mouse(m.surface().store(), InteractionEvent::PointerMove, cx, cy, &mut out);
        if !out.is_empty() {
            let _ = m.runtime_app_mut().dispatch_events(out.as_validated());
        }
        m.commit_to(FrameId(frame), s).expect("skia commit after hover");
    };

    let wide_vp = Viewport { width: 1280.0, height: 2440.0, scale_factor: 1.0 };
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut skia = new_skia_with_systems(wide_vp);

    let init_props = [
        NvMapEntry::new("demo", NvValue::from_str("style-v2")),
        NvMapEntry::new("theme", NvValue::from_str("light")),
    ];
    // SAFETY: `init_props` lives for the synchronous `set_props` call.
    assert!(module.set_props(unsafe { NvPropsRef::from_slice(&init_props) }));

    let buf_light = render_skia(&mut module, &mut skia, 1, 1280, 2440, ColorRgba::WHITE);

    // Verify `ScopedTheme` attached a live scoped palette to `ks-style-v2-theme-preview`, and starts
    // in Light mode.
    let preview_id = module
        .surface()
        .store()
        .get_by_test_id("ks-style-v2-theme-preview")
        .expect("ks-style-v2-theme-preview");
    assert!(
        module.surface().store().tokens().node_theme_attr(preview_id).is_some(),
        "ks-style-v2-theme-preview must carry a bound ScopedTheme palette"
    );
    let preview_r = skia.layout_of(preview_id).expect("theme preview rect");
    let preview_light_px = buf_light
        .get_rgb((preview_r.x + 8.0) as u32, (preview_r.y + 8.0) as u32)
        .expect("light preview sample");
    assert!(
        preview_light_px.0 > 210 && preview_light_px.1 > 210 && preview_light_px.2 > 210,
        "expected Light preview background, got {preview_light_px:?}"
    );

    // Verify 3-column `grid-rows-subgrid` row alignment parity across all 3 cards.
    let store = module.surface().store();
    let card_ids = [
        store.get_by_test_id("ks-style-v2-subgrid-card-a").expect("card a"),
        store.get_by_test_id("ks-style-v2-subgrid-card-b").expect("card b"),
        store.get_by_test_id("ks-style-v2-subgrid-card-c").expect("card c"),
    ];
    let mut row_rects: [[(f32, f32); 3]; 3] = [[(0.0, 0.0); 3]; 3];
    for (col, cid) in card_ids.into_iter().enumerate() {
        let kids = store.children(cid);
        assert_eq!(kids.len(), 3, "each subgrid card must have 3 row children");
        for (row, &kid) in kids.iter().enumerate() {
            let r = skia.layout_of(kid).expect("subgrid child layout");
            row_rects[row][col] = (r.y, r.height);
        }
    }
    for row in 0..3 {
        let (y0, h0) = row_rects[row][0];
        for col in 1..3 {
            let (yc, hc) = row_rects[row][col];
            assert!(
                (y0 - yc).abs() <= 0.5 && (h0 - hc).abs() <= 0.5,
                "subgrid row {row} misaligned between col 0 ({y0}, {h0}) and col {col} ({yc}, {hc}); all={row_rects:?}"
            );
        }
    }

    // Verify `w-[calc(100%-24px)]` width delta matches 24px.
    let calc_id = store.get_by_test_id("ks-style-v2-calc-bar").expect("calc bar");
    let calc_parent = store.parent(calc_id).expect("calc bar parent");
    let calc_r = skia.layout_of(calc_id).expect("calc bar rect");
    let parent_r = skia.layout_of(calc_parent).expect("calc parent rect");
    assert!(
        ((parent_r.width - calc_r.width) - 24.0).abs() <= 1.0,
        "expected calc bar 24px narrower than parent ({} vs {})",
        calc_r.width,
        parent_r.width
    );

    // Verify Card 1 hover row (`md:hover:bg-primary/80` + `@md/card:hover:border-primary` + `hover:px-6`)
    hover_on_skia(&mut module, &mut skia, "ks-style-v2-group-row", 2);
    let buf_hovered_row = render_skia(&mut module, &mut skia, 3, 1280, 2440, ColorRgba::WHITE);
    assert_ne!(
        buf_light.pixels(),
        buf_hovered_row.pixels(),
        "hovering ks-style-v2-group-row must visibly update Skia pixels"
    );

    // Toggle Editorial Dark + Cyan TenantBrand + peer/chk + data-[state=open] + ConstPacked + divide-y hide 1st + corner-scoop hover!
    let sample_tid_px = |module: &KitchenSinkModule, skia: &SkiaBackend, buf: &PixelBuffer, tid: &str| {
        let id = module.surface().store().get_by_test_id(tid).expect(tid);
        let r = skia.layout_of(id).expect("node rect");
        buf.get_rgb((r.x + 6.0) as u32, (r.y + 6.0) as u32).expect("node pixel")
    };
    let peer_chk_before = sample_tid_px(&module, &skia, &buf_light, "ks-style-v2-peer-chk");
    let peer_tgt_before = sample_tid_px(&module, &skia, &buf_light, "ks-style-v2-peer-target");
    let has_box_before = sample_tid_px(&module, &skia, &buf_light, "ks-style-v2-has-checked-box");
    let data_node_before = sample_tid_px(&module, &skia, &buf_light, "ks-style-v2-data-attr-node");
    press_on_skia(&mut module, &mut skia, "ks-style-v2-peer-chk", 4);
    press_on_skia(&mut module, &mut skia, "ks-style-v2-data-attr-node", 5);
    press_on_skia(&mut module, &mut skia, "ks-style-v2-const-toggle", 6);
    press_on_skia(&mut module, &mut skia, "ks-style-v2-skin-editorial", 7);
    press_on_skia(&mut module, &mut skia, "ks-style-v2-pol-dark", 8);
    press_on_skia(&mut module, &mut skia, "ks-style-v2-brand-cyan", 9);
    press_on_skia(&mut module, &mut skia, "ks-style-v2-divide-toggle", 10);
    hover_on_skia(&mut module, &mut skia, "ks-style-v2-corner-scoop", 11);

    let buf_editorial = render_skia(&mut module, &mut skia, 12, 1280, 2440, ColorRgba::WHITE);
    assert_ne!(buf_light.pixels(), buf_editorial.pixels(), "Editorial Dark + toggles must visibly update Skia pixels");
    assert_ne!(
        peer_chk_before,
        sample_tid_px(&module, &skia, &buf_editorial, "ks-style-v2-peer-chk"),
        "checked:bg-primary must repaint ks-style-v2-peer-chk"
    );
    assert_ne!(
        peer_tgt_before,
        sample_tid_px(&module, &skia, &buf_editorial, "ks-style-v2-peer-target"),
        "peer-checked/chk:bg-primary must repaint ks-style-v2-peer-target"
    );
    assert_ne!(
        has_box_before,
        sample_tid_px(&module, &skia, &buf_editorial, "ks-style-v2-has-checked-box"),
        "has-[:checked]:bg-primary/10 must repaint ks-style-v2-has-checked-box"
    );
    assert_ne!(
        data_node_before,
        sample_tid_px(&module, &skia, &buf_editorial, "ks-style-v2-data-attr-node"),
        "data-[state=open]:bg-accent must repaint ks-style-v2-data-attr-node"
    );

    // Verify `ks-style-v2-theme-preview` actually flipped to Dark Editorial surface & Cyan primary button!
    let preview_dark_px = buf_editorial
        .get_rgb((preview_r.x + 8.0) as u32, (preview_r.y + 8.0) as u32)
        .expect("dark preview sample");
    assert!(
        preview_dark_px.0 < 50 && preview_dark_px.1 < 50 && preview_dark_px.2 < 55,
        "expected Dark Editorial preview background inside ScopedTheme, got {preview_dark_px:?}"
    );
    let btn_id = module
        .surface()
        .store()
        .get_by_test_id("ks-style-v2-theme-btn")
        .expect("ks-style-v2-theme-btn");
    let btn_r = skia.layout_of(btn_id).expect("theme btn rect");
    let btn_px = buf_editorial
        .get_rgb((btn_r.x + 4.0) as u32, (btn_r.y + 4.0) as u32)
        .expect("theme btn sample");
    assert!(
        btn_px.1 > btn_px.0 + 40 && btn_px.2 > btn_px.0 + 50,
        "expected Cyan TenantBrand primary button inside ScopedTheme, got {btn_px:?}"
    );

    // Move pointer off `ks-style-v2-corner-scoop` so the narrow capture starts cleanly unhovered.
    {
        let mut out = EventBatchBuf::new();
        let _ = skia.resolve_mouse(
            module.surface().store(),
            InteractionEvent::PointerMove,
            2.0,
            2.0,
            &mut out,
        );
        if !out.is_empty() {
            let _ = module.runtime_app_mut().dispatch_events(out.as_validated());
        }
    }

    // Narrow 460x2960 viewport check (responsive + container rules + auto-fit + subgrid).
    let narrow_vp = Viewport { width: 460.0, height: 2960.0, scale_factor: 1.0 };
    skia.set_viewport(SurfaceId::ROOT, narrow_vp);
    let buf_narrow = render_skia(&mut module, &mut skia, 13, 460, 2960, ColorRgba::WHITE);
    let sec_id = module.surface().store().get_by_test_id("section-style-v2").expect("section-style-v2");
    let sec_r = skia.layout_of(sec_id).expect("narrow section rect");
    assert!(
        sec_r.x + sec_r.width <= 461.0,
        "narrow Style IR v2 section overflowed viewport: {sec_r:?}"
    );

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
        dump_ppm("skia-style-v2-light.ppm", &buf_light);
        dump_ppm("skia-style-v2-editorial-dark.ppm", &buf_editorial);
        dump_ppm("skia-style-v2-narrow.ppm", &buf_narrow);
    }
}

#[test]
fn a_guided_invitation_asks_for_the_phone_number_and_sends_the_greeting() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, Viewport { width: 1280.0, height: 840.0, scale_factor: 1.0 });
    app.commit_to(FrameId(1), &mut headless).unwrap();
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 2);
    let shown = |app: &nativeview_app::ReactiveRuntimeApp, id: &str| app.surface().store().get_by_test_id(id).is_ok();

    // Without a number the first step stays and says why.
    press_test_id(&mut app, &mut headless, "ks-guided-wizard-next", 3);
    assert!(text_of(&app, "ks-guided-wizard-error").contains("ten digits"));
    assert!(shown(&app, "ks-guided-phone"));

    // The palette jumps over it, and the last step asks again before it sends.
    press_test_id(&mut app, &mut headless, "ks-guided-palette-open", 4);
    press_test_id(&mut app, &mut headless, "ks-guided-palette-listbox-row-2", 5);
    assert!(!shown(&app, "ks-guided-palette-listbox"), "a choice closes the palette");
    press_test_id(&mut app, &mut headless, "ks-guided-wizard-next", 6);
    assert!(text_of(&app, "ks-guided-wizard-error").contains("ten digits"));
    assert!(text_of(&app, "ks-guided-review").starts_with("Send "), "nothing was sent");

    press_test_id(&mut app, &mut headless, "ks-guided-palette-open", 7);
    press_test_id(&mut app, &mut headless, "ks-guided-palette-listbox-row-0", 8);
    let phone = app.surface().store().get_by_test_id("ks-guided-phone").expect("phone field");
    let mut batch = EventBatchBuf::new();
    batch.push_text_change(SurfaceId::ROOT, phone, TimestampUs(144_000), "5551234567");
    assert!(app.dispatch_events(batch.as_validated()));
    app.commit_to(FrameId(9), &mut headless).unwrap();

    press_test_id(&mut app, &mut headless, "ks-guided-wizard-next", 10);
    press_test_id(&mut app, &mut headless, "ks-guided-greeting-cell-grinning", 11);
    press_test_id(&mut app, &mut headless, "ks-guided-wizard-next", 12);
    assert_eq!(text_of(&app, "ks-guided-review"), "Send \u{1F600} to (555) 123-4567");
    press_test_id(&mut app, &mut headless, "ks-guided-wizard-next", 13);
    assert_eq!(text_of(&app, "ks-guided-review"), "Sent \u{1F600} to (555) 123-4567");
}
