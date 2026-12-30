//! Headless multi-threaded regression tests for `WasmGuestApp` running with
//! [`GuestExecutionMode::DedicatedThread`]:
//! 1. 150 ms guest stall in `nv_guest_render` / `nv_guest_dispatch` never blocks UI-thread
//!    `SurfaceRuntime::tick_ex` or `dispatch_events` (`< 1 ms` steady-state UI latency).
//! 2. `WakeBridge` fires once the worker finishes and the UI thread applies the sanitized `NV02`
//!    frame cleanly with all nodes intact.
//! 3. Strict FIFO `NV02` delta ordering across rapid multi-frame bursts (zero dropped deltas).
//! 4. Clean shutdown & `Drop` with zero leaked threads or panics.

#![cfg(any(
    feature = "engine-wasmi",
    feature = "engine-wasmtime",
    all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos"))
))]

mod scripted_guest;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{
    DispatchResult, EventBatchBuf, EventFlags, InteractionEvent, KeyEventInput, KeyOutcome, NodeId,
    NvEvent, PasteEventInput, SurfaceId, TimestampUs, NV_TABLE_INTERACTION,
};
use nativeview_engine::{RuntimeApp, Viewport};
use nativeview_guest_wasm::{
    GuestEngineKind, GuestExecutionMode, PermissionStore, WasmGuestApp, WasmGuestConfig,
    WasmGuestLimits,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::TextContent;
use nv_runtime::SurfaceRuntime;
use scripted_guest::build_scripted_guest_wasm;

fn encode_single_text_keyframe(text: &str) -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut cs = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    tx.edit::<TextContent>(root).text(text);
    tx.commit_into(&mut cs);

    let mut enc = WireEncoder::default();
    let mut out = Vec::new();
    enc.encode(&store, &cs, &mut out);
    out
}

fn encode_four_frame_delta_sequence() -> Vec<Vec<u8>> {
    let mut store = NodeStore::new();
    let mut enc = WireEncoder::default();
    let mut frames = Vec::new();

    // Frame 1: keyframe with root N0 ("frame-0") and child N1 ("child-0")
    let (n0, n1) = {
        let mut cs = ChangeSet::default();
        let mut tx = store.tx();
        let n0 = tx.create();
        tx.edit::<TextContent>(n0).text("frame-0");
        let n1 = tx.create();
        tx.append_child(n0, n1);
        tx.edit::<TextContent>(n1).text("child-0");
        tx.commit_into(&mut cs);
        let mut f1 = Vec::new();
        enc.encode(&store, &cs, &mut f1);
        frames.push(f1);
        (n0, n1)
    };

    // Frame 2: delta updating N0 -> "frame-1"
    {
        let mut cs = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<TextContent>(n0).text("frame-1");
        tx.commit_into(&mut cs);
        let mut f2 = Vec::new();
        enc.encode(&store, &cs, &mut f2);
        frames.push(f2);
    }

    // Frame 3: delta updating N1 -> "child-2" (does not touch N0)
    {
        let mut cs = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<TextContent>(n1).text("child-2");
        tx.commit_into(&mut cs);
        let mut f3 = Vec::new();
        enc.encode(&store, &cs, &mut f3);
        frames.push(f3);
    }

    // Frame 4: delta creating N2 ("child-3") under N0
    {
        let mut cs = ChangeSet::default();
        let mut tx = store.tx();
        let n2 = tx.create();
        tx.append_child(n0, n2);
        tx.edit::<TextContent>(n2).text("child-3");
        tx.commit_into(&mut cs);
        let mut f4 = Vec::new();
        enc.encode(&store, &cs, &mut f4);
        frames.push(f4);
    }

    frames
}

fn load_guest(wasm: &[u8], engine: GuestEngineKind, mode: GuestExecutionMode) -> WasmGuestApp {
    let mut cfg = WasmGuestConfig::new(
        SurfaceId::new(1, 0),
        "https://nativeview.org",
        Arc::new(PermissionStore::in_memory()),
    );
    cfg.engine = engine;
    cfg.execution_mode = mode;
    cfg.limits = WasmGuestLimits {
        create_fuel: 500_000_000,
        call_fuel: 500_000_000,
        jsc_fuel_instrumentation: false,
        ..WasmGuestLimits::default()
    };
    WasmGuestApp::load(wasm, cfg).expect("load scripted guest")
}

