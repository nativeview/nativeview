use nativeview_tables::TestIdExt;
use std::path::PathBuf;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_web::WebBackend;
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_canvas_web::CanvasWebSystem;
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::{HotPatchMsg, NvApp, StoreBackend, StoreWireReplica, Viewport};
use nativeview_example_kitchen_sink::{
    create_surface, decode_kitchen_sink_state, encode_kitchen_sink_state, DensityPreset,
    GallerySection, KitchenSinkModule, KitchenSinkState, LocalePreset, SpringPreset, ThemeMode,
    KITCHEN_SINK_STATE_MAGIC,
};
use nativeview_i18n::CalendarDate;
use nativeview_ui::DateRange;
use nativeview_web_html_web::register_web_html_systems;

mod common;
use common::press_test_id;

#[test]
fn binary_state_codec_roundtrips_all_fields_and_rejects_corruption() {
    let state = KitchenSinkState {
        active_section: GallerySection::Motion,
        theme_mode: ThemeMode::Light,
        os: nativeview_ui::Appearance::DARK,
        text_scale_override: None,
        density: DensityPreset::Spacious,
        locale: LocalePreset::ArEg,
        pseudo_locale: true,
        reduced_motion: true,
        counter: -42,
        checkbox_terms: false,
        checkbox_indeterminate: false,
        switch_notifications: false,
        switch_telemetry: true,
        combobox_single: "swift".to_owned(),
        combobox_multi: vec!["skia".to_owned(), "i18n".to_owned(), "router".to_owned()],
        selected_date: CalendarDate::new(2026, 7, 4).ok(),
        selected_range: CalendarDate::new(2026, 7, 1)
            .ok()
            .zip(CalendarDate::new(2026, 7, 15).ok())
            .map(|(s, e)| DateRange::new(s, e)),
        notes: "Binary round-trip UTF-8: 日本語 / العربية / Deutsch".to_owned(),
        spring_preset: SpringPreset::Bouncy,
        motion_toggled: true,
        active_tab: "binary".to_owned(),
        ..KitchenSinkState::default()
    };

    let bytes = encode_kitchen_sink_state(&state);
    assert!(bytes.starts_with(&KITCHEN_SINK_STATE_MAGIC));
    let decoded = decode_kitchen_sink_state(&bytes).expect("valid state must decode");
    assert_eq!(decoded, state);

    // Reject bad magic, bad version, truncated bytes, trailing garbage, and invalid enums.
    assert!(decode_kitchen_sink_state(&[]).is_none());
    assert!(decode_kitchen_sink_state(&bytes[..bytes.len() - 1]).is_none());
    let mut trailing = bytes.clone();
    trailing.push(0xAA);
    assert!(decode_kitchen_sink_state(&trailing).is_none());

    let mut bad_magic = bytes.clone();
    bad_magic[0] = b'X';
    assert!(decode_kitchen_sink_state(&bad_magic).is_none());

    let mut bad_ver = bytes.clone();
    bad_ver[KITCHEN_SINK_STATE_MAGIC.len()] = 99;
    assert!(decode_kitchen_sink_state(&bad_ver).is_none());

    let mut bad_section = bytes.clone();
    bad_section[KITCHEN_SINK_STATE_MAGIC.len() + 2] = 250;
    assert!(decode_kitchen_sink_state(&bad_section).is_none());
}

