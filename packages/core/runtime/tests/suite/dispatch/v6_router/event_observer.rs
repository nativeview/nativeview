//! Regression & stress tests for `HostEventObserverState` re-entrancy (no deadlock on clear
//! during retained replay), replacement retained replay, and concurrent set/clear/emit races.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    HostServiceId, NvOwnedBuf, SurfaceId, SurfaceToken, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nv_runtime::{DirectEventHub, RuntimeBuilder, SurfaceRuntime};

/// Three words and the payload of one observed event.
type LoggedEvent = (u32, u32, u32, Vec<u8>);

#[derive(Default)]
struct EventLog {
    entries: Mutex<Vec<LoggedEvent>>,
}

unsafe extern "C" fn log_event(
    ctx: *mut c_void,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    payload: NvOwnedBuf,
) {
    // SAFETY: the context is the local this callback was registered with.
    let log = unsafe { &*(ctx as *const EventLog) };
    // SAFETY: the runtime lends a live buffer for the duration of this callback.
    let bytes = unsafe { payload.try_as_slice() }.unwrap_or(&[]).to_vec();
    // SAFETY: this callback owns `payload` and does not use it afterwards.
    unsafe { payload.release_now() };
    log.entries
        .lock()
        .expect("event log")
        .push((service_id.0, event_id, flags, bytes));
}

#[test]
fn host_event_observer_reentrant_clear_during_retained_replay_does_not_deadlock() {
    const SVC_REENTRANT: u32 = 0x4190;
    let hub = Arc::new(DirectEventHub::new());
    let _ = hub.emit(
        SurfaceToken::NULL,
        HostServiceId(SVC_REENTRANT),
        1,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        b"retained-a",
    );
    let _ = hub.emit(
        SurfaceToken::NULL,
        HostServiceId(SVC_REENTRANT),
        2,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        b"retained-b",
    );

    struct ReentrantCtx {
        rt: *const SurfaceRuntime,
        seen: AtomicUsize,
    }
    unsafe extern "C" fn on_event_clear(
        ctx: *mut c_void,
        service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        payload: NvOwnedBuf,
    ) {
        // SAFETY: this callback owns `payload` and does not use it afterwards.
        unsafe { payload.release_now() };
        if service_id.0 != SVC_REENTRANT {
            return;
        }
        // SAFETY: the context is the local this callback was registered with.
        let c = unsafe { &*(ctx as *const ReentrantCtx) };
        c.seen.fetch_add(1, Ordering::SeqCst);
        // SAFETY: the runtime outlives the callback it calls.
        let rt = unsafe { &*c.rt };
        rt.set_host_event_callback(None, std::ptr::null_mut())
            .expect("re-entrant clear during retained replay");
    }

    let rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::from_raw_or_null(12))
        .direct_event_hub(Arc::clone(&hub))
        .build();
    let ctx = Box::new(ReentrantCtx {
        rt: &rt as *const _,
        seen: AtomicUsize::new(0),
    });
    let ctx_ptr = (&*ctx as *const ReentrantCtx).cast_mut().cast::<c_void>();
    rt.set_host_event_callback(Some(on_event_clear), ctx_ptr)
        .expect("install observer");
    // Must see exactly the first matching retained event and then stop after re-entrant clear.
    assert_eq!(ctx.seen.load(Ordering::SeqCst), 1);

    let _ = hub.emit(
        SurfaceToken::NULL,
        HostServiceId(SVC_REENTRANT),
        3,
        0,
        b"after-clear",
    );
    assert_eq!(ctx.seen.load(Ordering::SeqCst), 1);
}

#[test]
fn host_event_observer_replacement_replays_retained_events() {
    const SVC_REPLACE: u32 = 0x4191;
    let hub = Arc::new(DirectEventHub::new());
    let _ = hub.emit(
        SurfaceToken::NULL,
        HostServiceId(SVC_REPLACE),
        10,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        b"snap-v1",
    );

    let rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::from_raw_or_null(13))
        .direct_event_hub(Arc::clone(&hub))
        .build();
    let log1 = Box::new(EventLog::default());
    let log2 = Box::new(EventLog::default());
    let p1 = (&*log1 as *const EventLog).cast_mut().cast::<c_void>();
    let p2 = (&*log2 as *const EventLog).cast_mut().cast::<c_void>();

    rt.set_host_event_callback(Some(log_event), p1)
        .expect("install obs1");
    rt.set_host_event_callback(Some(log_event), p2)
        .expect("replace with obs2");
    rt.set_host_event_callback(None, std::ptr::null_mut())
        .expect("clear obs2");

    let e1: Vec<_> = log1
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e.0 == SVC_REPLACE)
        .cloned()
        .collect();
    let e2: Vec<_> = log2
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e.0 == SVC_REPLACE)
        .cloned()
        .collect();
    assert_eq!(
        e1,
        vec![(SVC_REPLACE, 10, NV_DIRECT_EVENT_FLAG_RETAINED, b"snap-v1".to_vec())]
    );
    assert_eq!(
        e2,
        vec![(SVC_REPLACE, 10, NV_DIRECT_EVENT_FLAG_RETAINED, b"snap-v1".to_vec())]
    );
}

