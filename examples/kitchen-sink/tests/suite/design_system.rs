//! Integration tests covering the 3-layer design system dogfood showcases in Kitchen Sink:
//! - Unified `UiProvider` subtree in `StylingShowcaseCard`
//! - Interactive `ThemeStudio` + live `nv1:...` `ThemePresetCode` readout & export tabs
//! - Interactive `nv.context_menu` (`PresentationPolicy` switcher, submenus, `CheckboxItem`,
//!   `MenuActionAttributes::DESTRUCTIVE`, `Deferred`, `Preview`, `Accessory` + dismiss)
//! - Headless form primitives (`Field`, `NumberField` + `ScrubArea`, `PinInput`, `TagInput`,
//!   `Combobox`, `Dropzone`)
//! - Cross-paragraph `SelectionArea` + `SelectionController`
//! - Clean Web HTML SSR rendering across all updated sections with zero panics.

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::create_surface;
use nativeview_interop::traits::RealizedTables;
use nativeview_store::NvTable;
use nativeview_tables::tables::DragDrop;
use nativeview_tables::TestIdExt;
use nativeview_ui::primitives::context_menu::{read_context_menu_spec, ContextMenuTable};
use nativeview_ui::ThemePresetCode;

use super::common::{press_test_id, register_all_web_systems, text_of};

#[test]
fn theme_studio_card_updates_nv1_preset_code_and_exports_cleanly() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    let mut web = WebBackend::new();
    register_all_web_systems(&mut web);
    let vp = Viewport {
        width: 1440.0,
        height: 900.0,
        scale_factor: 1.0,
    };
    headless.set_viewport(SurfaceId::ROOT, vp);
    web.set_viewport(SurfaceId::ROOT, vp);

    app.reconcile(FrameId(1));
    headless
        .commit(app.surface().store(), app.surface().last_changes())
        .unwrap();
    web.commit(app.surface().store(), app.surface().last_changes())
        .unwrap();

    let initial_code = text_of(&app, "ks-theme-studio-code");
    assert!(
        initial_code.starts_with("nv1:shadcn:"),
        "expected initial nv1:shadcn:... code, got {initial_code}"
    );
    assert!(
        ThemePresetCode::decode(&initial_code).is_ok(),
        "initial preset code must round-trip decode"
    );
    assert!(text_of(&app, "ks-theme-studio-roundtrip").contains("nv1 valid"));

    let html = web.render_html(app.surface().store());
    assert!(html.contains("ks-theme-studio-card"));
    assert!(html.contains("theme-studio-contrast"));

    // Select Rose accent inside ThemeStudio -> updates ks-theme-studio-code live.
    press_test_id(&mut app, &mut headless, "theme-studio-accent-rose", 2);
    let rose_code = text_of(&app, "ks-theme-studio-code");
    assert_ne!(rose_code, initial_code);
    assert!(
        rose_code.contains(":a"),
        "expected OKLCH accent segment in {rose_code}"
    );
    assert!(ThemePresetCode::decode(&rose_code).is_ok());

    // Switch export tab to Rust UiProvider and trigger Copy callback.
    press_test_id(&mut app, &mut headless, "theme-studio-export-tab-rust", 3);
    let rust_panel = text_of(&app, "theme-studio-export-panel-rust");
    assert!(rust_panel.contains("UiProvider("));
    press_test_id(&mut app, &mut headless, "theme-studio-export-copy", 4);
    assert!(text_of(&app, "ks-theme-studio-copy-status").contains("Last exported snippet"));
}