#[test]
fn single_command_buffer_drives_headless_skia_and_web_with_events() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    let mut skia = SkiaBackend::new();
    skia.register_table_system(nativeview_image_skia::ImageSkiaSystem::new());
    skia.register_table_system(CanvasSkiaSystem::new());
    skia.register_table_system(nativeview_text_input_skia::TextInputSkiaSystem::new());
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    nativeview_accessibility_web::register_accessibility_web_tables(web.table_registry_mut());
    nativeview_linking_web::register_linking_web_tables(web.table_registry_mut());
    web.register_table_system(nativeview_image_web::ImageWebSystem);
    web.register_table_system(CanvasWebSystem::new());
    web.register_table_system(nativeview_text_input_web::TextInputWebSystem::new());

    let vp = Viewport {
        width: 1280.0,
        height: 860.0,
        scale_factor: 1.0,
    };
    headless.set_viewport(SurfaceId::ROOT, vp);
    skia.set_viewport(SurfaceId::ROOT, vp);
    web.set_viewport(SurfaceId::ROOT, vp);

    app.reconcile(FrameId(1));
    headless.commit(app.store(), app.last_changes()).unwrap();
    skia.commit(app.store(), app.last_changes()).unwrap();
    web.commit(app.store(), app.last_changes()).unwrap();

    assert!(headless.render_ascii_tree(app.store()).contains("Count: 0"));
    assert!(web.render_html(app.store()).contains("Count: 0"));
    assert!(skia.scene().live_op_count() > 0);

    // Press Increment + twice via testID lookup.
    for frame_id in 2..=3 {
        let inc_id = app.store().get_by_test_id("ks-counter-inc").expect("exactly one node with this test_id");
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, inc_id, TimestampUs(frame_id * 16_000), 10.0, 10.0);
        let handled = app.dispatch_events(batch.as_validated());
        assert!(handled);
        app.reconcile(FrameId(frame_id));
        headless.commit(app.store(), app.last_changes()).unwrap();
        skia.commit(app.store(), app.last_changes()).unwrap();
        web.commit(app.store(), app.last_changes()).unwrap();
    }

    assert!(headless.render_ascii_tree(app.store()).contains("Count: 2"));
    assert!(web.render_html(app.store()).contains("Count: 2"));

    // Tier-1 hot patch changes live style via binary RowPatch without recompile.
    let mut rp = nativeview_store::RowPatch::new();
    rp.set(nativeview_tables::tables::Visual::OPACITY, 0.9);
    let mut words = Vec::new();
    assert!(nativeview_store::FlatResource::write_words(&rp, &mut words));
    let patched = app.apply_hot_patch(&HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: 0,
        node_path: vec![0],
        target_test_id: None,
        row_patch_words: words,
        text_updates: vec![],
        text_replacements: vec![],
    });
    assert!(patched);
}

#[test]
fn gallery_navigates_all_sections_switches_controls_and_recovers_error_boundary() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1440.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );

    app.commit_to(FrameId(1), &mut headless).unwrap();
    assert!(headless.render_ascii_tree(app.store()).contains("Overview & Primitives"));

    // Toggle theme, density, locale, pseudo, and reduced motion.
    press_test_id(&mut app, &mut headless, "ks-theme-toggle", 2);
    assert!(headless.render_ascii_tree(app.store()).contains("Theme: Light"));
    press_test_id(&mut app, &mut headless, "ks-density-spacious", 3);
    press_test_id(&mut app, &mut headless, "ks-locale-de-DE", 4);
    press_test_id(&mut app, &mut headless, "ks-reduced-motion-toggle", 5);

    // Navigate through Forms, Selection, Overlays, Layout, Motion.
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 6);
    assert!(headless.render_ascii_tree(app.store()).contains("FormState Validation"));
    press_test_id(&mut app, &mut headless, "ks-nav-selection", 7);
    assert!(headless.render_ascii_tree(app.store()).contains("Locale-Aware DatePicker"));
    assert!(headless.render_ascii_tree(app.store()).contains("Monday"));
    press_test_id(&mut app, &mut headless, "ks-nav-overlays", 8);
    assert!(headless.render_ascii_tree(app.store()).contains("ToastProvider"));
    press_test_id(&mut app, &mut headless, "ks-toast-success", 9);
    assert!(headless.render_ascii_tree(app.store()).contains("Build Verified"));

    press_test_id(&mut app, &mut headless, "ks-nav-layout", 10);
    assert!(headless.render_ascii_tree(app.store()).contains("1,000 Variable-Height Rows"));
    press_test_id(&mut app, &mut headless, "ks-vl-jump-500", 11);
    assert!(headless.render_ascii_tree(app.store()).contains("Row #500"));

    // Motion + Canvas + ErrorBoundary trigger & Retry recovery!
    press_test_id(&mut app, &mut headless, "ks-nav-motion", 12);
    assert!(headless.render_ascii_tree(app.store()).contains("UiErrorBoundary Subtree Isolation"));
    press_test_id(&mut app, &mut headless, "ks-trigger-error", 13);
    let err_tree = headless.render_ascii_tree(app.store());
    assert!(
        err_tree.contains("Subtree Error Caught"),
        "expected error boundary fallback, got:\n{err_tree}"
    );
    assert!(err_tree.contains("Origin:"));
    // Sibling gallery chrome stayed alive.
    assert!(err_tree.contains("NV Kitchen Sink"));

    press_test_id(&mut app, &mut headless, "ks-error-boundary-retry", 14);
    let recovered_tree = headless.render_ascii_tree(app.store());
    assert!(recovered_tree.contains("Protected subtree is mounted and operational."));
    assert!(recovered_tree.contains("Recoveries: 1"));
}

