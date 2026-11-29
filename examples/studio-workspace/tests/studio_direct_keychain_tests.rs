//! Studio Slice 1 Direct-FFI `nve-secure-store` Keychain row: zero startup probe, save/load/clear, and error paths.

#![cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]

mod common;
mod direct_services;

use direct_services::*;

#[test]
fn keychain_zero_startup_probe_masked_save_load_clear_and_zero_plaintext_leak() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale.clone());
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);

    // 1. ZERO startup `get(...)` call; UI reports `"Keychain: Ready"`.
    assert_eq!(
        host.secure.get_calls.load(Ordering::Acquire),
        0,
        "booting Studio must NEVER call secure_store.get() eagerly"
    );
    let tree1 = rep.backend().render_ascii_tree(rep.store());
    assert!(tree1.contains("Keychain: Ready"), "expected Keychain: Ready:\n{tree1}");

    // 2. Open masked editor, verify `TextInput.secure == true`, save token, verify zero plaintext leak!
    press_test_id(&mut module, &mut rep, "keychain-edit-btn", &mut frame_no);
    let input_id =
        SemanticTree::new(module.surface().store()).find_by_test_id("keychain-token-input").expect("token input");
    let ti = module
        .surface()
        .store()
        .try_row::<TextInput>(input_id)
        .expect("TextInput row");
    assert!(ti.secure(), "keychain-token-input MUST set secure: true");

    let secret = "tok-secret-999";
    type_test_id(&mut module, &mut rep, "keychain-token-input", secret, &mut frame_no);
    press_test_id(&mut module, &mut rep, "keychain-save-btn", &mut frame_no);

    assert_eq!(
        host.secure.peek(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT),
        Some(secret.as_bytes().to_vec())
    );
    let (has_tok, tok_len) = module.surface_mut().in_root_scope(|| {
        let ctrl = try_use_studio_sync().expect("StudioSyncController mounted");
        (ctrl.has_auth_token(), ctrl.auth_token_len())
    });
    assert!(has_tok && tok_len == Some(secret.len()));
    let tree_saved = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree_saved.contains("Keychain: Stored (14B)"),
        "expected Stored (14B):\n{tree_saved}"
    );
    assert!(
        !tree_saved.contains(secret),
        "rendered UI tree must NEVER contain plaintext secret"
    );
    let snap_bytes = module.snapshot_state().to_vec();
    assert!(
        !snap_bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
        "persisted WorkspaceState snapshot must NEVER contain plaintext secret"
    );

    // Toggling the Studio inspector panel off and back on keeps the in-memory token without `get()`.
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    assert_eq!(host.secure.get_calls.load(Ordering::Acquire), 0);
    let tree_reopen = rep.backend().render_ascii_tree(rep.store());
    assert!(tree_reopen.contains("Keychain: Stored (14B)"));

    // 3. Clear deletes from Keychain and clears in-memory controller.
    press_test_id(&mut module, &mut rep, "keychain-clear-btn", &mut frame_no);
    assert_eq!(
        host.secure.peek(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT),
        None
    );
    let has_tok_after_clear = module
        .surface_mut()
        .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token());
    assert!(!has_tok_after_clear);
    let tree_cleared = rep.backend().render_ascii_tree(rep.store());
    assert!(tree_cleared.contains("Keychain: Empty"));

    // 4. Fresh module with pre-seeded Keychain secret: 0 startup `get()`, then lazy `"Load Token"`.
    let host2 = FullMockDirectEnv::new(theme, locale);
    let seeded = "preseeded-key-42";
    host2
        .secure
        .seed(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, seeded.as_bytes());
    let mut mod2 = headless_module(SurfaceId::ROOT);
    mod2.bind_direct_host(Some(host2.direct_env()));
    let mut rep2 = make_replica(1280.0, 800.0);
    let mut f2 = 1u64;
    render_module_frame(&mut mod2, &mut rep2, f2);
    assert_eq!(host2.secure.get_calls.load(Ordering::Acquire), 0);
    assert!(rep2.backend().render_ascii_tree(rep2.store()).contains("Keychain: Ready"));

    press_test_id(&mut mod2, &mut rep2, "keychain-load-btn", &mut f2);
    assert_eq!(host2.secure.get_calls.load(Ordering::Acquire), 1);
    let loaded_ok = mod2
        .surface_mut()
        .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token());
    assert!(loaded_ok);
    let tree_loaded = rep2.backend().render_ascii_tree(rep2.store());
    assert!(tree_loaded.contains("Keychain: Stored (16B)"));
    assert!(!tree_loaded.contains(seeded));
    let snap2 = mod2.snapshot_state().to_vec();
    assert!(!snap2.windows(seeded.len()).any(|w| w == seeded.as_bytes()));

    // 5. Unbound host cleanly reports `"Keychain: Unavailable"` and clears volatile auth token.
    mod2.bind_direct_host(None);
    f2 += 1;
    render_module_frame(&mut mod2, &mut rep2, f2);
    assert!(rep2.backend().render_ascii_tree(rep2.store()).contains("Keychain: Unavailable"));
    let cleared_on_unbind = mod2
        .surface_mut()
        .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token());
    assert!(cleared_on_unbind);
    assert!(matches!(
        direct_host::secure_store_set(
            Some(mod2.surface().direct_host()),
            Some(mod2.host_services().slots()),
            b"blocked",
        ),
        Err(ServiceError::Unsupported)
    ));

    module.bind_direct_host(None);
}


