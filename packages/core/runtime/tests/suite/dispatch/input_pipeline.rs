//! Comprehensive integration & zero-alloc tests for `SurfaceRuntime`'s `InputInterceptor` /
//! `DefaultAction` pipeline, static `#0 CloseRequestAction` precedence, and `dispatch_events_ex`
//! C ABI.


use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, NvEventBatch, NvRuntimeStatus,
    SurfaceId, TimestampUs, ValidatedEvent, ValidatedEvents, NV_INPUT_DISPOSITION_CONSUMED,
    NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT, NV_INPUT_DISPOSITION_PASS_THROUGH,
    NV_RUNTIME_ABI_VERSION,
};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{Layout, Overlay, OverlayFlags, OverlayLayer};
use nativeview_test_support::count_allocs;
use nv_runtime::{
    nv_runtime_get_interface, AppFrame, DefaultAction, Disposition, InputInterceptor, InputKinds,
    InputPriority, RuntimeApp, RuntimeBuilder, RuntimeInputCtx, SurfaceRuntime, KEY_DOWN,
};

const PRESS_MASK: InputKinds = InputKinds::from_raw(1 << InteractionEvent::Press as u32);

#[derive(Default)]
struct AppLog {
    events: Mutex<Vec<String>>,
    /// When `true`, `KeyDown` events are reported unconsumed (and close keys report `close_request`).
    leave_keys_unconsumed: AtomicBool,
    /// When `true`, `dispatch_events` reports `dirty = true` on `KeyDown`.
    dirty_on_key: AtomicBool,
    /// When `true`, `Custom("close")` clears `OPEN` on the target overlay.
    close_overlays: AtomicBool,
    seen_count: AtomicUsize,
}

struct PipelineApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
    log: Arc<AppLog>,
    close_request: bool,
    key_outcome: nativeview_abi::KeyOutcome,
    record_strings: bool,
}

impl PipelineApp {
    fn new(store: NodeStore, changes: ChangeSet, log: Arc<AppLog>) -> Self {
        Self {
            store,
            changes,
            dirty: true,
            log,
            close_request: false,
            key_outcome: nativeview_abi::KeyOutcome::Consumed,
            record_strings: true,
        }
    }
}

