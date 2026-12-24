use super::*;

#[test]
fn frame0_file_and_bytes_round_trip_and_auto_quarantine_mismatches() {
    let api = get_api();
    let dir = Scratch::new("frame0");
    let path = dir.0.join("nested").join("frame0.nv02");
    const BUILD_ID: u64 = 0xCAFE_BABE_0001;
    const ENV_HASH: u64 = 0xBEEF_F00D_0002;

    let h1 = create_handle(&api, 400.0, 300.0);
    // SAFETY: Owner thread, valid handles & slices.
    unsafe {
        assert_eq!((api.save_frame0_file)(h1, str_slice(&path), BUILD_ID, ENV_HASH), NOT_FOUND);
        assert!(!path.exists());

        let (_, _, _, frame) = build_card_tree(210.0, 90.0, "Hello Frame0");
        assert_eq!((api.submit_nv02)(h1, NvBufferSlice::from_slice(&frame)), OK);
        assert_eq!((api.save_frame0_file)(h1, str_slice(&path), BUILD_ID, ENV_HASH), OK);
        assert!(path.exists());
        let entries: Vec<_> = std::fs::read_dir(path.parent().expect("parent dir"))
            .expect("read parent dir")
            .collect();
        assert_eq!(entries.len(), 1, "atomic write leaves no temporary file");
        let saved = std::fs::read(&path).expect("read saved frame0");
        (api.destroy)(h1);

        // Boot from file into fresh surface + verify scene, text slab, and rect.
        let h2 = create_handle(&api, 400.0, 300.0);
        assert_eq!((api.boot_frame0_file)(h2, str_slice(&path), BUILD_ID, ENV_HASH), OK);
        let mut view = NvSceneView::default();
        assert_eq!((api.scene_acquire)(h2, &mut view), OK);
        assert_eq!(view.frame_id, 1);
        assert!(view.node_capacity >= 4);
        let rect2 = *view.rects.add(2);
        assert_eq!((rect2.width, rect2.height), (210.0, 90.0));
        let text = std::str::from_utf8(std::slice::from_raw_parts(
            view.text_slab,
            view.text_slab_len as usize,
        ))
        .expect("UTF-8 text slab");
        assert!(text.contains("Hello Frame0"), "text slab=`{text}`");
        // Busy check while scene is held MUST refuse without deleting the valid file!
        assert_eq!((api.boot_frame0_file)(h2, str_slice(&path), BUILD_ID, ENV_HASH), BUSY);
        assert!(path.exists(), "busy boot_frame0_file must leave file untouched");
        assert_eq!((api.scene_release)(h2), OK);
        (api.destroy)(h2);

        // Boot from in-memory bytes into fresh surface.
        let h3 = create_handle(&api, 400.0, 300.0);
        assert_eq!(
            (api.boot_frame0_bytes)(h3, NvBufferSlice::from_slice(&saved), BUILD_ID, ENV_HASH),
            OK
        );
        let mut view3 = NvSceneView::default();
        assert_eq!((api.scene_acquire)(h3, &mut view3), OK);
        assert_eq!(view3.frame_id, 1);
        assert_eq!((*view3.rects.add(2)).width, 210.0);
        assert_eq!((api.scene_release)(h3), OK);

        // 1. Corrupt NV02 payload (valid magic, corrupt body) -> auto-removed from disk & NotFound.
        let mut corrupt = saved.clone();
        corrupt[16] ^= 0xFF;
        std::fs::write(&path, &corrupt).expect("write corrupt frame0");
        assert_eq!((api.boot_frame0_file)(h3, str_slice(&path), BUILD_ID, ENV_HASH), NOT_FOUND);
        assert!(!path.exists(), "corrupt NV02 frame0 file must be auto-removed");
        assert_eq!(
            (api.boot_frame0_bytes)(h3, NvBufferSlice::from_slice(&corrupt), BUILD_ID, ENV_HASH),
            NOT_FOUND
        );

        // 1b. Non-NV02 file (corrupted magic / arbitrary file) -> NotFound and PRESERVED on disk.
        let mut bad_magic = saved.clone();
        bad_magic[0] ^= 0xFF;
        std::fs::write(&path, &bad_magic).expect("write non-nv02 file");
        assert_eq!((api.boot_frame0_file)(h3, str_slice(&path), BUILD_ID, ENV_HASH), NOT_FOUND);
        assert!(path.exists(), "non-NV02 file must not be deleted by boot_frame0_file");
        assert_eq!(
            (api.boot_frame0_bytes)(h3, NvBufferSlice::from_slice(&bad_magic), BUILD_ID, ENV_HASH),
            NOT_FOUND
        );

        // 2. app_build_id mismatch -> auto-removed & NotFound.
        std::fs::write(&path, &saved).expect("write frame0 for build_id mismatch");
        assert_eq!(
            (api.boot_frame0_file)(h3, str_slice(&path), BUILD_ID ^ 1, ENV_HASH),
            NOT_FOUND
        );
        assert!(!path.exists(), "build_id mismatch frame0 file must be auto-removed");
        assert_eq!(
            (api.boot_frame0_bytes)(h3, NvBufferSlice::from_slice(&saved), BUILD_ID ^ 1, ENV_HASH),
            NOT_FOUND
        );

        // 3. env_hash mismatch -> auto-removed & NotFound.
        std::fs::write(&path, &saved).expect("write frame0 for env_hash mismatch");
        assert_eq!(
            (api.boot_frame0_file)(h3, str_slice(&path), BUILD_ID, ENV_HASH ^ 1),
            NOT_FOUND
        );
        assert!(!path.exists(), "env_hash mismatch frame0 file must be auto-removed");
        assert_eq!(
            (api.boot_frame0_bytes)(h3, NvBufferSlice::from_slice(&saved), BUILD_ID, ENV_HASH ^ 1),
            NOT_FOUND
        );

        // 4. table_schema_hash mismatch (footer bytes 8..16) -> auto-removed & NotFound.
        let mut bad_schema = saved.clone();
        let footer_start = bad_schema.len() - FRAME0_FOOTER_SIZE;
        bad_schema[footer_start + 8] ^= 0x01;
        std::fs::write(&path, &bad_schema).expect("write bad_schema frame0");
        assert_eq!((api.boot_frame0_file)(h3, str_slice(&path), BUILD_ID, ENV_HASH), NOT_FOUND);
        assert!(!path.exists(), "schema mismatch frame0 file must be auto-removed");
        assert_eq!(
            (api.boot_frame0_bytes)(
                h3,
                NvBufferSlice::from_slice(&bad_schema),
                BUILD_ID,
                ENV_HASH
            ),
            NOT_FOUND
        );

        // 5. Missing file -> NotFound.
        assert_eq!((api.boot_frame0_file)(h3, str_slice(&path), BUILD_ID, ENV_HASH), NOT_FOUND);
        (api.destroy)(h3);
    }
}