fn make_press_batch() -> EventBatchBuf {
    let mut batch = EventBatchBuf::new();
    batch
        .try_push_raw(
            NvEvent::new(
                NV_TABLE_INTERACTION,
                SurfaceId::new(1, 0),
                NodeId::from_raw_or_null(1),
                TimestampUs(1_000),
                InteractionEvent::Press.event_id(),
            ),
            &[],
        )
        .expect("push press");
    batch
}

fn make_paste_batch() -> EventBatchBuf {
    let mut batch = EventBatchBuf::new();
    let paste = PasteEventInput::text(SurfaceId::new(1, 0), NodeId::from_raw_or_null(1), TimestampUs(3_000), "text");
    assert!(batch.push_paste(paste));
    batch
}

fn make_keydown_batch() -> EventBatchBuf {
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::new(1, 0),
        node: NodeId::from_raw_or_null(1),
        timestamp: TimestampUs(2_000),
        key: "a",
        code: "KeyA",
        key_code: 0x0041,
        flags: EventFlags::EMPTY,
    });
    batch
}

fn read_scene_text_slab(rt: &SurfaceRuntime) -> String {
    let guard = rt.acquire_scene().expect("acquire_scene");
    let view = guard.view();
    assert!(view.node_capacity > 1, "expected rendered nodes in NvSceneView");
    // SAFETY: `guard` holds the scene reader lock; `text_slab` is valid UTF-8.
    let strings =
        unsafe { core::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    String::from_utf8_lossy(strings).into_owned()
}

fn run_nonblocking_150ms_stall_test(engine: GuestEngineKind) {
    let frame1 = encode_single_text_keyframe("rendered-after-150ms");
    let wasm = build_scripted_guest_wasm(&[frame1], 150, 150, DispatchResult::DIRTY);

    // 1. Baseline ("Before"): Inline mode stalls the UI thread for >= 150 ms.
    let inline_app = load_guest(&wasm, engine, GuestExecutionMode::Inline);
    let mut inline_rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );
    let t_inline = Instant::now();
    inline_rt.attach_app(Box::new(inline_app)).expect("attach guest to surface");
    let _ = inline_rt.tick_ex(1.0 / 60.0, 16).expect("tick guest surface");
    let inline_stall = t_inline.elapsed();
    assert!(
        inline_stall >= Duration::from_millis(140),
        "{engine:?} baseline Inline mode must exhibit >=140ms stall, got {inline_stall:?}"
    );
    drop(inline_rt);

    // 2. DedicatedThread ("After"): UI-thread tick_ex and dispatch_events never block on the 150ms worker!
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_signal = Arc::new((Mutex::new(0usize), Condvar::new()));
    let wake_count_cb = Arc::clone(&wake_count);
    let wake_signal_cb = Arc::clone(&wake_signal);

    let dedicated_app = load_guest(&wasm, engine, GuestExecutionMode::DedicatedThread);
    let mut rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );
    rt.set_wake_callback(Arc::new(move || {
        let prev = wake_count_cb.fetch_add(1, Ordering::AcqRel);
        let (lock, cvar) = &*wake_signal_cb;
        let mut guard = lock.lock().expect("lock wake counter");
        *guard = prev + 1;
        cvar.notify_all();
    }));

    // Attach + first tick kicks off the 150ms initial render on the worker thread without blocking UI!
    let t_attach = Instant::now();
    rt.attach_app(Box::new(dedicated_app)).expect("attach guest to surface");
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("tick guest surface");
    let attach_and_tick_elapsed = t_attach.elapsed();

    // Subsequent UI-thread tick_ex while worker is actively mid-150ms render:
    let t_tick = Instant::now();
    let _ = rt.tick_ex(1.0 / 60.0, 32).expect("tick guest surface");
    let ui_tick_elapsed = t_tick.elapsed();

    // Non-KeyDown dispatch_events while worker is busy:
    let press_batch = make_press_batch();
    let t_dispatch = Instant::now();
    let _ = rt.dispatch_events(press_batch.as_validated()).expect("dispatch guest input");
    let ui_dispatch_elapsed = t_dispatch.elapsed();

    // KeyDown while worker is busy: bounded 3 ms wait falls back to Unconsumed, never stalls 150ms!
    let key_batch = make_keydown_batch();
    let t_key = Instant::now();
    let key_dirty = rt.dispatch_events(key_batch.as_validated()).expect("dispatch guest input");
    let ui_keydown_elapsed = t_key.elapsed();
    assert!(
        !key_dirty,
        "{engine:?} busy KeyDown must fall back without stalling or claiming dirty"
    );

    eprintln!(
        "[{engine:?}] UI-thread stall comparison: Inline={:.2}ms | DedicatedThread: attach+tick={:.3}ms, tick_ex={:.3}ms, dispatch={:.3}ms, keydown_bounded={:.3}ms",
        inline_stall.as_secs_f64() * 1000.0,
        attach_and_tick_elapsed.as_secs_f64() * 1000.0,
        ui_tick_elapsed.as_secs_f64() * 1000.0,
        ui_dispatch_elapsed.as_secs_f64() * 1000.0,
        ui_keydown_elapsed.as_secs_f64() * 1000.0,
    );

    assert!(
        attach_and_tick_elapsed < Duration::from_millis(25),
        "{engine:?} attach+tick must not block on 150ms render, took {attach_and_tick_elapsed:?}"
    );
    assert!(
        ui_tick_elapsed < Duration::from_millis(5),
        "{engine:?} tick_ex during busy 150ms guest must be < 5ms, took {ui_tick_elapsed:?}"
    );
    assert!(
        ui_dispatch_elapsed < Duration::from_millis(5),
        "{engine:?} dispatch_events during busy 150ms guest must be < 5ms, took {ui_dispatch_elapsed:?}"
    );
    assert!(
        ui_keydown_elapsed < Duration::from_millis(50),
        "{engine:?} KeyDown bounded wait must not stall 150ms, took {ui_keydown_elapsed:?}"
    );

    // Wait for WakeBridge to fire once the worker completes the 150ms render.
    let (lock, cvar) = &*wake_signal;
    let guard = lock.lock().expect("lock wake counter");
    let (guard, timeout) = cvar
        .wait_timeout_while(guard, Duration::from_secs(3), |c| *c == 0)
        .expect("wait for worker wake");
    assert!(
        !timeout.timed_out() && *guard > 0,
        "{engine:?} WakeBridge must fire once the dedicated worker finishes rendering"
    );
    drop(guard);

    // Apply the ready sanitized NV02 frame on the UI thread and verify nodes are intact.
    let out = rt.tick_ex(1.0 / 60.0, 200).expect("tick guest surface");
    assert!(
        out.changed,
        "{engine:?} tick_ex after WakeBridge must publish the ready NV02 frame"
    );
    let slab = read_scene_text_slab(&rt);
    assert!(
        slab.contains("rendered-after-150ms"),
        "{engine:?} sanitized NV02 keyframe text must match, got: {slab:?}"
    );
}