impl RuntimeApp for PipelineApp {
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
        let leave_unconsumed = self.log.leave_keys_unconsumed.load(Ordering::Relaxed);
        let dirty_on_key = self.log.dirty_on_key.load(Ordering::Relaxed);
        let close_overlays = self.log.close_overlays.load(Ordering::Relaxed);
        for ev in events.iter() {
            self.log.seen_count.fetch_add(1, Ordering::Relaxed);
            if ev.is_custom() && ev.custom_name() == "close" {
                if self.record_strings {
                    self.log
                        .events
                        .lock()
                        .expect("events lock")
                        .push("app:close".into());
                }
                if close_overlays {
                    self.changes = ChangeSet::default();
                    let mut tx = self.store.tx();
                    tx.edit::<Overlay>(ev.node())
                        .options(OverlayFlags::CLOSE_ON_ESCAPE);
                    tx.commit_into(&mut self.changes);
                    self.dirty = true;
                    changed = true;
                }
            } else {
                match ev.interaction() {
                    Some(InteractionEvent::KeyDown) => {
                        if self.record_strings {
                            self.log
                                .events
                                .lock()
                                .expect("events lock")
                                .push(format!("app:key:{}", ev.key()));
                        }
                        if leave_unconsumed {
                            self.key_outcome = nativeview_abi::KeyOutcome::Unconsumed;
                            self.close_request |= ev.is_close_request_key_down();
                        } else if dirty_on_key {
                            changed = true;
                        }
                    }
                    Some(InteractionEvent::Press) => {
                        if self.record_strings {
                            self.log
                                .events
                                .lock()
                                .expect("events lock")
                                .push(format!("app:press:{}{}", ev.node().raw(), if ev.alt() { "+alt" } else { "" }));
                        }
                        changed = true;
                    }
                    Some(InteractionEvent::Focus) if self.record_strings => {
                        self.log
                            .events
                            .lock()
                            .expect("events lock")
                            .push(format!("app:focus:{}", ev.node().raw()));
                    }
                    Some(InteractionEvent::Blur) if self.record_strings => {
                        self.log
                            .events
                            .lock()
                            .expect("events lock")
                            .push(format!("app:blur:{}", ev.node().raw()));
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

fn mount_with_modal(open: bool) -> (SurfaceRuntime, Arc<AppLog>, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (btn, modal) = {
        let mut tx = store.tx();
        let btn = tx.create();
        let modal = tx.create();
        tx.edit::<Layout>(btn)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Layout>(modal)
            .width(Length::points(200.0))
            .height(Length::points(120.0));
        let mut opts = OverlayFlags::CLOSE_ON_ESCAPE;
        if open {
            opts |= OverlayFlags::OPEN;
        }
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(opts);
        tx.set_children(NodeId::ROOT, &[btn, modal]);
        tx.commit_into(&mut changes);
        (btn, modal)
    };
    let log = Arc::new(AppLog::default());
    log.leave_keys_unconsumed.store(true, Ordering::Relaxed);
    log.close_overlays.store(true, Ordering::Relaxed);
    let app = PipelineApp::new(store, changes, Arc::clone(&log));
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    let _ = rt.tick(0.0).expect("initial tick");
    (rt, log, btn, modal)
}

#[test]
fn priority_ordering_partial_filter_prevent_default_and_non_recursive_synthetic() {
    let (mut rt, app_log, btn, _modal) = mount_with_modal(false);
    let trace = Arc::new(Mutex::new(Vec::<String>::new()));

    struct OrderHook {
        name: &'static str,
        trace: Arc<Mutex<Vec<String>>>,
        prevent_default: bool,
        consume_key: Option<&'static str>,
        emit_press_on: Option<NodeId>,
    }
    impl<'a> InputInterceptor<RuntimeInputCtx<'a>> for OrderHook {
        fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut RuntimeInputCtx<'a>) -> Disposition {
            self.trace
                .lock()
                .expect("trace lock")
                .push(format!("{}:{}", self.name, ev.key()));
            if self.prevent_default {
                cx.prevent_default = true;
            }
            if self.consume_key == Some(ev.key()) {
                if let Some(target) = self.emit_press_on {
                    cx.emit_press(target, ev);
                }
                return Disposition::ConsumedPreventDefault;
            }
            Disposition::PassThrough
        }
    }

    // Register out of priority order to verify (priority DESC, id ASC).
    let _low = rt
        .add_input_interceptor_with_priority(
            KEY_DOWN,
            InputPriority::LOW,
            Box::new(OrderHook {
                name: "low",
                trace: Arc::clone(&trace),
                prevent_default: false,
                consume_key: Some("c"),
                emit_press_on: Some(btn),
            }),
        )
        .expect("add low");
    let _norm = rt
        .add_input_interceptor(
            KEY_DOWN,
            Box::new(OrderHook {
                name: "norm",
                trace: Arc::clone(&trace),
                prevent_default: true,
                consume_key: None,
                emit_press_on: None,
            }),
        )
        .expect("add norm");
    let high_id = rt
        .add_input_interceptor_with_priority(
            KEY_DOWN,
            InputPriority::HIGH,
            Box::new(OrderHook {
                name: "high",
                trace: Arc::clone(&trace),
                prevent_default: false,
                consume_key: None,
                emit_press_on: None,
            }),
        )
        .expect("add high");

    // Pass-through with prevent_default = true delivers key to app AND reports ConsumedPreventDefault!
    let mut pass_batch = EventBatchBuf::new();
    pass_batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "a", code: "KeyA", flags: EventFlags::EMPTY, key_code: 65 });
    let out = rt
        .dispatch_events_with_outcome(pass_batch.as_validated())
        .expect("dispatch pass");
    assert_eq!(out.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(*trace.lock().expect("trace lock"), ["high:a", "norm:a", "low:a"]);
    assert_eq!(*app_log.events.lock().expect("events lock"), ["app:key:a"]);

    // Partial consumption: [Press, KeyDown("c"), KeyDown("b")] -> "c" consumed + synthetic Press emitted
    // non-recursively; Press hook proves synthetic Press never re-enters interceptors!
    let press_calls = Arc::new(AtomicUsize::new(0));
    struct CountPress(Arc<AtomicUsize>);
    impl<'a> InputInterceptor<RuntimeInputCtx<'a>> for CountPress {
        fn intercept(&mut self, _: &ValidatedEvent<'_>, _: &mut RuntimeInputCtx<'a>) -> Disposition {
            self.0.fetch_add(1, Ordering::Relaxed);
            Disposition::PassThrough
        }
    }
    let _ = rt.add_input_interceptor(PRESS_MASK, Box::new(CountPress(Arc::clone(&press_calls))));

    trace.lock().expect("trace lock").clear();
    app_log.events.lock().expect("events lock").clear();
    assert!(rt.remove_input_interceptor(high_id).expect("remove high"));
    assert!(!rt.remove_input_interceptor(high_id).expect("remove high again"));

    let mut mixed = EventBatchBuf::new();
    mixed.push_press(SurfaceId::ROOT, btn, TimestampUs(2), 5.0, 5.0);
    mixed.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(3), key: "c", code: "KeyC", flags: EventFlags::MOD_ALT, key_code: 67 });
    mixed.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(4), key: "b", code: "KeyB", flags: EventFlags::EMPTY, key_code: 66 });
    let out = rt
        .dispatch_events_with_outcome(mixed.as_validated())
        .expect("dispatch mixed");
    assert!(out.dirty);
    assert_eq!(out.disposition, Disposition::ConsumedPreventDefault);
    // Only the 1 incoming Press hit `CountPress`; the synthetic Press from "c" skipped interceptors!
    assert_eq!(press_calls.load(Ordering::Relaxed), 1);
    assert_eq!(
        *app_log.events.lock().expect("events lock"),
        [
            format!("app:press:{}", btn.raw()),
            "app:key:b".to_string(),
            format!("app:press:{}+alt", btn.raw()),
        ]
    );
}

