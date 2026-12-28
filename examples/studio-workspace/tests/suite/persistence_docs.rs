use crate::common::{self, MultiBackendHarness, live_node_ids, register_studio_tables, unique_test_dir};
use nativeview_abi::xxh64;
use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, NvMapEntry, NvPropsRef, NvValue, SurfaceId, TimestampUs,
    ROOT_NODE_ID,
};
use nativeview_canvas::{Canvas, CanvasOpRef, DrawList};
use nativeview_image::{Image, ImageFit, ImageSrc, ImageSrcView};
use nativeview_text_input::{TextInput, TextInputEvent};
use nativeview_engine::NvApp;
use nativeview_store::wire::WireDecoder;
use nativeview_store::{ChangeSet, FlatResource, NodeStore, ValidatedWords};
use nativeview_studio_workspace_app::{
    AccentTheme, ActiveView, ChannelKind, StudioCornerRadius, DensityMode, DocBlockKind,
    HOST_SURFACES, PersistConfig, STATE_FILE_NAME, StudioWorkspaceModule,
    WORKSPACE_SNAPSHOT_MAGIC, WORKSPACE_SNAPSHOT_VERSION, WorkbenchPreset, WorkspaceState,
    WorkspaceStore,
};

#[test]
fn command_buffer_emits_real_image_text_input_and_skia_canvas_with_flat_draw_list() {
    let mut h = MultiBackendHarness::new(960.0, 640.0);
    let store = h.surface.surface().store();

    let board_images: Vec<_> = live_node_ids(store)
        .into_iter()
        .filter_map(|id| store.try_row::<Image>(id).map(|row| (id, row)))
        .collect();
    assert!(
        board_images.len() >= 4,
        "expected PNG Image avatars on every issue card, got {}",
        board_images.len()
    );
    for (_, img) in &board_images {
        match store.resource::<ImageSrc>(img.src()) {
            Some(ImageSrcView::Url(src)) => {
                assert!(
                    src.starts_with("data:image/png;base64,"),
                    "expected PNG data URI src, got {src}"
                );
            }
            other => panic!("missing Image src resource: {other:?}"),
        }
        assert_eq!(img.fit(), ImageFit::Cover);
    }

    let board_inputs: Vec<_> = live_node_ids(store)
        .into_iter()
        .filter_map(|id| store.try_row::<TextInput>(id).map(|row| (id, row)))
        .collect();
    assert!(
        board_inputs.len() >= 2,
        "expected search + custom task TextInputs on Board, got {}",
        board_inputs.len()
    );
    for (_id, inp) in &board_inputs {
        assert!(
            inp.listeners().contains(TextInputEvent::Change),
            "TextInput must subscribe to TextInputEvent::Change"
        );
        assert!(!inp.placeholder().is_empty());
    }

    let html_board = h.html();
    assert!(html_board.contains("<img "));
    assert!(html_board.contains("<input "));

    h.press("nav-metrics");
    let canvas_id = h
        .find_by_test_id("metrics-sparkline-canvas")
        .expect("Canvas node in Metrics view");
    let canvas_row = h
        .surface
        .surface()
        .store()
        .try_row::<Canvas>(canvas_id)
        .expect("Canvas table row");
    let dl = h
        .surface
        .surface()
        .store()
        .resource::<DrawList>(canvas_row.draw_list())
        .expect("Canvas DrawList resource");
    assert!(
        dl.ops()
            .any(|op| matches!(op, CanvasOpRef::StrokePolyline { points, .. } if points.len() >= 8)),
        "expected telemetry StrokePolyline op in Canvas draw list, got {} ops",
        dl.len()
    );
    let mut flat_words = Vec::new();
    assert!(dl.to_owned().write_words(&mut flat_words));
    let validated = ValidatedWords::<DrawList>::try_new(&flat_words).expect("valid flat DrawList");
    assert!(DrawList::view(validated).len() >= 7);
    assert!(h.html().contains("<canvas "));

    // Verify NV02 wire roundtrip of the Canvas + DrawList resource through StudioWorkspaceModule.
    register_studio_tables();
    let mut app = common::headless_module(SurfaceId::ROOT);
    let metrics_entries = [NvMapEntry::new("view", NvValue::from_str("metrics"))];
    // SAFETY: `metrics_entries` outlives the synchronous `set_props` call.
    assert!(app.set_props(unsafe { NvPropsRef::from_slice(&metrics_entries) }));
    let wire_bytes = app.render(FrameId(1)).to_vec();

    let mut replica = NodeStore::replica();
    let mut decoder = WireDecoder::default();
    let mut changes = ChangeSet::default();
    let mut tx = replica.tx();
    decoder
        .apply(&mut tx, &wire_bytes)
        .expect("decode metrics NV02");
    tx.commit_into(&mut changes);

    let saw_canvas = live_node_ids(&replica).into_iter().any(|id| {
        replica
            .try_row::<Canvas>(id)
            .and_then(|c| replica.resource::<DrawList>(c.draw_list()))
            .is_some_and(|list| list.len() >= 7)
    });
    assert!(
        saw_canvas,
        "expected Canvas with >=7 DrawList ops in decoded NV02 replica"
    );
}

