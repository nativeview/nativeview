//! Core Kitchen Sink integration tests: binary state codec, multi-backend command buffer,
//! section navigation & error boundary recovery, module snapshot/restore, and Tier-2 cdylib
//! hot-swap with live C ABI `SERVICE_WINDOW` inset pushes.

use std::path::Path;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_web::WebBackend;
use nativeview_cargo::find_workspace_root;
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::{NvApp, RuntimeApp, StoreBackend, StoreWireReplica, Viewport};
use nativeview_example_kitchen_sink_app::{
    create_surface, decode_kitchen_sink_state, encode_kitchen_sink_state, DensityPreset,
    GallerySection, KitchenSinkModule, KitchenSinkState, LocalePreset, SpringPreset, ThemeMode,
    KITCHEN_SINK_STATE_MAGIC,
};
use nativeview_i18n::CalendarDate;
use nativeview_tables::TestIdExt;
use nativeview_test_support::cargo_artifact::build_workspace_cdylib;
use nativeview_ui::DateRange;

use super::common::{press_test_id, register_all_skia_systems, register_all_web_systems};

#[test]
fn binary_state_codec_roundtrips_all_fields_and_rejects_corruption() {
    let state = KitchenSinkState {
        active_section: GallerySection::Motion,
        theme_mode: ThemeMode::Light,
        platform_look: nativeview_ui::PlatformLook::Fluent,
        accent: nativeview_example_kitchen_sink_app::AccentPreset::Violet,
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
    register_all_skia_systems(&mut skia);
    let mut web = WebBackend::new();
    register_all_web_systems(&mut web);

    let vp = Viewport {
        width: 1280.0,
        height: 860.0,
        scale_factor: 1.0,
    };
    headless.set_viewport(SurfaceId::ROOT, vp);
    skia.set_viewport(SurfaceId::ROOT, vp);
    web.set_viewport(SurfaceId::ROOT, vp);

    app.reconcile(FrameId(1));
    headless.commit(app.surface().store(), app.surface().last_changes()).unwrap();
    skia.commit(app.surface().store(), app.surface().last_changes()).unwrap();
    web.commit(app.surface().store(), app.surface().last_changes()).unwrap();

    assert!(headless.render_ascii_tree(app.surface().store()).contains("Count: 0"));
    assert!(web.render_html(app.surface().store()).contains("Count: 0"));
    assert!(skia.scene().live_op_count() > 0);

    // Press Increment + twice via testID lookup.
    for frame_id in 2..=3 {
        let inc_id = app
            .surface()
            .store()
            .get_by_test_id("ks-counter-inc")
            .expect("exactly one node with this test_id");
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            inc_id,
            TimestampUs(frame_id * 16_000),
            10.0,
            10.0,
        );
        let handled = app.dispatch_events(batch.as_validated());
        assert!(handled);
        app.reconcile(FrameId(frame_id));
        headless.commit(app.surface().store(), app.surface().last_changes()).unwrap();
        skia.commit(app.surface().store(), app.surface().last_changes()).unwrap();
        web.commit(app.surface().store(), app.surface().last_changes()).unwrap();
    }

    assert!(headless.render_ascii_tree(app.surface().store()).contains("Count: 2"));
    assert!(web.render_html(app.surface().store()).contains("Count: 2"));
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
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("Overview & Primitives"));

    // Open Workbench popover to toggle theme, density, locale, and reduced motion.
    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 2);
    press_test_id(&mut app, &mut headless, "ks-theme-toggle", 3);
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("Theme: Light"));
    press_test_id(&mut app, &mut headless, "ks-density-spacious", 4);
    press_test_id(&mut app, &mut headless, "ks-locale-de-DE", 5);
    press_test_id(&mut app, &mut headless, "ks-reduced-motion-toggle", 6);
    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 7);

    // Navigate through Forms, Selection, Overlays, Layout, Motion.
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 8);
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("FormState Validation"));
    press_test_id(&mut app, &mut headless, "ks-nav-selection", 9);
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("Locale-Aware DatePicker"));
    assert!(headless.render_ascii_tree(app.surface().store()).contains("Monday"));
    press_test_id(&mut app, &mut headless, "ks-nav-overlays", 10);
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("ToastProvider"));
    press_test_id(&mut app, &mut headless, "ks-toast-success", 11);
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("Build Verified"));

    press_test_id(&mut app, &mut headless, "ks-nav-layout", 12);
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("1,000 Variable-Height Rows"));
    press_test_id(&mut app, &mut headless, "ks-vl-jump-500", 13);
    assert!(headless.render_ascii_tree(app.surface().store()).contains("Row #500"));

    // Motion + Canvas + ErrorBoundary trigger & Retry recovery!
    press_test_id(&mut app, &mut headless, "ks-nav-motion", 14);
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("UiErrorBoundary Subtree Isolation"));
    press_test_id(&mut app, &mut headless, "ks-trigger-error", 15);
    let err_tree = headless.render_ascii_tree(app.surface().store());
    assert!(
        err_tree.contains("Subtree Error Caught"),
        "expected error boundary fallback, got:\n{err_tree}"
    );
    assert!(err_tree.contains("Origin:"));
    // Sibling gallery chrome stayed alive.
    assert!(err_tree.contains("NV Kitchen Sink"));

    press_test_id(&mut app, &mut headless, "ks-error-boundary-retry", 16);
    let recovered_tree = headless.render_ascii_tree(app.surface().store());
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

    let inc_id = rep1
        .store()
        .get_by_test_id("ks-counter-inc")
        .expect("exactly one node with this test_id");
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
    assert!(rep2
        .backend()
        .render_ascii_tree(rep2.store())
        .contains("Count: 1"));
}

