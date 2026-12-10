//! Integration and `CountingAlloc == 0` tests for [`TvRuntimeInput`] + [`SpatialFocusPolicy`]
//! inside `nv_runtime::SurfaceRuntime`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, SurfaceId, TimestampUs,
    ValidatedEvents,
};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
};
use nativeview_test_support::count_allocs;
use nativeview_tv::{SpatialFocusPolicy, TvRuntimeInput};
use nv_runtime::{AppFrame, Disposition, RuntimeApp, RuntimeBuilder};

#[derive(Default)]
struct TvLog {
    events: Mutex<Vec<(InteractionEvent, NodeId, bool)>>,
    closes: AtomicUsize,
    presses: AtomicUsize,
    focuses: AtomicUsize,
    record: AtomicBool,
}

struct TvApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
    log: Arc<TvLog>,
    close_request: bool,
    key_outcome: nativeview_abi::KeyOutcome,
}

impl RuntimeApp for TvApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !std::mem::take(&mut self.dirty) {
            return AppFrame::Clean;
        }
        AppFrame::Direct {
            changes: &self.changes,
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut changed = false;
        self.close_request = false;
        self.key_outcome = nativeview_abi::KeyOutcome::Consumed;
        let record = self.log.record.load(Ordering::Relaxed);
        for ev in events.iter() {
            if ev.is_custom() && ev.custom_name() == "close" {
                self.log.closes.fetch_add(1, Ordering::Relaxed);
                self.changes = ChangeSet::default();
                let mut tx = self.store.tx();
                tx.edit::<Overlay>(ev.node())
                    .options(OverlayFlags::CLOSE_ON_ESCAPE);
                tx.commit_into(&mut self.changes);
                self.dirty = true;
                changed = true;
                continue;
            }
            if let Some(kind) = ev.interaction() {
                if record {
                    self.log
                        .events
                        .lock()
                        .expect("events lock")
                        .push((kind, ev.node(), ev.focus_visible()));
                }
                match kind {
                    InteractionEvent::KeyDown => {
                        self.key_outcome = nativeview_abi::KeyOutcome::Unconsumed;
                        self.close_request |= ev.is_close_request_key_down();
                    }
                    InteractionEvent::Press => {
                        self.log.presses.fetch_add(1, Ordering::Relaxed);
                        changed = true;
                    }
                    InteractionEvent::Focus => {
                        self.log.focuses.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => {}
                }
            }
        }
        changed
    }

    fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_request)
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        std::mem::take(&mut self.key_outcome)
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

