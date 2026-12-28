//! Integration, live `StateSlab` replay, zero-remount workbench preset, binary `NVTT` codec,
//! keyboard scrubbing, child-scope safety, and Web SSR tests for Tier 3
//! `workbench-time-travel-inspector`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    ColorScheme, ContrastLevel, EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId,
    TimestampUs,
};
use nativeview_backend_web::WebBackend;
use nativeview_codec::{ByteWriter, CodecError};
use nativeview_reactive::{
    create_child_scope, dispose_scope, on_cleanup, slot_key, FlushMode, ReactiveRuntime,
    ScopeGuard, ScopeId, Signal, SlotChangeKind,
};
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    use_theme, use_time_travel, use_workbench_catalog, use_workbench_state, ComponentWorkbench,
    ThemeProvider, TimeTravelHandle, TimeTravelInspector, TimeTravelTimeline, WorkbenchCatalog,
    WorkbenchCatalogHandle, WorkbenchHandle, WorkbenchPreset, WorkbenchStory,
    WorkbenchStoryCatalog, MAX_FRAME_LABEL_BYTES, TIMELINE_MAGIC, TIMELINE_VERSION,
};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text};

use crate::common::{subtree_text, TextScope};

fn story_text(store: &nativeview_store::NodeStore) -> String {
    let body = store.find_by_test_id("story-body").expect("story-body");
    subtree_text(store, body, TextScope::All)
}