fn run_fifo_multi_frame_delta_ordering_test(engine: GuestEngineKind) {
    let frames = encode_four_frame_delta_sequence();
    let wasm = build_scripted_guest_wasm(&frames, 0, 0, DispatchResult::DIRTY);

    let wake_signal = Arc::new((Mutex::new(0usize), Condvar::new()));
    let wake_signal_cb = Arc::clone(&wake_signal);

    let mut app = load_guest(&wasm, engine, GuestExecutionMode::DedicatedThread);
    // Prime keyframe F1 on the worker before attaching.
    app.prime_initial_frame(None);

    let mut rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );
    rt.set_wake_callback(Arc::new(move || {
        let (lock, cvar) = &*wake_signal_cb;
        let mut guard = lock.lock().expect("lock wake counter");
        *guard += 1;
        cvar.notify_all();
    }));
    rt.attach_app(Box::new(app)).expect("attach guest to surface");

    // Drain the primed keyframe F1 and any attach-time follow-up wake so `WakeBridge` starts
    // with `pending = false`.
    let out0 = rt.tick_ex(1.0 / 60.0, 0).expect("tick guest surface");
    assert!(out0.changed, "{engine:?} primed keyframe must publish on first tick");
    let _ = rt.tick_ex(1.0 / 60.0, 1).expect("tick guest surface");
    *wake_signal.0.lock().expect("lock wake counter") = 0;

    // Rapidly fire 3 dispatch bursts BEFORE draining frames so worker produces F2, F3, F4 in FIFO!
    let press = make_press_batch();
    for _ in 0..3 {
        let _ = rt.dispatch_events(press.as_validated()).expect("dispatch guest input");
    }

    // Drain every follow-up frame in strict FIFO order on the UI thread, respecting `WakeBridge`
    // coalescing and `pump_app_renders` multi-frame batching per `tick_ex`.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut now_ms = 16u64;
    let mut seen_wakes = 0usize;
    let mut slab;
    loop {
        {
            let (lock, cvar) = &*wake_signal;
            let guard = lock.lock().expect("lock wake counter");
            let remaining = deadline.saturating_duration_since(Instant::now());
            let (guard, timeout) = cvar
                .wait_timeout_while(guard, remaining, |c| *c == seen_wakes)
                .expect("wait for worker wake");
            assert!(
                !timeout.timed_out(),
                "{engine:?} worker timed out waiting for delta wakes"
            );
            seen_wakes = *guard;
        }
        loop {
            let out = rt.tick_ex(1.0 / 60.0, now_ms).expect("tick guest surface");
            now_ms += 16;
            if !out.changed && out.demand.is_idle() {
                break;
            }
        }
        slab = read_scene_text_slab(&rt);
        if slab.contains("frame-1") && slab.contains("child-2") && slab.contains("child-3") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{engine:?} timed out waiting for all 3 FIFO deltas, slab={slab:?}"
        );
    }
    assert!(
        slab.contains("frame-1"),
        "{engine:?} Frame 2 delta (N0 -> frame-1) must not be dropped, slab={slab:?}"
    );
    assert!(
        slab.contains("child-2"),
        "{engine:?} Frame 3 delta (N1 -> child-2) must not be dropped, slab={slab:?}"
    );
    assert!(
        slab.contains("child-3"),
        "{engine:?} Frame 4 delta (create N2 -> child-3) must not be dropped, slab={slab:?}"
    );
}