#[test]
fn module_snapshot_and_restore_preserves_full_gallery_state() {
    let mut m1 = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, Viewport::default());
    let mut rep1 =
        StoreWireReplica::new(headless, nativeview_tables::tables::core_realization_order());
    let f1 = m1.render(FrameId(1)).to_vec();
    rep1.submit_nv02_frame(&f1).unwrap();

    let inc_id = rep1.store().get_by_test_id("ks-counter-inc").expect("exactly one node with this test_id");
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(SurfaceId::ROOT, inc_id, TimestampUs(1_000), 4.0, 4.0);
    assert!(m1.dispatch_events(press_ev.as_validated()));
    let _ = m1.render(FrameId(2));
    assert_eq!(m1.count(), 1);

    let snap = m1.snapshot_state().to_vec();
    let mut m2 = KitchenSinkModule::create(SurfaceId::new(2, 0));
    assert!(m2.try_restore_state(&snap));
    assert_eq!(m2.count(), 1);
    let mut h2 = HeadlessBackend::new();
    h2.set_viewport(SurfaceId::new(2, 0), Viewport::default());
    let mut rep2 = StoreWireReplica::new(h2, nativeview_tables::tables::core_realization_order());
    rep2.submit_nv02_frame(m2.render(FrameId(1))).unwrap();
    assert!(rep2.backend().render_ascii_tree(rep2.store()).contains("Count: 1"));
}

