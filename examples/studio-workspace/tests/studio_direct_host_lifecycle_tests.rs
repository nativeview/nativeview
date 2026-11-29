//! Studio Slice 1 Direct-FFI host lifecycle: real `CAbiAppAdapter` round trip, unbind / host swap cleanup, and idempotent rebinds.

#![cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]

mod common;
mod direct_services;

use direct_services::*;

nve_engine::export_nve_app!(StudioWorkspaceModule, symbol = nve_studio_cabi_direct_test_iface);

unsafe extern "C" {
    fn nve_studio_cabi_direct_test_iface(id: InterfaceId) -> *const c_void;
}

#[test]
fn cabi_app_adapter_full_round_trip_system_env_frame1_linking_menu_and_async_fs() {
    register_studio_tables();
    let (light_theme, de_locale) = sample_light_de_theme_locale();
    let host = FullMockDirectEnv::new(light_theme, de_locale);
    host.linking
        .set_initial_url(Some("nve-studio://doc/2".into()));

    // SAFETY: `nve_studio_cabi_direct_test_iface` is statically linked by `export_nve_app!`.
    let mut app = unsafe {
        CAbiAppAdapter::from_get_interface(nve_studio_cabi_direct_test_iface, SurfaceId::ROOT)
    }
    .expect("CAbiAppAdapter must bind exported StudioWorkspaceModule");

    // Bind BEFORE Frame 1: Frame 1 must paint Light | de-DE (NOT clobbered by ServiceSlots)
    // and open Doc #2 from launch `initial_url()`.
    app.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let AppFrame::Wire(f1) = app.render_frame(FrameId(1)) else {
        panic!("expected NVE2 wire frame");
    };
    rep.submit_nve2_frame(f1).expect("frame 1");
    let tree1 = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree1.contains("Light | de-DE"),
        "Frame 1 must reflect bound Direct-FFI SystemEnv (not ServiceSlots):\n{tree1}"
    );
    assert!(
        tree1.contains("Release Checklist: v1.0"),
        "Frame 1 must route to initial_url nve-studio://doc/2:\n{tree1}"
    );
    assert!(
        !host.menu.app_menu().is_empty(),
        "binding Direct-FFI desktop-menu host must install Studio app menu"
    );

    // Live theme + locale push events over C ABI (`NVE_IFACE_DIRECT_HOST = 6`).
    let (dark_theme, _) = sample_dark_en_theme_locale();
    assert!(app.dispatch_direct_event(
        NVE_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        &dark_theme.to_repr_c_bytes(),
    ));
    let fr_bytes = encode_locale_changed_event(&LocaleSnapshot {
        tag: "fr-FR".into(),
        language: "fr".into(),
        region: "FR".into(),
        text_direction: TextDirection::Ltr,
        uses_24h_clock: true,
        timezone: "Europe/Paris".into(),
    })
    .expect("encode fr locale");
    assert!(app.dispatch_direct_event(
        NVE_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_LOCALE_CHANGED,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        &fr_bytes,
    ));

    // Menu action + unknown menu ID rejection over C ABI.
    assert!(app.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_VIEW_WORKBENCH),
    ));
    assert!(
        !app.dispatch_direct_event(
            NVE_MOD_DESKTOP_MENU_SERVICE_ID,
            EVENT_MENU_ACTION,
            0,
            &encode_menu_action(99_999),
        ),
        "unknown menu ID must return false"
    );

    // Live deep-link event + duplicate no-op + unmatched URL rejection over C ABI. Hosts enqueue
    // every URL before emitting `url_received`, which only wakes the drain.
    let link_payload = encode_url_received_payload("nve-studio://channel/design").expect("url");
    host.linking.enqueue_pending_url("nve-studio://channel/design").expect("enqueue");
    assert!(app.dispatch_direct_event(
        NVE_MOD_LINKING_SERVICE_ID,
        EVENT_URL_RECEIVED,
        0,
        &link_payload,
    ));
    assert!(
        !app.dispatch_direct_event(
            NVE_MOD_LINKING_SERVICE_ID,
            EVENT_URL_RECEIVED,
            0,
            &link_payload,
        ),
        "a wake-up with an already-drained queue must return false (no wasted frame)"
    );
    let external_payload = encode_url_received_payload("https://example.com/nope").expect("ext");
    host.linking.enqueue_pending_url("https://example.com/nope").expect("enqueue");
    assert!(
        !app.dispatch_direct_event(
            NVE_MOD_LINKING_SERVICE_ID,
            EVENT_URL_RECEIVED,
            0,
            &external_payload,
        ),
        "non-Studio URL must return false"
    );

    // Trigger async Markdown import via desktop menu action across the C ABI!
    let dir = unique_test_dir("cabi-import");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let md_path = dir.join("cabi-note.md");
    std::fs::write(&md_path, "# C-ABI Imported Spec\n\n- [x] Verified across FFI\n")
        .expect("write md");
    let _ = app.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), 1);
    assert!(host.fs.complete_next_pick(Ok(vec![md_path.to_string_lossy().into_owned()])));
    let completions = host.async_host.drain_completions();
    assert_eq!(completions.len(), 1);
    let (local_id, st, payload) = &completions[0];
    assert!(app.dispatch_direct_completion(*local_id, *st, payload));

    let AppFrame::Wire(f2) = app.render_frame(FrameId(2)) else {
        panic!("expected NVE2 wire frame 2");
    };
    rep.submit_nve2_frame(f2).expect("frame 2");
    let tree2 = rep.backend().render_ascii_tree(rep.store());
    assert!(tree2.contains("Dark | fr-FR"), "expected updated Dark | fr-FR:\n{tree2}");
    assert!(
        tree2.contains("C-ABI Imported Spec"),
        "expected imported Markdown doc rendered after C-ABI async completion:\n{tree2}"
    );
    let haptics_log = host.haptics.log();
    assert!(
        haptics_log.contains(&RecordedHaptic::Notification(NotificationHaptic::Success)),
        "expected #[batchable] confirm haptic batch after C-ABI import: {haptics_log:?}"
    );

    app.bind_direct_host(None);
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn p1_1_host_unbind_with_closed_panel_and_host_swap_clears_auth_token_and_repaints() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host_a = FullMockDirectEnv::new(theme, locale.clone());
    let host_b = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    assert!(!module.bind_direct_host_sync(None));
    let _ = module.bind_direct_host_sync(Some(host_a.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);

    // Save a secret under Host A, then close StudioPanel so `KeychainSyncRow` is unmounted.
    press_test_id(&mut module, &mut rep, "keychain-edit-btn", &mut frame_no);
    type_test_id(&mut module, &mut rep, "keychain-token-input", "secret-host-a", &mut frame_no);
    press_test_id(&mut module, &mut rep, "keychain-save-btn", &mut frame_no);
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    assert!(
        SemanticTree::new(module.surface().store()).find_by_test_id("sync-keychain-status").is_none(),
        "StudioPanel must be closed before testing unbind cleanup"
    );

    // (a) Unbind with StudioPanel closed: must return true AND clear auth_token BEFORE any render!
    assert!(
        module.bind_direct_host_sync(None),
        "unbinding a bound mounted surface must return true so leaves repaint"
    );
    let has_tok_after_unbind = module
        .surface_mut()
        .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token());
    assert!(
        !has_tok_after_unbind,
        "auth_token must be cleared synchronously on unbind even when StudioPanel is closed"
    );
    assert!(
        !module.bind_direct_host_sync(None),
        "second idempotent unbind must return false"
    );

    // (b) Re-open StudioPanel, bind Host A, save secret, then directly swap Host A -> Host B
    // (both supporting secure-store, identical theme/locale).
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    assert!(module.bind_direct_host_sync(Some(host_a.direct_env())));
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "keychain-edit-btn", &mut frame_no);
    type_test_id(&mut module, &mut rep, "keychain-token-input", "secret-host-a", &mut frame_no);
    press_test_id(&mut module, &mut rep, "keychain-save-btn", &mut frame_no);
    assert!(rep.backend().render_ascii_tree(rep.store()).contains("Keychain: Stored (13B)"));

    assert!(
        module.bind_direct_host_sync(Some(host_b.direct_env())),
        "direct Host A -> Host B swap on mounted surface must return true for repaint"
    );
    let has_tok_after_swap = module
        .surface_mut()
        .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token());
    assert!(
        !has_tok_after_swap,
        "Host A's auth_token must be cleared synchronously on Host A -> Host B swap"
    );
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    let tree_b = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree_b.contains("Keychain: Ready"),
        "KeychainSyncRow must reset from Stored to Ready after Host A -> Host B swap:\n{tree_b}"
    );

    // (c) Standalone DioxusSurface (bypassing StudioWorkspaceModule) clears token via
    // StudioDirectHostBridge even when StudioPanel is closed.
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    module.surface_mut().in_root_scope(|| {
        try_use_studio_sync()
            .expect("sync")
            .set_auth_token(Some("standalone-tok".into()));
    });
    assert!(module.surface_mut().bind_direct_host(Some(host_a.direct_env())));
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    let standalone_cleared = module
        .surface_mut()
        .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token());
    assert!(
        standalone_cleared,
        "StudioDirectHostBridge must clear auth_token on standalone DioxusSurface host swap"
    );

    let _ = module.bind_direct_host_sync(None);
}