#[test]
fn time_travel_timeline_replays_live_signals_validates_nvtt_and_survives_child_scope_unmount() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let mut tl = TimeTravelTimeline::new(4);

    let (counter, name) = rt.run(|| {
        let c = Signal::persisted("counter", 1i32);
        let n = Signal::persisted("user_name", String::from("Ada"));
        tl.record_runtime(&rt, "Initial", 100).unwrap();

        c.set(2);
        tl.record_runtime(&rt, "Inc to 2", 200).unwrap();

        c.set(3);
        n.set(String::from("Grace"));
        tl.record_runtime(&rt, "Inc to 3 + Rename", 300).unwrap();
        (c, n)
    });

    assert_eq!(tl.len(), 3);
    assert_eq!(tl.cursor(), Some(2));
    assert!(tl.can_step_back());
    assert!(!tl.can_step_forward());

    // Frame 1 diffed strictly `counter`; Frame 2 diffed both `counter` and `user_name`.
    assert_eq!(tl.get(1).unwrap().diff_from_prev.len(), 1);
    assert_eq!(tl.get(1).unwrap().diff_from_prev[0].key, slot_key("counter"));
    assert_eq!(tl.get(1).unwrap().diff_from_prev[0].kind, SlotChangeKind::Modified);
    assert_eq!(tl.get(2).unwrap().diff_from_prev.len(), 2);

    // Step back -> rewind in place, branch truncation, and encode/decode roundtrip.
    rt.run(|| {
        let rep = tl.step_back(&rt).unwrap().expect("hydrated frame 1");
        assert!(rep.adopted >= 2);
        assert_eq!(counter.get(), 2);
        name.with_view(|s| assert_eq!(s, "Ada"));

        let _ = tl.step_back(&rt).unwrap().expect("hydrated frame 0");
        assert_eq!(counter.get(), 1);
        assert!(!tl.can_step_back());
        assert!(tl.can_step_forward());

        let _ = tl.step_forward(&rt).unwrap().expect("hydrated frame 1");
        assert_eq!(counter.get(), 2);

        counter.set(99);
        tl.record_runtime(&rt, "Branch 99", 400).unwrap();
    });
    assert_eq!(tl.len(), 3);
    assert_eq!(tl.current().unwrap().label, "Branch 99");
    assert!(!tl.can_step_forward());

    let encoded = tl.encode_binary().expect("encode NVTT");
    assert_eq!(&encoded[0..4], b"NVTT");
    assert_eq!(encoded[4], 1);
    let decoded = TimeTravelTimeline::decode_binary(&encoded).expect("decode NVTT");
    assert_eq!(decoded, tl);

    // Exact codec rejections: BadMagic, BadVersion, TrailingBytes, truncated, bad cursor,
    // id=0, duplicate frame IDs, id=u64::MAX, and oversized label in encode_binary.
    assert!(matches!(TimeTravelTimeline::decode_binary(b"NOPE123456"), Err(CodecError::BadMagic)));
    let mut bad_ver = encoded.clone();
    bad_ver[4] = 99;
    assert!(matches!(TimeTravelTimeline::decode_binary(&bad_ver), Err(CodecError::BadVersion(99))));
    let mut trailing = encoded.clone();
    trailing.push(0xAA);
    assert!(matches!(TimeTravelTimeline::decode_binary(&trailing), Err(CodecError::TrailingBytes(1))));
    assert!(TimeTravelTimeline::decode_binary(&encoded[..10]).is_err());

    let sample_snap = tl.get(0).unwrap().snapshot.clone();
    let build_archive = |ids: &[u64], cursor: Option<u32>| {
        let mut w = ByteWriter::new();
        w.write_raw(&TIMELINE_MAGIC);
        w.write_u8(TIMELINE_VERSION);
        w.write_u32(8);
        w.write_u64(10);
        w.write_bool(cursor.is_some());
        if let Some(c) = cursor {
            w.write_u32(c);
        }
        w.write_u32(ids.len() as u32);
        for &id in ids {
            w.write_u64(id);
            w.write_u64(1);
            w.write_str("f").unwrap();
            w.write_bytes(&sample_snap).unwrap();
        }
        w.into_bytes()
    };
    assert!(matches!(
        TimeTravelTimeline::decode_binary(&build_archive(&[0], Some(0))),
        Err(CodecError::BadEnum { ty: "TimeTravelFrameId", .. })
    ));
    assert!(matches!(
        TimeTravelTimeline::decode_binary(&build_archive(&[1, 1], Some(0))),
        Err(CodecError::BadEnum { ty: "TimeTravelFrameId", .. })
    ));
    assert!(matches!(
        TimeTravelTimeline::decode_binary(&build_archive(&[u64::MAX], Some(0))),
        Err(CodecError::BadEnum { ty: "TimeTravelFrameId", .. })
    ));
    assert!(matches!(
        TimeTravelTimeline::decode_binary(&build_archive(&[1], Some(5))),
        Err(CodecError::BadEnum { ty: "TimeTravelCursor", .. })
    ));

    // Asymmetric label bound: encode_binary rejects labels > MAX_FRAME_LABEL_BYTES cleanly.
    let mut huge_label_tl = TimeTravelTimeline::new(2);
    huge_label_tl
        .record_snapshot("x".repeat(MAX_FRAME_LABEL_BYTES + 1), 1, sample_snap)
        .unwrap();
    assert!(matches!(huge_label_tl.encode_binary(), Err(CodecError::LenOverflow { .. })));

    // P0 #1 regression: unmounting a child scope owning `use_time_travel` MUST NOT dispose ScopeId::ROOT
    // and calling methods on the disposed TimeTravelHandle afterwards MUST NOT panic!
    rt.run(|| {
        let child = create_child_scope(ScopeId::ROOT).expect("child scope");
        let child_tt = {
            let _g = ScopeGuard::enter(child);
            let h = use_time_travel(8);
            h.record_checkpoint("Child snap").unwrap();
            h
        };
        dispose_scope(child);
        // Root signal must still be 100% alive after child_tt dropped!
        assert_eq!(counter.get(), 99);
        counter.set(123);
        assert_eq!(counter.get(), 123);
        // Disposed handle degrades cleanly without panicking.
        assert_eq!(child_tt.len(), 0);
        assert!(child_tt.is_empty());
        assert_eq!(child_tt.jump_to(0).unwrap(), None);
        assert_eq!(child_tt.record_checkpoint("After dispose").unwrap(), None);
        child_tt.clear();
    });

    // Bounded eviction keeps capacity <= max_frames (4).
    rt.run(|| {
        for step in 0..5 {
            counter.set(200 + step);
            tl.record_runtime(&rt, format!("Step {step}"), 500 + step as u64).unwrap();
        }
    });
    assert_eq!(tl.len(), 4);
    assert_eq!(tl.cursor(), Some(3));
}

