//! Native end-to-end verification of `NotificationsShowcaseApp` driving real
//! `ReactiveRuntimeApp` + bound `DirectHostEnv` (`MemoryNotifications` and error-injecting
//! backends) and `HeadlessBackend`.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, NvModStatus, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport};
use nativeview_notifications::{
    box_notifications_host_ops, ForegroundPresentation, MemoryNotifications,
    NotificationChannelSpec, NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationUrgency, NotificationsAsyncBackend, NotificationsBackend,
    NotificationsCapabilities, PendingNotificationInfo, PushMessageRecord, PushRegisterConfig,
    PushRegistration,
};
use nativeview_notifications_showcase::create_notifications_surface;
use nativeview_notifications_showcase::state::NOTIFICATION_PRESETS;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

struct DeniedNotifications;

impl NotificationsBackend for DeniedNotifications {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        Ok(NotificationsCapabilities::default())
    }

    fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        Ok(NotificationPermission::Denied)
    }

    fn schedule_or_show(&self, _request: NotificationRequest) -> Result<(), NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn cancel_notification(&self, _id: &str) -> Result<(), NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn cancel_all(&self) -> Result<(), NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn upsert_channel(&self, _channel: NotificationChannelSpec) -> Result<(), NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn delete_channel(&self, _channel_id: &str) -> Result<(), NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn set_badge_count(&self, _count: Option<u32>) -> Result<(), NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn set_foreground_presentation(
        &self,
        _policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn current_push_registration(&self) -> Result<Option<PushRegistration>, NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }

    fn poll_push_messages(&self) -> Result<Vec<PushMessageRecord>, NvModStatus> {
        Err(NvModStatus::PermissionDenied)
    }
}

impl NotificationsAsyncBackend for DeniedNotifications {
    fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::PermissionDenied));
        None
    }

    fn register_push(
        &self,
        _config: PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::PermissionDenied));
        None
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::PermissionDenied));
        None
    }
}

struct NotificationsHarness {
    app: ReactiveRuntimeApp,
    direct: Option<Arc<WebDirectState>>,
    notifications: Arc<MemoryNotifications>,
    headless: HeadlessBackend,
    changes_scratch: ChangeSet,
    frame: FrameId,
}

impl NotificationsHarness {
    fn new(bind_host: bool) -> Self {
        let notifications = Arc::new(MemoryNotifications::new());
        let ops = if bind_host {
            Some(vec![Box::new(box_notifications_host_ops(Arc::clone(
                &notifications,
            ))) as Box<dyn DirectOpsEntry>])
        } else {
            None
        };
        Self::with_ops(notifications, ops)
    }

    fn with_backend<B: NotificationsBackend + NotificationsAsyncBackend + Send + Sync + 'static>(
        backend: Arc<B>,
    ) -> Self {
        let ops: Vec<Box<dyn DirectOpsEntry>> =
            vec![Box::new(box_notifications_host_ops(backend))];
        Self::with_ops(Arc::new(MemoryNotifications::new()), Some(ops))
    }

    fn with_ops(
        notifications: Arc<MemoryNotifications>,
        ops: Option<Vec<Box<dyn DirectOpsEntry>>>,
    ) -> Self {
        let mut app = ReactiveRuntimeApp::new(create_notifications_surface());
        let direct = ops.map(|entries| {
            let state = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), entries);
            app.bind_direct_host(Some(state.direct_env()));
            state
        });

        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 1.0,
            },
        );

        let mut harness = Self {
            app,
            direct,
            notifications,
            headless,
            changes_scratch: ChangeSet::default(),
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
    }

    fn commit(&mut self) {
        if let Some(direct) = self.direct.as_ref() {
            let mut completions = Vec::new();
            let mut events = Vec::new();
            if direct.drain_into(&mut completions, &mut events) > 0 {
                for c in completions {
                    let _ = self
                        .app
                        .dispatch_direct_completion(c.local_req_id, c.status, &c.payload);
                }
                for ev in events {
                    let _ = self.app.dispatch_direct_event(
                        ev.service_id,
                        ev.event_id,
                        ev.flags,
                        &ev.payload,
                    );
                }
            }
        }
        self.frame = self.frame.next();
        let has_changes = match self.app.render_frame(self.frame) {
            AppFrame::Direct { changes } => {
                self.changes_scratch.copy_from(changes);
                true
            }
            _ => false,
        };
        if has_changes {
            let store = self.app.surface().store();
            self.headless
                .commit(store, &self.changes_scratch)
                .expect("headless commit succeeded");
        }
    }

    fn store(&self) -> &NodeStore {
        self.app.surface().store()
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.store()
            .find_by_test_id(test_id)
            .expect("target test_id must exist")
    }

    fn text_of(&self, test_id: &str) -> String {
        let id = self.node(test_id);
        collect_node_text(self.store(), id)
    }

    fn press(&mut self, test_id: &str) {
        let node = self.node(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node,
            TimestampUs(self.frame.0 * 16_000),
            10.0,
            10.0,
        );
        self.app.dispatch_events(batch.as_validated());
        self.commit();
    }
}

fn collect_node_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&collect_node_text(store, child));
    }
    out
}