#[test]
fn p1_2_idempotent_bind_preserves_inflight_fs_op_and_does_not_hijack_navigation() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    host.linking
        .set_initial_url(Some("nve-studio://doc/2".into()));
    let mut module = headless_module(SurfaceId::ROOT);
    let _ = module.bind_direct_host_sync(Some(host.direct_env()));
    assert_eq!(module.state_snapshot().current.active_view, ActiveView::Docs);

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);

    // User navigates to Board and kicks off an async Markdown import via menu.
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    assert_eq!(module.state_snapshot().current.active_view, ActiveView::Board);
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(module.surface().direct_host().local_async().len(), 1);

    // Idempotent re-bind with the exact same NveDirectHostEnv MUST NOT cancel in-flight ops,
    // MUST NOT hijack navigation back to initial_url, and MUST return false!
    assert!(
        !module.bind_direct_host_sync(Some(host.direct_env())),
        "idempotent bind_direct_host_sync(Some(same_env)) must return false"
    );
    assert!(
        host.async_host.cancelled_ids().is_empty(),
        "idempotent rebind must NOT abort live FsOpController ops"
    );
    assert_eq!(module.surface().direct_host().local_async().len(), 1);
    assert_eq!(
        module.state_snapshot().current.active_view,
        ActiveView::Board,
        "idempotent rebind must NOT hijack navigation back to initial_url"
    );

    // The preserved in-flight import still completes cleanly.
    let dir = unique_test_dir("idempotent-rebind");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let md_path = dir.join("kept.md");
    std::fs::write(&md_path, "# Survived Rebind\n\nStill alive.\n").expect("write");
    assert!(host
        .fs
        .complete_next_pick(Ok(vec![md_path.to_string_lossy().into_owned()])));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    assert_eq!(
        module.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("Survived Rebind")
    );

    let _ = module.bind_direct_host_sync(None);
    let _ = std::fs::remove_dir_all(&dir);
}