#[test]
fn tv_runtime_input_spatial_dpad_select_back_after_close_request_and_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (a, b, modal) = {
        let mut tx = store.tx();
        let row = tx.create();
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(400.0))
            .height(Length::points(100.0));
        let a = tx.create();
        let b = tx.create();
        for id in [a, b] {
            tx.edit::<Layout>(id)
                .width(Length::points(120.0))
                .height(Length::points(60.0));
            tx.edit::<Interaction>(id)
                .focusable(true)
                .listeners(EventSet::one(InteractionEvent::Press));
        }
        tx.set_children(row, &[a, b]);
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(200.0))
            .height(Length::points(120.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
        tx.set_children(NodeId::ROOT, &[row, modal]);
        tx.commit_into(&mut changes);
        (a, b, modal)
    };

    let log = Arc::new(TvLog::default());
    log.record.store(true, Ordering::Relaxed);
    let back_hits = Arc::new(AtomicUsize::new(0));
    let back_hits_cb = Arc::clone(&back_hits);

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .focus_traversal_policy(Box::new(SpatialFocusPolicy::new()))
        .app(Box::new(TvApp {
            store,
            changes,
            dirty: true,
            log: Arc::clone(&log),
            close_request: false,
            key_outcome: nativeview_abi::KeyOutcome::Consumed,
        }))
        .build();
    let _hooks = TvRuntimeInput::install(&mut rt, move |_focused| {
        back_hits_cb.fetch_add(1, Ordering::Relaxed);
        true
    })
    .expect("install tv runtime input");
    let _ = rt.tick(0.0).expect("initial tick");

    // 1. Open modal: GoBack closes modal via static #0 CloseRequestAction FIRST; TvRuntimeInput's
    // Back DefaultAction MUST NOT fire!
    let mut back = EventBatchBuf::new();
    back.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "GoBack", code: "BrowserBack", flags: EventFlags::EMPTY, key_code: 0 });
    let out = rt
        .dispatch_events_with_outcome(back.as_validated())
        .expect("dispatch back modal open");
    assert!(out.dirty);
    assert_eq!(out.disposition, Disposition::Consumed);
    assert_eq!(log.closes.load(Ordering::Relaxed), 1);
    assert_eq!(back_hits.load(Ordering::Relaxed), 0);
    assert!(rt.tick(0.0).expect("tick close modal"), "modal closes on tick");

    // 2. Modal closed: GoBack reaches TvRuntimeInput DefaultAction fallback!
    let out = rt
        .dispatch_events_with_outcome(back.as_validated())
        .expect("dispatch back modal closed");
    assert_eq!(out.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(back_hits.load(Ordering::Relaxed), 1);

    // 3. Focus node `a` via incoming Focus event, then D-pad ArrowRight moves to `b` via SpatialFocusPolicy!
    let mut focus_a = EventBatchBuf::new();
    focus_a.push_focus_with_flags(SurfaceId::ROOT, a, TimestampUs(2), EventFlags::FOCUS_VISIBLE);
    let _ = rt
        .dispatch_events_with_outcome(focus_a.as_validated())
        .expect("dispatch focus_a");
    assert_eq!(rt.focused_node().expect("focused_node"), Some(a));

    log.events.lock().expect("events lock").clear();
    let mut right = EventBatchBuf::new();
    right.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: a, timestamp: TimestampUs(3), key: "ArrowRight", code: "ArrowRight", flags: EventFlags::EMPTY, key_code: 39 });
    let out = rt
        .dispatch_events_with_outcome(right.as_validated())
        .expect("dispatch right");
    assert_eq!(out.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(rt.focused_node().expect("focused_node"), Some(b));
    assert_eq!(
        *log.events.lock().expect("events lock"),
        [
            (InteractionEvent::Blur, a, false),
            (InteractionEvent::Focus, b, true),
        ]
    );

    // 4. Select/Enter emits synthetic Press on `b`.
    log.events.lock().expect("events lock").clear();
    let mut select = EventBatchBuf::new();
    select.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: b, timestamp: TimestampUs(4), key: "Enter", code: "Enter", flags: EventFlags::EMPTY, key_code: 13 });
    let out = rt
        .dispatch_events_with_outcome(select.as_validated())
        .expect("dispatch select");
    assert!(out.dirty);
    assert_eq!(out.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(
        *log.events.lock().expect("events lock"),
        [(InteractionEvent::Press, b, false)]
    );

    // 5. Inside text input: ArrowLeft passes through to app untouched!
    log.events.lock().expect("events lock").clear();
    let mut left_in_text = EventBatchBuf::new();
    left_in_text.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: b, timestamp: TimestampUs(5), key: "ArrowLeft", code: "ArrowLeft", flags: EventFlags::IN_TEXT_INPUT, key_code: 37 });
    let out = rt
        .dispatch_events_with_outcome(left_in_text.as_validated())
        .expect("dispatch left_in_text");
    assert_eq!(out.disposition, Disposition::PassThrough);
    assert_eq!(rt.focused_node().expect("focused_node"), Some(b));
    assert_eq!(
        *log.events.lock().expect("events lock"),
        [(InteractionEvent::KeyDown, b, false)]
    );

    // 6. Zero-alloc guard on warm D-pad navigation, Select, and post-#0 Back fallback!
    let _ = modal;
    log.record.store(false, Ordering::Relaxed);
    let mut left = EventBatchBuf::new();
    left.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: b, timestamp: TimestampUs(6), key: "ArrowLeft", code: "ArrowLeft", flags: EventFlags::EMPTY, key_code: 37 });
    // Warm up left/right/select/back once.
    for batch in [&left, &right, &select, &back] {
        let _ = rt
            .dispatch_events_with_outcome(batch.as_validated())
            .expect("warmup dispatch");
    }
    back_hits.store(0, Ordering::Relaxed);
    log.presses.store(0, Ordering::Relaxed);
    log.focuses.store(0, Ordering::Relaxed);

    let (_, allocs) = count_allocs(|| {
        for _ in 0..200 {
            assert_eq!(
                rt.dispatch_events_with_outcome(left.as_validated())
                    .expect("left")
                    .disposition,
                Disposition::ConsumedPreventDefault
            );
            assert_eq!(
                rt.dispatch_events_with_outcome(right.as_validated())
                    .expect("right")
                    .disposition,
                Disposition::ConsumedPreventDefault
            );
            assert_eq!(
                rt.dispatch_events_with_outcome(select.as_validated())
                    .expect("select")
                    .disposition,
                Disposition::ConsumedPreventDefault
            );
            assert_eq!(
                rt.dispatch_events_with_outcome(back.as_validated())
                    .expect("back")
                    .disposition,
                Disposition::ConsumedPreventDefault
            );
        }
    });
    assert_eq!(allocs, 0, "warm TvRuntimeInput D-pad, Select, and Back must allocate 0 bytes");
    assert_eq!(log.focuses.load(Ordering::Relaxed), 400);
    assert_eq!(log.presses.load(Ordering::Relaxed), 200);
    assert_eq!(back_hits.load(Ordering::Relaxed), 200);
}