#[test]
fn workspace_snapshot_v4_xxh64_corruption_rejection_bitflips_truncation_and_legacy_rejection() {
    let mut state = WorkspaceState::default();
    assert!(state.create_custom_task("Verify XXH64 persistence"));
    state.send_quick_reply(ChannelKind::Engineering, "WorkspaceSnapshot v4 integrity gate");
    state.select_view(ActiveView::Docs);
    assert!(state.toggle_doc_checklist(7));
    let added = state
        .add_doc_block(DocBlockKind::Callout, "XXH64 checksummed block")
        .expect("add doc block");
    assert!(state.update_doc_block_text(added, "Edited checksummed callout"));
    state.toggle_doc_markdown_preview();
    state.select_view(ActiveView::Workbench);
    state.set_workbench_preset(WorkbenchPreset::Tablet);
    state.toggle_workbench_chrome();
    state.select_workbench_host("flutter");
    state.set_accent(AccentTheme::Amber);
    state.set_radius(StudioCornerRadius::Pill);
    state.set_density(DensityMode::Compact);
    state.cycle_sync_transport();

    let encoded = state.to_bytes();
    let ver_off = WORKSPACE_SNAPSHOT_MAGIC.len();
    assert!(encoded.starts_with(&WORKSPACE_SNAPSHOT_MAGIC));
    assert_eq!(
        u16::from_le_bytes([encoded[ver_off], encoded[ver_off + 1]]),
        WORKSPACE_SNAPSHOT_VERSION
    );
    assert_eq!(WORKSPACE_SNAPSHOT_VERSION, 4);

    let decoded =
        WorkspaceState::from_bytes(&encoded).expect("valid WorkspaceSnapshot v4 decode");
    assert_eq!(decoded, state);

    let len = encoded.len();
    let mut flip_positions = vec![
        0,
        1,
        ver_off - 1,
        ver_off,
        ver_off + 1,
        ver_off + 2,
        len / 4,
        len / 2,
        (len * 3) / 4,
    ];
    for tail in (len - 8)..len {
        flip_positions.push(tail);
    }
    for pos in flip_positions {
        let mut mutated = encoded.clone();
        mutated[pos] ^= 0x80;
        assert!(
            WorkspaceState::from_bytes(&mutated).is_none(),
            "single-bit flip at byte {pos}/{len} must be rejected by XXH64"
        );
    }

    for cut in [0, 1, 4, 16, 18, 25, len / 2, len - 9, len - 8, len - 1] {
        assert!(
            WorkspaceState::from_bytes(&encoded[..cut]).is_none(),
            "truncated WorkspaceSnapshot v4 slice of len {cut} must be rejected"
        );
    }

    let mut with_extra = encoded.clone();
    with_extra.push(0x42);
    assert!(WorkspaceState::from_bytes(&with_extra).is_none());

    for legacy_ver in [1u16, 3u16] {
        let mut forged = encoded.clone();
        forged[ver_off..ver_off + 2].copy_from_slice(&legacy_ver.to_le_bytes());
        let crc = xxh64(&forged[..len - 8], 0);
        forged[len - 8..].copy_from_slice(&crc.to_le_bytes());
        assert!(
            WorkspaceState::from_bytes(&forged).is_none(),
            "legacy v{legacy_ver} format must be strictly rejected"
        );
    }
}

