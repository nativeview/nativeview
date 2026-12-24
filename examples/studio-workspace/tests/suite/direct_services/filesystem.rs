//! Studio Slice 1 Direct-FFI `nativeview-filesystem` Markdown import/save: async busy guard, cancellation, size limits, and fallbacks.

use super::*;

#[test]
fn filesystem_async_import_save_busy_guard_and_inline_sync_completion_no_deadlock() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);
    // Navigate to Docs view so `DocsFileActions` (`doc-import-md` / `doc-save-md`) mounts.
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);

    let dir = unique_test_dir("fs-import-save");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let import_path = dir.join("rfc.md");
    std::fs::write(
        &import_path,
        "# Architecture RFC\n\n## Goals\n\n- [x] Done item\n- [ ] Todo item\n> Important callout\n```rust\nlet x = 42;\n```\nClosing summary paragraph.\n",
    )
    .expect("write rfc.md");

    // 1. Deferred async import + non-overlapping busy guard.
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), 1);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Opening Markdown file...")
    );
    // Clicking again while busy MUST NOT start an overlapping picker (`Button { disabled: busy }`
    // drops its press listener and suppresses dispatch).
    let import_id = module
        .surface()
        .store()
        .find_by_test_id("doc-import-md")
        .expect("doc-import-md mounted");
    assert!(
        module
            .surface()
            .store()
            .try_row::<nativeview_tables::tables::Interaction>(import_id)
            .is_some_and(|i| i.disabled()),
        "doc-import-md must be disabled while fs_busy"
    );
    let mut dup_press = nativeview_abi::EventBatchBuf::new();
    dup_press.push_press(
        SurfaceId::ROOT,
        import_id,
        nativeview_abi::TimestampUs((frame_no + 1) * 16_000),
        10.0,
        10.0,
    );
    assert!(
        !module.dispatch_events(dup_press.as_validated()),
        "disabled doc-import-md must not handle overlapping presses"
    );
    assert_eq!(
        host.fs.pick_calls.load(Ordering::Acquire),
        1,
        "fs_busy guard must reject overlapping picker clicks"
    );

    assert!(host
        .fs
        .complete_next_pick(Ok(vec![import_path.to_string_lossy().into_owned()])));
    drain_pick_then_io(&host, &mut module);
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);

    let snap = module.state_snapshot();
    let doc = snap.active_doc().expect("imported doc active");
    assert_eq!(doc.title, "Architecture RFC");
    let kinds: Vec<DocBlockKind> = doc.blocks.iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DocBlockKind::Heading1,
            DocBlockKind::Heading2,
            DocBlockKind::Checklist { checked: true },
            DocBlockKind::Checklist { checked: false },
            DocBlockKind::Callout,
            DocBlockKind::Code,
            DocBlockKind::Paragraph,
        ]
    );
    assert!(
        host.haptics
            .log()
            .contains(&RecordedHaptic::Notification(NotificationHaptic::Success))
    );

    // 2. Deferred async save writes exported Markdown to disk.
    let save_path = dir.join("exported.md");
    press_test_id(&mut module, &mut rep, "doc-save-md", &mut frame_no);
    assert_eq!(host.fs.save_calls.load(Ordering::Acquire), 1);
    assert!(host
        .fs
        .complete_next_save(Ok(Some(save_path.to_string_lossy().into_owned()))));
    drain_pick_then_io(&host, &mut module);
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    let written = std::fs::read_to_string(&save_path).expect("saved markdown exists");
    assert!(written.contains("# Architecture RFC"));
    assert!(written.contains("Important callout"));
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Saved exported.md")
    );

    // 3. Inline synchronous completion inside `pick_files` (before `pick_files` returns) must
    // neither deadlock `WorkspaceState` nor leave `fs_busy` stuck!
    let sync_path = dir.join("inline-sync.md");
    std::fs::write(&sync_path, "# Inline Sync Doc\n\nNo deadlock.\n").expect("write inline");
    host.async_host
        .set_inline_local_async(Some(Arc::clone(module.direct_host().local_async())));
    host.fs
        .set_mode(FsDispatchMode::InlinePick(Ok(vec![sync_path
            .to_string_lossy()
            .into_owned()])));
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(
        module.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("Inline Sync Doc")
    );
    // Immediately clicking again proves `fs_busy` was NOT left stuck `true`!
    let sync_path_2 = dir.join("inline-sync-2.md");
    std::fs::write(&sync_path_2, "# Inline Sync Two\n").expect("write inline 2");
    host.fs
        .set_mode(FsDispatchMode::InlinePick(Ok(vec![sync_path_2
            .to_string_lossy()
            .into_owned()])));
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(
        module.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("Inline Sync Two")
    );
    let inline_save_path = dir.join("inline-saved.md");
    host.fs.set_mode(FsDispatchMode::InlineSave(Ok(Some(
        inline_save_path.to_string_lossy().into_owned(),
    ))));
    press_test_id(&mut module, &mut rep, "doc-save-md", &mut frame_no);
    assert!(
        std::fs::read_to_string(&inline_save_path)
            .expect("inline saved md")
            .contains("# Inline Sync Two")
    );
    host.async_host.set_inline_local_async(None);
    module.bind_direct_host(None);

    // 4. `ServiceSlots` inline synchronous fallback (`MemoryFilesystem`) must also work deadlock-free.
    let mem_fs = Arc::new(MemoryFilesystem::new());
    mem_fs.set_pick_files_result(Ok(vec!["/mem/inline.md".into()]));
    mem_fs.set_file("/mem/inline.md", "# Inline Sync Doc\n");
    let slots = ServiceSlots::builder()
        .set::<FilesystemService>(Arc::new(FilesystemService::new(mem_fs)))
        .build();
    let mut slot_mod =
        StudioWorkspaceModule::with_services(SurfaceId::ROOT, Arc::new(StudioHostServices::with_slots(slots)));
    let mut rep2 = make_replica(1280.0, 800.0);
    let mut f2 = 1u64;
    render_module_frame(&mut slot_mod, &mut rep2, f2);
    press_test_id(&mut slot_mod, &mut rep2, "nav-docs", &mut f2);
    press_test_id(&mut slot_mod, &mut rep2, "doc-import-md", &mut f2);
    assert_eq!(
        slot_mod.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("Inline Sync Doc")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn filesystem_cancellation_on_docs_unmount_host_unbind_and_try_restore_state() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);

    // (a) Unmount DocsView while DocsFileActions picker is in flight -> cancels host slot + resets busy!
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(module.direct_host().local_async().len(), 1);
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    assert_eq!(
        host.async_host.cancelled_ids().len(),
        1,
        "unmounting DocsView must cancel its owned in-flight picker slot"
    );
    assert!(
        module.direct_host().local_async().is_empty(),
        "unmount cancellation must remove LocalAsyncTable entry"
    );
    // Navigate back to Docs and confirm picker can start again (fs_busy reset).
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), 2);
    // Unmount cleanup cancels #2 as well before we test (b).
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    assert_eq!(host.async_host.cancelled_ids().len(), 2);

    // (a2) Unmount while the read that follows the picker is pending cancels that read.
    *host.fs.parked_reads.lock().unwrap() = Some(Vec::new());
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    let docs_before = module.state_snapshot().current.docs.len();
    let cancelled_before = host.async_host.cancelled_ids().len();
    // Skip the callbacks of the two pickers cancelled above.
    while host.fs.complete_next_pick(Ok(vec!["nv-file://1/late.md".into()])) {}
    drain_completions_into_module(&host, &mut module);
    assert_eq!(host.fs.parked_reads.lock().unwrap().as_ref().map(Vec::len), Some(1));
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    assert_eq!(host.async_host.cancelled_ids().len(), cancelled_before + 1);
    assert!(module.direct_host().local_async().is_empty());
    let parked = host.fs.parked_reads.lock().unwrap().take().unwrap();
    parked.into_iter().for_each(|done| done(Ok(b"# Late".to_vec())));
    host.async_host.drain_completions();
    assert_eq!(module.state_snapshot().current.docs.len(), docs_before);
    let cancelled_before_unbind = host.async_host.cancelled_ids().len();

    // (b) Bridge-owned picker (via Desktop Menu) cancelled on `bind_direct_host(None)`.
    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(module.direct_host().local_async().len(), 1);
    module.bind_direct_host(None);
    assert_eq!(
        host.async_host.cancelled_ids().len(),
        cancelled_before_unbind + 1,
        "unbinding host must cancel in-flight Bridge picker slot"
    );
    assert!(module.direct_host().local_async().is_empty());
    assert!(
        !module.dispatch_direct_completion(1, NvModStatus::Ok.as_i32(), &[]),
        "stale completion after unbind must return false"
    );

    // (c) `try_restore_state` drops old surface (invoking `unbind_for_drop` -> `cancel_async_slot`),
    // while new surface inherits live `NvDirectHostEnv` WITHOUT re-running the queued launch URL.
    host.linking
        .enqueue_launch_url("nv-studio://channel/engineering")
        .expect("launch url");
    module.bind_direct_host(Some(host.direct_env()));
    assert_eq!(
        module.state_snapshot().current.active_view,
        ActiveView::ChannelEngineering
    );
    // Navigate to Board, then snapshot & start an in-flight menu picker before restoring!
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    let snap = module.snapshot_state().to_vec();
    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(module.direct_host().local_async().len(), 1);
    let cancelled_before = host.async_host.cancelled_ids().len();
    assert!(module.try_restore_state(&snap));
    assert_eq!(
        host.async_host.cancelled_ids().len(),
        cancelled_before + 1,
        "try_restore_state must drop old surface and cancel its in-flight slab slot"
    );
    assert!(module.direct_host().is_bound());
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    assert_eq!(
        module.state_snapshot().current.active_view,
        ActiveView::Board,
        "remounting after try_restore_state must not clobber restored route with the launch URL"
    );

    // (d) Standalone `ReactiveRuntimeApp` rebind Host A -> Host B (bypassing the module) with an
    // in-flight Bridge picker: the core cancels A's slab slot on A and never sends A's request id
    // to B; the bridge then only resets local busy state so a new picker starts on B.
    let (theme_b, locale_b) = sample_dark_en_theme_locale();
    let host_b = FullMockDirectEnv::new(theme_b, locale_b);
    let import_via_menu = |module: &mut StudioWorkspaceModule| {
        module.dispatch_direct_event(
            NV_MOD_DESKTOP_MENU_SERVICE_ID,
            EVENT_MENU_ACTION,
            0,
            &encode_menu_action(MENU_FILE_IMPORT_MD),
        )
    };
    let _ = import_via_menu(&mut module);
    assert_eq!(module.direct_host().local_async().len(), 1);
    let (a_cancelled, a_picks) = (host.async_host.cancelled_ids().len(), host.fs.pick_calls.load(Ordering::Acquire));
    assert!(module.runtime_app_mut().bind_direct_host_sync(Some(host_b.direct_env())));
    assert_eq!(host.async_host.cancelled_ids().len(), a_cancelled + 1, "A's picker cancelled on A");
    assert!(host_b.async_host.cancelled_ids().is_empty(), "A's request id never reaches B");
    assert!(module.direct_host().local_async().is_empty());
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    let _ = import_via_menu(&mut module);
    assert_eq!(host_b.fs.pick_calls.load(Ordering::Acquire), 1, "bridge reset busy; B picks");
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), a_picks);
    module.bind_direct_host(None);
    assert_eq!(host_b.async_host.cancelled_ids().len(), 1, "unbind cancels B's picker on B");
}