#[test]
fn static_close_request_zero_always_runs_before_high_priority_default_actions() {
    let (mut rt, app_log, _btn, _modal) = mount_with_modal(true);
    let da_hits = Arc::new(AtomicUsize::new(0));

    struct HighDefault(Arc<AtomicUsize>);
    impl<'a> DefaultAction<RuntimeInputCtx<'a>> for HighDefault {
        fn run(&mut self, ev: &ValidatedEvent<'_>, _: &mut RuntimeInputCtx<'a>) -> Disposition {
            if ev.key() == "Escape" {
                self.0.fetch_add(1, Ordering::Relaxed);
                return Disposition::ConsumedPreventDefault;
            }
            Disposition::PassThrough
        }
    }

    rt.add_default_action_with_priority(
        KEY_DOWN,
        InputPriority::HIGH,
        Box::new(HighDefault(Arc::clone(&da_hits))),
    )
    .expect("add default action");

    let mut esc = EventBatchBuf::new();
    esc.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(10), key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 27 });

    // 1. Modal is open: static #0 CloseRequestAction closes it; dynamic HIGH DefaultAction MUST NOT fire!
    let out1 = rt
        .dispatch_events_with_outcome(esc.as_validated())
        .expect("dispatch esc modal open");
    assert!(out1.dirty);
    assert_eq!(out1.disposition, Disposition::Consumed);
    assert_eq!(da_hits.load(Ordering::Relaxed), 0, "#0 must preempt dynamic DefaultActions");
    assert_eq!(
        *app_log.events.lock().expect("events lock"),
        ["app:key:Escape", "app:close"]
    );

    // Tick commits the modal closing.
    assert!(rt.tick(0.0).expect("tick"));

    // 2. Modal is now closed: static #0 passes through, so dynamic DefaultAction fires!
    app_log.events.lock().expect("events lock").clear();
    let out2 = rt
        .dispatch_events_with_outcome(esc.as_validated())
        .expect("dispatch esc modal closed");
    assert!(!out2.dirty);
    assert_eq!(out2.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(da_hits.load(Ordering::Relaxed), 1);
    assert_eq!(*app_log.events.lock().expect("events lock"), ["app:key:Escape"]);

    // 3. When the app consumes Escape itself, neither #0 nor dynamic DefaultAction runs!
    app_log.leave_keys_unconsumed.store(false, Ordering::Relaxed);
    app_log.dirty_on_key.store(true, Ordering::Relaxed);
    let out3 = rt
        .dispatch_events_with_outcome(esc.as_validated())
        .expect("dispatch esc consumed");
    assert!(out3.dirty);
    assert_eq!(out3.disposition, Disposition::Consumed);
    assert_eq!(da_hits.load(Ordering::Relaxed), 1);
}