#[derive(NvTable)]
#[nv_table(name = "nv.test.frame0_module", storage = "sparse", flags = "publish")]
#[allow(dead_code)]
struct TestFrame0ModuleTable {
    #[effect(paint)]
    pub marker: u32,
}

struct DirectModuleApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
}

impl RuntimeApp for DirectModuleApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.dirty {
            return AppFrame::Clean;
        }
        self.dirty = false;
        AppFrame::Direct {
            changes: &self.changes,
        }
    }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }
    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }
    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

#[test]
fn frame0_atomic_failure_preserves_scene_app_guard_and_module_table_schema() {
    let dir = Scratch::new("frame0-atomic");
    const BUILD_ID: u64 = 0x1234_5678;
    const ENV_HASH: u64 = 0x9ABC_DEF0;
    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(BUILD_ID),
        env_hash: ENV_HASH,
    };

    // 1. Arbitrary non-NV02 file on disk is NEVER deleted on `boot_frame0_file`.
    let user_file = dir.0.join("important_notes.txt");
    std::fs::write(&user_file, b"do-not-delete-me-important-user-data").expect("write user file");
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .build();
    assert!(matches!(
        rt.boot_frame0_file(&user_file, BUILD_ID, ENV_HASH),
        Err(RuntimeError::NotFound(_))
    ));
    assert_eq!(
        std::fs::read(&user_file).expect("user file preserved"),
        b"do-not-delete-me-important-user-data"
    );

    // 2. Atomic staging failure: establish live scene (card 210x90, frame_id == 1), then attempt
    //    `boot_frame0_bytes` with (a) mismatched `node_count` and (b) truncated mid-stream NV02 body
    //    carrying valid footers + XXH64. Both MUST fail with `NotFound` and preserve prior scene!
    let (src_store, _, _, frame) = build_card_tree(210.0, 90.0, "Prior Live Scene");
    rt.submit_nv02(&frame).expect("submit live scene");
    let mut full_nv02 = Vec::new();
    WireEncoder::default().encode_full(&src_store, &mut full_nv02);
    assert!(src_store.stats().live_nodes >= 3);

    // (a) Valid NV02 payload, valid footer + XXH64, wrong `node_count` (1 != 3).
    let wrong_count_env =
        Frame0File::encode_nv02(&full_nv02, 1, meta).expect("encode wrong node_count");
    assert!(matches!(
        rt.boot_frame0_bytes(&wrong_count_env, BUILD_ID, ENV_HASH),
        Err(RuntimeError::NotFound(_))
    ));
    {
        let g = rt.acquire_scene().expect("acquire after node_count fail");
        assert_eq!(g.view().frame_id, 1);
        // SAFETY: `g` holds reader lock and tree has >= 3 nodes.
        let r2 = unsafe { *g.view().rects.add(2) };
        assert_eq!((r2.width, r2.height), (210.0, 90.0));
    }

    // (b) Valid 24-byte NV02 header + corrupt mid-stream op tag + valid footer/XXH64 -> staging decode error.
    let mut corrupt_nv02 = full_nv02.clone();
    assert!(corrupt_nv02.len() >= 28);
    corrupt_nv02[24..28].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    let corrupt_env =
        Frame0File::encode_nv02(&corrupt_nv02, 3, meta).expect("encode corrupt op body");
    assert!(matches!(
        rt.boot_frame0_bytes(&corrupt_env, BUILD_ID, ENV_HASH),
        Err(RuntimeError::NotFound(_))
    ));
    {
        let g = rt.acquire_scene().expect("acquire after decode fail");
        assert_eq!(g.view().frame_id, 1);
        // SAFETY: `g` holds reader lock and tree has >= 3 nodes.
        let r2 = unsafe { *g.view().rects.add(2) };
        assert_eq!((r2.width, r2.height), (210.0, 90.0));
    }

    // 3. `boot_frame0_file` & `boot_frame0_bytes` refused with `InvalidArg` while app or pair attached!
    let valid_path = dir.0.join("valid.nv02");
    rt.save_frame0_file(&valid_path, BUILD_ID, ENV_HASH)
        .expect("save valid frame0");
    let valid_bytes = std::fs::read(&valid_path).expect("read valid frame0");
    let (app_store, _, _, _) = build_card_tree(100.0, 50.0, "App");
    let mut app_changes = ChangeSet::default();
    let mut s_mut = app_store;
    {
        let tx = s_mut.tx();
        tx.commit_into(&mut app_changes);
    }
    rt.attach_app(Box::new(DirectModuleApp {
        store: s_mut,
        changes: app_changes,
        dirty: true,
    }))
    .expect("attach app");
    assert!(matches!(
        rt.boot_frame0_file(&valid_path, BUILD_ID, ENV_HASH),
        Err(RuntimeError::InvalidArg(_))
    ));
    assert!(matches!(
        rt.boot_frame0_bytes(&valid_bytes, BUILD_ID, ENV_HASH),
        Err(RuntimeError::InvalidArg(_))
    ));
    assert!(valid_path.exists(), "refused boot must leave valid file intact");
    rt.detach_app().expect("detach app");

    #[cfg(feature = "wire")]
    {
        rt.pair_connect("ws://127.0.0.1:9/nativeview-wire", "tok")
            .expect("pair connect");
        assert!(matches!(
            rt.boot_frame0_file(&valid_path, BUILD_ID, ENV_HASH),
            Err(RuntimeError::InvalidArg(_))
        ));
        assert!(matches!(
            rt.boot_frame0_bytes(&valid_bytes, BUILD_ID, ENV_HASH),
            Err(RuntimeError::InvalidArg(_))
        ));
        rt.pair_disconnect().expect("pair disconnect");
    }

    // 4. `save_frame0_file` with an optional custom module table attached to a live node MUST emit
    //    a schema hash distinct from `core_tables_schema_hash()`, rejected by core-only boot!
    let mut mod_store = NodeStore::new();
    let mut mod_changes = ChangeSet::default();
    {
        let mut tx = mod_store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<TestFrame0ModuleTable>(n).marker(777);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut mod_changes);
        assert_eq!(mod_store.row::<TestFrame0ModuleTable>(n).marker(), 777);
    }
    let mut rt_mod = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        })
        .app(Box::new(DirectModuleApp {
            store: mod_store,
            changes: mod_changes,
            dirty: true,
        }))
        .build();
    assert!(rt_mod.tick(1.0 / 60.0).expect("tick module app"));
    let mod_path = dir.0.join("module_frame0.nv02");
    rt_mod
        .save_frame0_file(&mod_path, BUILD_ID, ENV_HASH)
        .expect("save module frame0");
    let mod_bytes = std::fs::read(&mod_path).expect("read module frame0");
    let footer_arr: [u8; FRAME0_FOOTER_SIZE] = mod_bytes[mod_bytes.len() - FRAME0_FOOTER_SIZE..]
        .try_into()
        .expect("footer slice");
    let footer = Frame0Footer::from_bytes(&footer_arr);
    assert_ne!(
        footer.table_schema_hash,
        core_tables_schema_hash(),
        "Frame0 with live custom module table must NOT be tagged with core-only schema hash"
    );
    let mut core_only_rt = RuntimeBuilder::new().build();
    assert!(matches!(
        core_only_rt.boot_frame0_bytes(&mod_bytes, BUILD_ID, ENV_HASH),
        Err(RuntimeError::NotFound(_))
    ));
}