#[test]
fn workspace_store_cold_save_atomic_replace_corrupt_recovery_and_full_restart() {
    let dir = unique_test_dir("persist");
    assert!(
        PersistConfig::default().sync_on_save,
        "PersistConfig::default() must be crash-durable (sync_on_save: true)"
    );
    let cfg = PersistConfig::default();

    let mut store = WorkspaceStore::open_with_config(&dir, cfg).expect("cold open store");
    assert!(store.is_enabled());
    assert!(!store.recovery_stats().loaded_from_disk);
    assert_eq!(store.generation(), 0);

    let mut state = store.initial_state().clone();
    assert!(state.create_custom_task("Ship local-first StateFile persistence"));
    state.send_quick_reply(ChannelKind::Engineering, "StateFile commit #1 verified");
    let out1 = store.save(&state).expect("state commit 1");
    assert_eq!(out1.generation, 1);
    assert!(out1.byte_len.0 > 24);
    assert!(dir.join(STATE_FILE_NAME).exists());

    state.select_view(ActiveView::Docs);
    assert!(state.toggle_doc_checklist(7));
    let added_blk = state
        .add_doc_block(DocBlockKind::Code, "WorkspaceStore::open(dir)")
        .expect("add code block");
    assert!(state.update_doc_block_text(4, "Updated binary CommandBuffer invariant."));
    let out2 = store.save(&state).expect("state commit 2");
    assert_eq!(out2.generation, 2);

    state.set_accent(AccentTheme::Violet);
    state.set_radius(StudioCornerRadius::Pill);
    state.set_density(DensityMode::Compact);
    state.send_quick_reply(ChannelKind::Design, "Post-save message");
    assert!(state.toggle_doc_checklist(6));
    let out3 = store.save(&state).expect("state commit 3");
    assert_eq!(out3.generation, 3);
    assert_eq!(store.load_state().expect("load_state"), state);
    drop(store);

    let store_cold = WorkspaceStore::open_with_config(&dir, cfg).expect("cold restart");
    let cold_stats = store_cold.recovery_stats();
    assert!(cold_stats.loaded_from_disk);
    let restored = store_cold.initial_state();
    assert_eq!(restored, &state);
    assert!(
        restored
            .current
            .tasks
            .iter()
            .any(|t| t.title == "Ship local-first StateFile persistence")
    );
    assert!(
        restored
            .current
            .eng_messages
            .iter()
            .any(|m| m.body == "StateFile commit #1 verified")
    );
    assert!(
        restored
            .current
            .design_messages
            .iter()
            .any(|m| m.body == "Post-save message")
    );
    assert_eq!(restored.current.studio.accent, AccentTheme::Violet);
    assert_eq!(restored.current.studio.radius, StudioCornerRadius::Pill);
    assert_eq!(restored.current.studio.density, DensityMode::Compact);
    let doc1 = restored
        .current
        .docs
        .iter()
        .find(|d| d.id == 1)
        .expect("doc 1 preserved");
    assert!(
        doc1.blocks
            .iter()
            .any(|b| b.id == 7 && matches!(b.kind, DocBlockKind::Checklist { checked: true }))
    );
    assert!(
        doc1.blocks
            .iter()
            .any(|b| b.id == 6 && matches!(b.kind, DocBlockKind::Checklist { checked: false }))
    );
    assert!(
        doc1.blocks
            .iter()
            .any(|b| b.id == added_blk && b.text == "WorkspaceStore::open(dir)")
    );
    drop(store_cold);

    // Older schema version (v2 < v3) on disk rotates to `state.nv.v2` and keeps persistence active.
    let older_env = nativeview_engine::StateFile::encode_envelope(2, b"legacy-v2-payload")
        .expect("encode older v2 schema");
    std::fs::write(dir.join(STATE_FILE_NAME), &older_env).expect("write v2 state");
    let mut store_upgraded =
        WorkspaceStore::open_with_config(&dir, cfg).expect("older schema rotates cleanly");
    assert_eq!(
        store_upgraded.recovery_stats().rotated_from_older_schema,
        Some(2)
    );
    assert!(
        dir.join(format!("{STATE_FILE_NAME}.v2")).exists(),
        "older schema must be rotated to state.nv.v2 backup"
    );
    store_upgraded
        .save(&WorkspaceState::default())
        .expect("persistence stays active after older-schema rotation");
    drop(store_upgraded);

    // Newer schema version (v99 > v4) on disk must return SchemaMismatch WITHOUT deleting state.nv.
    let newer_env = nativeview_engine::StateFile::encode_envelope(99, b"future-v99-payload")
        .expect("encode future schema");
    std::fs::write(dir.join(STATE_FILE_NAME), &newer_env).expect("write v99 state");
    assert!(matches!(
        WorkspaceStore::open_with_config(&dir, cfg),
        Err(nativeview_studio_workspace_app::PersistError::Persistence(
            nativeview_engine::PersistenceError::SchemaMismatch {
                expected,
                actual: 99
            }
        )) if expected == u32::from(WORKSPACE_SNAPSHOT_VERSION)
    ));
    assert!(
        dir.join(STATE_FILE_NAME).exists(),
        "newer schema mismatch must preserve state.nv on disk"
    );
    // StudioWorkspaceModule::with_services_and_persist_dir (sharing the exact open path with
    // `with_services`) must surface the future-schema failure via `persist_open_error()`.
    let mod_v99 = StudioWorkspaceModule::with_services_and_persist_dir(
        SurfaceId::ROOT,
        std::sync::Arc::new(nativeview_studio_workspace_app::StudioHostServices::new()),
        &dir,
    );
    assert!(mod_v99.persist_store().is_none());
    let open_err = mod_v99
        .persist_open_error()
        .expect("future v99 schema must populate persist_open_error()");
    assert!(
        open_err.contains("99"),
        "persist_open_error must preserve schema mismatch diagnostic, got: {open_err}"
    );
    assert!(
        dir.join(STATE_FILE_NAME).exists(),
        "future v99 state.nv must remain untouched on disk"
    );

    std::fs::write(dir.join(STATE_FILE_NAME), b"CORRUPTED_STATE_BYTES")
        .expect("corrupt state file");
    let store_corrupt =
        WorkspaceStore::open_with_config(&dir, cfg).expect("fallback on corrupt state file");
    assert!(store_corrupt.recovery_stats().recovered_from_corrupt);
    assert_eq!(store_corrupt.initial_state(), &WorkspaceState::default());
    assert!(
        dir.join(format!("{STATE_FILE_NAME}.corrupt")).exists(),
        "corrupt state.nv must be quarantined to state.nv.corrupt"
    );
    drop(store_corrupt);

    let mod_dir = unique_test_dir("module-persist");
    {
        let mut app = StudioWorkspaceModule::create_with_persist_dir(SurfaceId::ROOT, &mod_dir)
            .expect("create module");
        let _ = app.render(FrameId(1));
        let docs_entries = [
            NvMapEntry::new("accent", NvValue::from_str("green")),
            NvMapEntry::new("view", NvValue::from_str("docs")),
        ];
        // SAFETY: `docs_entries` outlives the synchronous `set_props` call.
        assert!(app.set_props(unsafe { NvPropsRef::from_slice(&docs_entries) }));
        let _ = app.render(FrameId(2));
        assert!(app.persist_store().expect("persist store").generation() >= 1);
    }
    {
        let app2 = StudioWorkspaceModule::create_with_persist_dir(SurfaceId::ROOT, &mod_dir)
            .expect("reopen module");
        let snap = app2.state_snapshot();
        assert_eq!(snap.current.studio.accent, AccentTheme::Green);
        assert_eq!(snap.current.active_view, ActiveView::Docs);
    }

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&mod_dir);
}