#[test]
fn double_escape_batch_closes_modal_once_and_never_runs_dynamic_fallback_mid_batch() {
    let (mut rt, app_log, _btn, _modal) = mount_with_modal(true);
    let da_hits = Arc::new(AtomicUsize::new(0));

    struct HighDefault(Arc<AtomicUsize>);
    impl<'a> DefaultAction<RuntimeInputCtx<'a>> for HighDefault {
        fn run(&mut self, ev: &ValidatedEvent<'_>, _: &mut RuntimeInputCtx<'a>) -> Disposition {
            if ev.key() == "Escape" {
                self.0.fetch_add(1, Ordering::Relaxed);
                return Disposition::ConsumedPreventDefault;
            }
            Disposition::PassThrough
        }
    }
    rt.add_default_action_with_priority(
        KEY_DOWN,
        InputPriority::HIGH,
        Box::new(HighDefault(Arc::clone(&da_hits))),
    )
    .expect("add default action");

    let mut double_esc = EventBatchBuf::new();
    for ts in [10u64, 11] {
        double_esc.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(ts), key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 27 });
    }
    let out = rt
        .dispatch_events_with_outcome(double_esc.as_validated())
        .expect("dispatch double escape");
    assert!(out.dirty);
    assert_eq!(out.disposition, Disposition::Consumed);
    assert_eq!(
        da_hits.load(Ordering::Relaxed),
        0,
        "second Escape in same batch must not fire dynamic #1..N before modal close commits"
    );
    assert_eq!(
        *app_log.events.lock().expect("events lock"),
        ["app:key:Escape", "app:close", "app:key:Escape"],
        "Custom(close) must fire strictly once per batch"
    );
}

#[test]
fn focus_move_without_app_listener_sets_scene_dirty_and_c_abi_out_changed() {
    let (mut rt, _log, btn, _modal) = mount_with_modal(false);

    struct MoveFocusToBtn(NodeId);
    impl<'a> InputInterceptor<RuntimeInputCtx<'a>> for MoveFocusToBtn {
        fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut RuntimeInputCtx<'a>) -> Disposition {
            if ev.key() == "ArrowRight" {
                cx.emit_focus_change(cx.focused(), Some(self.0), true, ev.timestamp());
                return Disposition::ConsumedPreventDefault;
            }
            Disposition::PassThrough
        }
    }
    rt.add_input_interceptor(KEY_DOWN, Box::new(MoveFocusToBtn(btn)))
        .expect("add MoveFocusToBtn");

    let api_ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    // SAFETY: Static vtable returned for matching ABI version.
    let api = unsafe { *api_ptr };
    let handle = (&mut rt as *mut SurfaceRuntime).cast::<c_void>();

    let mut arrow = EventBatchBuf::new();
    arrow.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "ArrowRight", code: "ArrowRight", flags: EventFlags::EMPTY, key_code: 39 });
    let mut changed = 0u32;
    let mut disp = 0u32;
    // SAFETY: `handle` points to live owner-thread `SurfaceRuntime`; `arrow` outlives the call.
    let rc = unsafe {
        (api.dispatch_events_ex)(handle, arrow.as_validated().as_raw_batch(), &mut changed, &mut disp)
    };
    assert_eq!(NvRuntimeStatus::from_i32(rc), NvRuntimeStatus::Ok);
    assert_eq!(
        changed, 1,
        "focus-ring move on node without app onfocus listener must set out_changed = 1"
    );
    assert_eq!(disp, NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT);

    // Repeating focus move to the SAME node + modality must be a no-op (`out_changed == 0`).
    let mut changed2 = 99u32;
    // SAFETY: `handle` points to live owner-thread `SurfaceRuntime`; `arrow` outlives the call.
    let rc2 = unsafe {
        (api.dispatch_events_ex)(handle, arrow.as_validated().as_raw_batch(), &mut changed2, &mut disp)
    };
    assert_eq!(NvRuntimeStatus::from_i32(rc2), NvRuntimeStatus::Ok);
    assert_eq!(changed2, 0, "idempotent focus update must not set scene_dirty");
}

