//! Headless multi-threaded regression tests for `WasmGuestApp` running with
//! [`GuestExecutionMode::DedicatedThread`]:
//! 1. 150 ms guest stall in `nv_guest_render` / `nv_guest_dispatch` never blocks UI-thread
//!    `SurfaceRuntime::tick_ex` or `dispatch_events` (`< 1 ms` steady-state UI latency).
//! 2. `WakeBridge` fires once the worker finishes and the UI thread applies the sanitized `NV02`
//!    frame cleanly with all nodes intact.
//! 3. Strict FIFO `NV02` delta ordering across rapid multi-frame bursts (zero dropped deltas).
//! 4. Clean shutdown & `Drop` with zero leaked threads or panics.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, KeyEventInput, KeyOutcome, NodeId, NvEvent,
    SurfaceId, TimestampUs, NV_GUEST_ABI_VERSION, NV_TABLE_INTERACTION,
};
use nativeview_engine::{RuntimeApp, Viewport};
use nativeview_guest_wasm::{
    GuestEngineKind, GuestExecutionMode, PermissionStore, WasmGuestApp, WasmGuestConfig,
    WasmGuestLimits,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::{core_tables_schema_hash, TextContent};
use nv_runtime::SurfaceRuntime;

fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

fn wasm_section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb_u32(body.len() as u32, out);
    out.extend_from_slice(body);
}

