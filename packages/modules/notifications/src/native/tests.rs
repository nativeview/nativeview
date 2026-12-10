use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Barrier, Mutex};
use std::time::Duration;

use nativeview_abi::{HostServiceId, SurfaceToken};

use super::*;
use crate::spec::NotificationEventKind;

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

#[test]
fn concurrent_second_clear_waits_for_in_flight_emit_started_under_first_sink() {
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
        emitter_inner.on_os_event(NotificationEventKind::Clicked, "double-clear", Some(0));
    });
    ctx.entered.wait();

    let spawn_clearer = |cleared: Arc<AtomicBool>| {
        let n = Arc::clone(&notif);
        std::thread::spawn(move || {
            n.set_event_sink(None);
            cleared.store(true, Ordering::Release);
        })
    };
    let first = Arc::new(AtomicBool::new(false));
    let first_thread = spawn_clearer(Arc::clone(&first));
    std::thread::sleep(Duration::from_millis(15));
    // The sink is already `None` now; a second clear must still wait for the in-flight emit.
    let second = Arc::new(AtomicBool::new(false));
    let second_thread = spawn_clearer(Arc::clone(&second));
    std::thread::sleep(Duration::from_millis(25));
    assert!(
        !first.load(Ordering::Acquire),
        "first clear returned during in-flight emit"
    );
    assert!(
        !second.load(Ordering::Acquire),
        "second clear returned during in-flight emit"
    );

    ctx.release.wait();
    first_thread.join().expect("first clearer");
    second_thread.join().expect("second clearer");
    ctx.freed.store(true, Ordering::Release);
    emitter.join().expect("emitter");
    assert_eq!(ctx.emit_count.load(Ordering::Acquire), 1);
}

struct CrossCtx {
    host_1: Arc<NativeNotificationsInner>,
    host_2: Arc<NativeNotificationsInner>,
    hops: AtomicUsize,
}

unsafe extern "C" fn host_1_emit_fn(
    ctx: *mut std::ffi::c_void,
    _target: SurfaceToken,
    _svc: HostServiceId,
    _ev_id: u32,
    _flags: u32,
    _ptr: *const u8,
    _len: usize,
) -> i32 {
    // SAFETY: `ctx` is live for the duration of the test.
    let state = unsafe { &*(ctx as *const CrossCtx) };
    state.hops.fetch_add(1, Ordering::AcqRel);
    state
        .host_2
        .on_os_event(NotificationEventKind::Clicked, "cross-2", None);
    NvModStatus::Ok.as_i32()
}

unsafe extern "C" fn host_2_emit_fn(
    ctx: *mut std::ffi::c_void,
    _target: SurfaceToken,
    _svc: HostServiceId,
    _ev_id: u32,
    _flags: u32,
    _ptr: *const u8,
    _len: usize,
) -> i32 {
    // SAFETY: `ctx` is live for the duration of the test.
    let state = unsafe { &*(ctx as *const CrossCtx) };
    state.hops.fetch_add(1, Ordering::AcqRel);
    state.host_1.set_event_sink(None);
    NvModStatus::Ok.as_i32()
}

#[test]
fn cross_instance_reentrant_clear_does_not_deadlock() {
    let host_1 = NativeNotifications::new();
    let host_2 = NativeNotifications::new();
    let ctx = Arc::new(CrossCtx {
        host_1: Arc::clone(&host_1.inner),
        host_2: Arc::clone(&host_2.inner),
        hops: AtomicUsize::new(0),
    });
    let ctx_ptr = Arc::as_ptr(&ctx) as *mut std::ffi::c_void;
    host_1.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: ctx_ptr,
        emit_fn: Some(host_1_emit_fn),
    }));
    host_2.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: ctx_ptr,
        emit_fn: Some(host_2_emit_fn),
    }));

    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let inner_1 = Arc::clone(&host_1.inner);
    let worker = std::thread::spawn(move || {
        inner_1.on_os_event(NotificationEventKind::Clicked, "cross-1", None);
        done_tx.send(()).expect("signal done");
    });
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("host_1 -> host_2 -> host_1.set_event_sink(None) deadlocked");
    worker.join().expect("worker");
    assert_eq!(ctx.hops.load(Ordering::Acquire), 2);

    // host_1 is cleared; host_2 still emits (its callback clears host_1 again, a no-op).
    host_1
        .inner
        .on_os_event(NotificationEventKind::Dismissed, "after-1", None);
    assert_eq!(ctx.hops.load(Ordering::Acquire), 2);
    host_2.set_event_sink(None);
}

struct CaptureCtx {
    payloads: Mutex<Vec<(u32, Vec<u8>)>>,
}

unsafe extern "C" fn capture_emit_fn(
    ctx: *mut std::ffi::c_void,
    _target: SurfaceToken,
    _svc: HostServiceId,
    ev_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    // SAFETY: `ctx` is live for the duration of the test.
    let state = unsafe { &*(ctx as *const CaptureCtx) };
    // SAFETY: `ptr..ptr+len` is a valid byte slice for the duration of this callback.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    state
        .payloads
        .lock()
        .expect("payloads")
        .push((ev_id, bytes));
    NvModStatus::Ok.as_i32()
}