#[test]
fn tier2_cdylib_hotswap_preserves_state_across_generations() {
    let root = find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("workspace root");
    let dylib_path = build_workspace_cdylib(&root, "nativeview-example-kitchen-sink").expect("nativeview-example-kitchen-sink cdylib");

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

    let mut inst =
        HotAppInstance::load(&dylib_path, SurfaceId::ROOT, 1, None).expect("load gen 1");
    let frame1 = inst.render(FrameId(1));
    rep.submit_nv02_frame(frame1).unwrap();
    assert!(rep
        .backend()
        .render_ascii_tree(rep.store())
        .contains("Count: 0"));

    let inc_node = rep
        .store()
        .get_by_test_id("ks-counter-inc")
        .expect("exactly one node with this test_id");
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(SurfaceId::ROOT, inc_node, TimestampUs(1000), 10.0, 10.0);

    assert!(inst.dispatch_events(press_ev.as_validated()));
    let f2 = inst.render(FrameId(2));
    rep.submit_nv02_frame(f2).unwrap();
    assert!(inst.dispatch_events(press_ev.as_validated()));
    let f3 = inst.render(FrameId(3));
    rep.submit_nv02_frame(f3).unwrap();
    assert!(rep
        .backend()
        .render_ascii_tree(rep.store())
        .contains("Count: 2"));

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
        rep2.backend()
            .render_ascii_tree(rep2.store())
            .contains("Count: 2"),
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

    let layout_tab = rep2
        .store()
        .get_by_test_id("ks-nav-layout")
        .expect("exactly one node with this test_id");
    let mut nav_ev = EventBatchBuf::new();
    nav_ev.push_press(SurfaceId::ROOT, layout_tab, TimestampUs(4_000), 4.0, 4.0);
    assert!(inst.dispatch_events(nav_ev.as_validated()));
    rep2.submit_nv02_frame(inst.render(FrameId(5))).unwrap();
    let kav_before = rep2
        .store()
        .get_by_test_id("ks-keyboard-avoiding")
        .expect("exactly one node with this test_id");
    assert_eq!(
        rep2.store()
            .row::<Layout>(kav_before)
            .padding_bottom()
            .value(),
        0.0
    );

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

    // Safe-area push alone (without keyboard): shell already consumed SafeAreaEdges::ALL around
    // gallery content, so `KeyboardAvoidingView` must NOT double-pad `safe.bottom` (`0.0`).
    rep2.submit_nv02_frame(inst.render(FrameId(6))).unwrap();
    let kav_safe_only = rep2
        .store()
        .get_by_test_id("ks-keyboard-avoiding")
        .expect("exactly one node with this test_id");
    assert_eq!(
        rep2.store()
            .row::<Layout>(kav_safe_only)
            .padding_bottom()
            .value(),
        0.0,
        "KeyboardAvoidingView must not double-pad shell-consumed safe-area bottom"
    );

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

    rep2.submit_nv02_frame(inst.render(FrameId(7))).unwrap();
    let kav_after = rep2
        .store()
        .get_by_test_id("ks-keyboard-avoiding")
        .expect("exactly one node with this test_id");
    assert_eq!(
        rep2.store()
            .row::<Layout>(kav_after)
            .padding_bottom()
            .value(),
        300.0,
        "KeyboardAvoidingView padding_bottom must track live C ABI KeyboardInsets"
    );
    let tree_after = rep2.backend().render_ascii_tree(rep2.store());
    // Diagnostics readout reports raw window `SafeArea` (`use_window_safe_area_insets()`) while
    // `KeyboardAvoidingView` tracks live `KB: 300dp` without double-padding shell-consumed edges.
    assert!(
        tree_after.contains("KB: 300dp")
            && tree_after.contains("SafeArea: T=48 R=0 B=34 L=0")
            && tree_after.contains("Effective bottom: 300dp"),
        "expected live C ABI inset readout in tree:\n{tree_after}"
    );
}