#[test]
fn permissions_presets_cancellations_and_polled_events_roundtrip() {
    let mut h = NotificationsHarness::new(true);

    assert_eq!(h.text_of("badge-permission"), "Not Determined");
    assert_eq!(h.text_of("badge-active-count"), "Active: 0");
    assert_eq!(h.text_of("badge-last-op"), "Ready");

    // 1. Check permission and request permission asynchronously.
    h.press("action-check-permission");
    assert_eq!(h.text_of("badge-permission"), "Not Determined");
    assert_eq!(h.text_of("badge-last-op"), "Checked Permission");

    h.press("action-request-permission");
    h.commit();
    assert_eq!(h.text_of("badge-permission"), "Granted");
    assert_eq!(h.text_of("badge-last-op"), "Requested Permission");

    // 2. Post all 4 notification presets (normal, critical, silent, actions).
    for preset in NOTIFICATION_PRESETS {
        h.press(preset.test_id);
    }
    let active = h.notifications.active_notifications();
    assert_eq!(active.len(), 4);
    assert_eq!(active[1].urgency, NotificationUrgency::Critical);
    assert!(active[2].silent);
    let actions: Vec<(&str, &str)> =
        active[3].actions.iter().map(|a| (a.id.as_str(), a.label.as_str())).collect();
    assert_eq!(actions, vec![("reply", "Reply"), ("mark-read", "Mark Read")]);
    assert_eq!(h.text_of("badge-active-count"), "Active: 4");
    assert_eq!(
        h.text_of("notifications-delivered-readout"),
        "Delivered Total: 4 (Last: notif-actions)"
    );

    // 3. Cancel last removes `notif-actions` while keeping the other 3 active.
    h.press("action-cancel-last");
    assert_eq!(h.notifications.active_notifications().len(), 3);
    assert_eq!(h.notifications.cancelled_ids(), vec!["notif-actions"]);
    assert_eq!(h.text_of("badge-active-count"), "Active: 3");
    assert_eq!(h.text_of("badge-last-op"), "Cancelled notif-actions");

    // 4. Simulate body click, action click, and dismiss, then drain via Poll Events.
    h.notifications
        .simulate_click("notif-normal", None)
        .expect("simulate body click");
    h.notifications
        .simulate_click("notif-critical", Some(1))
        .expect("simulate action click");
    h.notifications
        .simulate_dismiss("notif-silent")
        .expect("simulate dismiss");

    h.press("action-poll-events");
    assert_eq!(h.text_of("badge-events-count"), "Events: 3");
    assert_eq!(h.text_of("badge-active-count"), "Active: 0");
    assert_eq!(
        h.text_of("notifications-delivered-readout"),
        "Delivered Total: 4 (Last: none)"
    );
    assert_eq!(
        h.text_of("notifications-events-readout"),
        "Polled Events: Clicked(notif-normal) · Clicked(notif-critical, action #1) · Dismissed(notif-silent)"
    );

    // Cancel Last after poll drained every active notification reports `(none)` instead of stale ID.
    h.press("action-cancel-last");
    assert_eq!(h.text_of("badge-last-op"), "Cancel Last (none)");

    // Second poll drains empty.
    h.press("action-poll-events");
    assert_eq!(h.text_of("badge-events-count"), "Events: 0");
    assert_eq!(
        h.text_of("notifications-events-readout"),
        "Polled Events: (none)"
    );

    // 5. Dismissing only the newest active notification via poll_events refreshes `last_delivered_id`
    // so `Cancel Last` targets the remaining active notification.
    h.press("preset-normal");
    h.press("preset-critical");
    assert_eq!(h.notifications.active_notifications().len(), 2);
    h.notifications
        .simulate_dismiss("notif-critical")
        .expect("simulate dismiss newest");
    h.press("action-poll-events");
    assert_eq!(h.text_of("badge-active-count"), "Active: 1");
    assert_eq!(
        h.text_of("notifications-delivered-readout"),
        "Delivered Total: 6 (Last: notif-normal)"
    );
    h.press("action-cancel-last");
    assert_eq!(h.text_of("badge-last-op"), "Cancelled notif-normal");
    assert!(h.notifications.active_notifications().is_empty());

    // 6. Post again and cancel all.
    h.press("preset-normal");
    h.press("preset-critical");
    assert_eq!(h.notifications.active_notifications().len(), 2);
    h.press("action-cancel-all");
    assert!(h.notifications.active_notifications().is_empty());
    assert_eq!(h.notifications.cancel_all_count(), 1);
    assert_eq!(h.text_of("badge-active-count"), "Active: 0");
    assert_eq!(h.text_of("notifications-status-readout"), "Status: OK");
}

#[test]
fn unbound_host_reports_error_cleanly() {
    let mut h = NotificationsHarness::new(false);
    h.press("preset-normal");
    assert_eq!(
        h.text_of("notifications-status-readout"),
        "Status: Notifications Direct-FFI host not bound"
    );
    assert_eq!(h.text_of("badge-active-count"), "Active: 0");
}

#[test]
fn denied_backend_preserves_exact_permission_denied_status() {
    let mut h = NotificationsHarness::with_backend(Arc::new(DeniedNotifications));

    h.press("action-check-permission");
    assert_eq!(h.text_of("badge-permission"), "Denied");

    h.press("preset-normal");
    assert_eq!(
        h.text_of("notifications-status-readout"),
        "Status: PermissionDenied"
    );
    assert_eq!(h.text_of("badge-active-count"), "Active: 0");

    h.press("action-request-permission");
    h.commit();
    assert_eq!(
        h.text_of("notifications-status-readout"),
        "Status: PermissionDenied"
    );
}
