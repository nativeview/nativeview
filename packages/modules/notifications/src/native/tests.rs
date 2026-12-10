use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Barrier;
use std::time::Duration;

use nativeview_abi::HostServiceId;

use super::*;

struct DrainTestCtx {
    entered: Barrier,
    release: Barrier,
    freed: AtomicBool,
    emit_count: AtomicUsize,
}

unsafe extern "C" fn blocking_emit_fn(
    ctx: *mut std::ffi::c_void,
    _target: SurfaceToken,
    _svc: HostServiceId,
    _ev_id: u32,
    _flags: u32,
    _ptr: *const u8,
    _len: usize,
) -> i32 {
    // SAFETY: `ctx` stays alive until `set_event_sink(None)` finishes draining.
    let state = unsafe { &*(ctx as *const DrainTestCtx) };
    state.entered.wait();
    state.release.wait();
    assert!(
        !state.freed.load(Ordering::Acquire),
        "sink ctx was freed before in-flight emit completed!"
    );
    state.emit_count.fetch_add(1, Ordering::AcqRel);
    NvModStatus::Ok.as_i32()
}

#[test]
fn set_event_sink_none_drains_in_flight_emits_before_returning() {
    let notif = Arc::new(NativeNotifications::new());
    let ctx = Box::new(DrainTestCtx {
        entered: Barrier::new(2),
        release: Barrier::new(2),
        freed: AtomicBool::new(false),
        emit_count: AtomicUsize::new(0),
    });
    let ctx_ptr = std::ptr::from_ref(ctx.as_ref()) as *mut std::ffi::c_void;
    notif.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: ctx_ptr,
        emit_fn: Some(blocking_emit_fn),
    }));

    let emitter_inner = Arc::clone(&notif.inner);
    let emitter = std::thread::spawn(move || {
        emitter_inner.on_os_event(NotificationEventKind::Clicked, "drain-1", Some(0));
    });

    ctx.entered.wait();

    let cleared = Arc::new(AtomicBool::new(false));
    let cleared_bg = Arc::clone(&cleared);
    let clearer_notif = Arc::clone(&notif);
    let clearer = std::thread::spawn(move || {
        clearer_notif.set_event_sink(None);
        cleared_bg.store(true, Ordering::Release);
    });

    std::thread::sleep(Duration::from_millis(25));
    assert!(
        !cleared.load(Ordering::Acquire),
        "set_event_sink(None) must block while an emit is in flight"
    );

    ctx.release.wait();
    emitter.join().expect("emitter thread");
    clearer.join().expect("clearer thread");
    ctx.freed.store(true, Ordering::Release);
    assert!(cleared.load(Ordering::Acquire));
    assert_eq!(ctx.emit_count.load(Ordering::Acquire), 1);
}

struct ReentrantCtx {
    inner: Arc<NativeNotificationsInner>,
    calls: AtomicUsize,
}

unsafe extern "C" fn reentrant_clear_emit_fn(
    ctx: *mut std::ffi::c_void,
    _target: SurfaceToken,
    _svc: HostServiceId,
    _ev_id: u32,
    _flags: u32,
    _ptr: *const u8,
    _len: usize,
) -> i32 {
    // SAFETY: `ctx` is live for the duration of the test.
    let state = unsafe { &*(ctx as *const ReentrantCtx) };
    state.calls.fetch_add(1, Ordering::AcqRel);
    state.inner.set_event_sink(None);
    NvModStatus::Ok.as_i32()
}

#[test]
fn reentrant_set_event_sink_none_does_not_deadlock() {
    let notif = NativeNotifications::new();
    let ctx = Box::new(ReentrantCtx {
        inner: Arc::clone(&notif.inner),
        calls: AtomicUsize::new(0),
    });
    let ctx_ptr = std::ptr::from_ref(ctx.as_ref()) as *mut std::ffi::c_void;
    notif.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: ctx_ptr,
        emit_fn: Some(reentrant_clear_emit_fn),
    }));

    notif
        .inner
        .on_os_event(NotificationEventKind::Dismissed, "reentrant-1", None);
    notif
        .inner
        .on_os_event(NotificationEventKind::Dismissed, "reentrant-2", None);
    assert_eq!(ctx.calls.load(Ordering::Acquire), 1);
}

#[test]
fn invalid_os_event_id_is_filtered_before_queue_and_sink() {
    static SINK_CALLS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn counting_emit(
        _ctx: *mut std::ffi::c_void,
        _target: SurfaceToken,
        _svc: HostServiceId,
        _ev_id: u32,
        _flags: u32,
        _ptr: *const u8,
        _len: usize,
    ) -> i32 {
        SINK_CALLS.fetch_add(1, Ordering::AcqRel);
        NvModStatus::Ok.as_i32()
    }

    SINK_CALLS.store(0, Ordering::Release);
    let notif = NativeNotifications::new();
    notif.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: std::ptr::null_mut(),
        emit_fn: Some(counting_emit),
    }));

    notif
        .inner
        .on_os_event(NotificationEventKind::Clicked, "bad id with space", Some(0));
    notif
        .inner
        .on_os_event(NotificationEventKind::Clicked, "bad\u{202E}bidi", Some(0));
    notif
        .inner
        .on_os_event(NotificationEventKind::Dismissed, "valid-id", Some(2));
    notif.set_event_sink(None);

    assert_eq!(SINK_CALLS.load(Ordering::Acquire), 1);
    let events = notif.poll_events().expect("poll_events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].id, "valid-id");
    assert_eq!(events[0].kind, NotificationEventKind::Dismissed);
    assert_eq!(events[0].action_index, None);
}
