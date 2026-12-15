//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-notifications` hot paths:
//! - Validation (`validate_notification_id`, `validate_notification_request`) on both valid and error paths
//! - Clean-string sanitization (`sanitize_single_line`, `sanitize_body`)
//! - v2 field validators (channel, trigger, URL, attachment, data, push config) and clean channel
//!   sanitization
//! - `capabilities`, `check_permission`, `cancel`, `cancel_all`, `set_badge_count`,
//!   `set_foreground_presentation`, `delete_channel`, and empty `poll_events`, `list_pending`,
//!   `list_delivered`, `current_push_registration`, `poll_push_messages` across `ServiceSlots`,
//!   Direct C-ABI (`DirectNotificationsClient`), and Wire (`WireNotificationsClient`)

use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_notifications::spec::wire::{WireNotificationsClient, dispatch_notifications_wire};
use nativeview_notifications::{
    DirectNotificationsClient, ForegroundPresentation, NotificationAction, NotificationAttachment,
    NotificationChannelSpec, NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationTrigger, NotificationUrgency, NotificationsAsyncBackend, NotificationsBackend,
    NotificationsCapabilities, NotificationsContract, NotificationsRules, NotificationsService,
    PendingNotificationInfo, PushMessageRecord, PushRegisterConfig, PushRegistration,
    box_notifications_host_ops, data_entry, sanitize_body, sanitize_notification_channel,
    sanitize_notification_request, sanitize_single_line, validate_notification_attachment,
    validate_notification_channel, validate_notification_data, validate_notification_id,
    validate_notification_request, validate_notification_trigger, validate_notification_url,
    validate_push_register_config,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[derive(Default)]
struct NoAllocNotifications {
    calls: AtomicUsize,
}

impl NotificationsBackend for NoAllocNotifications {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(NotificationsCapabilities::default())
    }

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

    fn cancel_all_package(&self) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(Vec::new())
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(Vec::new())
    }

    fn upsert_channel(&self, _channel: NotificationChannelSpec) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn delete_channel(&self, _channel_id: &str) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn set_badge_count(&self, _count: Option<u32>) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn set_foreground_presentation(
        &self,
        _policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn current_push_registration(&self) -> Result<Option<PushRegistration>, NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(None)
    }

    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(Vec::new())
    }

    fn poll_push_messages(&self) -> Result<Vec<PushMessageRecord>, NvModStatus> {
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

    fn register_push(
        &self,
        _config: PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(()));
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

    fn call_async(&self, _service_id: u32, _method_id: u32, _req: &[u8], on_done: TransportDoneFn) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn notifications_validation_and_steady_state_dispatch_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(42u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let valid_req = NotificationRequest::new("sync-job-42", "Build succeeded")
        .body("All checks passed\nready to ship")
        .subtitle("Workspace")
        .tag("ci")
        .url("myapp://builds/42")
        .action(NotificationAction::button("open", "Open"))
        .action(NotificationAction::button("logs", "Logs"));
    let invalid_req = NotificationRequest::new("bad id with space", "")
        .urgency(NotificationUrgency::Low)
        .silent(true);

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
        "validation and clean sanitization must perform 0 allocs"
    );

    let channel = NotificationChannelSpec::new("alerts", "Alerts")
        .description("Build alerts")
        .group_id("ci");
    let bad_channel = NotificationChannelSpec::new("bad id", " ");
    let weekly = NotificationTrigger::weekly(1, 9, 30, true);
    let bad_trigger = NotificationTrigger::daily(24, 0, true);
    let attachment =
        NotificationAttachment::image("https://cdn.example.com/a.png").with_mime_type("image/png");
    let bad_attachment = NotificationAttachment::video("https://");
    let data = [data_entry("thread", "t-1"), data_entry("kind", "build")];
    let bad_data = [data_entry("bad key", "v")];
    let push_cfg = PushRegisterConfig::web_push("BEl62iUYgUivxIkv69yViEuiBIa");
    let bad_push_cfg = PushRegisterConfig {
        vapid_public_key: None,
        service_worker_path: Some("   ".to_owned()),
        request_provisional: false,
    };
    let (_, v2_allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert!(validate_notification_channel(black_box(&channel)).is_ok());
            assert!(validate_notification_channel(black_box(&bad_channel)).is_err());
            assert!(validate_notification_trigger(black_box(&weekly)).is_ok());
            assert!(validate_notification_trigger(black_box(&bad_trigger)).is_err());
            assert!(validate_notification_url(black_box("myapp://builds/42")).is_ok());
            assert!(validate_notification_url(black_box(" javascript:alert(1)")).is_err());
            assert!(validate_notification_attachment(black_box(&attachment)).is_ok());
            assert!(validate_notification_attachment(black_box(&bad_attachment)).is_err());
            assert!(validate_notification_data(black_box(&data)).is_ok());
            assert!(validate_notification_data(black_box(&bad_data)).is_err());
            assert!(validate_push_register_config(black_box(&push_cfg)).is_ok());
            assert!(validate_push_register_config(black_box(&bad_push_cfg)).is_err());
        }
    });
    assert_eq!(
        v2_allocs, 0,
        "v2 field validators must perform 0 allocs on valid and error paths"
    );

    let (sanitized_channel, channel_allocs) =
        count_allocs(|| sanitize_notification_channel(black_box(channel)).expect("clean channel"));
    assert_eq!(
        channel_allocs, 0,
        "clean channel sanitize must perform 0 allocs"
    );
    drop(sanitized_channel);

    let clean_ascii = valid_req.clone();
    let clean_utf8 = NotificationRequest::new("sync-utf8-42", "Build succeeded 🚀")
        .body("All checks passed 日本語\nready to ship")
        .subtitle("Workspace ✨")
        .tag("ci-tag")
        .action(NotificationAction::button("open", "Open 🚀"))
        .action(NotificationAction::button("logs", "Logs"));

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
        "clean ASCII sanitize must perform 0 allocs"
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
        "clean UTF-8 sanitize must perform 0 allocs"
    );
    drop(sanitized_utf8);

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
            let _ = black_box(svc.capabilities().unwrap());
            assert_eq!(
                black_box(svc.check_permission().unwrap()),
                NotificationPermission::Granted
            );
            svc.cancel_notification(black_box("sync-job-42")).unwrap();
            svc.cancel_all().unwrap();
            svc.cancel_all_package().unwrap();
            svc.set_badge_count(Some(3)).unwrap();
            svc.set_foreground_presentation(ForegroundPresentation::all())
                .unwrap();
            assert!(black_box(svc.poll_events().unwrap()).is_empty());
            svc.delete_channel(black_box("alerts")).unwrap();
            assert!(black_box(svc.list_pending().unwrap()).is_empty());
            assert!(black_box(svc.list_delivered().unwrap()).is_empty());
            assert!(black_box(svc.current_push_registration().unwrap()).is_none());
            assert!(black_box(svc.poll_push_messages().unwrap()).is_empty());

            let _ = black_box(direct.capabilities().unwrap());
            assert_eq!(
                black_box(direct.check_permission().unwrap()),
                NotificationPermission::Granted
            );
            direct
                .cancel_notification(black_box("sync-job-42"))
                .unwrap();
            direct.cancel_all().unwrap();
            direct.cancel_all_package().unwrap();
            direct.set_badge_count(Some(3)).unwrap();
            direct
                .set_foreground_presentation(ForegroundPresentation::all())
                .unwrap();
            assert!(black_box(direct.poll_events().unwrap()).is_empty());
            direct.delete_channel(black_box("alerts")).unwrap();
            assert!(black_box(direct.list_pending().unwrap()).is_empty());
            assert!(black_box(direct.list_delivered().unwrap()).is_empty());
            assert!(black_box(direct.current_push_registration().unwrap()).is_none());
            assert!(black_box(direct.poll_push_messages().unwrap()).is_empty());

            let _ = black_box(wire.capabilities().unwrap());
            assert_eq!(
                black_box(wire.check_permission().unwrap()),
                NotificationPermission::Granted
            );
            wire.cancel_notification(black_box("sync-job-42")).unwrap();
            wire.cancel_all().unwrap();
            wire.cancel_all_package().unwrap();
            wire.set_badge_count(Some(3)).unwrap();
            wire.set_foreground_presentation(ForegroundPresentation::all())
                .unwrap();
            assert!(black_box(wire.poll_events().unwrap()).is_empty());
            wire.delete_channel(black_box("alerts")).unwrap();
            assert!(black_box(wire.list_pending().unwrap()).is_empty());
            assert!(black_box(wire.list_delivered().unwrap()).is_empty());
            assert!(black_box(wire.current_push_registration().unwrap()).is_none());
            assert!(black_box(wire.poll_push_messages().unwrap()).is_empty());
        }
    });
    assert_eq!(
        dispatch_allocs, 0,
        "steady-state ServiceSlots/Direct/Wire notification dispatch must perform 0 heap allocations"
    );
}