#[test]
fn tv_runtime_input_install_with_throttle_shift_pass_through_and_back_blurs_text_input() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (a, b) = {
        let mut tx = store.tx();
        let row = tx.create();
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(400.0))
            .height(Length::points(100.0));
        let a = tx.create();
        let b = tx.create();
        for id in [a, b] {
            tx.edit::<Layout>(id)
                .width(Length::points(120.0))
                .height(Length::points(60.0));
            tx.edit::<Interaction>(id)
                .focusable(true)
                .listeners(EventSet::one(InteractionEvent::Press));
        }
        tx.set_children(row, &[a, b]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
        (a, b)
    };

    let log = Arc::new(TvLog::default());
    let back_hits = Arc::new(AtomicUsize::new(0));
    let back_hits_cb = Arc::clone(&back_hits);
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .focus_traversal_policy(Box::new(SpatialFocusPolicy::new()))
        .app(Box::new(TvApp {
            store,
            changes,
            dirty: true,
            log: Arc::clone(&log),
            close_request: false,
            key_outcome: nativeview_abi::KeyOutcome::Consumed,
        }))
        .build();
    let _hooks = TvRuntimeInput::new()
        .with_repeat_interval_us(100_000)
        .with_on_back(move |_| {
            back_hits_cb.fetch_add(1, Ordering::Relaxed);
            true
        })
        .install_with(&mut rt)
        .expect("install_with");
    let _ = rt.tick(0.0).expect("initial tick");

    let mut focus_a = EventBatchBuf::new();
    focus_a.push_focus_with_flags(SurfaceId::ROOT, a, TimestampUs(1), EventFlags::FOCUS_VISIBLE);
    let _ = rt.dispatch_events_with_outcome(focus_a.as_validated()).expect("focus a");

    // 1. Shift+ArrowRight passes through without moving focus.
    let mut shift_right = EventBatchBuf::new();
    shift_right.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: a, timestamp: TimestampUs(2), key: "ArrowRight", code: "ArrowRight", flags: EventFlags::MOD_SHIFT, key_code: 39 });
    let out = rt
        .dispatch_events_with_outcome(shift_right.as_validated())
        .expect("shift right");
    assert_eq!(out.disposition, Disposition::PassThrough);
    assert_eq!(rt.focused_node().expect("focused"), Some(a));

    // 2. Rapid repeated ArrowRight within 100ms throttle window is consumed without moving focus.
    let mut right_initial = EventBatchBuf::new();
    right_initial.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: a, timestamp: TimestampUs(10_000), key: "ArrowRight", code: "ArrowRight", flags: EventFlags::EMPTY, key_code: 39 });
    let _ = rt.dispatch_events_with_outcome(right_initial.as_validated()).expect("right");
    assert_eq!(rt.focused_node().expect("focused"), Some(b));

    let mut left_initial = EventBatchBuf::new();
    left_initial.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: b, timestamp: TimestampUs(20_000), key: "ArrowLeft", code: "ArrowLeft", flags: EventFlags::EMPTY, key_code: 37 });
    let _ = rt.dispatch_events_with_outcome(left_initial.as_validated()).expect("left");
    assert_eq!(rt.focused_node().expect("focused"), Some(a));

    let mut right_fast_repeat = EventBatchBuf::new();
    right_fast_repeat.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: a, timestamp: TimestampUs(50_000), key: "ArrowRight", code: "ArrowRight", flags: EventFlags::MOD_REPEAT, key_code: 39 });
    let out_rep = rt
        .dispatch_events_with_outcome(right_fast_repeat.as_validated())
        .expect("fast repeat");
    assert_eq!(out_rep.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(
        rt.focused_node().expect("focused"),
        Some(a),
        "repeat within interval_us must be throttled"
    );

    // 3. Back inside text input blurs focused text control first, then second Back calls on_back!
    let mut back_in_text = EventBatchBuf::new();
    back_in_text.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: a, timestamp: TimestampUs(200_000), key: "GoBack", code: "BrowserBack", flags: EventFlags::IN_TEXT_INPUT, key_code: 0 });
    let out_blur = rt
        .dispatch_events_with_outcome(back_in_text.as_validated())
        .expect("back in text");
    assert_eq!(out_blur.disposition, Disposition::ConsumedPreventDefault);
    assert!(out_blur.scene_dirty);
    assert_eq!(rt.focused_node().expect("focused"), None);
    assert_eq!(back_hits.load(Ordering::Relaxed), 0);

    let mut back_out_text = EventBatchBuf::new();
    back_out_text.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(300_000), key: "GoBack", code: "BrowserBack", flags: EventFlags::EMPTY, key_code: 0 });
    let out_nav = rt
        .dispatch_events_with_outcome(back_out_text.as_validated())
        .expect("back after blur");
    assert_eq!(out_nav.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(back_hits.load(Ordering::Relaxed), 1);
}
