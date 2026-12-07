//! Unit and integration tests for `nativeview-notifications`:
//! - Validation & sanitization edge cases
//! - `MemoryNotifications` lifecycle, replacement, permission transitions, click/dismiss events
//! - Direct C-ABI (`DirectNotificationsClient`) + push event sink decoding + Wire dispatch
//! - Native OS `NativeNotifications` lifecycle (verifying unbundled macOS test processes never crash)

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_notifications::spec::wire::{dispatch_notifications_wire, WireNotificationsClient};
use nativeview_notifications::{
    box_notifications_host_ops, sanitize_body, sanitize_notification_request, sanitize_single_line,
    validate_notification_id, validate_notification_id_utf8, validate_notification_request,
    DirectNotificationsClient, MemoryNotifications, NotificationEvent, NotificationEventKind,
    NotificationPermission, NotificationRequest, NotificationUrgency, NotificationsAsyncBackend,
    NotificationsBackend, NotificationsService, MAX_NOTIFICATION_ACTION_LABELS, MAX_NOTIFICATION_ACTION_LABEL_BYTES,
    MAX_NOTIFICATION_BODY_BYTES, MAX_NOTIFICATION_ID_BYTES, MAX_NOTIFICATION_SUBTITLE_BYTES,
    MAX_NOTIFICATION_TAG_BYTES, MAX_NOTIFICATION_TITLE_BYTES, MAX_PENDING_EVENTS,
    NV_MOD_NOTIFICATIONS_SERVICE_ID,
};

fn sample_request(id: &str) -> NotificationRequest {
    NotificationRequest {
        id: id.to_owned(),
        title: "Build finished".to_owned(),
        body: "All checks passed\non main".to_owned(),
        subtitle: Some("CI Runner".to_owned()),
        tag: Some("ci-group".to_owned()),
        urgency: NotificationUrgency::Normal,
        silent: false,
        action_labels: vec!["Open".to_owned(), "Retry".to_owned()],
    }
}

