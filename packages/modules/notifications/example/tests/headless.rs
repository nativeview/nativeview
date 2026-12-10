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
    ForegroundPresentation, MemoryNotifications, NotificationActionKind, NotificationChannelSpec,
    NotificationDataEntry, NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationsAsyncBackend, NotificationsBackend, NotificationsCapabilities,
    PendingNotificationInfo, PushMessageRecord, PushRegisterConfig, PushRegistration,
    box_notifications_host_ops,
};
use nativeview_notifications_showcase::create_notifications_surface;
use nativeview_notifications_showcase::state::{NOTIFICATION_PRESETS, SHOWCASE_CHANNEL_ID};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;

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
            Some(vec![
                Box::new(box_notifications_host_ops(Arc::clone(&notifications)))
                    as Box<dyn DirectOpsEntry>,
            ])
        } else {
            None
        };
        Self::with_ops(notifications, ops)
    }

    fn with_backend<B: NotificationsBackend + NotificationsAsyncBackend + Send + Sync + 'static>(
        backend: Arc<B>,
    ) -> Self {
        let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(box_notifications_host_ops(backend))];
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
                    let _ =
                        self.app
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
fn v2_surface_roundtrips_through_the_showcase() {
    let mut h = NotificationsHarness::new(true);

    // Binding the host loads capabilities, permission, push state, and lists.
    assert_eq!(h.text_of("badge-permission"), "Not Determined");
    assert_eq!(h.text_of("badge-last-op"), "Refreshed");
    assert_eq!(
        h.text_of("notifications-capabilities"),
        "Capabilities: scheduling, repeating, actions, inline reply, channels, attachments, badge, \
         remote push, foreground policy · up to 4 actions · push custom"
    );
    assert_eq!(
        h.text_of("notifications-push-readout"),
        "Push: not registered"
    );

    h.press("action-request-permission");
    h.commit();
    assert_eq!(h.text_of("badge-permission"), "Granted");

    // Channel first, then every preset: chat (actions + inline reply + url + data), order (channel,
    // badge, url, data), reminder (OS delay trigger), silent.
    h.press("action-create-channel");
    assert_eq!(h.notifications.channels()[0].id, SHOWCASE_CHANNEL_ID);
    for preset in NOTIFICATION_PRESETS {
        h.press(preset.test_id);
    }
    let active = h.notifications.active_notifications();
    let ids: Vec<&str> = active.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, vec!["chat-alex", "order-1042", "sync-done"]);
    let chat = &active[0];
    let actions: Vec<(&str, NotificationActionKind)> = chat
        .actions
        .iter()
        .map(|a| (a.id.as_str(), a.kind))
        .collect();
    assert_eq!(
        actions,
        vec![
            ("like", NotificationActionKind::Button),
            ("open", NotificationActionKind::Button),
            ("reply", NotificationActionKind::TextInput),
        ]
    );
    assert_eq!(active[1].channel_id.as_deref(), Some(SHOWCASE_CHANNEL_ID));
    assert!(active[2].silent);
    assert_eq!(
        h.notifications.pending_notifications()[0].id,
        "reminder-standup"
    );
    assert_eq!(
        h.text_of("notifications-pending-readout"),
        "Pending: reminder-standup"
    );
    assert_eq!(
        h.text_of("notifications-delivered-readout"),
        "Delivered: chat-alex, order-1042, sync-done"
    );
    assert_eq!(h.text_of("badge-active-count"), "Delivered: 3");

    h.press("action-cancel-reminder");
    assert!(h.notifications.pending_notifications().is_empty());
    assert_eq!(
        h.text_of("notifications-pending-readout"),
        "Pending: (none)"
    );

    // Badge (the order preset set 1), foreground presentation, push registration.
    h.press("action-badge-5");
    assert_eq!(h.notifications.badge_count(), Some(5));
    h.press("action-foreground-quiet");
    assert!(!h.notifications.foreground_presentation().play_sound);
    assert_eq!(
        h.text_of("notifications-settings-readout"),
        "Channel showcase-updates: created · Badge: 5 · Foreground: banner + badge + list"
    );
    h.press("action-register-push");
    h.commit();
    assert_eq!(
        h.text_of("notifications-push-readout"),
        "Push: custom memory-push-token-1"
    );

    // Interactions carry action ids, reply text, deep links, and metadata into the log.
    h.notifications
        .simulate_reply("chat-alex", 2, "On my way")
        .expect("reply");
    h.notifications
        .simulate_click("order-1042", Some(0))
        .expect("click");
    h.notifications
        .simulate_dismiss("sync-done")
        .expect("dismiss");
    h.notifications
        .simulate_push_received(PushMessageRecord {
            id: "push-1".to_owned(),
            title: Some("Inbox".to_owned()),
            body: None,
            url: Some("showcase://inbox".to_owned()),
            silent: true,
            data: vec![NotificationDataEntry {
                key: "unread".to_owned(),
                value: "2".to_owned(),
            }],
            received_unix_ms: 1,
        })
        .expect("push");
    h.press("action-poll-events");
    assert_eq!(
        h.text_of("notifications-events-readout"),
        "Push push-1 · title \"Inbox\" · silent · url showcase://inbox · data unread=2\n\
         Dismissed sync-done\n\
         Clicked order-1042 · action track (#0) · url showcase://orders/1042 · data order=1042, carrier=DHL\n\
         Replied chat-alex · action reply (#2) · reply \"On my way\" · url showcase://chat/alex · data thread=alex"
    );
    assert_eq!(h.text_of("badge-events-count"), "Events: 4");
    assert_eq!(
        h.text_of("notifications-delivered-readout"),
        "Delivered: (none)"
    );

    h.press("action-unregister-push");
    h.commit();
    assert_eq!(
        h.text_of("notifications-push-readout"),
        "Push: not registered"
    );
    h.press("action-delete-channel");
    assert!(h.notifications.channels().is_empty());
    h.press("preset-chat");
    h.press("action-cancel-all");
    assert!(h.notifications.active_notifications().is_empty());
    assert_eq!(h.text_of("notifications-status-readout"), "Status: OK");
}