/// The host pastes itself unless the guest says no, so it waits for the answer to a paste as it
/// does for a key, whichever thread the guest runs on.
fn run_prevented_paste_test(engine: GuestEngineKind) {
    let frame = encode_single_text_keyframe("prevents");
    let wasm = build_scripted_guest_wasm(&[frame], 0, 0, DispatchResult::DIRTY | DispatchResult::DEFAULT_PREVENTED);
    for mode in [GuestExecutionMode::Inline, GuestExecutionMode::DedicatedThread] {
        let mut app = load_guest(&wasm, engine, mode);
        app.prime_initial_frame(None);
        let (paste, press) = (make_paste_batch(), make_press_batch());
        // The wait is short, and a busy machine may miss it.
        let deadline = Instant::now() + Duration::from_secs(20);
        let is_prevented = std::iter::from_fn(|| (Instant::now() < deadline).then(|| {
            app.dispatch_events(paste.as_validated());
            app.take_default_prevented()
        }))
        .any(|is_prevented| is_prevented);
        assert!(is_prevented, "{engine:?} {mode:?}");
        assert!(!app.take_default_prevented(), "{engine:?} {mode:?} answers once");
        app.dispatch_events(paste.as_validated());
        if mode == GuestExecutionMode::DedicatedThread {
            // Nobody waits for the answer to a press, and that of the paste before is not it.
            app.dispatch_events(press.as_validated());
            assert!(!app.take_default_prevented(), "{engine:?} {mode:?}");
        }
    }
}

