//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-notifications` hot paths:
//! - Validation (`validate_notification_id`, `validate_notification_request`) on both valid and error paths
//! - Clean-string sanitization (`sanitize_single_line`, `sanitize_body`)
//! - `check_permission`, `cancel`, `cancel_all`, and empty `poll_events` across `ServiceSlots`,
//!   Direct C-ABI (`DirectNotificationsClient`), and Wire (`WireNotificationsClient`)

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_notifications::spec::wire::{dispatch_notifications_wire, WireNotificationsClient};
use nativeview_notifications::{
    box_notifications_host_ops, sanitize_body, sanitize_notification_request, sanitize_single_line,
    validate_notification_id, validate_notification_request, DirectNotificationsClient,
    NotificationEventRecord, NotificationPermission, NotificationRequest, NotificationUrgency,
    NotificationsAsyncBackend, NotificationsBackend, NotificationsContract, NotificationsRules,
    NotificationsService,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[derive(Default)]
struct NoAllocNotifications {
    calls: AtomicUsize,
}

impl NotificationsBackend for NoAllocNotifications {
    fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(NotificationPermission::Granted)
    }

    fn schedule_or_show(&self, _request: NotificationRequest) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn cancel_notification(&self, _id: &str) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn cancel_all(&self) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(Vec::new())
    }
}

impl NotificationsAsyncBackend for NoAllocNotifications {
    fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(NotificationPermission::Granted));
        None
    }
}

struct InlineWireTransport(Arc<NoAllocNotifications>);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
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
fn notifications_validation_and_steady_state_dispatch_are_zero_alloc() {
    // Positive control: CountingAlloc must detect a real heap allocation.
    let (_, probe) = count_allocs(|| black_box(Box::new(42u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let valid_req = NotificationRequest {
        id: "sync-job-42".to_owned(),
        title: "Build succeeded".to_owned(),
        body: "All checks passed\nready to ship".to_owned(),
        subtitle: Some("Workspace".to_owned()),
        tag: Some("ci".to_owned()),
        urgency: NotificationUrgency::Normal,
        silent: false,
        action_labels: vec!["Open".to_owned(), "Logs".to_owned()],
    };
    let invalid_req = NotificationRequest {
        id: "bad id with space".to_owned(),
        title: String::new(),
        body: String::new(),
        subtitle: None,
        tag: None,
        urgency: NotificationUrgency::Low,
        silent: true,
        action_labels: Vec::new(),
    };

    // 1. Validation & clean-text sanitization: 0 allocs on both success and failure.
    let (_, val_allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert!(validate_notification_id(black_box("sync-job-42")).is_ok());
            assert!(validate_notification_id(black_box("bad id")).is_err());
            assert!(validate_notification_request(black_box(&valid_req)).is_ok());
            assert!(validate_notification_request(black_box(&invalid_req)).is_err());
            let _ = black_box(sanitize_single_line(black_box("Clean Title")));
            let _ = black_box(sanitize_body(black_box("Line 1\n\tLine 2")));
            let _ = black_box(sanitize_single_line(black_box("Clean UTF-8 🚀")));
            let _ = black_box(sanitize_body(black_box("Line 1 🚀\n\tLine 2")));
        }
    });
    assert_eq!(
        val_allocs, 0,
        "notification validation and clean sanitization must perform 0 heap allocations"
    );

    // 1b. Full `sanitize_notification_request` and `NotificationsRules::schedule_or_show` on
    // already-clean requests (both ASCII and UTF-8): 0 extra heap allocations.
    let clean_ascii = valid_req.clone();
    let clean_utf8 = NotificationRequest {
        id: "sync-utf8-42".to_owned(),
        title: "Build succeeded 🚀".to_owned(),
        body: "All checks passed 日本語\nready to ship".to_owned(),
        subtitle: Some("Workspace ✨".to_owned()),
        tag: Some("ci-tag".to_owned()),
        urgency: NotificationUrgency::Normal,
        silent: false,
        action_labels: vec!["Open 🚀".to_owned(), "Logs".to_owned()],
    };
    let (sanitized_ascii, sanitize_ascii_allocs) = count_allocs(|| {
        let r = sanitize_notification_request(black_box(clean_ascii)).expect("clean ascii");
        let mut out = None;
        NotificationsRules::schedule_or_show(r, |clean| {
            out = Some(clean);
            Ok(())
        })
        .expect("rules ascii");
        out.expect("forwarded")
    });
    assert_eq!(
        sanitize_ascii_allocs, 0,
        "sanitize_notification_request and NotificationsRules::schedule_or_show must perform 0 allocs on clean ASCII"
    );
    drop(sanitized_ascii);

    let (sanitized_utf8, sanitize_utf8_allocs) = count_allocs(|| {
        let r = sanitize_notification_request(black_box(clean_utf8)).expect("clean utf8");
        let mut out = None;
        NotificationsRules::schedule_or_show(r, |clean| {
            out = Some(clean);
            Ok(())
        })
        .expect("rules utf8");
        out.expect("forwarded")
    });
    assert_eq!(
        sanitize_utf8_allocs, 0,
        "sanitize_notification_request and NotificationsRules::schedule_or_show must perform 0 allocs on clean UTF-8"
    );
    drop(sanitized_utf8);

    // 2. ServiceSlots, Direct C-ABI, and Wire dispatch for zero-payload / empty-poll hot paths.
    let backend = Arc::new(NoAllocNotifications::default());
    let slots = ServiceSlotsBuilder::new()
        .set::<NotificationsService>(Arc::new(NotificationsService::new(Arc::clone(&backend))))
        .build();
    let owned_ops = box_notifications_host_ops(Arc::clone(&backend));
    let direct = DirectNotificationsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireNotificationsClient::new(InlineWireTransport(backend));

    let (_, dispatch_allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<NotificationsService>().unwrap();
            assert_eq!(
                black_box(svc.check_permission().unwrap()),
                NotificationPermission::Granted
            );
            svc.cancel_notification(black_box("sync-job-42")).unwrap();
            svc.cancel_all().unwrap();
            assert!(black_box(svc.poll_events().unwrap()).is_empty());

            assert_eq!(
                black_box(direct.check_permission().unwrap()),
                NotificationPermission::Granted
            );
            direct.cancel_notification(black_box("sync-job-42")).unwrap();
            direct.cancel_all().unwrap();
            assert!(black_box(direct.poll_events().unwrap()).is_empty());

            assert_eq!(
                black_box(wire.check_permission().unwrap()),
                NotificationPermission::Granted
            );
            wire.cancel_notification(black_box("sync-job-42")).unwrap();
            wire.cancel_all().unwrap();
            assert!(black_box(wire.poll_events().unwrap()).is_empty());
        }
    });
    assert_eq!(
        dispatch_allocs, 0,
        "steady-state ServiceSlots/Direct/Wire notification dispatch must perform 0 heap allocations"
    );
}