#[test]
fn sink_and_poll_observe_identical_normalized_records() {
    let notif = NativeNotifications::new();
    let ctx = Box::new(CaptureCtx {
        payloads: Mutex::new(Vec::new()),
    });
    notif.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: std::ptr::from_ref(ctx.as_ref()) as *mut std::ffi::c_void,
        emit_fn: Some(capture_emit_fn),
    }));

    notif.inner.on_os_event_record(NotificationEventRecord {
        kind: NotificationEventKind::Replied,
        id: "norm-1".to_owned(),
        action_id: Some("reply".to_owned()),
        action_index: Some(99),
        reply_text: Some("hi\u{202E}\u{7}there".to_owned()),
        url: None,
        data: Vec::new(),
        is_remote: false,
        foreground: false,
    });
    notif.inner.on_os_event_record(NotificationEventRecord {
        kind: NotificationEventKind::Clicked,
        id: "norm-2".to_owned(),
        action_id: None,
        action_index: Some(1),
        reply_text: Some("stray reply on click".to_owned()),
        url: None,
        data: Vec::new(),
        is_remote: false,
        foreground: false,
    });
    notif.set_event_sink(None);

    let polled = notif.poll_events().expect("poll_events");
    assert_eq!(polled.len(), 2);
    assert_eq!(polled[0].action_index, None, "out-of-range index clamped");
    assert_eq!(polled[0].reply_text.as_deref(), Some("hithere"));
    assert_eq!(polled[1].action_index, Some(1));
    assert_eq!(
        polled[1].reply_text, None,
        "reply_text cleared for non-Replied"
    );
    assert!(
        !polled[0].foreground && !polled[1].foreground,
        "background actions keep foreground = false"
    );

    let payloads = ctx.payloads.lock().expect("payloads");
    assert_eq!(payloads.len(), 2);
    for ((ev_id, bytes), polled) in payloads.iter().zip(&polled) {
        assert_eq!(*ev_id, crate::spec::NV_MOD_NOTIFICATIONS_EVENT_CLICKED);
        let emitted = crate::spec::decode_notifications_clicked(bytes)
            .expect("decode clicked")
            .event;
        assert_eq!(&emitted, polled);
    }
}

#[test]
fn events_before_sink_attach_are_replayed_once_on_attach() {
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
    let sink = NvDirectEventSink {
        sink_ctx: std::ptr::null_mut(),
        emit_fn: Some(counting_emit),
    };

    SINK_CALLS.store(0, Ordering::Release);
    let notif = NativeNotifications::new();
    notif
        .inner
        .on_os_event(NotificationEventKind::Clicked, "cold-tap", Some(0));
    notif
        .inner
        .on_push_token_changed(crate::spec::PushRegistration {
            transport: crate::spec::PushTransportKind::Apns,
            token: "aa".into(),
            web_push_p256dh: None,
            web_push_auth: None,
            sandbox: true,
        });
    notif
        .inner
        .on_push_token_changed(crate::spec::PushRegistration {
            transport: crate::spec::PushTransportKind::Apns,
            token: "bb".into(),
            web_push_p256dh: None,
            web_push_auth: None,
            sandbox: true,
        });
    assert_eq!(SINK_CALLS.load(Ordering::Acquire), 0);

    notif.inner.on_push_message(crate::spec::PushMessageRecord {
        id: "cold-push".into(),
        silent: true,
        ..Default::default()
    });
    assert_eq!(SINK_CALLS.load(Ordering::Acquire), 0);

    notif.set_event_sink(Some(sink));
    // One click, one push, and only the latest (retained) token.
    assert_eq!(SINK_CALLS.load(Ordering::Acquire), 3);
    notif.set_event_sink(None);
    notif.set_event_sink(Some(sink));
    assert_eq!(
        SINK_CALLS.load(Ordering::Acquire),
        3,
        "backlog replays only once"
    );
    assert_eq!(notif.poll_push_messages().unwrap().len(), 1);
    // The registration cache backs `current_push_registration` only on Apple; other leaves keep
    // their own transport state.
    assert_eq!(
        notif
            .inner
            .registration
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| r.token.clone()),
        Some("bb".to_owned())
    );
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    assert_eq!(
        notif.current_push_registration().unwrap().map(|r| r.token),
        Some("bb".to_owned())
    );
    assert_eq!(notif.poll_events().unwrap().len(), 1);
    notif.set_event_sink(None);
}

#[test]
fn clearing_the_push_registration_drops_a_backlogged_token() {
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
    notif
        .inner
        .on_push_token_changed(crate::spec::PushRegistration {
            transport: crate::spec::PushTransportKind::Apns,
            token: "stale".into(),
            web_push_p256dh: None,
            web_push_auth: None,
            sandbox: false,
        });
    notif.inner.clear_push_registration();
    notif.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: std::ptr::null_mut(),
        emit_fn: Some(counting_emit),
    }));
    assert_eq!(
        SINK_CALLS.load(Ordering::Acquire),
        0,
        "an unregistered token must not be replayed"
    );
    assert!(notif.inner.registration.lock().unwrap().is_none());
    notif.set_event_sink(None);
}