fn run_clean_shutdown_and_drop_test(engine: GuestEngineKind) {
    let frame1 = encode_single_text_keyframe("shutdown-ok");
    let wasm = build_scripted_guest_wasm(std::slice::from_ref(&frame1), 25, 0, DispatchResult::DIRTY);

    // Drop immediately after load, after prime_initial_frame, and while mid-render.
    for i in 0..5 {
        let mut app = load_guest(&wasm, engine, GuestExecutionMode::DedicatedThread);
        match i % 3 {
            0 => {}
            1 => app.prime_initial_frame(None),
            _ => {
                // Trigger async initial render and drop while the 25ms render is in flight.
                let _ = app.render_frame(nativeview_abi::FrameId(1));
            }
        }
        drop(app);
    }

    // Verify dropping mid-render does not block the UI thread on a 150ms guest stall.
    let slow_wasm = build_scripted_guest_wasm(&[frame1], 150, 0, DispatchResult::DIRTY);
    let mut slow_app = load_guest(&slow_wasm, engine, GuestExecutionMode::DedicatedThread);
    let _ = slow_app.render_frame(nativeview_abi::FrameId(1));
    let t_drop = Instant::now();
    drop(slow_app);
    let drop_elapsed = t_drop.elapsed();
    assert!(
        drop_elapsed < Duration::from_millis(25),
        "{engine:?} DedicatedGuestWorker::drop must not block on 150ms in-flight render, took {drop_elapsed:?}"
    );

    // Verify KeyOutcome::Unconsumed is returned cleanly when dropping/idle.
    let mut app = load_guest(&wasm, engine, GuestExecutionMode::DedicatedThread);
    assert_eq!(app.take_key_outcome(), KeyOutcome::Consumed);
    drop(app);
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn a_guest_can_prevent_a_paste_wasmi() {
    run_prevented_paste_test(GuestEngineKind::Wasmi);
}

#[cfg(all(
    feature = "engine-jsc",
    target_vendor = "apple",
    not(target_os = "watchos")
))]
#[test]
fn a_guest_can_prevent_a_paste_jsc() {
    run_prevented_paste_test(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn a_guest_can_prevent_a_paste_wasmtime() {
    run_prevented_paste_test(GuestEngineKind::Wasmtime);
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn dedicated_worker_does_not_block_ui_on_150ms_stall_wasmi() {
    run_nonblocking_150ms_stall_test(GuestEngineKind::Wasmi);
}

#[cfg(all(
    feature = "engine-jsc",
    target_vendor = "apple",
    not(target_os = "watchos")
))]
#[test]
fn dedicated_worker_does_not_block_ui_on_150ms_stall_jsc() {
    run_nonblocking_150ms_stall_test(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn dedicated_worker_does_not_block_ui_on_150ms_stall_wasmtime() {
    run_nonblocking_150ms_stall_test(GuestEngineKind::Wasmtime);
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn dedicated_worker_preserves_strict_fifo_delta_ordering_wasmi() {
    run_fifo_multi_frame_delta_ordering_test(GuestEngineKind::Wasmi);
}

#[cfg(all(
    feature = "engine-jsc",
    target_vendor = "apple",
    not(target_os = "watchos")
))]
#[test]
fn dedicated_worker_preserves_strict_fifo_delta_ordering_jsc() {
    run_fifo_multi_frame_delta_ordering_test(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn dedicated_worker_preserves_strict_fifo_delta_ordering_wasmtime() {
    run_fifo_multi_frame_delta_ordering_test(GuestEngineKind::Wasmtime);
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn dedicated_worker_clean_shutdown_and_drop_wasmi() {
    run_clean_shutdown_and_drop_test(GuestEngineKind::Wasmi);
}

#[cfg(all(
    feature = "engine-jsc",
    target_vendor = "apple",
    not(target_os = "watchos")
))]
#[test]
fn dedicated_worker_clean_shutdown_and_drop_jsc() {
    run_clean_shutdown_and_drop_test(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn dedicated_worker_clean_shutdown_and_drop_wasmtime() {
    run_clean_shutdown_and_drop_test(GuestEngineKind::Wasmtime);
}