#[test]
fn tier2_cdylib_hotswap_preserves_state_across_generations() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
    let target_dir = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || workspace_root.join("target"),
        |raw| {
            let p = PathBuf::from(raw);
            if p.is_absolute() {
                p
            } else {
                workspace_root.join(p)
            }
        },
    );
    let dylib_path = target_dir.join(format!(
        "debug/{}nativeview_example_kitchen_sink.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    // Always rebuild (incremental no-op when fresh): a dylib left over from an older commit
    // speaks a stale wire format and fails spuriously.
    let status = std::process::Command::new("cargo")
        .args(["build", "-p", "nativeview-example-kitchen-sink"])
        .current_dir(workspace_root)
        .status()
        .expect("build cdylib");
    assert!(status.success());

    let mut host = HeadlessBackend::new();
    host.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 860.0,
            scale_factor: 1.0,
        },
    );
    let mut rep = StoreWireReplica::new(host, nativeview_tables::tables::core_realization_order());

    let mut inst = HotAppInstance::load(&dylib_path, SurfaceId::ROOT, 1, None).expect("load gen 1");
    let frame1 = inst.render(FrameId(1));
    rep.submit_nv02_frame(frame1).unwrap();
    assert!(rep.backend().render_ascii_tree(rep.store()).contains("Count: 0"));

    let inc_node = rep.store().get_by_test_id("ks-counter-inc").expect("exactly one node with this test_id");
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(SurfaceId::ROOT, inc_node, TimestampUs(1000), 10.0, 10.0);

    assert!(inst.dispatch_events(press_ev.as_validated()));
    let f2 = inst.render(FrameId(2));
    rep.submit_nv02_frame(f2).unwrap();
    assert!(inst.dispatch_events(press_ev.as_validated()));
    let f3 = inst.render(FrameId(3));
    rep.submit_nv02_frame(f3).unwrap();
    assert!(rep.backend().render_ascii_tree(rep.store()).contains("Count: 2"));

    // Live Tier-2 dylib hot-swap to generation 2: count == 2 MUST survive!
    let outcome = inst.reload(&dylib_path).expect("reload gen 2");
    assert_eq!(outcome.previous_generation, 1);
    assert_eq!(outcome.generation, 2);
    assert_eq!(inst.generation(), 2);

    let mut host2 = HeadlessBackend::new();
    host2.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 860.0,
            scale_factor: 1.0,
        },
    );
    let mut rep2 =
        StoreWireReplica::new(host2, nativeview_tables::tables::core_realization_order());
    let f4 = inst.render(FrameId(4));
    rep2.submit_nv02_frame(f4).unwrap();
    assert!(
        rep2.backend().render_ascii_tree(rep2.store()).contains("Count: 2"),
        "restored tree was:\n{}",
        rep2.backend().render_ascii_tree(rep2.store())
    );

    // End-to-end C ABI check: canonical `SERVICE_WINDOW` inset pushes through `HotAppInstance`
    // (`export_nv_app!`) must update `KeyboardAvoidingView` and `ks-kb-live-readout` live.
    use nativeview_abi::{
        encode_single_push_into, NV_EVENT_WINDOW_KEYBOARD_INSETS,
        NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
    };
    use nativeview_tables::tables::Layout;

    let layout_tab = rep2.store().get_by_test_id("ks-nav-layout").expect("exactly one node with this test_id");
    let mut nav_ev = EventBatchBuf::new();
    nav_ev.push_press(SurfaceId::ROOT, layout_tab, TimestampUs(4_000), 4.0, 4.0);
    assert!(inst.dispatch_events(nav_ev.as_validated()));
    rep2.submit_nv02_frame(inst.render(FrameId(5))).unwrap();
    let kav_before = rep2.store().get_by_test_id("ks-keyboard-avoiding").expect("exactly one node with this test_id");
    assert_eq!(rep2.store().row::<Layout>(kav_before).padding_bottom().value(), 0.0);

    let mut sa_payload = [0u8; 16];
    sa_payload[0..4].copy_from_slice(&48.0f32.to_le_bytes());
    sa_payload[8..12].copy_from_slice(&34.0f32.to_le_bytes());
    let mut sa_batch = [0u8; 64];
    let sa_wire = encode_single_push_into(
        &mut sa_batch,
        SERVICE_WINDOW,
        NV_EVENT_WINDOW_SAFE_AREA_INSETS,
        &sa_payload,
    )
    .expect("encode safe-area batch");
    assert!(inst.dispatch_host_events(sa_wire));

    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&300.0f32.to_le_bytes());
    kb_payload[4..6].copy_from_slice(&250u16.to_le_bytes());
    kb_payload[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    let mut kb_batch = [0u8; 64];
    let kb_wire = encode_single_push_into(
        &mut kb_batch,
        SERVICE_WINDOW,
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
        &kb_payload,
    )
    .expect("encode keyboard batch");
    assert!(inst.dispatch_host_events(kb_wire));
    assert!(
        !inst.dispatch_host_events(kb_wire),
        "identical keyboard inset push must deduplicate"
    );

    rep2.submit_nv02_frame(inst.render(FrameId(6))).unwrap();
    let kav_after = rep2.store().get_by_test_id("ks-keyboard-avoiding").expect("exactly one node with this test_id");
    assert_eq!(
        rep2.store().row::<Layout>(kav_after).padding_bottom().value(),
        300.0,
        "KeyboardAvoidingView padding_bottom must track live C ABI KeyboardInsets"
    );
    let tree_after = rep2.backend().render_ascii_tree(rep2.store());
    assert!(
        tree_after.contains("KB: 300dp")
            && tree_after.contains("SafeArea: T=48 R=0 B=34 L=0")
            && tree_after.contains("Effective bottom: 300dp"),
        "expected live C ABI inset readout in tree:\n{tree_after}"
    );
}