#[test]
fn docs_view_interactive_blocks_textinput_markdown_export_and_time_travel() {
    let mut h = MultiBackendHarness::new(1280.0, 800.0);

    assert!(h.find_by_test_id("nav-docs").is_some());
    h.press("nav-docs");
    assert!(h.ascii().contains("Workspace Docs"));
    assert!(h.ascii().contains("RFC-042: Zero-Copy NvSceneView"));
    assert!(h.ascii().contains("Release Checklist: v1.0"));
    assert!(h.ascii().contains("1/2 checks"));
    h.assert_no_horizontal_overflow("docs-1280x800-initial");

    h.press("doc-tab-2");
    assert!(h.ascii().contains("Pre-Flight Gates"));
    assert!(h.ascii().contains("2/3 checks"));
    h.press("doc-tab-1");
    assert!(h.ascii().contains("Binary ABI Invariants"));

    h.press("doc-check-7");
    assert!(h.ascii().contains("2/2 checks"));

    h.press("doc-block-edit-4");
    assert!(h.find_by_test_id("doc-block-input-4").is_some());
    h.type_text(
        "doc-block-input-4",
        "Flat zero-copy binary frames everywhere.",
    );
    h.press("doc-block-save-4");
    assert!(
        h.ascii()
            .contains("Flat zero-copy binary frames everywhere.")
    );
    assert!(h.find_by_test_id("doc-block-input-4").is_none());

    h.press("doc-new-block-kind");
    h.type_text(
        "doc-new-block-input",
        "Verify crash-safe .nvwal compaction",
    );
    h.press("doc-new-block-submit");
    assert!(h.ascii().contains("Verify crash-safe .nvwal compaction"));
    assert!(h.ascii().contains("2/3 checks"));

    h.press("doc-block-kind-5");
    h.press("doc-block-up-5");

    assert!(h.find_by_test_id("doc-block-3").is_some());
    h.press("doc-block-del-3");
    assert!(h.find_by_test_id("doc-block-3").is_none());
    h.press("tt-undo");
    assert!(
        h.find_by_test_id("doc-block-3").is_some(),
        "Time-Travel Undo must restore deleted doc block"
    );
    h.press("tt-redo");
    assert!(
        h.find_by_test_id("doc-block-3").is_none(),
        "Time-Travel Redo must re-apply block deletion"
    );

    h.press("doc-export-md");
    assert!(h.find_by_test_id("doc-markdown-preview").is_some());
    let tree_md = h.ascii();
    assert!(tree_md.contains("# RFC-042: Zero-Copy NvSceneView"));
    assert!(
        tree_md.contains(
            "- [x] Enable crash-safe Frame-0 NV02 + StateFile local persistence in Studio"
        )
    );
    assert!(tree_md.contains("- [ ] Verify crash-safe .nvwal compaction"));
    h.assert_no_horizontal_overflow("docs-1280x800-with-markdown");

    // Toggle Rendered mode -> mounts standalone `<MarkdownView>` with headings, checklists & code copy.
    h.press("doc-md-mode-rendered");
    assert!(h.find_by_test_id("doc-markdown-rendered").is_some());
    let rendered_md = h.ascii();
    assert!(rendered_md.contains("MARKDOWN PREVIEW"));
    assert!(rendered_md.contains("RFC-042: Zero-Copy NvSceneView"));
    assert!(rendered_md.contains("Flat zero-copy binary frames everywhere."));
    assert!(rendered_md.contains("Verify crash-safe .nvwal compaction"));
    assert!(rendered_md.contains("Copy"));
    h.assert_no_horizontal_overflow("docs-1280x800-with-markdown-rendered");
    h.press("doc-md-mode-export");
    assert!(h.find_by_test_id("doc-markdown-rendered").is_none());

    let default_state = WorkspaceState::default();
    let md = default_state.active_doc_markdown();
    assert!(md.starts_with("# RFC-042: Zero-Copy NvSceneView"));
    assert!(md.contains("\n\n> Status: Accepted"));
    assert!(md.contains("\n\n## Binary ABI Invariants\n\n"));
    assert!(md.contains("```\nnv_get_interface(NV_IFACE_SURFACE) -> submit_frame(&[u8])\n```"));
    assert!(md.contains("- [x] Eliminate JSON scene descriptors"));
    assert!(md.contains("- [ ] Enable crash-safe Frame-0 NV02"));

    let mut app = common::headless_module(SurfaceId::ROOT);
    let _ = app.render(FrameId(1));
    let mut cmd_k = EventBatchBuf::new();
    cmd_k.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: ROOT_NODE_ID, timestamp: TimestampUs(1000), key: "k", code: "", flags: EventFlags::from_modifiers(true, false, false, false, false), key_code: 0 });
    assert!(app.dispatch_events(cmd_k.as_validated()));
    assert!(app.state_snapshot().palette.open);

    let mut h_mob = MultiBackendHarness::new(393.0, 852.0);
    h_mob.press("mobile-toggle-nav");
    h_mob.press("nav-docs");
    assert!(h_mob.ascii().contains("Workspace Docs"));
    h_mob.assert_no_horizontal_overflow("docs-393x852-mobile");
}

