//! Integration, live `StateSlab` replay, zero-remount workbench preset, binary `NVTT` codec,
//! keyboard scrubbing, and Web SSR tests for Tier 3 `workbench-time-travel-inspector`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorScheme, EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_codec::CodecError;
use nativeview_reactive::{slot_key, FlushMode, ReactiveRuntime, Signal, SlotChangeKind};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    use_theme, use_time_travel, use_workbench_state, ComponentWorkbench, ThemeProvider,
    TimeTravelHandle, TimeTravelInspector, TimeTravelTimeline, WorkbenchHandle, WorkbenchPreset,
};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text};

fn story_text(store: &nativeview_store::NodeStore) -> String {
    let body = store.find_by_test_id("story-body").expect("story-body");
    let mut out = String::new();
    for &cid in store.children(body) {
        if let Some(t) = store.try_row::<TextContent>(cid) {
            out.push_str(t.text());
        }
    }
    out
}

#[test]
fn time_travel_timeline_replays_live_signals_truncates_branch_and_roundtrips_binary_codec() {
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

    // Step back to frame 1 -> live signals rewind in place!
    rt.run(|| {
        let rep = tl.step_back(&rt).unwrap().expect("hydrated frame 1");
        assert!(rep.adopted >= 2);
        assert_eq!(counter.get(), 2);
        name.with_view(|s| assert_eq!(s, "Ada"));

        // Step back to frame 0 -> live signals rewind to initial!
        let _ = tl.step_back(&rt).unwrap().expect("hydrated frame 0");
        assert_eq!(counter.get(), 1);
        assert!(!tl.can_step_back());
        assert!(tl.can_step_forward());

        // Step forward -> frame 1 again.
        let _ = tl.step_forward(&rt).unwrap().expect("hydrated frame 1");
        assert_eq!(counter.get(), 2);

        // Record new branch from frame 1 -> truncates frame 2!
        counter.set(99);
        tl.record_runtime(&rt, "Branch 99", 400).unwrap();
    });
    assert_eq!(tl.len(), 3);
    assert_eq!(tl.current().unwrap().label, "Branch 99");
    assert!(!tl.can_step_forward());

    // Binary NVTT codec roundtrip + exact error variant checks!
    let encoded = tl.encode_binary().expect("encode NVTT");
    assert_eq!(&encoded[0..4], b"NVTT");
    assert_eq!(encoded[4], 1);
    let decoded = TimeTravelTimeline::decode_binary(&encoded).expect("decode NVTT");
    assert_eq!(decoded, tl);

    // Exact BadMagic check.
    assert!(matches!(TimeTravelTimeline::decode_binary(b"NOPE123456"), Err(CodecError::BadMagic)));
    // Exact BadVersion check at byte 4.
    let mut bad_ver = encoded.clone();
    bad_ver[4] = 99;
    assert!(matches!(TimeTravelTimeline::decode_binary(&bad_ver), Err(CodecError::BadVersion(99))));
    // Trailing garbage rejected.
    let mut trailing = encoded.clone();
    trailing.push(0xAA);
    assert!(matches!(TimeTravelTimeline::decode_binary(&trailing), Err(CodecError::TrailingBytes(1))));
    // Corrupted embedded NVSS snapshot rejected.
    let mut bad_snap = encoded.clone();
    let last = bad_snap.len() - 1;
    bad_snap[last] ^= 0xFF;
    assert!(TimeTravelTimeline::decode_binary(&bad_snap).is_err());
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
    let story_mounts = Rc::new(Cell::new(0u32));
    let story_mounts_c = Rc::clone(&story_mounts);
    let wb_slot: Rc<RefCell<Option<WorkbenchHandle>>> = Rc::new(RefCell::new(None));
    let tt_slot: Rc<RefCell<Option<TimeTravelHandle>>> = Rc::new(RefCell::new(None));
    let count_slot: Rc<RefCell<Option<Signal<i32>>>> = Rc::new(RefCell::new(None));
    let wb_cap = Rc::clone(&wb_slot);
    let tt_cap = Rc::clone(&tt_slot);
    let count_cap = Rc::clone(&count_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let count = Signal::persisted("demo_count", 10i32);
        *count_cap.borrow_mut() = Some(count);
        let wb = use_workbench_state(WorkbenchPreset::DESKTOP_LIGHT);
        let tt = use_time_travel(32);
        *wb_cap.borrow_mut() = Some(wb);
        *tt_cap.borrow_mut() = Some(tt);
        let _ = tt.record("Initial 10", 1);

        let mounts = Rc::clone(&story_mounts_c);
        ThemeProvider::builder()
            .children(
                Node::new()
                    .child(
                        ComponentWorkbench::builder()
                            .workbench(wb)
                            .title("Counter Story".to_owned())
                            .test_id("wb")
                            .children({
                                mounts.set(mounts.get() + 1);
                                Node::new()
                                    .test_id("story-body")
                                    .child(Text(move || {
                                        let theme = use_theme();
                                        let mode = if theme.is_dark() { "DARK" } else { "LIGHT" };
                                        let hc = if theme.is_high_contrast() { "HC" } else { "STD" };
                                        format!("STORY:{}:{}:{:.2}:{}", mode, hc, theme.text_scale, count.get())
                                    }))
                                    .into_any_view()
                            })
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

    assert_eq!(story_mounts.get(), 1);
    assert_eq!(story_text(surface.store()), "STORY:LIGHT:STD:1.00:10");

    // Toggle Dark + High Contrast + 1.5x TextScale via WorkbenchHandle -> ZERO story remounts!
    let wb = wb_slot.borrow().expect("workbench handle");
    let tt = tt_slot.borrow().expect("time travel handle");
    let count = count_slot.borrow().expect("counter signal");
    surface.runtime().run(|| {
        wb.toggle_color_scheme();
        wb.toggle_high_contrast();
        wb.set_text_scale(1.5);
        assert_eq!(wb.preset().color_scheme, ColorScheme::Dark);
    });
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(story_mounts.get(), 1, "preset switches must NOT remount story");
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:10");

    // Mutate live signal, record checkpoints, then scrub backward via keyboard ArrowUp on listbox!
    surface.runtime().run(|| {
        count.set(25);
        let _ = tt.record("Set 25", 2);
        count.set(77);
        let _ = tt.record("Set 77", 3);
    });
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:77");

    let list_node = surface.store().find_by_test_id("tt-list").expect("tt-list");
    let mut key_ev = EventBatchBuf::new();
    key_ev.push_key(
        SurfaceId::new(1, 0),
        list_node,
        TimestampUs(50),
        InteractionEvent::KeyDown,
        "ArrowUp",
        "ArrowUp",
        EventFlags::EMPTY,
        0,
    );
    surface.dispatch_events(key_ev.as_validated());
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(
        story_text(surface.store()),
        "STORY:DARK:HC:1.50:25",
        "ArrowUp on TimeTravelInspector listbox must rewind live StateSlab signal to 25"
    );

    // Home jumps to frame 0 (value 10), End jumps back to latest (value 77).
    let mut home_ev = EventBatchBuf::new();
    home_ev.push_key(
        SurfaceId::new(1, 0),
        list_node,
        TimestampUs(60),
        InteractionEvent::KeyDown,
        "Home",
        "Home",
        EventFlags::EMPTY,
        0,
    );
    surface.dispatch_events(home_ev.as_validated());
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(story_text(surface.store()), "STORY:DARK:HC:1.50:10");

    // Verify Web SSR emits group toolbar, aria-pressed, listbox, option, aria-activedescendant, and diff!
    let html = WebBackend::new().render_html(surface.store());
    assert!(html.contains("role=\"group\""), "missing group role in SSR");
    assert!(html.contains("role=\"listbox\""), "missing listbox role in SSR");
    assert!(html.contains("role=\"option\""), "missing option role in SSR");
    assert!(html.contains("aria-activedescendant=\"tt-frame-1\""), "missing active descendant in SSR: {html}");
    assert!(html.contains("aria-pressed=\"true\""), "missing aria-pressed in SSR");
}