#[test]
fn service_window_insets_reach_kitchen_sink_module_and_survive_state_restore() {
    use nativeview_abi::{
        encode_single_push_into, NV_EVENT_WINDOW_KEYBOARD_INSETS,
        NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
    };
    use nativeview_tables::tables::Layout;

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 860.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");
    press_test_id(module.surface_mut(), &mut headless, "ks-nav-layout", 2);

    let mut sa_payload = [0u8; 16];
    sa_payload[0..4].copy_from_slice(&44.0f32.to_le_bytes());
    sa_payload[8..12].copy_from_slice(&34.0f32.to_le_bytes());
    let mut sa_batch = [0u8; 64];
    let sa_wire = encode_single_push_into(
        &mut sa_batch,
        SERVICE_WINDOW,
        NV_EVENT_WINDOW_SAFE_AREA_INSETS,
        &sa_payload,
    )
    .expect("safe-area batch");
    assert!(module.dispatch_host_events(sa_wire));

    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&280.0f32.to_le_bytes());
    kb_payload[4..6].copy_from_slice(&200u16.to_le_bytes());
    kb_payload[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    let mut kb_batch = [0u8; 64];
    let kb_wire = encode_single_push_into(
        &mut kb_batch,
        SERVICE_WINDOW,
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
        &kb_payload,
    )
    .expect("keyboard batch");
    assert!(module.dispatch_host_events(kb_wire));

    module.commit_to(FrameId(3), &mut headless).expect("frame 3");
    let kav = module.surface().store().get_by_test_id("ks-keyboard-avoiding").expect("exactly one node with this test_id");
    assert_eq!(module.surface().store().row::<Layout>(kav).padding_bottom().value(), 280.0);

    // Restoring state rebuilds `self.surface` while preserving live host insets.
    let snap = module.snapshot_state().to_vec();
    assert!(module.try_restore_state(&snap));
    module.commit_to(FrameId(4), &mut headless).expect("frame 4");
    let kav_restored = module.surface().store().get_by_test_id("ks-keyboard-avoiding").expect("exactly one node with this test_id");
    assert_eq!(
        module.surface().store().row::<Layout>(kav_restored).padding_bottom().value(),
        280.0
    );
}