#[test]
fn non_keydown_default_action_gates_on_app_dirty_and_c_abi_rejects_bad_batch_and_paired_mode() {
    let (mut rt, _log, btn, _modal) = mount_with_modal(false);
    let press_da_hits = Arc::new(AtomicUsize::new(0));
    struct PressDefault(Arc<AtomicUsize>);
    impl<'a> DefaultAction<RuntimeInputCtx<'a>> for PressDefault {
        fn run(&mut self, ev: &ValidatedEvent<'_>, _: &mut RuntimeInputCtx<'a>) -> Disposition {
            if ev.interaction() == Some(InteractionEvent::Press) {
                self.0.fetch_add(1, Ordering::Relaxed);
                return Disposition::Consumed;
            }
            Disposition::PassThrough
        }
    }
    rt.add_default_action(PRESS_MASK, Box::new(PressDefault(Arc::clone(&press_da_hits))))
        .expect("add PressDefault");

    // PipelineApp marks `dirty = true` on `Press`, so non-KeyDown DefaultAction MUST NOT fire.
    let mut press = EventBatchBuf::new();
    press.push_press(SurfaceId::ROOT, btn, TimestampUs(1), 5.0, 5.0);
    let out = rt
        .dispatch_events_with_outcome(press.as_validated())
        .expect("dispatch press");
    assert!(out.dirty);
    assert_eq!(
        press_da_hits.load(Ordering::Relaxed),
        0,
        "non-KeyDown DefaultAction must not fire when app handled the event"
    );

    // On a clean (unhandled) non-KeyDown event (`PointerMove`), DefaultAction DOES fire.
    let ptr_move_mask = nativeview_engine::ext::input::InputKinds::from_raw(
        1 << InteractionEvent::PointerMove as u32,
    );
    let move_da_hits = Arc::new(AtomicUsize::new(0));
    struct MoveDefault(Arc<AtomicUsize>);
    impl<'a> DefaultAction<RuntimeInputCtx<'a>> for MoveDefault {
        fn run(&mut self, ev: &ValidatedEvent<'_>, _: &mut RuntimeInputCtx<'a>) -> Disposition {
            if ev.interaction() == Some(InteractionEvent::PointerMove) {
                self.0.fetch_add(1, Ordering::Relaxed);
                return Disposition::Consumed;
            }
            Disposition::PassThrough
        }
    }
    rt.add_default_action(ptr_move_mask, Box::new(MoveDefault(Arc::clone(&move_da_hits))))
        .expect("add MoveDefault");
    let mut mv = EventBatchBuf::new();
    mv.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, btn, TimestampUs(2), InteractionEvent::PointerMove, 1.0, 2.0) });
    let out_mv = rt
        .dispatch_events_with_outcome(mv.as_validated())
        .expect("dispatch move");
    assert_eq!(out_mv.disposition, Disposition::Consumed);
    assert_eq!(move_da_hits.load(Ordering::Relaxed), 1);

    // Invalid NvEventBatch (null pointer with event_count > 0) rejected by C ABI.
    let api_ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    // SAFETY: Static vtable returned for matching ABI version.
    let api = unsafe { *api_ptr };
    let handle = (&mut rt as *mut SurfaceRuntime).cast::<c_void>();
    let bad_batch = NvEventBatch {
        events: std::ptr::null(),
        bytes: std::ptr::null(),
        event_count: 1,
        bytes_len: nativeview_abi::ByteLen(0),
    };
    let mut changed = 99u32;
    let mut disp = 99u32;
    // SAFETY: Testing malformed batch rejection on live owner-thread handle.
    let bad_rc = unsafe { (api.dispatch_events_ex)(handle, bad_batch, &mut changed, &mut disp) };
    assert_eq!(NvRuntimeStatus::from_i32(bad_rc), NvRuntimeStatus::InvalidArg);

    // Paired mode: dispatch_events_ex forwards cleanly with changed=0, PASS_THROUGH.
    rt.pair_connect("ws://127.0.0.1:9/nativeview-wire", "tok")
        .expect("pair_connect");
    let handle_paired = (&mut rt as *mut SurfaceRuntime).cast::<c_void>();
    // SAFETY: Testing paired-mode dispatch_events_ex on live owner-thread handle.
    let pair_rc = unsafe {
        (api.dispatch_events_ex)(
            handle_paired,
            mv.as_validated().as_raw_batch(),
            &mut changed,
            &mut disp,
        )
    };
    assert_eq!(NvRuntimeStatus::from_i32(pair_rc), NvRuntimeStatus::Ok);
    assert_eq!(changed, 0);
    assert_eq!(disp, NV_INPUT_DISPOSITION_PASS_THROUGH);
    rt.pair_disconnect().expect("pair_disconnect");
}