#[test]
fn kitchen_sink_3d_card_flip_skia_backface_hit_test_and_reduced_motion() {
    use nativeview_abi::ColorRgba;
    use nativeview_backend_skia::PixelBuffer;
    use nativeview_test_support::text::{test_id_text, TextScope};

    let mut app = create_surface(SurfaceId::ROOT);
    let mut skia = SkiaBackend::new();
    register_all_skia_systems(&mut skia);
    // High enough for the whole page down to the card, so that nothing has to scroll.
    let (w, h) = (1180u32, 4800u32);
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );

    let mut frame = 1u64;
    let commit = |app: &mut nativeview_app::ReactiveRuntimeApp,
                  skia: &mut SkiaBackend,
                  frame: &mut u64| {
        app.reconcile(FrameId(*frame));
        *frame += 1;
        skia.commit(app.surface().store(), app.surface().last_changes())
            .expect("skia commit");
    };
    let press_id = |app: &mut nativeview_app::ReactiveRuntimeApp,
                    skia: &mut SkiaBackend,
                    test_id: &str,
                    frame: &mut u64| {
        let id = app
            .surface()
            .store()
            .get_by_test_id(test_id)
            .unwrap_or_else(|e| panic!("missing test_id {test_id}: {e:?}"));
        let rect = skia.layout_of(id).unwrap_or_default();
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            id,
            TimestampUs(*frame * 16_000),
            rect.x + 2.0,
            rect.y + 2.0,
        );
        assert!(app.dispatch_events(batch.as_validated()));
        commit(app, skia, frame);
    };

    commit(&mut app, &mut skia, &mut frame);
    // Navigate to Motion section where Transform3DCard lives.
    press_id(&mut app, &mut skia, "ks-nav-motion", &mut frame);

    let stage = app
        .surface()
        .store()
        .get_by_test_id("ks-3d-flip-stage")
        .expect("ks-3d-flip-stage");
    let front_btn = app
        .surface()
        .store()
        .get_by_test_id("ks-3d-front-action")
        .expect("ks-3d-front-action");
    let back_btn = app
        .surface()
        .store()
        .get_by_test_id("ks-3d-back-action")
        .expect("ks-3d-back-action");
    let stage_rect = skia.layout_of(stage).expect("stage layout");
    let front_rect = skia.layout_of(front_btn).expect("front button layout");
    let back_rect = skia.layout_of(back_btn).expect("back button layout");
    assert!(
        stage_rect.y + stage_rect.height <= h as f32,
        "the page above the card has outgrown the window of this test: {stage_rect:?}"
    );

    let dump_crop = |skia: &mut SkiaBackend, name: &str| {
        if let Ok(dir) = std::env::var("NV_DUMP_3D_SCREENSHOTS") {
            let _ = std::fs::create_dir_all(&dir);
            let mut buf = PixelBuffer::new(w, h);
            skia.rasterize(&mut buf, ColorRgba::rgb(24, 24, 27));
            let card_node = skia.layout_of(stage).unwrap_or(stage_rect);
            let x0 = (card_node.x - 40.0).max(0.0) as u32;
            let y0 = (card_node.y - 80.0).max(0.0) as u32;
            let cw = 720u32.min(w.saturating_sub(x0));
            let ch = 360u32.min(h.saturating_sub(y0));
            let mut ppm = format!("P6\n{cw} {ch}\n255\n").into_bytes();
            let px = buf.pixels();
            for y in y0..(y0 + ch) {
                for x in x0..(x0 + cw) {
                    let c = px[(y * w + x) as usize];
                    ppm.push(((c >> 16) & 0xFF) as u8);
                    ppm.push(((c >> 8) & 0xFF) as u8);
                    ppm.push((c & 0xFF) as u8);
                }
            }
            let _ = std::fs::write(format!("{dir}/{name}.ppm"), ppm);
        }
    };

    dump_crop(&mut skia, "skia_0deg");

    // At 0deg, clicking Front Action coordinates hits Front Action (not Back Action).
    let fx = front_rect.x + front_rect.width * 0.5;
    let fy = front_rect.y + front_rect.height * 0.5;
    let hit0 = skia
        .hit_test(app.surface().store(), fx, fy)
        .expect("hit at 0deg");
    assert!(
        hit0 == front_btn || app.surface().store().parent(hit0) == Some(front_btn),
        "0deg must hit Front Action (got {hit0:?}, front={front_btn:?}, back={back_btn:?})"
    );
    press_id(&mut app, &mut skia, "ks-3d-front-action", &mut frame);
    assert!(
        test_id_text(app.surface().store(), "ks-3d-hit-readout", TextScope::All)
            .contains("Front clicks: 1")
    );

    // Mid-flip 45deg: dump foreshortened screenshot.
    press_id(&mut app, &mut skia, "ks-3d-angle-45", &mut frame);
    dump_crop(&mut skia, "skia_45deg");

    // Flipped 180deg: dump screenshot and hit-test Back Action button coordinates!
    press_id(&mut app, &mut skia, "ks-3d-angle-180", &mut frame);
    dump_crop(&mut skia, "skia_180deg");

    let bx = back_rect.x + back_rect.width * 0.5;
    let by = back_rect.y + back_rect.height * 0.5;
    let hit180 = skia
        .hit_test(app.surface().store(), bx, by)
        .expect("hit at 180deg");
    assert!(
        hit180 == back_btn || app.surface().store().parent(hit180) == Some(back_btn),
        "180deg must hit Back Action with Front culled (got {hit180:?}, front={front_btn:?}, back={back_btn:?})"
    );
    press_id(&mut app, &mut skia, "ks-3d-back-action", &mut frame);
    let readout = test_id_text(app.surface().store(), "ks-3d-hit-readout", TextScope::All);
    assert!(
        readout.contains("Front clicks: 1") && readout.contains("Back clicks: 1"),
        "expected Front=1, Back=1 after flipped click; got: {readout}"
    );

    // Reduced-motion mode switches to flat cross-fade without 3D rotation.
    press_id(&mut app, &mut skia, "ks-workbench-toggle", &mut frame);
    press_id(&mut app, &mut skia, "ks-reduced-motion-toggle", &mut frame);
    press_id(&mut app, &mut skia, "ks-workbench-toggle", &mut frame);
    let rm_readout = test_id_text(app.surface().store(), "ks-3d-hit-readout", TextScope::All);
    assert!(
        rm_readout.contains("reduced-motion cross-fade"),
        "expected reduced-motion cross-fade label, got: {rm_readout}"
    );
    dump_crop(&mut skia, "skia_reduced_motion");
}

#[test]
fn toolbar_motion_tracks_runtime_and_workbench_preferences() {
    use nativeview_motion::{Motion, Transitions};
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut backend = HeadlessBackend::new();
    let mut verify = |module: &mut KitchenSinkModule, frame, reduced| {
        module
            .commit_to(FrameId(frame), &mut backend)
            .expect("commit");
        let store = module.surface().store();
        for name in ["ks-sidebar-toggle", "ks-workbench-toggle"] {
            let node = store.get_by_test_id(name).expect("toolbar control");
            let list = store
                .resource::<Transitions>(store.row::<Motion>(node).transitions())
                .expect("theme transitions");
            assert!(list.iter().next().is_some());
            assert!(
                list.iter().all(|t| (t.duration_ms.0 == 0) == reduced),
                "{name} uses the theme fast duration"
            );
        }
    };
    verify(&mut module, 1, false);
    module.runtime_app_mut().set_reduced_motion(true);
    verify(&mut module, 2, true);
    module.update_state(|s| {
        s.reduced_motion = true;
        true
    });
    module.runtime_app_mut().set_reduced_motion(false);
    verify(&mut module, 3, true);
    module.update_state(|s| {
        s.reduced_motion = false;
        true
    });
    verify(&mut module, 4, false);
}