#[test]
fn workbench_view_multi_viewport_presets_live_telemetry_and_no_overflow() {
    let mut h = MultiBackendHarness::new(1280.0, 800.0);
    assert!(h.find_by_test_id("nav-workbench").is_some());
    h.press("nav-workbench");
    assert!(h.ascii().contains("Meta Workbench"));
    assert!(h.ascii().contains("CONNECTED HOST SURFACES (9)"));

    let desk_id = h
        .find_by_test_id("wb-frame-desktop")
        .expect("desktop frame");
    let tab_id = h.find_by_test_id("wb-frame-tablet").expect("tablet frame");
    let mob_id = h.find_by_test_id("wb-frame-mobile").expect("mobile frame");
    let r_desk = h.headless.layout_of(desk_id).expect("desktop rect");
    let r_tab = h.headless.layout_of(tab_id).expect("tablet rect");
    let r_mob = h.headless.layout_of(mob_id).expect("mobile rect");
    assert!(
        r_desk.x < r_tab.x && r_tab.x < r_mob.x,
        "Desktop, Tablet, Mobile frames must sit side-by-side at 1280x800: desk={r_desk:?}, tab={r_tab:?}, mob={r_mob:?}"
    );
    assert!(h.ascii().contains("1280x800"));
    assert!(h.ascii().contains("820x1180"));
    assert!(h.ascii().contains("390x844"));
    h.assert_no_horizontal_overflow("workbench-1280x800-all");

    assert_eq!(HOST_SURFACES.len(), 9);
    for spec in HOST_SURFACES {
        let tid = format!("wb-host-{}", spec.slug);
        assert!(
            h.find_by_test_id(&tid).is_some(),
            "missing connected host surface card '{tid}'"
        );
        assert!(
            h.ascii().contains(spec.name),
            "workbench missing host surface name '{}'",
            spec.name
        );
    }
    assert!(h.ascii().contains("LAN QUIC"));
    assert!(h.ascii().contains("3.8 KB/s"));
    assert!(h.ascii().contains("6.4x"));

    h.press("accent-violet");
    h.press("radius-pill");
    h.press("layout-yoga");
    let tree_tokens = h.ascii();
    assert!(tree_tokens.contains("Violet | 18px | Normal | Yoga | 4 issues | 2 docs"));

    h.press("wb-sync-cycle");
    let tree_sync = h.ascii();
    assert!(tree_sync.contains("USB Mux"));
    assert!(tree_sync.contains("2.4 KB/s"));
    assert!(tree_sync.contains("7.2x"));

    h.press("wb-preset-desktop");
    assert!(h.find_by_test_id("wb-frame-desktop").is_some());
    assert!(h.find_by_test_id("wb-frame-tablet").is_none());
    assert!(h.find_by_test_id("wb-frame-mobile").is_none());
    h.assert_no_horizontal_overflow("workbench-1280x800-desktop");

    h.press("wb-preset-tablet");
    assert!(h.find_by_test_id("wb-frame-desktop").is_none());
    assert!(h.find_by_test_id("wb-frame-tablet").is_some());
    assert!(h.find_by_test_id("wb-frame-mobile").is_none());
    h.assert_no_horizontal_overflow("workbench-1280x800-tablet");

    h.press("wb-preset-mobile");
    assert!(h.find_by_test_id("wb-frame-desktop").is_none());
    assert!(h.find_by_test_id("wb-frame-tablet").is_none());
    assert!(h.find_by_test_id("wb-frame-mobile").is_some());
    h.assert_no_horizontal_overflow("workbench-1280x800-mobile");

    h.press("wb-preset-all");
    assert!(h.find_by_test_id("wb-frame-desktop").is_some());
    assert!(h.find_by_test_id("wb-frame-tablet").is_some());
    assert!(h.find_by_test_id("wb-frame-mobile").is_some());

    h.press("wb-toggle-chrome");
    assert!(!h.ascii().contains("1280x800"));
    h.press("wb-toggle-chrome");
    assert!(h.ascii().contains("1280x800"));

    h.press("wb-host-skia-metal");
    assert!(h.ascii().contains("Host -> Skia Metal"));

    let mut h_mob = MultiBackendHarness::new(393.0, 852.0);
    h_mob.press("mobile-toggle-nav");
    h_mob.press("nav-workbench");
    assert!(h_mob.ascii().contains("Meta Workbench"));
    assert!(h_mob.find_by_test_id("wb-frame-desktop").is_some());
    assert!(h_mob.find_by_test_id("wb-frame-tablet").is_some());
    assert!(h_mob.find_by_test_id("wb-frame-mobile").is_some());
    h_mob.assert_no_horizontal_overflow("workbench-393x852-all");

    h_mob.press("wb-preset-mobile");
    h_mob.assert_no_horizontal_overflow("workbench-393x852-mobile");
}
