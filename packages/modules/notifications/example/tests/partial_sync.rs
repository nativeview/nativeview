//! A failing or unsupported list query must neither lose drained events nor discard the parts of a
//! refresh that succeeded.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::sync::Arc;

use common::NotificationsHarness;
use nativeview_abi::NvModStatus;
use nativeview_notifications::{
    ForegroundPresentation, MemoryNotifications, NotificationChannelSpec, NotificationEventRecord,
    NotificationPermission, NotificationRequest, NotificationsAsyncBackend, NotificationsBackend,
    NotificationsCapabilities, PendingNotificationInfo, PushMessageRecord, PushRegisterConfig,
    PushRegistration,
};

/// `MemoryNotifications` whose `list_pending` fails (`IoError`) and whose `list_delivered` and
/// `current_push_registration` are unsupported.
struct PartialHost(Arc<MemoryNotifications>);

impl NotificationsBackend for PartialHost {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        self.0.capabilities()
    }
    fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        self.0.check_permission()
    }
    fn schedule_or_show(&self, request: NotificationRequest) -> Result<(), NvModStatus> {
        self.0.schedule_or_show(request)
    }
    fn cancel_notification(&self, id: &str) -> Result<(), NvModStatus> {
        self.0.cancel_notification(id)
    }
    fn cancel_all(&self) -> Result<(), NvModStatus> {
        self.0.cancel_all()
    }
    fn cancel_all_package(&self) -> Result<(), NvModStatus> {
        self.0.cancel_all_package()
    }
    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        Err(NvModStatus::IoError)
    }
    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn upsert_channel(&self, channel: NotificationChannelSpec) -> Result<(), NvModStatus> {
        self.0.upsert_channel(channel)
    }
    fn delete_channel(&self, channel_id: &str) -> Result<(), NvModStatus> {
        self.0.delete_channel(channel_id)
    }
    fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus> {
        self.0.set_badge_count(count)
    }
    fn set_foreground_presentation(
        &self,
        policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        self.0.set_foreground_presentation(policy)
    }
    fn current_push_registration(&self) -> Result<Option<PushRegistration>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        self.0.poll_events()
    }
    fn poll_push_messages(&self) -> Result<Vec<PushMessageRecord>, NvModStatus> {
        self.0.poll_push_messages()
    }
}

impl NotificationsAsyncBackend for PartialHost {
    fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.0.request_permission(on_done)
    }
    fn register_push(
        &self,
        config: PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.0.register_push(config, on_done)
    }
    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.0.unregister_push(on_done)
    }
}

#[test]
fn drained_events_and_successful_refresh_parts_survive_failing_queries() {
    let memory = Arc::new(MemoryNotifications::with_permission(
        NotificationPermission::Granted,
    ));
    let mut h = NotificationsHarness::with_backend(Arc::new(PartialHost(Arc::clone(&memory))));

    // The bind-time refresh applied capabilities and permission although `list_pending` failed and
    // the registration / delivered queries are unsupported (treated as empty, not as errors).
    assert_eq!(h.text_of("badge-permission"), "Granted");
    assert!(
        h.text_of("notifications-capabilities")
            .starts_with("Capabilities: scheduling")
    );
    assert_eq!(h.text_of("notifications-status-readout"), "Status: IoError");

    h.press("preset-chat");
    memory.simulate_click("chat-alex", Some(0)).expect("click");
    memory.simulate_dismiss("chat-alex").expect("dismiss");
    h.press("action-poll-events");
    assert_eq!(
        h.text_of("notifications-events-readout"),
        "Dismissed chat-alex\nClicked chat-alex · action like (#0) · url showcase://chat/alex · data thread=alex · background",
        "events drained before a failing list query must still be logged"
    );
    assert_eq!(h.text_of("notifications-status-readout"), "Status: IoError");
    assert!(
        memory.poll_events().expect("poll").is_empty(),
        "drained exactly once"
    );
}