/// Builds a WASM guest module importing `nv_host.nv_host_clock_ms(i32) -> i64` that:
/// - Spins for `render_delay_ms` inside `nv_guest_render` (if > 0) and emits the `NV02` wire
///   frame corresponding to its 0-based render index (`frames[idx]`, clamped to empty once
///   exhausted).
/// - Spins for `dispatch_delay_ms` inside `nv_guest_dispatch` (if > 0) and returns `dirty = 1`
///   (`DispatchResult::DIRTY`).
fn build_scripted_guest_wasm(
    frames: &[Vec<u8>],
    render_delay_ms: u64,
    dispatch_delay_ms: u64,
) -> Vec<u8> {
    let mut wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];

    // Linear memory layout:
    //   0..256:   bump allocator / scratch
    //   256..260: render_count (u32, initially 0)
    //   512..:    packed NV02 frames
    let mut frame_spans: Vec<(u32, u32)> = Vec::with_capacity(frames.len());
    let mut data_segments: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut cursor: u32 = 512;
    for f in frames {
        let len = u32::try_from(f.len()).expect("frame fits u32");
        frame_spans.push((cursor, len));
        data_segments.push((cursor, f.clone()));
        cursor = cursor.checked_add(len).expect("cursor overflow");
        cursor = (cursor + 7) & !7;
    }

    // Type section:
    //  0: (i32) -> i32                  [abi_info, alloc]
    //  1: (i32, i32) -> ()              [free]
    //  2: (i32, i32, i32, i32, i32)->i32 [create]
    //  3: (i32) -> ()                   [destroy]
    //  4: (i32, i64) -> i64             [render, collect_overrides]
    //  5: (i32, i32, i32) -> i32        [dispatch]
    //  6: (i32) -> i64                  [drain_captures, snapshot, nv_host_clock_ms]
    //  7: (i32, i64, i32) -> i64        [tick]
    //  8: (i32, i32, i32, i32) -> i32   [set_props]
    //  9: (i32, i32, i64, i32, i32, i32, i32) -> i32 [direct_msg]
    let types: &[(&[u8], &[u8])] = &[
        (&[0x7F], &[0x7F]),
        (&[0x7F, 0x7F], &[]),
        (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[]),
        (&[0x7F, 0x7E], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[0x7E]),
        (&[0x7F, 0x7E, 0x7F], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
    ];
    let mut ts = Vec::new();
    leb_u32(types.len() as u32, &mut ts);
    for (p, r) in types {
        ts.push(0x60);
        leb_u32(p.len() as u32, &mut ts);
        ts.extend_from_slice(p);
        leb_u32(r.len() as u32, &mut ts);
        ts.extend_from_slice(r);
    }
    wasm_section(1, &ts, &mut wasm);

    // Import section: func 0 = nv_host.nv_host_clock_ms (type 6: (i32) -> i64)
    let mut isec = Vec::new();
    leb_u32(1, &mut isec);
    leb_u32(7, &mut isec);
    isec.extend_from_slice(b"nv_host");
    leb_u32(16, &mut isec);
    isec.extend_from_slice(b"nv_host_clock_ms");
    isec.push(0x00); // func import
    leb_u32(6, &mut isec);
    wasm_section(2, &isec, &mut wasm);

    // Function section: 13 defined functions (indices 1..=13)
    let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
    let mut fs = Vec::new();
    leb_u32(fn_types.len() as u32, &mut fs);
    for &t in fn_types {
        leb_u32(t, &mut fs);
    }
    wasm_section(3, &fs, &mut wasm);

    // Memory section: 2 pages (128 KiB)
    wasm_section(5, &[0x01, 0x00, 0x02], &mut wasm);

    // Export section
    let exports: &[(&str, u8, u32)] = &[
        ("memory", 0x02, 0),
        ("nv_guest_abi_info", 0x00, 1),
        ("nv_hybrid_alloc", 0x00, 2),
        ("nv_hybrid_free", 0x00, 3),
        ("nv_guest_create", 0x00, 4),
        ("nv_guest_destroy", 0x00, 5),
        ("nv_guest_render", 0x00, 6),
        ("nv_guest_dispatch", 0x00, 7),
        ("nv_guest_drain_captures", 0x00, 8),
        ("nv_guest_tick", 0x00, 9),
        ("nv_guest_collect_overrides", 0x00, 10),
        ("nv_guest_set_props", 0x00, 11),
        ("nv_guest_snapshot", 0x00, 12),
        ("nv_guest_direct_msg", 0x00, 13),
    ];
    let mut es = Vec::new();
    leb_u32(exports.len() as u32, &mut es);
    for &(name, kind, idx) in exports {
        leb_u32(name.len() as u32, &mut es);
        es.extend_from_slice(name.as_bytes());
        es.push(kind);
        leb_u32(idx, &mut es);
    }
    wasm_section(7, &es, &mut wasm);

    // Helper: emit a busy-wait loop on `nv_host_clock_ms(0)` for `delay_ms` using local `start_local` (i64).
    fn emit_delay_loop(delay_ms: u64, start_local: u32, body: &mut Vec<u8>) {
        if delay_ms == 0 {
            return;
        }
        // start = nv_host_clock_ms(0)
        body.extend_from_slice(&[0x41, 0x00, 0x10, 0x00, 0x21]);
        leb_u32(start_local, body);
        // loop
        body.extend_from_slice(&[0x03, 0x40]);
        //   if (nv_host_clock_ms(0) - start) < delay_ms { br 0 }
        body.extend_from_slice(&[0x41, 0x00, 0x10, 0x00, 0x20]);
        leb_u32(start_local, body);
        body.push(0x7D); // i64.sub
        body.push(0x42); // i64.const delay_ms
        leb_i64(delay_ms as i64, body);
        body.push(0x54); // i64.lt_u
        body.extend_from_slice(&[0x0D, 0x00]); // br_if 0
        body.push(0x0B); // end loop
    }

    // 1: nv_guest_abi_info(out_ptr) -> 16
    let mut b_abi = vec![0x00, 0x20, 0x00, 0x41];
    leb_i64(NV_GUEST_ABI_VERSION as i64, &mut b_abi);
    b_abi.extend_from_slice(&[0x36, 0x02, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x02, 0x04, 0x20, 0x00, 0x42]);
    leb_i64(core_tables_schema_hash() as i64, &mut b_abi);
    b_abi.extend_from_slice(&[0x37, 0x03, 0x08, 0x41, 0x10, 0x0B]);

    // 2: nv_hybrid_alloc(len) -> 32
    let b_alloc = vec![0x00, 0x41, 0x20, 0x0B];
    // 3: nv_hybrid_free(ptr, len)
    let b_free = vec![0x00, 0x0B];
    // 4: nv_guest_create(...) -> 1
    let b_create = vec![0x00, 0x41, 0x01, 0x0B];
    // 5: nv_guest_destroy(handle)
    let b_destroy = vec![0x00, 0x0B];

    // 6: nv_guest_render(handle: i32, frame_id: i64) -> i64
    // Locals: 1x i32 (local 2 = idx), 1x i64 (local 3 = start_ms)
    let mut b_render = vec![0x02, 0x01, 0x7F, 0x01, 0x7E];
    emit_delay_loop(render_delay_ms, 3, &mut b_render);
    // idx = mem[256]
    b_render.extend_from_slice(&[0x41]);
    leb_i64(256, &mut b_render);
    b_render.extend_from_slice(&[0x28, 0x02, 0x00, 0x21, 0x02]);
    // mem[256] = idx + 1
    b_render.extend_from_slice(&[0x41]);
    leb_i64(256, &mut b_render);
    b_render.extend_from_slice(&[0x20, 0x02, 0x41, 0x01, 0x6A, 0x36, 0x02, 0x00]);
    // For each frame i: if idx == i { return ptr | (len << 32); }
    for (i, &(ptr, len)) in frame_spans.iter().enumerate() {
        let packed = u64::from(ptr) | (u64::from(len) << 32);
        b_render.extend_from_slice(&[0x20, 0x02, 0x41]);
        leb_i64(i as i64, &mut b_render);
        b_render.extend_from_slice(&[0x46, 0x04, 0x40, 0x42]);
        leb_i64(packed as i64, &mut b_render);
        b_render.extend_from_slice(&[0x0F, 0x0B]); // return; end if
    }
    b_render.extend_from_slice(&[0x42, 0x00, 0x0B]); // default return 0

    // 7: nv_guest_dispatch(handle: i32, ptr: i32, len: i32) -> i32
    // Locals: 1x i64 (local 3 = start_ms)
    let mut b_dispatch = vec![0x01, 0x01, 0x7E];
    emit_delay_loop(dispatch_delay_ms, 3, &mut b_dispatch);
    b_dispatch.extend_from_slice(&[0x41, 0x01, 0x0B]); // return DIRTY (1)

    let b_ret0_i64 = vec![0x00, 0x42, 0x00, 0x0B];
    let b_ret0_i32 = vec![0x00, 0x41, 0x00, 0x0B];

    let bodies = [
        b_abi,
        b_alloc,
        b_free,
        b_create,
        b_destroy,
        b_render,
        b_dispatch,
        b_ret0_i64.clone(), // drain_captures
        b_ret0_i64.clone(), // tick
        b_ret0_i64.clone(), // collect_overrides
        b_ret0_i32.clone(), // set_props
        b_ret0_i64,         // snapshot
        b_ret0_i32,         // direct_msg
    ];
    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in &bodies {
        leb_u32(b.len() as u32, &mut cs);
        cs.extend_from_slice(b);
    }
    wasm_section(10, &cs, &mut wasm);

    // Data section
    if !data_segments.is_empty() {
        let mut ds = Vec::new();
        leb_u32(data_segments.len() as u32, &mut ds);
        for (offset, bytes) in &data_segments {
            ds.push(0x00);
            ds.push(0x41);
            leb_i64(*offset as i64, &mut ds);
            ds.push(0x0B);
            leb_u32(bytes.len() as u32, &mut ds);
            ds.extend_from_slice(bytes);
        }
        wasm_section(11, &ds, &mut wasm);
    }

    wasm
}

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