#[test]
fn os_appearance_host_events_retheme_auto_mode_in_place_and_pinned_modes_ignore_the_os_scheme() {
    use nativeview_abi::{ColorScheme, ContrastLevel, HostServiceId, NV_DIRECT_EVENT_FLAG_RETAINED};
    use nativeview_tables::tables::Visual;
    use nativeview_system_env::{ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID};

    let os = |scheme, contrast| {
        ThemeSnapshot {
            color_scheme: Some(scheme),
            contrast,
            ..ThemeSnapshot::default()
        }
        .to_repr_c_bytes()
    };
    let root_bg = |m: &KitchenSinkModule| {
        let store = m.surface().store();
        store.row::<Visual>(store.get_by_test_id("kitchen-sink-root").expect("exactly one node with this test_id")).background()
    };
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, Viewport { width: 1440.0, height: 900.0, scale_factor: 1.0 });
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");
    assert!(headless.render_ascii_tree(module.surface().store()).contains("Theme: Auto"));
    let dark = root_bg(&module);
    press_test_id(module.surface_mut(), &mut headless, "ks-counter-inc", 2);

    let light_raw = os(ColorScheme::Light, ContrastLevel::Standard);
    assert!(!module.dispatch_host_events(&light_raw), "raw 12-byte slices without NVHB magic are ignored");
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &light_raw,
    ));
    assert!(
        !module.dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            &light_raw,
        ),
        "same appearance is a no-op"
    );
    assert!(
        !module.dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            0,
            b"not a theme snapshot",
        ),
        "malformed payloads are ignored"
    );
    assert!(
        !module.dispatch_direct_event(HostServiceId(0xDEAD_BEEF), EVENT_THEME_CHANGED, 0, &light_raw),
        "foreign services are ignored"
    );
    module.commit_to(FrameId(3), &mut headless).expect("frame 3");
    let light = root_bg(&module);
    assert_ne!(light, dark, "Auto mode follows the OS light scheme");
    assert!(headless.render_ascii_tree(module.surface().store()).contains("Count: 1"), "re-themed without losing state");

    let hc_dark_raw = os(ColorScheme::Dark, ContrastLevel::High);
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &hc_dark_raw,
    ));
    module.commit_to(FrameId(4), &mut headless).expect("frame 4");
    let hc_dark = root_bg(&module);
    assert!(hc_dark != dark && hc_dark != light, "high contrast resolves its own polarity");

    // Auto -> Light -> Dark: a pinned scheme ignores the OS scheme.
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &light_raw,
    ));
    press_test_id(module.surface_mut(), &mut headless, "ks-theme-toggle", 5);
    press_test_id(module.surface_mut(), &mut headless, "ks-theme-toggle", 6);
    assert!(headless.render_ascii_tree(module.surface().store()).contains("Theme: Dark"));
    assert_eq!(root_bg(&module), dark, "pinned Dark under a light OS");
}

/// Native backends do not evaluate `@media` rules yet, so this covers the base (row) layout; the
/// stacked 390px column is guarded in the browser by `run_docs_e2e.mjs` (collapsed flex items).
#[test]
fn two_col_cells_share_the_row_with_equal_widths() {
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, Viewport { width: 1440.0, height: 900.0, scale_factor: 1.0 });
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");
    let [counter, cursor, buttons] = ["ks-counter-card", "ks-cursor-card", "ks-buttons-card"].map(|tid| {
        headless.layout_of(module.surface().store().get_by_test_id(tid).expect("exactly one node with this test_id")).unwrap_or_default()
    });
    assert_eq!(counter.y, cursor.y, "counter and cursor cards share one row");
    assert!((counter.width - cursor.width).abs() < 1.0, "equal-width cells {counter:?} {cursor:?}");
    assert!(counter.height > 60.0 && cursor.height > 60.0, "cells keep their content height");
    assert!(buttons.y >= counter.y + counter.height, "the next row starts below the first");
}