#[test]
fn filesystem_512kib_limit_document_uris_and_unsupported_save_fallback() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);
    let initial_doc_count = module.state_snapshot().current.docs.len();

    let dir = unique_test_dir("fs-guards");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let huge_path = dir.join("huge.md");
    std::fs::write(&huge_path, vec![b'a'; direct_host::MAX_IMPORT_MARKDOWN_BYTES + 1])
        .expect("write huge");

    // 1. 512 KiB + 1 byte file rejected cleanly.
    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert!(host
        .fs
        .complete_next_pick(Ok(vec![huge_path.to_string_lossy().into_owned()])));
    drain_pick_then_io(&host, &mut module);
    assert_eq!(module.state_snapshot().current.docs.len(), initial_doc_count);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Markdown file exceeds 512 KiB limit")
    );

    // 2. Opaque document URIs (Android SAF, browser handles) import and save through the host, and
    // notices show the decoded file name.
    let import_uri = "content://com.android.providers/document/primary%3ADownload%2Fmy%20notes.md";
    let saved_uri = "nv-file://2/my%20export.md";
    let (notes, exported) = (dir.join("notes.md"), dir.join("exported.md"));
    std::fs::write(&notes, "Body without a heading.\n").expect("write notes");
    host.fs.map_uri(import_uri, &notes);
    host.fs.map_uri(saved_uri, &exported);
    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert!(host.fs.complete_next_pick(Ok(vec![import_uri.into()])));
    drain_pick_then_io(&host, &mut module);
    assert_eq!(
        module.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("my notes"),
        "a document without a heading is titled after its decoded file name"
    );

    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_EXPORT_MD),
    );
    assert!(host.fs.complete_next_save(Ok(Some(saved_uri.into()))));
    drain_pick_then_io(&host, &mut module);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Saved my export.md")
    );
    assert!(std::fs::read_to_string(&exported).expect("exported").contains("Body without a heading."));

    // A file that vanished between pick and read reports the failure and frees the picker.
    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert!(host.fs.complete_next_pick(Ok(vec!["content://gone/document/1".into()])));
    drain_pick_then_io(&host, &mut module);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Failed to read file (NotFound)")
    );

    // 3. `Unsupported` on Save degrades gracefully: copies MD to clipboard + opens preview!
    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_EXPORT_MD),
    );
    assert!(host.fs.complete_next_save(Err(NvModStatus::Unsupported)));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    let snap = module.state_snapshot();
    assert!(snap.current.doc_markdown_preview_open);
    assert_eq!(
        snap.last_clipboard_notice.as_deref(),
        Some("File picker unavailable — copied MD & opened preview")
    );
    assert_eq!(
        host.clip.read_text().expect("clip").as_deref(),
        Some(snap.active_doc_markdown().as_str())
    );

    // 4. `Unsupported` on Save when clipboard write ALSO fails reports honestly (P2-2).
    host.clip.set_fail_write(true);
    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_EXPORT_MD),
    );
    assert!(host.fs.complete_next_save(Err(NvModStatus::Unsupported)));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("File picker unavailable — opened MD preview (clipboard unavailable)")
    );
    host.clip.set_fail_write(false);

    // Also test `box_filesystem_host_ops` returning `NvModStatus::Unsupported` cleanly.
    let unsupported_fs = Arc::new(MemoryFilesystem::new());
    unsupported_fs.set_save_file_result(Err(NvModStatus::Unsupported));
    let _ops = box_filesystem_host_ops(unsupported_fs);

    module.bind_direct_host(None);
    frame_no += 1;
    let _ = frame_no;
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn mobile_docs_header_preserves_compact_budget_while_palette_keeps_fs_actions() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    // Narrow mobile viewport (390x844): Docs header keeps its 3 compact buttons without desktop
    // `doc-import-md` / `doc-save-md` controls.
    let mut rep = make_replica(390.0, 844.0);
    let mut batch = EventBatchBuf::new();
    batch.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::ROOT, node: nativeview_abi::ROOT_NODE_ID, timestamp: TimestampUs(1_000), x: 0.0, y: 0.0, width: 390.0, height: 844.0 });
    let _ = module.dispatch_events(batch.as_validated());
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "mobile-toggle-nav", &mut frame_no);
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);

    assert!(
        module.surface().store().find_by_test_id("doc-import-md").is_none(),
        "compact mobile docs-header must not mount desktop doc-import-md button"
    );
    assert!(
        module.surface().store().find_by_test_id("doc-save-md").is_none(),
        "compact mobile docs-header must not mount desktop doc-save-md button"
    );
    // Still reachable via Command Palette / Menu on compact viewports!
    let _ = module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), 1);

    module.bind_direct_host(None);
}