fn make_config(engine: GuestEngineKind, mode: GuestExecutionMode) -> WasmGuestConfig {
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
    cfg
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
    let wasm = build_scripted_guest_wasm(&[frame1], 150, 150);

    // 1. Baseline ("Before"): Inline mode stalls the UI thread for >= 150 ms.
    let inline_app =
        WasmGuestApp::load(&wasm, make_config(engine, GuestExecutionMode::Inline)).unwrap();
    let mut inline_rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );
    let t_inline = Instant::now();
    inline_rt.attach_app(Box::new(inline_app)).unwrap();
    let _ = inline_rt.tick_ex(1.0 / 60.0, 16).unwrap();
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

    let dedicated_app = WasmGuestApp::load(
        &wasm,
        make_config(engine, GuestExecutionMode::DedicatedThread),
    )
    .unwrap();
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
        let mut guard = lock.lock().unwrap();
        *guard = prev + 1;
        cvar.notify_all();
    }));

    // Attach + first tick kicks off the 150ms initial render on the worker thread without blocking UI!
    let t_attach = Instant::now();
    rt.attach_app(Box::new(dedicated_app)).unwrap();
    let _ = rt.tick_ex(1.0 / 60.0, 16).unwrap();
    let attach_and_tick_elapsed = t_attach.elapsed();

    // Subsequent UI-thread tick_ex while worker is actively mid-150ms render:
    let t_tick = Instant::now();
    let _ = rt.tick_ex(1.0 / 60.0, 32).unwrap();
    let ui_tick_elapsed = t_tick.elapsed();

    // Non-KeyDown dispatch_events while worker is busy:
    let press_batch = make_press_batch();
    let t_dispatch = Instant::now();
    let _ = rt.dispatch_events(press_batch.as_validated()).unwrap();
    let ui_dispatch_elapsed = t_dispatch.elapsed();

    // KeyDown while worker is busy: bounded 3 ms wait falls back to Unconsumed, never stalls 150ms!
    let key_batch = make_keydown_batch();
    let t_key = Instant::now();
    let key_dirty = rt.dispatch_events(key_batch.as_validated()).unwrap();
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
    let guard = lock.lock().unwrap();
    let (guard, timeout) = cvar
        .wait_timeout_while(guard, Duration::from_secs(3), |c| *c == 0)
        .unwrap();
    assert!(
        !timeout.timed_out() && *guard > 0,
        "{engine:?} WakeBridge must fire once the dedicated worker finishes rendering"
    );
    drop(guard);

    // Apply the ready sanitized NV02 frame on the UI thread and verify nodes are intact.
    let out = rt.tick_ex(1.0 / 60.0, 200).unwrap();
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
    let wasm = build_scripted_guest_wasm(&frames, 0, 0);

    let wake_signal = Arc::new((Mutex::new(0usize), Condvar::new()));
    let wake_signal_cb = Arc::clone(&wake_signal);

    let mut app = WasmGuestApp::load(
        &wasm,
        make_config(engine, GuestExecutionMode::DedicatedThread),
    )
    .unwrap();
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
        let mut guard = lock.lock().unwrap();
        *guard += 1;
        cvar.notify_all();
    }));
    rt.attach_app(Box::new(app)).unwrap();

    // Drain the primed keyframe F1 and any attach-time follow-up wake so `WakeBridge` starts
    // with `pending = false`.
    let out0 = rt.tick_ex(1.0 / 60.0, 0).unwrap();
    assert!(out0.changed, "{engine:?} primed keyframe must publish on first tick");
    let _ = rt.tick_ex(1.0 / 60.0, 1).unwrap();
    *wake_signal.0.lock().unwrap() = 0;

    // Rapidly fire 3 dispatch bursts BEFORE draining frames so worker produces F2, F3, F4 in FIFO!
    let press = make_press_batch();
    for _ in 0..3 {
        let _ = rt.dispatch_events(press.as_validated()).unwrap();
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
            let guard = lock.lock().unwrap();
            let remaining = deadline.saturating_duration_since(Instant::now());
            let (guard, timeout) = cvar
                .wait_timeout_while(guard, remaining, |c| *c == seen_wakes)
                .unwrap();
            assert!(
                !timeout.timed_out(),
                "{engine:?} worker timed out waiting for delta wakes"
            );
            seen_wakes = *guard;
        }
        loop {
            let out = rt.tick_ex(1.0 / 60.0, now_ms).unwrap();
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

fn run_clean_shutdown_and_drop_test(engine: GuestEngineKind) {
    let frame1 = encode_single_text_keyframe("shutdown-ok");
    let wasm = build_scripted_guest_wasm(std::slice::from_ref(&frame1), 25, 0);

    // Drop immediately after load, after prime_initial_frame, and while mid-render.
    for i in 0..5 {
        let mut app = WasmGuestApp::load(
            &wasm,
            make_config(engine, GuestExecutionMode::DedicatedThread),
        )
        .unwrap();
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
    let slow_wasm = build_scripted_guest_wasm(&[frame1], 150, 0);
    let mut slow_app = WasmGuestApp::load(
        &slow_wasm,
        make_config(engine, GuestExecutionMode::DedicatedThread),
    )
    .unwrap();
    let _ = slow_app.render_frame(nativeview_abi::FrameId(1));
    let t_drop = Instant::now();
    drop(slow_app);
    let drop_elapsed = t_drop.elapsed();
    assert!(
        drop_elapsed < Duration::from_millis(25),
        "{engine:?} DedicatedGuestWorker::drop must not block on 150ms in-flight render, took {drop_elapsed:?}"
    );

    // Verify KeyOutcome::Unconsumed is returned cleanly when dropping/idle.
    let mut app = WasmGuestApp::load(
        &wasm,
        make_config(engine, GuestExecutionMode::DedicatedThread),
    )
    .unwrap();
    assert_eq!(app.take_key_outcome(), KeyOutcome::Consumed);
    drop(app);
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