#[test]
fn validation_accepts_bounds_and_rejects_malformed_inputs() {
    assert_eq!(validate_notification_id("n-1.a_b:2"), Ok("n-1.a_b:2"));
    assert_eq!(validate_notification_id(""), Err(NvModStatus::InvalidArg));
    assert_eq!(
        validate_notification_id("has space"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_notification_id("tab\there"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_notification_id("ctrl\x07"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_notification_id("del\x7f"),
        Err(NvModStatus::InvalidArg)
    );
    let max_id = "a".repeat(MAX_NOTIFICATION_ID_BYTES);
    assert_eq!(validate_notification_id(&max_id), Ok(max_id.as_str()));
    let over_id = "a".repeat(MAX_NOTIFICATION_ID_BYTES + 1);
    assert_eq!(
        validate_notification_id(&over_id),
        Err(NvModStatus::InvalidArg)
    );

    assert_eq!(
        validate_notification_id_utf8(&[0xFF, 0xFE]),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(validate_notification_id_utf8(b"valid-id"), Ok("valid-id"));

    // Request bounds and embedded NUL / whitespace-only title checks.
    assert_eq!(validate_notification_request(&sample_request("ok-1")), Ok(()));

    let mut bad_title = sample_request("bad-title");
    bad_title.title = "   \x01\x02  ".to_owned();
    assert_eq!(
        validate_notification_request(&bad_title),
        Err(NvModStatus::InvalidArg)
    );

    let mut nul_title = sample_request("nul-title");
    nul_title.title = "hello\0world".to_owned();
    assert_eq!(
        validate_notification_request(&nul_title),
        Err(NvModStatus::InvalidArg)
    );

    let mut over_title = sample_request("over-title");
    over_title.title = "T".repeat(MAX_NOTIFICATION_TITLE_BYTES + 1);
    assert_eq!(
        validate_notification_request(&over_title),
        Err(NvModStatus::InvalidArg)
    );

    let mut over_body = sample_request("over-body");
    over_body.body = "B".repeat(MAX_NOTIFICATION_BODY_BYTES + 1);
    assert_eq!(
        validate_notification_request(&over_body),
        Err(NvModStatus::InvalidArg)
    );

    let mut over_sub = sample_request("over-sub");
    over_sub.subtitle = Some("S".repeat(MAX_NOTIFICATION_SUBTITLE_BYTES + 1));
    assert_eq!(
        validate_notification_request(&over_sub),
        Err(NvModStatus::InvalidArg)
    );

    let mut bad_tag = sample_request("bad-tag");
    bad_tag.tag = Some("tag with space".to_owned());
    assert_eq!(
        validate_notification_request(&bad_tag),
        Err(NvModStatus::InvalidArg)
    );

    let mut over_tag = sample_request("over-tag");
    over_tag.tag = Some("g".repeat(MAX_NOTIFICATION_TAG_BYTES + 1));
    assert_eq!(
        validate_notification_request(&over_tag),
        Err(NvModStatus::InvalidArg)
    );

    let mut too_many_actions = sample_request("too-many-actions");
    too_many_actions.action_labels = (0..=MAX_NOTIFICATION_ACTION_LABELS)
        .map(|i| format!("Action {i}"))
        .collect();
    assert_eq!(
        validate_notification_request(&too_many_actions),
        Err(NvModStatus::InvalidArg)
    );

    let mut over_action = sample_request("over-action");
    over_action.action_labels = vec!["A".repeat(MAX_NOTIFICATION_ACTION_LABEL_BYTES + 1)];
    assert_eq!(
        validate_notification_request(&over_action),
        Err(NvModStatus::InvalidArg)
    );

    let mut empty_action = sample_request("empty-action");
    empty_action.action_labels = vec!["   ".to_owned()];
    assert_eq!(
        validate_notification_request(&empty_action),
        Err(NvModStatus::InvalidArg)
    );

    // Unicode whitespace, C1 controls, Bidi overrides/isolates, and zero-width-only rejection.
    for bad_id in [
        "nbsp\u{00A0}id",
        "ideo\u{3000}id",
        "zwsp\u{200B}id",
        "c1\u{0085}id",
        "bidi\u{202E}id",
        "lsep\u{2028}id",
    ] {
        assert_eq!(
            validate_notification_id(bad_id),
            Err(NvModStatus::InvalidArg),
            "expected invalid id: {bad_id:?}"
        );
    }

    for invisible in [
        "\u{00A0}\u{3000}",
        "\u{200B}\u{200C}\u{200D}\u{FEFF}",
        "\u{202E}\u{2066}\u{0085}\u{2028}\u{2029}",
    ] {
        let mut inv_title = sample_request("inv-title");
        inv_title.title = invisible.to_owned();
        assert_eq!(
            validate_notification_request(&inv_title),
            Err(NvModStatus::InvalidArg)
        );

        let mut inv_action = sample_request("inv-action");
        inv_action.action_labels = vec![invisible.to_owned()];
        assert_eq!(
            validate_notification_request(&inv_action),
            Err(NvModStatus::InvalidArg)
        );
    }
}

#[test]
fn sanitization_borrows_clean_strings_and_strips_controls() {
    assert!(matches!(sanitize_single_line("Clean title 🚀"), Cow::Borrowed("Clean title 🚀")));
    assert_eq!(sanitize_single_line("Hi\x07\nThere\x7f!"), "HiThere!");
    assert_eq!(
        sanitize_single_line("Safe\u{0085}\u{202E}\u{2066}\u{200E}\u{061C}\u{2028}\u{2029}Text"),
        "SafeText"
    );

    assert!(matches!(sanitize_body("Line 1\n\tLine 2"), Cow::Borrowed("Line 1\n\tLine 2")));
    assert!(matches!(sanitize_body("Line 1 🚀\n\tLine 2"), Cow::Borrowed("Line 1 🚀\n\tLine 2")));
    assert_eq!(sanitize_body("Line 1\x07\n\tLine 2\x1b[31m"), "Line 1\n\tLine 2[31m");
    assert_eq!(
        sanitize_body("A\u{0080}\u{009F}\u{202A}\u{202E}\u{2069}\u{2028}\nB"),
        "A\nB"
    );

    let mut dirty = sample_request("clean-me");
    dirty.title = "Alert\x07\n\u{202E}Title".to_owned();
    dirty.body = "Body\x0b\u{0085}\n\tKeep".to_owned();
    dirty.subtitle = Some("Sub\x1f\u{2066}Title".to_owned());
    dirty.action_labels = vec!["Go\x08\u{200F}Now".to_owned()];

    let cleaned = sanitize_notification_request(dirty).expect("sanitized");
    assert_eq!(cleaned.title, "AlertTitle");
    assert_eq!(cleaned.body, "Body\n\tKeep");
    assert_eq!(cleaned.subtitle.as_deref(), Some("SubTitle"));
    assert_eq!(cleaned.action_labels, vec!["GoNow"]);

    // Control-only and whitespace/zero-width-only subtitles normalize to `None`, never `Some("")`.
    for empty_sub in ["\x07", "\x01\x1f", "   ", "\u{200B}\u{202E}"] {
        let mut r = sample_request("sub-none");
        r.subtitle = Some(empty_sub.to_owned());
        let cleaned_sub = sanitize_notification_request(r).expect("sanitized");
        assert_eq!(cleaned_sub.subtitle, None, "subtitle {empty_sub:?} must normalize to None");
    }
}

#[test]
fn memory_notifications_lifecycle_replacement_permissions_and_events() {
    let mem = MemoryNotifications::new();
    assert_eq!(
        mem.check_permission().unwrap(),
        NotificationPermission::NotDetermined
    );

    // Denied permission blocks delivery.
    mem.set_permission(NotificationPermission::Denied);
    assert_eq!(
        mem.schedule_or_show(sample_request("n-1")),
        Err(NvModStatus::PermissionDenied)
    );

    // Requesting permission transitions to configured target.
    mem.set_request_permission_result(Some(NotificationPermission::Granted));
    let perm_out = Arc::new(Mutex::new(None));
    let perm_clone = Arc::clone(&perm_out);
    mem.request_permission(Box::new(move |res| {
        *perm_clone.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        *perm_out.lock().unwrap(),
        Some(Ok(NotificationPermission::Granted))
    );
    assert_eq!(
        mem.check_permission().unwrap(),
        NotificationPermission::Granted
    );

    // Schedule and deterministically replace by id.
    mem.schedule_or_show(sample_request("n-1")).unwrap();
    let mut updated = sample_request("n-1");
    updated.title = "Build updated".to_owned();
    updated.urgency = NotificationUrgency::Critical;
    mem.schedule_or_show(updated).unwrap();
    mem.schedule_or_show(sample_request("n-2")).unwrap();

    assert_eq!(mem.active_notifications().len(), 2);
    assert_eq!(mem.active_notifications()[0].title, "Build updated");
    assert_eq!(mem.delivered_history().len(), 3);

    // Simulate action click and body dismissal.
    mem.simulate_click("n-1", Some(1)).unwrap();
    mem.simulate_dismiss("n-2").unwrap();
    assert!(mem.active_notifications().is_empty());

    let polled: Vec<NotificationEvent> = mem
        .poll_events()
        .unwrap()
        .into_iter()
        .map(NotificationEvent::from)
        .collect();
    assert_eq!(
        polled,
        vec![
            NotificationEvent::Clicked {
                id: "n-1".to_owned(),
                action_index: Some(1),
            },
            NotificationEvent::Dismissed {
                id: "n-2".to_owned(),
            },
        ]
    );
    assert!(mem.poll_events().unwrap().is_empty());

    // Cancel and cancel_all tracking.
    mem.schedule_or_show(sample_request("n-3")).unwrap();
    mem.schedule_or_show(sample_request("n-4")).unwrap();
    mem.cancel_notification("n-3").unwrap();
    assert_eq!(mem.cancelled_ids(), vec!["n-3"]);
    assert_eq!(mem.active_notifications().len(), 1);
    mem.cancel_all().unwrap();
    assert!(mem.active_notifications().is_empty());
    assert_eq!(mem.cancel_all_count(), 1);

    mem.clear_history();
    assert!(mem.delivered_history().is_empty());
    assert!(mem.cancelled_ids().is_empty());
    assert_eq!(mem.cancel_all_count(), 0);
}

#[test]
fn memory_event_queue_evicts_oldest_on_overflow() {
    let mem = MemoryNotifications::with_permission(NotificationPermission::Granted);
    for i in 0..(MAX_PENDING_EVENTS + 5) {
        mem.simulate_click(&format!("ev-{i}"), None).unwrap();
    }
    let drained = mem.poll_events().unwrap();
    assert_eq!(drained.len(), MAX_PENDING_EVENTS);
    assert_eq!(drained[0].id, "ev-5");
    assert_eq!(drained[MAX_PENDING_EVENTS - 1].id, format!("ev-{}", MAX_PENDING_EVENTS + 4));
    assert_eq!(drained[0].kind, NotificationEventKind::Clicked);
}

struct InlineWireTransport(Arc<MemoryNotifications>);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        assert_eq!(service_id, NV_MOD_NOTIFICATIONS_SERVICE_ID.0);
        dispatch_notifications_wire(&self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn direct_c_abi_service_slots_wire_and_push_event_sink_roundtrip() {
    let mem = Arc::new(MemoryNotifications::with_permission(
        NotificationPermission::Granted,
    ));
    let pushed: Arc<Mutex<Vec<NotificationEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let pushed_ptr = Arc::as_ptr(&pushed) as *mut std::ffi::c_void;

    unsafe extern "C" fn capture_event(
        ctx: *mut std::ffi::c_void,
        _surface: SurfaceToken,
        service_id: nativeview_abi::HostServiceId,
        event_id: u32,
        _flags: u32,
        payload: *const u8,
        payload_len: usize,
    ) -> i32 {
        if service_id != NV_MOD_NOTIFICATIONS_SERVICE_ID {
            return NvModStatus::InvalidArg.as_i32();
        }
        let bytes = if payload.is_null() || payload_len == 0 {
            &[]
        } else {
            // SAFETY: valid slice for the synchronous emit call.
            unsafe { std::slice::from_raw_parts(payload, payload_len) }
        };
        if let Some(ev) = NotificationEvent::read_direct(event_id, bytes) {
            // SAFETY: `ctx` points to `pushed` for the lifetime of this test.
            let vec = unsafe { &*(ctx as *const Mutex<Vec<NotificationEvent>>) };
            vec.lock().unwrap().push(ev);
        }
        NvModStatus::Ok.as_i32()
    }

    let sink = NvDirectEventSink {
        sink_ctx: pushed_ptr,
        emit_fn: Some(capture_event),
    };
    mem.set_event_sink(Some(sink));

    let slots = ServiceSlotsBuilder::new()
        .set::<NotificationsService>(Arc::new(NotificationsService::new(Arc::clone(&mem))))
        .build();
    let owned_ops = box_notifications_host_ops(Arc::clone(&mem));
    let direct = DirectNotificationsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireNotificationsClient::new(InlineWireTransport(Arc::clone(&mem)));

    assert_eq!(
        slots.get::<NotificationsService>().unwrap().check_permission().unwrap(),
        NotificationPermission::Granted
    );
    assert_eq!(direct.check_permission().unwrap(), NotificationPermission::Granted);
    assert_eq!(wire.check_permission().unwrap(), NotificationPermission::Granted);

    // Contract rejects bad request over Direct C-ABI and Wire before reaching host.
    let mut bad = sample_request("bad");
    bad.title.clear();
    assert_eq!(direct.schedule_or_show(bad.clone()), Err(NvModStatus::InvalidArg));
    assert_eq!(wire.schedule_or_show(bad), Err(NvModStatus::InvalidArg));

    direct.schedule_or_show(sample_request("direct-1")).unwrap();
    wire.schedule_or_show(sample_request("wire-1")).unwrap();
    assert_eq!(mem.active_notifications().len(), 2);

    mem.simulate_click("direct-1", Some(0)).unwrap();
    mem.simulate_dismiss("wire-1").unwrap();

    let pushed_events = pushed.lock().unwrap().clone();
    assert_eq!(
        pushed_events,
        vec![
            NotificationEvent::Clicked {
                id: "direct-1".to_owned(),
                action_index: Some(0),
            },
            NotificationEvent::Dismissed {
                id: "wire-1".to_owned(),
            },
        ]
    );

    let wire_polled = wire.poll_events().unwrap();
    assert_eq!(wire_polled.len(), 2);
    assert_eq!(wire_polled[0].id, "direct-1");
    assert_eq!(wire_polled[0].action_index, Some(0));
    assert_eq!(wire_polled[1].id, "wire-1");
    assert_eq!(wire_polled[1].kind, NotificationEventKind::Dismissed);

    mem.set_event_sink(None);
}

#[cfg(feature = "native")]
#[test]
fn native_notifications_lifecycle_is_safe_in_headless_or_unbundled_process() {
    use nativeview_notifications::NativeNotifications;

    let native = NativeNotifications::new();
    let perm = native.check_permission();

    #[cfg(target_os = "macos")]
    {
        // Unbundled `cargo test` binaries on macOS must NEVER abort with
        // `NSInternalInconsistencyException` from `UNUserNotificationCenter`.
        assert!(
            !native.is_bundled_runtime(),
            "cargo test binary should be detected as unbundled on macOS"
        );
        assert_eq!(perm, Ok(NotificationPermission::NotDetermined));

        let req_perm = Arc::new(Mutex::new(None));
        let req_perm_clone = Arc::clone(&req_perm);
        native.request_permission(Box::new(move |res| {
            *req_perm_clone.lock().unwrap() = Some(res);
        }));
        assert_eq!(
            *req_perm.lock().unwrap(),
            Some(Err(NvModStatus::Unsupported))
        );

        // Mutating calls return structured Unsupported rather than crashing.
        assert_eq!(
            native.schedule_or_show(sample_request("macos-headless-1")),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            native.cancel_notification("macos-headless-1"),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(native.cancel_all(), Err(NvModStatus::Unsupported));
        assert!(native.poll_events().unwrap().is_empty());
    }

    #[cfg(not(target_os = "macos"))]
    {
        // On Linux/Windows CI without a desktop daemon, calls must return a structured status and never panic.
        let _ = perm;
        assert!(native.poll_events().unwrap().is_empty());
    }
}