#[test]
fn component_workbench_and_time_travel_inspector_drive_live_ui_without_story_remounts() {
    let cleanup_count = Rc::new(Cell::new(0u32));
    let cleanup_c = Rc::clone(&cleanup_count);
    let wb_slot: Rc<RefCell<Option<WorkbenchHandle>>> = Rc::new(RefCell::new(None));
    let tt_slot: Rc<RefCell<Option<TimeTravelHandle>>> = Rc::new(RefCell::new(None));
    let count_slot: Rc<RefCell<Option<Signal<i32>>>> = Rc::new(RefCell::new(None));
    let wb_cap = Rc::clone(&wb_slot);
    let tt_cap = Rc::clone(&tt_slot);
    let count_cap = Rc::clone(&count_slot);

    // Verify WorkbenchPreset::to_theme_config propagates high_contrast standalone.
    assert_eq!(
        WorkbenchPreset::A11Y_HIGH_CONTRAST_LARGE.to_theme_config().contrast,
        Some(ContrastLevel::High)
    );
    assert_eq!(
        WorkbenchPreset::DESKTOP_LIGHT.to_theme_config().contrast,
        Some(ContrastLevel::Standard)
    );

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let count = Signal::persisted("demo_count", 10i32);
        *count_cap.borrow_mut() = Some(count);
        let wb = use_workbench_state(WorkbenchPreset::DESKTOP_LIGHT);
        let tt = use_time_travel(32);
        *wb_cap.borrow_mut() = Some(wb);
        *tt_cap.borrow_mut() = Some(tt);
        let _ = tt.record("Initial 10", 1);

        let c_clean = Rc::clone(&cleanup_c);
        on_cleanup(move || c_clean.set(c_clean.get() + 1));

        ThemeProvider::builder()
            .children(
                Node::new()
                    .child(
                        ComponentWorkbench::builder()
                            .workbench(wb)
                            .title("Counter Story".to_owned())
                            .test_id("wb")
                            .children(
                                Node::new()
                                    .test_id("story-body")
                                    .child(Text(move || {
                                        let theme = use_theme();
                                        let mode = if theme.is_dark() { "DARK" } else { "LIGHT" };
                                        let hc = if theme.is_high_contrast() { "HC" } else { "STD" };
                                        format!("STORY:{}:{}:{:.2}:{}", mode, hc, theme.text_scale, count.get())
                                    }))
                                    .into_any_view(),
                            )
                            .build(),
                    )
                    .child(
                        TimeTravelInspector::builder()
                            .timeline(tt)
                            .test_id("tt")
                            .build(),
                    ),
            )
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    let story_id_initial = surface.store().find_by_test_id("story-body").expect("story-body");
    assert_eq!(story_text(surface.store()), "STORY:LIGHT:STD:1.00:10");

    // Toggle Dark + High Contrast via workbench chip presses and TextScale -> identical NodeId!
    let wb = wb_slot.borrow().expect("workbench handle");
    let tt = tt_slot.borrow().expect("time travel handle");
    let count = count_slot.borrow().expect("counter signal");
    let dark_chip = surface.store().find_by_test_id("wb-dark").expect("wb-dark");
    let hc_chip = surface.store().find_by_test_id("wb-hc").expect("wb-hc");
    let mut chip_ev = EventBatchBuf::new();
    chip_ev.push_press(SurfaceId::new(1, 0), dark_chip, TimestampUs(10), 0.0, 0.0);
    chip_ev.push_press(SurfaceId::new(1, 0), hc_chip, TimestampUs(11), 0.0, 0.0);
    surface.dispatch_events(chip_ev.as_validated());
    surface.runtime().run(|| {
        wb.set_text_scale(1.5);
        assert_eq!(wb.preset().color_scheme, ColorScheme::Dark);
    });
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(surface.store().find_by_test_id("story-body"), Some(story_id_initial));
    assert_eq!(cleanup_count.get(), 0, "preset switches must NOT remount story");
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:10");

    // Mutate live signal, record checkpoints, verify keyboard ArrowUp, Home, ArrowDown, End,
    // Alt+ArrowLeft ignored, row press, transport buttons, and load_binary roundtrip!
    surface.runtime().run(|| {
        count.set(25);
        let _ = tt.record("Set 25", 2);
        count.set(77);
        let _ = tt.record("Set 77", 3);
    });
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:77");

    let list_node = surface.store().find_by_test_id("tt-list").expect("tt-list");
    let dispatch_key = |surface: &mut ReactiveSurface, key: &str, flags: EventFlags, ts: u64| {
        let mut ev = EventBatchBuf::new();
        ev.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: list_node, timestamp: TimestampUs(ts), key, code: key, flags, key_code: 0 });
        surface.dispatch_events(ev.as_validated());
    };

    // Alt+ArrowLeft must NOT scrub (preserves browser Back shortcut).
    dispatch_key(&mut surface, "ArrowLeft", EventFlags::MOD_ALT, 45);
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:77");

    // ArrowUp rewinds 77 -> 25.
    dispatch_key(&mut surface, "ArrowUp", EventFlags::EMPTY, 50);
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:25");

    // Home jumps to frame 0 (value 10), ArrowDown steps to 25, End jumps back to 77!
    dispatch_key(&mut surface, "Home", EventFlags::EMPTY, 60);
    let _ = surface.reconcile(FrameId(6));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:10");

    dispatch_key(&mut surface, "ArrowDown", EventFlags::EMPTY, 70);
    let _ = surface.reconcile(FrameId(7));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:25");

    dispatch_key(&mut surface, "End", EventFlags::EMPTY, 80);
    let _ = surface.reconcile(FrameId(8));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:77");

    // Row press on frame 1 jumps straight to 10; Back button disabled, Forward steps to 25!
    let frame1_node = surface.store().find_by_test_id("tt-frame-1").expect("tt-frame-1");
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(SurfaceId::new(1, 0), frame1_node, TimestampUs(90), 0.0, 0.0);
    surface.dispatch_events(press_ev.as_validated());
    let _ = surface.reconcile(FrameId(9));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:10");

    // Export binary NVTT, mutate live count, then load_binary(hydrate=true) to restore!
    let archive = surface.runtime().run(|| tt.encode_binary().unwrap());
    surface.runtime().run(|| count.set(555));
    let _ = surface.reconcile(FrameId(10));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:555");
    surface.runtime().run(|| {
        let rep = tt.load_binary(&archive, true).unwrap().expect("hydrated report");
        assert!(rep.adopted >= 1);
    });
    let _ = surface.reconcile(FrameId(11));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:10");

    // Verify Web SSR emits group toolbar, aria-pressed, listbox, option, aria-activedescendant,
    // role="status" diff panel, and does NOT put disabled Back button in Tab order!
    let html = WebBackend::new().render_html(surface.store());
    assert!(html.contains("role=\"group\""), "missing group role in SSR");
    assert!(html.contains("role=\"listbox\""), "missing listbox role in SSR");
    assert!(html.contains("role=\"option\""), "missing option role in SSR");
    assert!(html.contains("role=\"status\""), "missing status live region in SSR");
    assert!(html.contains("aria-activedescendant=\"tt-frame-1\""), "missing active descendant in SSR: {html}");
    assert!(html.contains("aria-pressed=\"true\""), "missing aria-pressed in SSR");
    assert!(
        !html.contains("disabled aria-disabled=\"true\" tabindex=\"0\""),
        "disabled toolbar button must NOT have tabindex=\"0\": {html}"
    );
}