#[test]
fn desktop_menu_direct_ffi_syncs_caps_and_dispatches_menu_and_tray_events() {
    use std::ffi::c_void;
    use std::sync::Arc;

    use nativeview_abi::{
        DirectOpsHeader, InterfaceId, NvDirectHostEnv, SurfaceToken, NV_DIRECT_ABI_VERSION,
    };
    use nativeview_desktop_menu::{
        box_desktop_menu_backend_host_ops, DesktopMenuCapabilities, MemoryDesktopMenu, MenuEventSource,
        NvModDesktopMenuHostOps, TrayTrigger, EVENT_CONTEXT_MENU_CLOSED, EVENT_MENU_ACTION,
        EVENT_TRAY_ACTIVATED, NV_MOD_DESKTOP_MENU_SERVICE_ID,
    };
    use nativeview_example_kitchen_sink::{KS_MENU_INCREMENT, KS_MENU_RESET};

    unsafe extern "C" fn test_get_ops(
        env_ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void {
        if env_ctx.is_null() {
            return core::ptr::null();
        }
        // SAFETY: `env_ctx` points to a pinned `OwnedHostOps<NvModDesktopMenuHostOps>` alive for the test.
        let ops = unsafe { &*(env_ctx as *const nativeview_abi::OwnedHostOps<NvModDesktopMenuHostOps>) };
        if ops.interface_id() == interface_id && ops.schema_hash() == schema_hash {
            let ptr = ops.as_ptr().cast::<c_void>();
            // SAFETY: `ptr` is owned by `ops`.
            if unsafe {
                DirectOpsHeader::validate_prefix(ptr, interface_id, schema_hash, expected_size)
            } {
                return ptr;
            }
        }
        core::ptr::null()
    }

    let mem = Arc::new(MemoryDesktopMenu::new());
    let owned_ops = box_desktop_menu_backend_host_ops(Arc::clone(&mem));
    let env = NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        env_ctx: (&owned_ops as *const nativeview_abi::OwnedHostOps<NvModDesktopMenuHostOps>)
            .cast_mut()
            .cast(),
        get_host_ops: Some(test_get_ops),
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1440.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");
    press_test_id(module.surface_mut(), &mut headless, "ks-nav-overlays", 2);

    assert!(module.bind_direct_host_sync(Some(env)));
    assert_eq!(
        module.state_snapshot().desktop_menu_caps,
        DesktopMenuCapabilities {
            has_app_menu_bar: true,
            has_window_menu_bar: true,
            has_native_context_menu: true,
            has_system_tray: true,
            has_tray_title: true,
            has_tray_anchor_rect: true,
            has_tray_split_clicks: true,
            reserved: 0,
        }
    );

    // Clicking Install Native Menu populates `mem.app_menu()` over Direct-FFI!
    press_test_id(module.surface_mut(), &mut headless, "ks-desktop-menu-install", 3);
    assert!(!mem.app_menu().is_empty(), "Kitchen Sink install button must push menu over Direct-FFI");

    // Emit MenuAction(KS_MENU_INCREMENT) -> increments counter and updates last-event badge.
    let mut payload = Vec::with_capacity(9);
    payload.push(MenuEventSource::AppMenuBar as u8);
    payload.extend_from_slice(&0u32.to_le_bytes());
    payload.extend_from_slice(&KS_MENU_INCREMENT.to_le_bytes());
    assert!(module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &payload,
    ));
    assert_eq!(module.count(), 1);
    assert_eq!(
        module.state_snapshot().desktop_menu_last_event,
        format!("MenuAction(#{KS_MENU_INCREMENT})")
    );

    // Emit MenuAction(KS_MENU_RESET) -> resets counter to 0.
    payload.clear();
    payload.push(MenuEventSource::ContextMenu as u8);
    payload.extend_from_slice(&1u32.to_le_bytes());
    payload.extend_from_slice(&KS_MENU_RESET.to_le_bytes());
    assert!(module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &payload,
    ));
    assert_eq!(module.count(), 0);

    // Emit ContextMenuClosed and TrayActivated events.
    assert!(module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_CONTEXT_MENU_CLOSED,
        0,
        &42u64.to_le_bytes(),
    ));
    assert_eq!(
        module.state_snapshot().desktop_menu_last_event,
        "ContextMenuClosed(#42)"
    );

    let mut tray_payload = Vec::with_capacity(33);
    tray_payload.extend_from_slice(&1u32.to_le_bytes());
    tray_payload.push(TrayTrigger::LeftClick as u8);
    // 28-byte TrayAnchorRect POD (x=100, y=20, w=22, h=22, scale=2, display=1, bar_edge=Top(1), is_exact=1, pad=0,0).
    tray_payload.extend_from_slice(&100.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&20.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&22.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&22.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&2.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&1u32.to_le_bytes());
    tray_payload.extend_from_slice(&[1u8, 1u8, 0u8, 0u8]);
    assert!(module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_TRAY_ACTIVATED,
        0,
        &tray_payload,
    ));
    assert!(module.state_snapshot().desktop_menu_last_event.contains("TrayActivated(#1"));

    module.commit_to(FrameId(4), &mut headless).expect("frame 4");
    let tree = headless.render_ascii_tree(module.surface().store());
    assert!(tree.contains("App Menu: On"));
    assert!(tree.contains("TrayActivated(#1"));
}