#[test]
fn context_menu_showcase_exercises_policies_submenus_checkboxes_deferred_preview_and_destructive() {
    let mut app = create_surface(SurfaceId::ROOT);
    // Declare a host that realizes `nv.context_menu` so Native mode resolves natively.
    app.traits()
        .set::<RealizedTables>(RealizedTables::from_keys([ContextMenuTable::DESC.key.0]));
    let mut headless = HeadlessBackend::new();
    let mut web = WebBackend::new();
    register_all_web_systems(&mut web);
    let vp = Viewport {
        width: 1440.0,
        height: 900.0,
        scale_factor: 1.0,
    };
    headless.set_viewport(SurfaceId::ROOT, vp);
    web.set_viewport(SurfaceId::ROOT, vp);

    app.commit_to(FrameId(1), &mut headless).unwrap();
    press_test_id(&mut app, &mut headless, "ks-nav-overlays", 2);
    assert!(app.surface().store().get_by_test_id("ks-context-menu-card").is_ok());

    // Switch to Native policy -> trigger must carry nv.context_menu table + encoded spec.
    press_test_id(&mut app, &mut headless, "ks-cm-policy-native", 3);
    assert!(text_of(&app, "ks-cm-resolved-mode").contains("Native"));
    let trigger_id = app.surface().store().get_by_test_id("ks-cm-trigger").unwrap();
    let cm_row = app
        .surface()
        .store()
        .try_row::<ContextMenuTable>(trigger_id)
        .expect("nv.context_menu row must be attached in Native mode");
    let spec_view = read_context_menu_spec(app.surface().store(), cm_row.spec())
        .expect("ContextMenuSpec resource must decode cleanly");
    assert_eq!(spec_view.title(), "Design Asset Actions");
    assert!(spec_view.items().len() >= 5);
    assert_eq!(spec_view.accessories().len(), 1);

    // Open Custom mode menu -> exercises CheckboxItem, Submenu, Deferred, Preview, Accessory, Destructive.
    press_test_id(&mut app, &mut headless, "ks-cm-open-custom", 4);
    assert!(text_of(&app, "ks-cm-resolved-mode").contains("Custom"));
    assert!(app.surface().store().get_by_test_id("ks-cm-content").is_ok());
    assert!(app.surface().store().get_by_test_id("ks-cm-preview").is_ok());
    assert!(app.surface().store().get_by_test_id("ks-cm-accessory").is_ok());
    // Deferred auto-resolved on Custom menu open.
    assert!(text_of(&app, "ks-cm-deferred-badge").contains("Ready"));
    assert!(app.surface().store().get_by_test_id("ks-cm-deferred-tokens").is_ok());

    // Toggle CheckboxItems (keeps menu presented).
    press_test_id(&mut app, &mut headless, "ks-cm-item-pin", 5);
    assert!(text_of(&app, "ks-cm-pin-badge").contains("Off"));
    press_test_id(&mut app, &mut headless, "ks-cm-item-compact", 6);
    assert!(text_of(&app, "ks-cm-compact-badge").contains("On"));

    // Accessory reaction button updates reaction count (like keeps menu open).
    press_test_id(&mut app, &mut headless, "ks-cm-react-like", 7);
    assert!(text_of(&app, "ks-cm-reactions-badge").contains("Reactions: 1"));

    // Open submenu and trigger Copy Link.
    press_test_id(&mut app, &mut headless, "ks-cm-sub-trigger", 8);
    assert!(app.surface().store().get_by_test_id("ks-cm-sub-content").is_ok());
    press_test_id(&mut app, &mut headless, "ks-cm-item-copy-link", 9);
    assert!(text_of(&app, "ks-cm-feedback").contains("Copy Link"));

    // Reopen and click heart reaction in Accessory -> increments reaction count & dismisses menu.
    press_test_id(&mut app, &mut headless, "ks-cm-open-custom", 10);
    assert!(app.surface().store().get_by_test_id("ks-cm-accessory").is_ok());
    press_test_id(&mut app, &mut headless, "ks-cm-react-heart", 11);
    assert!(text_of(&app, "ks-cm-reactions-badge").contains("Reactions: 2"));
    assert!(app.surface().store().get_by_test_id("ks-cm-content").is_err());

    // Reopen and click Destructive item.
    press_test_id(&mut app, &mut headless, "ks-cm-open-custom", 12);
    press_test_id(&mut app, &mut headless, "ks-cm-item-delete", 13);
    assert!(text_of(&app, "ks-cm-feedback").contains("Destructive action"));

    // Render Overlays cleanly into Web HTML.
    web.commit(app.surface().store(), app.surface().last_changes())
        .unwrap();
    assert!(web.render_html(app.surface().store()).contains("ks-context-menu-card"));
}