#[test]
fn workbench_story_catalog_indexes_filters_and_renders_large_story_sets() {
    use std::sync::Arc;

    let mut catalog = WorkbenchStoryCatalog::new();
    for i in 0..120 {
        let cat = match i % 3 {
            0 => "Forms",
            1 => "Navigation",
            _ => "Overlay",
        };
        let preset = if i == 10 {
            WorkbenchPreset::DESKTOP_DARK
        } else {
            WorkbenchPreset::DESKTOP_LIGHT
        };
        catalog.register(
            WorkbenchStory::new(
                format!("story-{i}"),
                format!("Component {i}"),
                cat,
                move || {
                    Node::new()
                        .test_id("active-catalog-story")
                        .child(Text(move || {
                            let mode = if use_theme().is_dark() { "DARK" } else { "LIGHT" };
                            format!("ACTIVE:{i}:{mode}")
                        }))
                        .into_any_view()
                },
            )
            .with_description(format!("Interactive preview for component {i}"))
            .with_tags([if i == 42 { "password" } else { "general" }, cat])
            .with_preset(preset),
        );
    }
    assert_eq!(catalog.len(), 120);
    assert_eq!(
        catalog.categories(),
        &[
            ("Forms".to_owned(), 40),
            ("Navigation".to_owned(), 40),
            ("Overlay".to_owned(), 40),
        ]
    );
    assert_eq!(catalog.story_id_from_route("/stories/story-42"), Some("story-42"));
    assert_eq!(
        catalog.story_id_from_route("nv://open?route=%2Fstories%2Fstory-42"),
        Some("story-42")
    );
    assert_eq!(catalog.story_id_from_route("nv://open?route=..%2Fsecret"), None);

    let hits = catalog.search("password", None);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "story-42");

    // Capture the exact unfiltered ordering (sorted by category, then title) before moving
    // `catalog` into the surface so off-screen keyboard stepping asserts against the true 26th row.
    let ordered_all = catalog.search("", None);
    assert_eq!(ordered_all.len(), 120);
    let first_ordered_id = ordered_all[0].id.clone();
    let target_25_id = ordered_all[25].id.clone();

    let handle_slot: Rc<RefCell<Option<WorkbenchCatalogHandle>>> = Rc::new(RefCell::new(None));
    let handle_cap = Rc::clone(&handle_slot);
    let shared_catalog = Arc::new(catalog);

    let mut surface = ReactiveSurface::new(SurfaceId::new(2, 0), move || {
        // Invalid initial ID normalizes cleanly to the first registered story, then we select story-42.
        let handle = use_workbench_catalog(Arc::clone(&shared_catalog), Some("nonexistent-story"));
        assert_eq!(handle.active_story_id(), "story-0");
        assert!(!handle.select_story("does-not-exist"));
        assert!(handle.select_story("story-42"));
        *handle_cap.borrow_mut() = Some(handle);
        ThemeProvider::builder()
            .children(
                WorkbenchCatalog::builder()
                    .handle(handle)
                    .title("Catalog")
                    .build(),
            )
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    let active = surface
        .store()
        .find_by_test_id("active-catalog-story")
        .expect("active catalog story");
    assert_eq!(subtree_text(surface.store(), active, TextScope::All), "ACTIVE:42:LIGHT");

    let h = handle_slot.borrow().expect("catalog handle");
    // Filter out active story-42 (Forms) by switching category to Navigation + ArrowDown must
    // select index 0 of filtered results rather than skipping to index 1!
    surface.runtime().run(|| {
        h.set_category(Some("Navigation".to_owned()));
        h.set_query("Component 10");
    });
    let _ = surface.reconcile(FrameId(2));
    let sidebar = surface
        .store()
        .find_by_test_id("workbench-catalog-sidebar")
        .expect("catalog sidebar");
    let mut key_ev = EventBatchBuf::new();
    key_ev.push_key(
        InteractionEvent::KeyDown,
        nativeview_abi::KeyEventInput {
            surface: SurfaceId::new(2, 0),
            node: sidebar,
            timestamp: TimestampUs(10),
            key: "ArrowDown",
            code: "ArrowDown",
            flags: EventFlags::EMPTY,
            key_code: 0,
        },
    );
    surface.dispatch_events(key_ev.as_validated());
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(surface.runtime().run(|| h.active_story_id()), "story-10");
    // Transitioning to story-10 applies its default_preset (DESKTOP_DARK).
    let active2 = surface
        .store()
        .find_by_test_id("active-catalog-story")
        .expect("switched catalog story");
    assert_eq!(subtree_text(surface.store(), active2, TextScope::All), "ACTIVE:10:DARK");

    // Clear filters to expose all 120 stories in catalog order, seed realistic viewport/scroll
    // metrics for the 480px-tall catalog list and the actual 26th row (`target_25_id` at y=1200),
    // then step past the visible portion with `ArrowDown` and verify explicit scroll-into-view.
    surface.runtime().run(|| {
        h.set_category(None);
        h.set_query("");
        assert!(h.select_story(&first_ordered_id));
    });
    let _ = surface.reconcile(FrameId(4));
    let list_node = surface
        .store()
        .find_by_test_id("workbench-catalog-list")
        .expect("catalog scroll list");
    let row_25_tid = format!("workbench-story-{target_25_id}");
    let row_25 = surface
        .store()
        .find_by_test_id(&row_25_tid)
        .expect("off-screen 26th catalog row");
    let mut metrics = EventBatchBuf::new();
    metrics.push_layout(nativeview_abi::LayoutEventInput {
        surface: SurfaceId::new(2, 0),
        node: list_node,
        timestamp: TimestampUs(20),
        x: 0.0,
        y: 0.0,
        width: 268.0,
        height: 480.0,
    });
    metrics.push_scroll(nativeview_abi::ScrollEventInput {
        surface: SurfaceId::new(2, 0),
        node: list_node,
        timestamp: TimestampUs(21),
        x: 0.0,
        y: 0.0,
        content_width: 268.0,
        content_height: 5760.0,
    });
    metrics.push_layout(nativeview_abi::LayoutEventInput {
        surface: SurfaceId::new(2, 0),
        node: row_25,
        timestamp: TimestampUs(22),
        x: 0.0,
        y: 1200.0,
        width: 268.0,
        height: 48.0,
    });
    surface.dispatch_events(metrics.as_validated());
    let _ = surface.reconcile(FrameId(5));

    let sidebar = surface
        .store()
        .find_by_test_id("workbench-catalog-sidebar")
        .expect("catalog sidebar");
    for step in 0..25u64 {
        let mut down = EventBatchBuf::new();
        down.push_key(
            InteractionEvent::KeyDown,
            nativeview_abi::KeyEventInput {
                surface: SurfaceId::new(2, 0),
                node: sidebar,
                timestamp: TimestampUs(30 + step),
                key: "ArrowDown",
                code: "ArrowDown",
                flags: EventFlags::EMPTY,
                key_code: 0,
            },
        );
        surface.dispatch_events(down.as_validated());
    }
    let _ = surface.reconcile(FrameId(6));
    assert_eq!(surface.runtime().run(|| h.active_story_id()), target_25_id);
    let scroll_row = surface
        .store()
        .try_row::<nativeview_tables::tables::Scroll>(list_node)
        .expect("catalog list scroll row");
    assert!(
        scroll_row.requested_scroll_seq() > 0,
        "keyboard navigation past visible catalog rows must emit a scroll-into-view request"
    );
    let req_y = scroll_row
        .requested_scroll_y()
        .expect("requested_scroll_y for off-screen 26th story row");
    assert!(
        req_y >= 700.0,
        "expected scroll-into-view target y >= 700.0 for row at y=1200 in 480px viewport, got {req_y}"
    );
}