#[test]
fn p1_3_keychain_delete_error_and_load_invalid_utf8_or_empty_bytes() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale.clone());
    let mut module = headless_module(SurfaceId::ROOT);
    let _ = module.bind_direct_host_sync(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);

    // (a) Failed `secure_store_delete` (IoError) must keep Stored status & volatile token honestly.
    press_test_id(&mut module, &mut rep, "keychain-edit-btn", &mut frame_no);
    type_test_id(&mut module, &mut rep, "keychain-token-input", "tok-keep-me", &mut frame_no);
    press_test_id(&mut module, &mut rep, "keychain-save-btn", &mut frame_no);
    host.secure
        .set_fail_delete(Some(ServiceError::IoError("keychain locked".into())));
    press_test_id(&mut module, &mut rep, "keychain-clear-btn", &mut frame_no);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Keychain clear failed")
    );
    assert!(
        rep.backend()
            .render_ascii_tree(rep.store())
            .contains("Keychain: Stored (11B)"),
        "failed delete must NOT transition status to Empty"
    );
    assert!(
        module
            .surface_mut()
            .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token())
    );

    // `Err(ServiceError::Unsupported)` on delete transitions cleanly to Unavailable + clears token.
    host.secure.set_fail_delete(Some(ServiceError::Unsupported));
    press_test_id(&mut module, &mut rep, "keychain-clear-btn", &mut frame_no);
    assert!(
        rep.backend()
            .render_ascii_tree(rep.store())
            .contains("Keychain: Unavailable")
    );
    assert!(
        module
            .surface_mut()
            .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token())
    );

    // (b) Invalid UTF-8 bytes on `Load Token`: scrubs bytes, does NOT set Stored, reports honestly.
    let host_utf8 = FullMockDirectEnv::new(theme, locale.clone());
    host_utf8
        .secure
        .seed(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, &[0xFF, 0xFE, 0x80]);
    let mut mod_utf8 = headless_module(SurfaceId::ROOT);
    let _ = mod_utf8.bind_direct_host_sync(Some(host_utf8.direct_env()));
    let mut rep_utf8 = make_replica(1280.0, 800.0);
    let mut f_utf8 = 1u64;
    render_module_frame(&mut mod_utf8, &mut rep_utf8, f_utf8);
    press_test_id(&mut mod_utf8, &mut rep_utf8, "keychain-load-btn", &mut f_utf8);
    assert_eq!(
        mod_utf8.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Keychain token is not valid UTF-8")
    );
    assert!(
        rep_utf8
            .backend()
            .render_ascii_tree(rep_utf8.store())
            .contains("Keychain: Ready")
    );
    assert!(
        mod_utf8
            .surface_mut()
            .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token())
    );

    // (c) Empty bytes `&[]` on `Load Token`: treated as Empty, not Stored (0B).
    let host_empty = FullMockDirectEnv::new(theme, locale);
    host_empty
        .secure
        .seed(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, &[]);
    let mut mod_empty = headless_module(SurfaceId::ROOT);
    let _ = mod_empty.bind_direct_host_sync(Some(host_empty.direct_env()));
    let mut rep_empty = make_replica(1280.0, 800.0);
    let mut f_empty = 1u64;
    render_module_frame(&mut mod_empty, &mut rep_empty, f_empty);
    press_test_id(&mut mod_empty, &mut rep_empty, "keychain-load-btn", &mut f_empty);
    assert_eq!(
        mod_empty.state_snapshot().last_clipboard_notice.as_deref(),
        Some("No Keychain token stored")
    );
    assert!(
        rep_empty
            .backend()
            .render_ascii_tree(rep_empty.store())
            .contains("Keychain: Empty")
    );
    assert!(
        mod_empty
            .surface_mut()
            .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token())
    );

    let _ = module.bind_direct_host_sync(None);
    let _ = mod_utf8.bind_direct_host_sync(None);
    let _ = mod_empty.bind_direct_host_sync(None);
}