#[test]
fn c_abi_dispatch_events_ex_validates_and_reports_disposition() {
    let api_ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    assert!(!api_ptr.is_null());
    // SAFETY: Static vtable returned for matching ABI version.
    let api = unsafe { *api_ptr };

    // Null handle rejected.
    let mut changed = 99u32;
    let mut disp = 99u32;
    // SAFETY: Testing null-handle validation with valid stack out pointers.
    let rc_null = unsafe {
        (api.dispatch_events_ex)(std::ptr::null_mut(), NvEventBatch::EMPTY, &mut changed, &mut disp)
    };
    assert_eq!(NvRuntimeStatus::from_i32(rc_null), NvRuntimeStatus::InvalidArg);

    let (mut rt, _log, _btn, _modal) = mount_with_modal(false);
    struct PreventKey;
    impl<'a> InputInterceptor<RuntimeInputCtx<'a>> for PreventKey {
        fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut RuntimeInputCtx<'a>) -> Disposition {
            if ev.key() == "k" {
                cx.prevent_default = true;
            }
            Disposition::PassThrough
        }
    }
    rt.add_input_interceptor(KEY_DOWN, Box::new(PreventKey))
        .expect("add PreventKey");

    let handle = (&mut rt as *mut SurfaceRuntime).cast::<c_void>();

    // Plain key -> PASS_THROUGH
    let mut a = EventBatchBuf::new();
    a.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "a", code: "KeyA", flags: EventFlags::EMPTY, key_code: 65 });
    // SAFETY: `handle` points to live owner-thread `SurfaceRuntime` and `a` outlives the call.
    let rc = unsafe {
        (api.dispatch_events_ex)(handle, a.as_validated().as_raw_batch(), &mut changed, &mut disp)
    };
    assert_eq!(NvRuntimeStatus::from_i32(rc), NvRuntimeStatus::Ok);
    assert_eq!(changed, 0);
    assert_eq!(disp, NV_INPUT_DISPOSITION_PASS_THROUGH);

    // Key with prevent_default -> CONSUMED_PREVENT_DEFAULT
    let mut k = EventBatchBuf::new();
    k.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(2), key: "k", code: "KeyK", flags: EventFlags::EMPTY, key_code: 75 });
    // SAFETY: `handle` points to live owner-thread `SurfaceRuntime` and `k` outlives the call.
    let rc = unsafe {
        (api.dispatch_events_ex)(handle, k.as_validated().as_raw_batch(), &mut changed, &mut disp)
    };
    assert_eq!(NvRuntimeStatus::from_i32(rc), NvRuntimeStatus::Ok);
    assert_eq!(disp, NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT);

    // Nullable out pointers accepted.
    // SAFETY: `handle` points to live owner-thread `SurfaceRuntime`; null out pointers are permitted.
    let rc_opt = unsafe {
        (api.dispatch_events_ex)(
            handle,
            k.as_validated().as_raw_batch(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(NvRuntimeStatus::from_i32(rc_opt), NvRuntimeStatus::Ok);

    // Consumed by app -> CONSUMED
    let mut press_key = EventBatchBuf::new();
    press_key.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(3), key: "z", code: "KeyZ", flags: EventFlags::EMPTY, key_code: 90 });
    _log.leave_keys_unconsumed.store(false, Ordering::Relaxed);
    _log.dirty_on_key.store(true, Ordering::Relaxed);
    // SAFETY: `handle` points to live owner-thread `SurfaceRuntime` and `press_key` outlives the call.
    let rc = unsafe {
        (api.dispatch_events_ex)(
            handle,
            press_key.as_validated().as_raw_batch(),
            &mut changed,
            &mut disp,
        )
    };
    assert_eq!(NvRuntimeStatus::from_i32(rc), NvRuntimeStatus::Ok);
    assert_eq!(changed, 1);
    assert_eq!(disp, NV_INPUT_DISPOSITION_CONSUMED);

    // Cross-thread call rejected.
    let raw_addr = handle as usize;
    let disp_fn = api.dispatch_events_ex;
    let other_rc = std::thread::spawn(move || {
        // SAFETY: `rt` stays alive until `join()`; cross-thread check rejects before touching `!Sync` state.
        unsafe {
            disp_fn(
                raw_addr as *mut c_void,
                NvEventBatch::EMPTY,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        }
    })
    .join()
    .expect("spawn join");
    assert_eq!(NvRuntimeStatus::from_i32(other_rc), NvRuntimeStatus::InvalidArg);
}

#[test]
fn warm_runtime_input_pipeline_allocates_zero_bytes() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        let b = tx.create();
        tx.edit::<Layout>(b)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut changes);
        b
    };
    let log = Arc::new(AppLog::default());
    log.leave_keys_unconsumed.store(true, Ordering::Relaxed);
    let mut app = PipelineApp::new(store, changes, Arc::clone(&log));
    app.record_strings = false;

    struct ZeroAllocInterceptor {
        target: NodeId,
    }
    impl<'a> InputInterceptor<RuntimeInputCtx<'a>> for ZeroAllocInterceptor {
        fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut RuntimeInputCtx<'a>) -> Disposition {
            if ev.key() == "Enter" {
                cx.emit_press(self.target, ev);
                return Disposition::ConsumedPreventDefault;
            }
            if ev.key() == "k" {
                cx.prevent_default = true;
            }
            Disposition::PassThrough
        }
    }
    struct ZeroAllocDefault(Arc<AtomicUsize>);
    impl<'a> DefaultAction<RuntimeInputCtx<'a>> for ZeroAllocDefault {
        fn run(&mut self, ev: &ValidatedEvent<'_>, _: &mut RuntimeInputCtx<'a>) -> Disposition {
            if ev.key() == "GoBack" {
                self.0.fetch_add(1, Ordering::Relaxed);
                return Disposition::ConsumedPreventDefault;
            }
            Disposition::PassThrough
        }
    }

    let back_hits = Arc::new(AtomicUsize::new(0));
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .input_interceptor(KEY_DOWN, Box::new(ZeroAllocInterceptor { target: btn }))
        .default_action(KEY_DOWN, Box::new(ZeroAllocDefault(Arc::clone(&back_hits))))
        .app(Box::new(app))
        .build();
    let _ = rt.tick(0.0).expect("initial tick");

    let mut pass_key = EventBatchBuf::new();
    pass_key.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "k", code: "KeyK", flags: EventFlags::EMPTY, key_code: 75 });
    let mut synth_key = EventBatchBuf::new();
    synth_key.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(2), key: "Enter", code: "Enter", flags: EventFlags::EMPTY, key_code: 13 });
    let mut back_key = EventBatchBuf::new();
    back_key.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(3), key: "GoBack", code: "BrowserBack", flags: EventFlags::EMPTY, key_code: 0 });
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(SurfaceId::ROOT, btn, TimestampUs(4), 10.0, 10.0);

    // Warm up scratch buffers once.
    for batch in [&pass_key, &synth_key, &back_key, &press_ev] {
        let _ = rt
            .dispatch_events_with_outcome(batch.as_validated())
            .expect("warmup dispatch");
    }
    back_hits.store(0, Ordering::Relaxed);

    let (_, allocs) = count_allocs(|| {
        for _ in 0..250 {
            let o1 = rt
                .dispatch_events_with_outcome(pass_key.as_validated())
                .expect("pass_key");
            assert_eq!(o1.disposition, Disposition::ConsumedPreventDefault);
            let o2 = rt
                .dispatch_events_with_outcome(synth_key.as_validated())
                .expect("synth_key");
            assert_eq!(o2.disposition, Disposition::ConsumedPreventDefault);
            let o3 = rt
                .dispatch_events_with_outcome(back_key.as_validated())
                .expect("back_key");
            assert_eq!(o3.disposition, Disposition::ConsumedPreventDefault);
            let o4 = rt
                .dispatch_events_with_outcome(press_ev.as_validated())
                .expect("press_ev");
            assert!(o4.dirty);
        }
    });
    assert_eq!(allocs, 0, "warm runtime input pipeline must allocate 0 bytes");
    assert_eq!(back_hits.load(Ordering::Relaxed), 250);
}
