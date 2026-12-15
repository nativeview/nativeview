use crate::common;

use nativeview_tables::TestIdExt;
use std::path::{Path, PathBuf};

use crate::common::{
    MultiBackendHarness, live_node_ids, register_studio_tables, write_ppm,
};
use nativeview_abi::{
    ColorRgba, EventBatchBuf, FrameId, NvGestureDisposition, NvMapEntry, NvPropsRef,
    NvSizeConstraints, NvValue, SurfaceId, TimestampUs, xxh64,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::tables::Visual;
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::{BackendError, HotPatchMsg, NvApp, StoreBackend, StoreWireReplica, Viewport};
use nativeview_store::wire::{Op, WireError};
use nativeview_studio_workspace_app::state::StudioConfig;
use nativeview_studio_workspace_app::theme::{XRayPalette, studio_radius, studio_theme};
use nativeview_studio_workspace_app::ui::store::{DomainMask, DomainValues};
use nativeview_studio_workspace_app::{
    AccentTheme, ActiveView, ChannelKind, CornerRadiusMode, DensityMode, MAX_HISTORY,
    SyncTransportMode, TaskStatus, WORKSPACE_SNAPSHOT_MAGIC, WORKSPACE_SNAPSHOT_VERSION,
    WorkspaceState,
};
use nativeview_test_support::cargo_artifact::{build_workspace_cdylib, workspace_root};
use nativeview_ui::{Appearance, ColorHex, Theme};

/// The Studio theme the harness renders (its `StudioSystemEnv` reports a dark, standard-contrast
/// OS) for the default config after `edit`.
fn harness_theme(edit: impl FnOnce(&mut StudioConfig)) -> Theme {
    let mut config = WorkspaceState::default().current.studio;
    edit(&mut config);
    studio_theme(&config, config.accent, Appearance::DARK)
}

fn has_border(h: &MultiBackendHarness, min_width: f32, color: ColorRgba) -> bool {
    live_node_ids(h.surface.surface().store()).into_iter().any(|id| {
        h.surface.surface().store().try_row::<Visual>(id).is_some_and(|v| {
            v.border_width() >= min_width && ColorRgba::from(v.border_color()) == color
        })
    })
}

#[test]
fn single_command_buffer_drives_all_backends_views_and_interactions() {
    let mut h = MultiBackendHarness::new(960.0, 640.0);

    let tree = h.ascii();
    let html = h.html();
    for expected in [
        "AETHER",
        "Issue Board",
        "AET-101",
        "AET-102",
        "NV STUDIO",
        "Snapshot 1 / 1",
    ] {
        assert!(tree.contains(expected), "headless missing '{expected}'");
        assert!(html.contains(expected), "web missing '{expected}'");
    }
    assert!(h.skia.scene().live_op_count() > 0);

    h.press("btn-new-task");
    assert!(h.ascii().contains("AET-105"));
    assert!(h.html().contains("AET-105"));
    assert!(h.ascii().contains("All (5)"));
    assert!(h.ascii().contains("Active (4)"));

    h.press("task-status-2");
    assert!(h.ascii().contains("Status -> In Progress"));
    h.press("task-status-2");
    assert!(h.ascii().contains("Status -> Done"));
    assert!(h.ascii().contains("Done (2)"));

    h.press("filter-done");
    assert!(h.ascii().contains("AET-102"));
    assert!(h.ascii().contains("AET-103"));
    assert!(!h.ascii().contains("AET-101"));

    h.press("filter-active");
    assert!(h.ascii().contains("AET-101"));
    assert!(!h.ascii().contains("AET-103"));

    h.press("filter-all");
    assert!(h.ascii().contains("AET-101"));
    assert!(h.ascii().contains("AET-103"));

    h.press("nav-engineering");
    assert!(h.ascii().contains("# engineering"));
    assert!(h.ascii().contains("+1  4"));
    h.press("msg-react-1");
    assert!(h.ascii().contains("+1  5"));
    h.press("reply-ship");
    assert!(h.ascii().contains("Ship It - all checks green!"));
    h.press("reply-bench");
    assert!(h.ascii().contains("Run Benches - checking p99."));

    h.press("nav-design");
    assert!(h.ascii().contains("# design-sync"));
    h.press("msg-react-101");
    assert!(h.ascii().contains("+1  6"));
    h.press("reply-lgtm");
    assert!(h.ascii().contains("LGTM - clean single-ABI PR."));

    h.press("nav-metrics");
    assert!(h.ascii().contains("Live Metrics"));
    assert!(h.ascii().contains("Node Batch #04"));
    h.press("stress-add-8");
    assert!(h.ascii().contains("Node Batch #12"));
    h.press("stress-add-24");
    assert!(h.ascii().contains("Node Batch #36"));
    h.press("stress-reset");
    assert!(h.ascii().contains("Node Batch #04"));
    assert!(!h.ascii().contains("Node Batch #05"));
}

#[test]
fn studio_live_self_patching_xray_and_deterministic_time_travel() {
    let mut h = MultiBackendHarness::new(960.0, 640.0);

    let cyan = harness_theme(|_| {});
    let violet = harness_theme(|c| c.accent = AccentTheme::Violet);
    let ssr_boot = h.web.render_ssr(h.surface.surface().store());
    for (role, color) in [
        ("canvas", cyan.surface.canvas),
        ("cyan accent", cyan.status.accent.solid),
    ] {
        let hex = color.hex().to_string();
        assert!(
            ssr_boot.style_css.contains(&hex),
            "expected {role} {hex} in boot SSR stylesheet"
        );
    }

    h.press("accent-violet");
    assert!(h.ascii().contains("Accent -> Violet"));
    let ssr_violet = h.web.render_ssr(h.surface.surface().store());
    let violet_solid = violet.status.accent.solid.hex().to_string();
    let cyan_ink = cyan.status.accent.text.hex().to_string();
    assert!(
        ssr_violet.style_css.contains(&violet_solid),
        "expected violet accent {violet_solid} in SSR stylesheet, got:\n{}",
        ssr_violet.style_css
    );
    assert!(
        !ssr_violet.style_css.contains(&cyan_ink),
        "cyan accent {cyan_ink} must be fully replaced"
    );

    let pill_radius = format!(
        "border-radius:{}px",
        studio_radius(&StudioConfig {
            radius: CornerRadiusMode::Pill,
            ..WorkspaceState::default().current.studio
        })
        .lg
    );
    h.press("radius-pill");
    assert!(h.ascii().contains("Radius -> Pill (18)"));
    let ssr_pill = h.web.render_ssr(h.surface.surface().store());
    assert!(
        ssr_pill.style_css.contains(&pill_radius),
        "expected {pill_radius} in SSR stylesheet, got:\n{}",
        ssr_pill.style_css
    );

    h.press("radius-sharp");
    assert!(
        h.ascii().contains("Radius -> Sharp (0)"),
        "expected 'Radius -> Sharp (0)' in tree:\n{}",
        h.ascii()
    );
    let ssr_sharp = h.web.render_ssr(h.surface.surface().store());
    assert!(
        !ssr_sharp.style_css.contains(&pill_radius),
        "expected sharp radius to clear {pill_radius} from SSR stylesheet, got:\n{}",
        ssr_sharp.style_css
    );

    h.press("density-compact");
    assert!(h.ascii().contains("Density -> Compact"));

    let xray = XRayPalette::for_theme(&violet);
    assert!(
        !has_border(&h, 2.0, xray.card),
        "no X-Ray card border before toggling"
    );
    h.press("toggle-xray");
    assert!(h.ascii().contains("X-Ray HUD: ON"));
    assert!(
        has_border(&h, 2.0, xray.card),
        "X-Ray violet card border expected"
    );
    assert!(
        has_border(&h, 2.0, xray.panel),
        "X-Ray cyan panel border expected"
    );

    h.press("toggle-xray");
    assert!(h.ascii().contains("X-Ray HUD: OFF"));
    assert!(
        !has_border(&h, 2.0, xray.card),
        "X-Ray borders must cleanly reset when OFF"
    );

    h.press("btn-new-task");
    assert!(h.ascii().contains("AET-105"));
    assert!(h.ascii().contains("Snapshot 8 / 8"));

    h.press("tt-undo");
    assert!(h.ascii().contains("Snapshot 7 / 8"));
    assert!(!h.ascii().contains("AET-105"));

    h.press("tt-first");
    assert!(h.ascii().contains("Snapshot 1 / 8"));
    assert!(h.ascii().contains("Workspace Boot"));
    let ssr_first = h.web.render_ssr(h.surface.surface().store());
    let cyan_solid = cyan.status.accent.solid.hex().to_string();
    assert!(
        ssr_first.style_css.contains(&cyan_solid),
        "expected time travel to restore cyan accent {cyan_solid}, got:\n{}",
        ssr_first.style_css
    );

    h.press("tt-redo");
    assert!(h.ascii().contains("Snapshot 2 / 8"));
    assert!(h.ascii().contains("Accent -> Violet"));

    h.press("tt-live");
    assert!(h.ascii().contains("Snapshot 8 / 8"));
    assert!(h.ascii().contains("AET-105"));

    h.press("tt-first");
    assert!(h.ascii().contains("Snapshot 1 / 8"));
    h.press("accent-green");
    assert!(h.ascii().contains("Snapshot 2 / 2"));
    assert!(h.ascii().contains("Accent -> Green"));

    assert!(h.find_by_test_id("studio-panel").is_some());
    h.press("btn-toggle-studio");
    assert!(h.find_by_test_id("studio-panel").is_none());
    assert!(h.ascii().contains("OFF"));

    h.press("btn-toggle-studio");
    assert!(h.find_by_test_id("studio-panel").is_some());
    assert!(h.ascii().contains("ON"));
}

/// `(label, action on a state given a task id, domains it must republish)`.
type DomainCase = (&'static str, fn(&mut WorkspaceState, u32), DomainMask);

#[test]
fn store_updates_publish_only_the_domains_they_change() {
    let mut st = WorkspaceState::default();
    // Every interaction bumps the live frame counter (inspector); committed actions also append a
    // frame-timing telemetry sample (metrics). A `Todo` task moves to `InProgress` (still active).
    let task = st
        .current
        .tasks
        .iter()
        .find(|t| t.status == TaskStatus::Todo)
        .map(|t| t.id)
        .expect("seeded Todo task");
    // Committed actions also stamp the history the palette lists. Task edits reach every reader
    // of the task list (board, workbench preview, palette) but never the sidebar counts.
    let frame = DomainMask::INSPECTOR;
    let committed = frame.union(DomainMask::METRICS).union(DomainMask::PALETTE);
    let task_readers = DomainMask::BOARD.union(DomainMask::WORKBENCH);
    let cases: [DomainCase; 9] = [
        (
            "cycle task status",
            |s, t| s.cycle_task_status(t),
            committed.union(task_readers),
        ),
        (
            "type board draft",
            |s, _| s.set_new_task_draft("Ship"),
            frame.union(DomainMask::BOARD_DRAFT),
        ),
        (
            "type channel draft",
            |s, _| s.set_channel_draft(ChannelKind::Design, "Hi"),
            frame.union(DomainMask::CHANNEL_DRAFTS),
        ),
        (
            "type doc draft",
            |s, _| s.set_doc_new_block_draft("Note"),
            frame.union(DomainMask::DOC_DRAFTS),
        ),
        (
            "toggle studio panel",
            |s, _| s.toggle_studio_panel(),
            committed.union(DomainMask::CHROME),
        ),
        (
            "scroll stream",
            |s, _| s.set_stream_scroll_offset(4_000),
            frame.union(DomainMask::STREAM),
        ),
        (
            "same scroll",
            |s, _| s.set_stream_scroll_offset(4_000),
            DomainMask::NONE,
        ),
        (
            "cycle sync transport",
            |s, _| s.cycle_sync_transport(),
            frame.union(DomainMask::SYNC),
        ),
        (
            "open palette",
            |s, _| s.open_palette(),
            frame.union(DomainMask::NAV).union(DomainMask::PALETTE),
        ),
    ];
    for (label, action, expected) in cases {
        let before = DomainValues::project(&st);
        action(&mut st, task);
        let changed = before.changed(&st);
        assert_eq!(
            changed, expected,
            "{label}: published {changed:?}, expected {expected:?}"
        );
        assert_eq!(
            DomainValues::project(&st).changed(&st),
            DomainMask::NONE,
            "{label}: projection is stable"
        );
    }
}

#[test]
fn history_is_bounded_and_nv_app_snapshot_restore_roundtrips_cleanly() {
    let mut state = WorkspaceState::default();
    for i in 0..80 {
        if i % 2 == 0 {
            state.set_accent(AccentTheme::Amber);
        } else {
            state.set_accent(AccentTheme::Cyan);
        }
    }
    assert_eq!(state.history.len(), MAX_HISTORY);
    assert_eq!(state.cursor, MAX_HISTORY - 1);

    state.scrub_first();
    assert_eq!(state.cursor, 0);
    state.scrub_undo();
    assert_eq!(state.cursor, 0);

    state.scrub_live();
    assert_eq!(state.cursor, MAX_HISTORY - 1);
    state.scrub_redo();
    assert_eq!(state.cursor, MAX_HISTORY - 1);

    let mut app = common::headless_module(SurfaceId::ROOT);
    let measured = app.measure(NvSizeConstraints {
        min_w: 320.0,
        max_w: 960.0,
        min_h: 240.0,
        max_h: 640.0,
    });
    assert_eq!((measured.width, measured.height), (960.0, 640.0));
    assert_eq!(app.hit_test(10.0, 10.0, 0), NvGestureDisposition::Claim);

    let direct_entries = [
        NvMapEntry::new("accent", NvValue::from_str("amber")),
        NvMapEntry::new("view", NvValue::from_str("metrics")),
        NvMapEntry::new("studioOpen", NvValue::bool(true)),
        NvMapEntry::new("syncTransport", NvValue::from_str("usb-mux")),
        NvMapEntry::new("syncPeers", NvValue::i64(3)),
        NvMapEntry::new("syncKbps", NvValue::f64(4.6)),
        NvMapEntry::new("syncCompression", NvValue::f64(7.2)),
        NvMapEntry::new("syncRttMs", NvValue::f64(0.8)),
    ];
    // SAFETY: `direct_entries` outlives `direct_props`.
    let direct_props = unsafe { NvPropsRef::from_slice(&direct_entries) };
    assert!(app.set_props(direct_props));
    let _ = app.render(FrameId(1));
    let mut rp = nativeview_store::RowPatch::new();
    rp.set(nativeview_tables::tables::Visual::OPACITY, 0.95);
    let mut words = Vec::new();
    assert!(nativeview_store::FlatResource::write_words(&rp, &mut words));
    let patch = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: 0,
        node_path: vec![0],
        target_test_id: None,
        row_patch_words: words,
        text_updates: vec![],
        text_replacements: vec![],
    };
    assert!(app.apply_hot_patch(&patch));
    let _ = app.render(FrameId(2));

    let saved = app.snapshot_state().to_vec();
    assert!(!saved.is_empty());
    assert!(
        saved.starts_with(&WORKSPACE_SNAPSHOT_MAGIC),
        "snapshot_state must emit binary WorkspaceSnapshot format"
    );

    let mut restored_app = common::headless_module(SurfaceId::ROOT);
    restored_app.restore_state(b"{not-valid-binary");
    assert_eq!(
        restored_app.state_snapshot().current.studio.accent,
        AccentTheme::Cyan
    );

    restored_app.restore_state(&saved);
    let snap = restored_app.state_snapshot();
    assert_eq!(snap.current.studio.accent, AccentTheme::Amber);
    assert_eq!(snap.current.active_view, ActiveView::Metrics);
    assert!(snap.current.studio.panel_open);
    assert_eq!(snap.sync_telemetry.transport, SyncTransportMode::UsbMux);
    assert_eq!(snap.sync_telemetry.connected_peers, 3);
    assert_eq!(snap.sync_telemetry.kbps_tenths, 46);
    assert_eq!(snap.sync_telemetry.compression_tenths, 72);
    assert_eq!(snap.sync_telemetry.rtt_ms_tenths, 8);

    let green_entries = [NvMapEntry::new("accent", NvValue::from_str("green"))];
    // SAFETY: `green_entries` outlives the synchronous `set_props` call.
    assert!(restored_app.set_props(unsafe { NvPropsRef::from_slice(&green_entries) }));
    assert_eq!(
        restored_app.state_snapshot().current.studio.accent,
        AccentTheme::Green
    );

    register_studio_tables();
    let frame = restored_app.render(FrameId(3));
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 960.0,
            height: 640.0,
            scale_factor: 1.0,
        },
    );
    let mut host = StoreWireReplica::new(backend, nativeview_tables::tables::core_realization_order());
    host.submit_nv02_frame(frame).unwrap();
    let tree = host.backend().render_ascii_tree(host.store());
    assert!(tree.contains("Live Metrics"));
    assert!(tree.contains("LIVE SYNC"));
    assert!(tree.contains("USB Mux"));
    assert!(tree.contains("3 peers"));
    assert!(tree.contains("4.6 KB/s | 7.2x | 0.8ms"));

    let mut s2 = WorkspaceState::default();
    s2.set_radius(CornerRadiusMode::Pill);
    s2.set_density(DensityMode::Compact);
    s2.toggle_xray();
    s2.send_quick_reply(ChannelKind::Engineering, "Checking roundtrip");
    let raw = s2.to_bytes();
    assert!(raw.starts_with(&WORKSPACE_SNAPSHOT_MAGIC));
    let decoded = WorkspaceState::from_bytes(&raw).expect("roundtrip state");
    assert_eq!(decoded, s2);
}