#[test]
fn unbound_host_reports_error_cleanly() {
    let mut h = NotificationsHarness::new(false);
    h.press("preset-chat");
    assert_eq!(
        h.text_of("notifications-status-readout"),
        "Status: Notifications Direct-FFI host not bound"
    );
    assert_eq!(
        h.text_of("notifications-capabilities"),
        "Capabilities: unknown"
    );
}

#[test]
fn denied_backend_preserves_exact_permission_denied_status() {
    let mut h = NotificationsHarness::with_backend(Arc::new(DeniedNotifications));
    // The bind-time refresh fails at `list_pending` after reading the permission.
    assert_eq!(
        h.text_of("notifications-status-readout"),
        "Status: PermissionDenied"
    );

    h.press("preset-chat");
    assert_eq!(
        h.text_of("notifications-status-readout"),
        "Status: PermissionDenied"
    );
    assert_eq!(h.text_of("badge-last-op"), "Sent chat-alex");

    h.press("action-request-permission");
    h.commit();
    assert_eq!(
        h.text_of("notifications-status-readout"),
        "Status: PermissionDenied"
    );
    assert_eq!(
        h.text_of("notifications-push-readout"),
        "Push: not registered"
    );
}

#[test]
fn scheduled_reminder_moves_from_pending_to_delivered() {
    let mut h = NotificationsHarness::new(true);
    h.notifications
        .set_permission(NotificationPermission::Granted);
    h.press("preset-reminder");
    assert_eq!(h.text_of("badge-last-op"), "Scheduled reminder-standup");
    assert_eq!(
        h.text_of("notifications-pending-readout"),
        "Pending: reminder-standup"
    );
    assert_eq!(
        h.text_of("notifications-delivered-readout"),
        "Delivered: (none)"
    );

    assert!(
        h.notifications
            .simulate_fire_pending("reminder-standup")
            .expect("fire")
    );
    h.press("action-poll-events");
    assert_eq!(
        h.text_of("notifications-pending-readout"),
        "Pending: (none)"
    );
    assert_eq!(
        h.text_of("notifications-delivered-readout"),
        "Delivered: reminder-standup"
    );
}