#[test]
fn host_event_observer_concurrent_set_clear_and_emit_stress() {
    const SVC_STRESS: u32 = 0x4192;
    let hub = Arc::new(DirectEventHub::new());
    let rt = Arc::new(
        RuntimeBuilder::new()
            .surface_id(SurfaceId::from_raw_or_null(14))
            .direct_event_hub(Arc::clone(&hub))
            .build(),
    );
    let hits = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));

    unsafe extern "C" fn count_event(
        ctx: *mut c_void,
        service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        payload: NvOwnedBuf,
    ) {
        // SAFETY: this callback owns `payload` and does not use it afterwards.
        unsafe { payload.release_now() };
        if service_id.0 == SVC_STRESS {
            // SAFETY: the context is the local this callback was registered with.
            let counter = unsafe { &*(ctx as *const AtomicUsize) };
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }

    let mut handles = Vec::new();
    for _ in 0..4 {
        let rt_c = Arc::clone(&rt);
        let hits_c = Arc::clone(&hits);
        handles.push(std::thread::spawn(move || {
            let ptr = Arc::as_ptr(&hits_c).cast_mut().cast::<c_void>();
            for i in 0..150 {
                if i % 2 == 0 {
                    let _ = rt_c.set_host_event_callback(Some(count_event), ptr);
                } else {
                    let _ = rt_c.set_host_event_callback(None, std::ptr::null_mut());
                }
            }
        }));
    }
    for t in 0..2u8 {
        let done_c = Arc::clone(&done);
        let hub_c = Arc::clone(&hub);
        handles.push(std::thread::spawn(move || {
            let mut n = 0u32;
            while !done_c.load(Ordering::Relaxed) {
                let payload = [t, (n & 0xff) as u8];
                let _ = hub_c.emit(
                    SurfaceToken::NULL,
                    HostServiceId(SVC_STRESS),
                    1,
                    NV_DIRECT_EVENT_FLAG_RETAINED,
                    &payload,
                );
                n = n.wrapping_add(1);
            }
        }));
    }
    for h in handles.drain(0..4) {
        h.join().expect("toggler thread");
    }
    done.store(true, Ordering::Relaxed);
    for h in handles {
        h.join().expect("emitter thread");
    }

    rt.set_host_event_callback(None, std::ptr::null_mut())
        .expect("final clear");
    let before = hits.load(Ordering::SeqCst);
    let _ = hub.emit(
        SurfaceToken::NULL,
        HostServiceId(SVC_STRESS),
        2,
        0,
        b"after-stress-clear",
    );
    assert_eq!(hits.load(Ordering::SeqCst), before);
}

#[test]
fn host_event_observer_reentrant_emit_during_delivery_does_not_deadlock() {
    const SVC_REENT_EMIT: u32 = 0x4193;
    struct ReemitCtx {
        hub: Arc<DirectEventHub>,
        seen: AtomicUsize,
    }
    let ctx = Box::new(ReemitCtx {
        hub: Arc::new(DirectEventHub::new()),
        seen: AtomicUsize::new(0),
    });
    unsafe extern "C" fn on_event_reemit(
        ctx: *mut c_void,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        payload: NvOwnedBuf,
    ) {
        // SAFETY: this callback owns `payload` and does not use it afterwards.
        unsafe { payload.release_now() };
        if service_id.0 != SVC_REENT_EMIT {
            return;
        }
        // SAFETY: the context is the local this callback was registered with.
        let c = unsafe { &*(ctx as *const ReemitCtx) };
        c.seen.fetch_add(1, Ordering::SeqCst);
        if event_id == 1 {
            // Re-entrantly emit another retained event on the same thread during callback delivery.
            let _ = c.hub.emit(
                SurfaceToken::NULL,
                HostServiceId(SVC_REENT_EMIT),
                2,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                b"nested",
            );
        }
    }

    let rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::from_raw_or_null(15))
        .direct_event_hub(Arc::clone(&ctx.hub))
        .build();
    let ptr = (&*ctx as *const ReemitCtx).cast_mut().cast::<c_void>();
    rt.set_host_event_callback(Some(on_event_reemit), ptr)
        .expect("install observer");
    let _ = ctx.hub.emit(
        SurfaceToken::NULL,
        HostServiceId(SVC_REENT_EMIT),
        1,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        b"outer",
    );
    assert_eq!(ctx.seen.load(Ordering::SeqCst), 2);
    rt.set_host_event_callback(None, std::ptr::null_mut())
        .expect("clear observer");
}