#[test]
fn tick_hook_request_frame_without_changes_wakes_without_bumping_frame_id() {
    struct RequestOnlyHook(bool);
    impl FrameTickHook for RequestOnlyHook {
        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> nv_runtime::TickDemand {
            if self.0 {
                nv_runtime::TickDemand::NextFrame
            } else {
                nv_runtime::TickDemand::Idle
            }
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
    }
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        })
        .app(Box::new(DirectModuleApp {
            store,
            changes,
            dirty: true,
        }))
        .tick_hook(Box::new(RequestOnlyHook(true)))
        .build();

    // Tick 1 mounts initial tree (`frame_id == 1`).
    assert!(rt.tick(1.0 / 60.0).expect("tick 1"));
    assert_eq!(rt.acquire_scene().expect("acquire 1").view().frame_id, 1);

    // Tick 2: app clean, hook returns `true` WITHOUT writing any changes -> MUST return `false`,
    // MUST NOT bump `frame_id`, and MUST arm `wake_bridge` for follow-up scheduling!
    assert!(
        !rt.tick(1.0 / 60.0).expect("tick 2"),
        "empty hook changes must not report a newly published scene"
    );
    assert_eq!(
        rt.acquire_scene().expect("acquire 2").view().frame_id,
        1,
        "empty hook changes must not bump frame_id"
    );
    assert!(
        rt.wake_bridge().is_pending(),
        "hook returning true must still schedule follow-up wake"
    );
}