fn studio_cdylib_path() -> PathBuf {
    let root = workspace_root(Path::new(env!("CARGO_MANIFEST_DIR")));
    build_workspace_cdylib(&root, "nativeview-studio-workspace")
}

fn studio_replica(vp: Viewport) -> StoreWireReplica<HeadlessBackend> {
    register_studio_tables();
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, vp);
    StoreWireReplica::new(backend, nativeview_tables::tables::core_realization_order())
}

fn press_hot_id(host: &mut StoreWireReplica<HeadlessBackend>, inst: &mut HotAppInstance, tid: &str, fid: u64) {
    let nid = host.store().find_by_test_id(tid).unwrap_or_else(|| panic!("missing testID='{tid}'"));
    let rect = host.backend().layout_of(nid).unwrap();
    let mut ev = EventBatchBuf::new();
    ev.push_press(SurfaceId::ROOT, nid, TimestampUs(fid * 16_000), rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    assert!(inst.dispatch_events(ev.as_validated()));
    host.submit_nv02_frame(inst.render(FrameId(fid))).unwrap();
}

#[test]
fn tier2_cdylib_hotswap_loads_via_nv_get_interface_and_preserves_full_state() {
    let dylib_path = studio_cdylib_path();
    let vp = Viewport { width: 960.0, height: 640.0, scale_factor: 1.0 };
    let mut host = studio_replica(vp);

    let mut inst = HotAppInstance::load(&dylib_path, SurfaceId::ROOT, 1, None).expect("load gen 1");
    let f1 = inst.render(FrameId(1));
    assert!(!f1.is_empty());
    host.submit_nv02_frame(f1).unwrap();
    let tree1 = host.backend().render_ascii_tree(host.store());
    assert!(tree1.contains("AETHER") && tree1.contains("AET-101"));

    press_hot_id(&mut host, &mut inst, "btn-new-task", 2);
    press_hot_id(&mut host, &mut inst, "accent-violet", 3);
    press_hot_id(&mut host, &mut inst, "toggle-xray", 4);
    let tree_before = host.backend().render_ascii_tree(host.store());
    assert!(tree_before.contains("AET-105") && tree_before.contains("X-Ray HUD: ON") && tree_before.contains("Snapshot 4 / 4"));

    let outcome = inst.reload(&dylib_path).expect("reload gen 2");
    assert_eq!((outcome.generation, inst.generation()), (2, 2));

    let mut host2 = studio_replica(vp);
    host2.submit_nv02_frame(inst.render(FrameId(5))).unwrap();
    let tree2 = host2.backend().render_ascii_tree(host2.store());
    assert!(tree2.contains("AET-105"), "lost new task after reload:\n{tree2}");
    assert!(tree2.contains("X-Ray HUD: ON"), "lost X-Ray toggle after reload:\n{tree2}");
    assert!(tree2.contains("Snapshot 4 / 4"), "lost time-travel history after reload:\n{tree2}");
}

#[test]
fn tier2_cdylib_rejects_incompatible_state_snapshot_and_wire_schema() {
    let dylib_path = studio_cdylib_path();
    let vp = Viewport { width: 960.0, height: 640.0, scale_factor: 1.0 };
    let mut host = studio_replica(vp);

    let mut inst = HotAppInstance::load(&dylib_path, SurfaceId::ROOT, 1, None).expect("load gen 1");
    let frame1 = inst.render(FrameId(1)).to_vec();
    host.submit_nv02_frame(&frame1).unwrap();

    // 1. Intentional wire-level `SchemaMismatch`: corrupt the first `DeclareTables` schema hash.
    assert!(frame1.len() >= 48 && frame1[24] == Op::DeclareTables as u8);
    let expected_key = u64::from_le_bytes(frame1[32..40].try_into().unwrap());
    let mut mismatched_frame = frame1.clone();
    mismatched_frame[40] ^= 0x01;
    let mut bad_host = studio_replica(vp);
    let err = bad_host.submit_nv02_frame(&mismatched_frame);
    assert!(
        matches!(err, Err(BackendError::NeedsKeyframe(Some(WireError::SchemaMismatch { key }))) if key == expected_key),
        "expected NeedsKeyframe(Some(SchemaMismatch {{ key: {expected_key:#x} }})), got {err:?}"
    );
    bad_host.submit_nv02_frame(&frame1).unwrap();
    assert!(bad_host.backend().render_ascii_tree(bad_host.store()).contains("AETHER"));

    // 2. Capture a real mutated snapshot, then forge incompatible schema versions (with valid
    //    recomputed XXH64 checksums) and a corrupted-checksum payload.
    press_hot_id(&mut host, &mut inst, "btn-new-task", 2);
    press_hot_id(&mut host, &mut inst, "toggle-xray", 3);
    let valid_snap = inst.snapshot_state().to_vec();
    assert!(valid_snap.starts_with(&WORKSPACE_SNAPSHOT_MAGIC));

    let ver_off = WORKSPACE_SNAPSHOT_MAGIC.len();
    let forge_version = |ver: u16| {
        let mut buf = valid_snap.clone();
        buf[ver_off..ver_off + 2].copy_from_slice(&ver.to_le_bytes());
        let tail = buf.len() - 8;
        let crc = xxh64(&buf[..tail], 0);
        buf[tail..].copy_from_slice(&crc.to_le_bytes());
        buf
    };
    let mut bad_crc = valid_snap.clone();
    bad_crc[ver_off + 2] ^= 0x01;

    for (label, bad_snap) in [
        ("future-version", forge_version(WORKSPACE_SNAPSHOT_VERSION + 1)),
        ("legacy-version", forge_version(WORKSPACE_SNAPSHOT_VERSION - 1)),
        ("corrupt-checksum", bad_crc),
    ] {
        let mut cold = HotAppInstance::load(&dylib_path, SurfaceId::ROOT, 1, Some(&bad_snap))
            .unwrap_or_else(|err| panic!("load with {label} snapshot failed: {err}"));
        let mut replica = studio_replica(vp);
        replica.submit_nv02_frame(cold.render(FrameId(1))).unwrap();
        let tree = replica.backend().render_ascii_tree(replica.store());
        assert!(tree.contains("AETHER") && tree.contains("Snapshot 1 / 1"), "{label}:\n{tree}");
        assert!(!tree.contains("AET-105") && !tree.contains("X-Ray HUD: ON"), "{label}:\n{tree}");
        press_hot_id(&mut replica, &mut cold, "btn-new-task", 2);
        assert!(replica.backend().render_ascii_tree(replica.store()).contains("AET-105"));
    }
}

#[test]
fn layout_fits_cleanly_at_960x640_and_640x420_and_rasterizes_screenshots() {
    let dump_dir = std::env::var("NV_STUDIO_DUMP_DIR").ok().map(PathBuf::from);
    if let Some(dir) = &dump_dir {
        std::fs::create_dir_all(dir).expect("create dump dir");
    }
    let check_and_dump = |h: &mut MultiBackendHarness, label: &str, file: &str| {
        h.assert_no_horizontal_overflow(label);
        if let Some(dir) = &dump_dir {
            write_ppm(&dir.join(file), &h.rasterize());
        }
    };

    let mut h960 = MultiBackendHarness::new(960.0, 640.0);
    h960.assert_no_horizontal_overflow("960x640-board");
    let buf_board = h960.rasterize();
    assert!(
        buf_board.pixels().iter().any(|&p| p != 0x000b1120),
        "board screenshot should render non-empty UI pixels"
    );
    if let Some(dir) = &dump_dir {
        write_ppm(&dir.join("01_board_960x640.ppm"), &buf_board);
    }

    h960.press("nav-engineering");
    check_and_dump(&mut h960, "960x640-engineering", "02_engineering_960x640.ppm");
    h960.press("nav-metrics");
    h960.press("stress-add-8");
    check_and_dump(&mut h960, "960x640-metrics", "03_metrics_960x640.ppm");
    for id in ["nav-board", "accent-violet", "radius-pill", "toggle-xray"] {
        h960.press(id);
    }
    check_and_dump(&mut h960, "960x640-xray-violet", "04_xray_violet_960x640.ppm");

    let mut h640 = MultiBackendHarness::new(640.0, 420.0);
    check_and_dump(&mut h640, "640x420-board", "05_board_640x420.ppm");
    h640.press("nav-engineering");
    check_and_dump(&mut h640, "640x420-engineering", "06_engineering_640x420.ppm");
    h640.press("nav-metrics");
    check_and_dump(&mut h640, "640x420-metrics", "07_metrics_640x420.ppm");
}

/// Regression guard: `KeychainSyncRow` must render the exact same DOM shape
/// (`sync-keychain-row` -> `sync-keychain-status` "Keychain: Unavailable") regardless of whether
/// the `secure-store` Cargo feature is compiled in, guaranteeing 0 cold-SSG hydration mismatches
/// between native prerender (`secure-store` enabled) and wasm32 client (`secure-store` disabled).
#[test]
fn keychain_sync_row_renders_identical_dom_when_capability_is_absent() {
    let h = MultiBackendHarness::new(1280.0, 800.0);
    let store = h.surface.surface().store();
    let row = store
        .find_by_test_id("sync-keychain-row")
        .expect("sync-keychain-row container must always mount");
    let status = store
        .find_by_test_id("sync-keychain-status")
        .expect("sync-keychain-status leaf must always mount");
    assert_eq!(
        store.parent(status),
        Some(row),
        "sync-keychain-status must be a direct child of sync-keychain-row"
    );
    assert_eq!(
        store.children(row),
        &[status],
        "no keychain action or editor nodes may mount when secure-store capability is unavailable"
    );
    let html = h.html();
    assert!(
        html.contains("data-testid=\"sync-keychain-row\"")
            && html.contains("data-testid=\"sync-keychain-status\"")
            && html.contains("Keychain: Unavailable"),
        "SSR HTML must emit unified keychain row markup: {html}"
    );
}