#[test]
fn headless_form_primitives_and_selection_area_render_and_interact_cleanly() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    let mut web = WebBackend::new();
    register_all_web_systems(&mut web);
    let vp = Viewport {
        width: 1440.0,
        height: 900.0,
        scale_factor: 1.0,
    };
    headless.set_viewport(SurfaceId::ROOT, vp);
    web.set_viewport(SurfaceId::ROOT, vp);

    app.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. Forms -> HeadlessFormPrimitivesCard
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 2);
    assert!(app
        .surface()
        .store()
        .get_by_test_id("ks-headless-form-primitives-card")
        .is_ok());

    // Field validation mounts Error on validate and clears on valid fill.
    assert!(app.surface().store().get_by_test_id("ks-prim-field-error").is_err());
    press_test_id(&mut app, &mut headless, "ks-prim-field-validate", 3);
    assert!(app.surface().store().get_by_test_id("ks-prim-field-error").is_ok());
    press_test_id(&mut app, &mut headless, "ks-prim-field-fill", 4);
    assert!(app.surface().store().get_by_test_id("ks-prim-field-error").is_err());

    // NumberField increment & decrement update readout; ScrubArea is mounted.
    assert!(app.surface().store().get_by_test_id("ks-prim-number-scrub").is_ok());
    assert!(text_of(&app, "ks-prim-number-readout").contains("24"));
    press_test_id(&mut app, &mut headless, "ks-prim-number-inc", 5);
    assert!(text_of(&app, "ks-prim-number-readout").contains("25"));
    press_test_id(&mut app, &mut headless, "ks-prim-number-dec", 6);
    assert!(text_of(&app, "ks-prim-number-readout").contains("24"));

    // PinInput 6 slots mounted.
    for idx in 0..6 {
        assert!(app
            .surface()
            .store()
            .get_by_test_id(&format!("ks-prim-pin-slot-{idx}"))
            .is_ok());
    }

    // TagInput add & pop.
    assert!(text_of(&app, "ks-prim-tags-count").contains("3 tags"));
    press_test_id(&mut app, &mut headless, "ks-prim-tags-add-sample", 7);
    assert!(text_of(&app, "ks-prim-tags-count").contains("4 tags"));
    press_test_id(&mut app, &mut headless, "ks-prim-tags-pop", 8);
    assert!(text_of(&app, "ks-prim-tags-count").contains("3 tags"));

    // Headless Combobox trigger opens listbox and selects item.
    press_test_id(&mut app, &mut headless, "ks-prim-combobox-trigger", 9);
    assert!(app
        .surface()
        .store()
        .get_by_test_id("ks-prim-combobox-content")
        .is_ok());
    press_test_id(&mut app, &mut headless, "ks-prim-combobox-item-tokens", 10);
    assert_eq!(text_of(&app, "ks-prim-combobox-value"), "tokens");

    // Dropzone wires nv.drag_drop and validates sample files.
    let dz_id = app.surface().store().get_by_test_id("ks-prim-dropzone").unwrap();
    assert!(app.surface().store().try_row::<DragDrop>(dz_id).is_some());
    press_test_id(&mut app, &mut headless, "ks-prim-dropzone-sim", 11);
    let dz_status = text_of(&app, "ks-prim-dropzone-status");
    assert!(dz_status.contains("tokens.png") && dz_status.contains("archive.zip"));

    web.commit(app.surface().store(), app.surface().last_changes())
        .unwrap();
    assert!(web
        .render_html(app.surface().store())
        .contains("ks-headless-form-primitives-card"));

    // 2. Selection -> CrossParagraphSelectionCard (SelectionArea)
    press_test_id(&mut app, &mut headless, "ks-nav-selection", 12);
    assert!(app.surface().store().get_by_test_id("ks-selection-area").is_ok());

    press_test_id(&mut app, &mut headless, "ks-sel-cross", 13);
    let range_txt = text_of(&app, "ks-selection-range");
    assert!(
        range_txt.contains("p0:11 .. p2:33"),
        "expected cross-paragraph range, got {range_txt}"
    );
    let readout_txt = text_of(&app, "ks-selection-readout");
    assert!(readout_txt.contains("SelectionArea enables cross-paragraph"));

    // Cmd+C inside SelectionArea triggers on_copy callback.
    let sel_id = app.surface().store().get_by_test_id("ks-selection-area").unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: sel_id,
        timestamp: TimestampUs(14 * 16_000),
        key: "c",
        code: "KeyC",
        flags: EventFlags::from_modifiers(true, false, false, false, false),
        key_code: 0,
    });
    app.dispatch_events(batch.as_validated());
    app.commit_to(FrameId(14), &mut headless).unwrap();
    assert!(text_of(&app, "ks-selection-copied").contains("Copied ("));

    // Clear resets selection.
    press_test_id(&mut app, &mut headless, "ks-sel-clear", 15);
    assert!(text_of(&app, "ks-selection-range").contains("none"));

    web.commit(app.surface().store(), app.surface().last_changes())
        .unwrap();
    assert!(web
        .render_html(app.surface().store())
        .contains("ks-selection-area-card"));
}