/// The key C hosts get is the one `Frame0Environment` builds, and a frame saved under it is refused
/// once any input differs.
#[test]
fn frame0_key_refuses_a_frame_of_another_environment() {
    use nativeview_abi::runtime::{
        NvFrame0Environment, NvFrame0Key, NV_COLOR_SCHEME_DARK, NV_COLOR_SCHEME_LIGHT,
        NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_RTL,
    };
    use nativeview_abi::{NvMapEntry, NvValue};

    let api = get_api();
    let dir = Scratch::new("frame0-key");
    let binary = dir.0.join("app.bin");
    std::fs::write(&binary, b"build 1").unwrap();
    let path = dir.0.join("frame0.nv02");
    let text = |s: &'static str| NvStrSlice::from_str(s);
    let prop = |v: &'static str| [NvMapEntry { key: text("title"), value: NvValue::from_str(v) }];
    let (props, other_props) = (prop("A"), prop("B"));
    let base = NvFrame0Environment {
        binary_path: str_slice(&binary),
        app_version: text("1.0 (1)"),
        locale: text("en-US"),
        launch_props: props.as_ptr(),
        launch_prop_count: 1,
        viewport_width: 393.0,
        viewport_height: 852.0,
        scale_factor: 3.0,
        text_scale: 1.0,
        color_scheme: NV_COLOR_SCHEME_LIGHT,
        layout_direction: NV_LAYOUT_DIR_LTR,
        reserved: 0,
    };
    let key = |env: &NvFrame0Environment| {
        let mut out = NvFrame0Key::default();
        // SAFETY: `env` and everything it points to live for the call.
        (unsafe { (api.frame0_key)(env, &raw mut out) }, out)
    };
    let (status, saved_as) = key(&base);
    assert_eq!(status, OK);
    // SAFETY: live handles from `rt_create`, destroyed once.
    unsafe {
        let h = create_handle(&api, 393.0, 852.0);
        let (_, _, _, frame) = build_card_tree(210.0, 90.0, "Keyed");
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&frame)), OK);
        assert_eq!((api.save_frame0_file)(h, str_slice(&path), saved_as.app_build_id, saved_as.env_hash), OK);
        (api.destroy)(h);
    }
    let envelope = std::fs::read(&path).unwrap();
    let boots = |k: NvFrame0Key| {
        // SAFETY: as above.
        unsafe {
            let h = create_handle(&api, 393.0, 852.0);
            let status =
                (api.boot_frame0_bytes)(h, NvBufferSlice::from_slice(&envelope), k.app_build_id, k.env_hash);
            (api.destroy)(h);
            status
        }
    };
    assert_eq!(boots(key(&base).1), OK);
    for (what, env) in [
        ("theme", NvFrame0Environment { color_scheme: NV_COLOR_SCHEME_DARK, ..base }),
        ("scale", NvFrame0Environment { scale_factor: 2.0, ..base }),
        ("text size", NvFrame0Environment { text_scale: 1.35, ..base }),
        ("locale", NvFrame0Environment { locale: text("de-DE"), ..base }),
        ("direction", NvFrame0Environment { layout_direction: NV_LAYOUT_DIR_RTL, ..base }),
        ("viewport", NvFrame0Environment { viewport_width: 852.0, viewport_height: 393.0, ..base }),
        ("launch props", NvFrame0Environment { launch_props: other_props.as_ptr(), ..base }),
        ("no launch props", NvFrame0Environment { launch_props: std::ptr::null(), launch_prop_count: 0, ..base }),
        ("version", NvFrame0Environment { app_version: text("1.0 (2)"), ..base }),
    ] {
        let (status, other) = key(&env);
        assert_eq!((status, boots(other)), (OK, NOT_FOUND), "{what}");
    }
    std::fs::write(&binary, b"build 2, larger").unwrap();
    assert_eq!(boots(key(&base).1), NOT_FOUND, "a new build");

    let gone = dir.0.join("gone");
    assert_eq!(key(&NvFrame0Environment { binary_path: str_slice(&gone), ..base }).0, NOT_FOUND);
    assert_eq!(key(&NvFrame0Environment { color_scheme: 9, ..base }).0, INVALID);
    assert_eq!(key(&NvFrame0Environment { layout_direction: 2, ..base }).0, INVALID);
    assert_eq!(key(&NvFrame0Environment { reserved: 1, ..base }).0, INVALID);
    assert_eq!(key(&NvFrame0Environment { launch_props: std::ptr::null(), ..base }).0, INVALID);
    // SAFETY: null arguments are rejected.
    unsafe {
        assert_eq!((api.frame0_key)(std::ptr::null(), &mut NvFrame0Key::default()), INVALID);
        assert_eq!((api.frame0_key)(&raw const base, std::ptr::null_mut()), INVALID);
        let mut out = NvFrame0Key::default();
        let off_by_one = (&raw const base).cast::<u8>().wrapping_add(1).cast::<NvFrame0Environment>();
        assert_eq!((api.frame0_key)(off_by_one, &raw mut out), INVALID);
        let off_by_one = (&raw mut out).cast::<u8>().wrapping_add(1).cast::<NvFrame0Key>();
        assert_eq!((api.frame0_key)(&raw const base, off_by_one), INVALID);
    }
}