#[test]
fn theme_changed_font_scale_x1000_drives_kitchen_sink_typography_and_sanitizes_zero() {
    use nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED;
    use nativeview_system_env::{ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID};
    use nativeview_tables::tables::Typography;

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");

    let val_node = module.surface().store().get_by_test_id("ks-scaled-row-value").expect("exactly one node with this test_id");
    let sz_1x = module.surface().store().row::<Typography>(val_node).font_size();
    assert!((sz_1x - 15.0).abs() < 0.01, "expected 15px body at 1.0x, got {sz_1x}");

    // Dispatch live EVENT_THEME_CHANGED with 200% font scale (2000).
    let raw_2x = ThemeSnapshot {
        font_scale_x1000: 2000,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &raw_2x,
    ));
    module.commit_to(FrameId(2), &mut headless).expect("frame 2");
    let val_node_2x = module.surface().store().get_by_test_id("ks-scaled-row-value").expect("exactly one node with this test_id");
    let sz_2x = module.surface().store().row::<Typography>(val_node_2x).font_size();
    assert!((sz_2x - 30.0).abs() < 0.01, "expected 30px body at 2.0x, got {sz_2x}");
    let tree_2x = headless.render_ascii_tree(module.surface().store());
    assert!(tree_2x.contains("Scale: 200%") && tree_2x.contains("Stacked (Column)"));

    // Corrupt/zero font_scale_x1000 sanitizes safely back to 1.0x (15px).
    let raw_zero = ThemeSnapshot {
        font_scale_x1000: 0,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &raw_zero,
    ));
    module.commit_to(FrameId(3), &mut headless).expect("frame 3");
    let val_node_zero = module.surface().store().get_by_test_id("ks-scaled-row-value").expect("exactly one node with this test_id");
    let sz_zero = module.surface().store().row::<Typography>(val_node_zero).font_size();
    assert!((sz_zero - 15.0).abs() < 0.01, "expected sanitized 15px body, got {sz_zero}");
}

#[test]
fn direct_event_subscriber_on_theme_changed_does_not_short_circuit_kitchen_sink_os_theme_apply() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use nativeview_abi::{ColorScheme, ContrastLevel, NV_DIRECT_EVENT_FLAG_RETAINED};
    use nativeview_system_env::{ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID};
    use nativeview_tables::tables::{Typography, Visual};

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");

    let dark_bg = module
        .surface()
        .store()
        .row::<Visual>(module.surface().store().get_by_test_id("kitchen-sink-root").expect("exactly one node with this test_id"))
        .background();

    // Register a DirectEventBus subscriber on EVENT_THEME_CHANGED so `surface.dispatch_direct_event`
    // returns `true` — KitchenSinkModule MUST still run `apply_os_theme` (no `||` short-circuit)!
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_cb = Arc::clone(&hits);
    let _sub = module.surface().direct_events().subscribe(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        move |_| {
            hits_cb.fetch_add(1, Ordering::AcqRel);
        },
    );

    let light_2x = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        font_scale_x1000: 2000,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &light_2x,
    ));
    assert_eq!(hits.load(Ordering::Acquire), 1);

    module.commit_to(FrameId(2), &mut headless).expect("frame 2");
    let light_bg = module
        .surface()
        .store()
        .row::<Visual>(module.surface().store().get_by_test_id("kitchen-sink-root").expect("exactly one node with this test_id"))
        .background();
    assert_ne!(
        light_bg, dark_bg,
        "apply_os_theme must still retheme root background when a DirectEventBus subscriber handles EVENT_THEME_CHANGED"
    );
    let val_node = module.surface().store().get_by_test_id("ks-scaled-row-value").expect("exactly one node with this test_id");
    let sz_2x = module.surface().store().row::<Typography>(val_node).font_size();
    assert!(
        (sz_2x - 30.0).abs() < 0.01,
        "apply_os_theme must still update TextScale to 2.0x (30px), got {sz_2x}"
    );
}
