//! Deterministic in-memory [`NotificationsBackend`] for unit tests, headless runners, and SSR.

use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::contract::{
    MAX_NOTIFICATION_ACTIONS, MAX_NOTIFICATION_ATTACHMENTS, MAX_NOTIFICATION_PENDING_LIST,
    PendingNotificationEventQueue, PendingPushMessageQueue,
    sanitize_notification_channel_if_unchecked, sanitize_notification_request_if_unchecked,
    validate_notification_channel_id_if_unchecked, validate_notification_id,
    validate_notification_id_if_unchecked, validate_notification_reply,
    validate_push_register_config_if_unchecked,
};
use crate::spec::{
    ForegroundPresentation, LiveSurfaceKind, NotificationChannelSpec, NotificationEventKind,
    NotificationEventRecord, NotificationPermission, NotificationRequest, NotificationTriggerKind,
    NotificationsAsyncBackend, NotificationsBackend, NotificationsCapabilities,
    PendingNotificationInfo, PushMessageRecord, PushRegisterConfig, PushRegistration,
    PushTransportKind, emit_notifications_clicked, emit_notifications_dismissed,
    emit_notifications_push_received, emit_notifications_push_token_changed,
};

struct MemoryNotificationsState {
    capabilities: NotificationsCapabilities,
    permission: NotificationPermission,
    request_permission_result: Option<NotificationPermission>,
    active: Vec<NotificationRequest>,
    pending: Vec<NotificationRequest>,
    delivered_history: Vec<NotificationRequest>,
    channels: Vec<NotificationChannelSpec>,
    badge_count: Option<u32>,
    foreground_presentation: ForegroundPresentation,
    cancelled_ids: Vec<String>,
    cancel_all_count: usize,
    cancel_all_package_count: usize,
    push_registration: Option<PushRegistration>,
    next_push_registration: PushRegistration,
    events: PendingNotificationEventQueue,
    push_messages: PendingPushMessageQueue,
    event_sink: Option<NvDirectEventSink>,
}

/// Deterministic in-memory [`NotificationsBackend`] recording delivered/pending/cancelled
/// notifications, channels, badge count, foreground presentation, permission transitions, remote
/// push registrations, and simulated click/reply/dismiss/push events.
pub struct MemoryNotifications {
    state: Mutex<MemoryNotificationsState>,
}

impl Default for MemoryNotifications {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryNotifications {
    /// Creates an empty in-memory backend starting with [`NotificationPermission::NotDetermined`].
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryNotificationsState {
                capabilities: NotificationsCapabilities {
                    supports_scheduling: true,
                    supports_repeating_schedule: true,
                    supports_action_buttons: true,
                    supports_inline_reply: true,
                    supports_channels: true,
                    supports_attachments: true,
                    supports_app_badge: true,
                    supports_remote_push: true,
                    supports_silent_push: true,
                    supports_foreground_policy: true,
                    supports_sandboxed_portal: false,
                    max_actions: MAX_NOTIFICATION_ACTIONS as u8,
                    max_attachments: MAX_NOTIFICATION_ATTACHMENTS as u8,
                    push_transport: PushTransportKind::Custom,
                    live_surface: LiveSurfaceKind::WebNotification,
                    supports_live_promoted: true,
                    supports_live_progress: true,
                    supports_live_timer: true,
                    reserved0: 0,
                    reserved1: 0,
                },
                permission: NotificationPermission::NotDetermined,
                request_permission_result: Some(NotificationPermission::Granted),
                active: Vec::new(),
                pending: Vec::new(),
                delivered_history: Vec::new(),
                channels: Vec::new(),
                badge_count: None,
                foreground_presentation: ForegroundPresentation::all(),
                cancelled_ids: Vec::new(),
                cancel_all_count: 0,
                cancel_all_package_count: 0,
                push_registration: None,
                next_push_registration: PushRegistration {
                    transport: PushTransportKind::Custom,
                    token: "memory-push-token-1".to_owned(),
                    web_push_p256dh: None,
                    web_push_auth: None,
                    sandbox: true,
                },
                events: PendingNotificationEventQueue::default(),
                push_messages: PendingPushMessageQueue::default(),
                event_sink: None,
            }),
        }
    }

    /// Creates an in-memory backend pre-configured with `permission`.
    pub fn with_permission(permission: NotificationPermission) -> Self {
        let mem = Self::new();
        mem.set_permission(permission);
        mem
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryNotificationsState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Overrides the reported [`NotificationsCapabilities`].
    pub fn set_capabilities(&self, caps: NotificationsCapabilities) {
        self.lock().capabilities = caps;
    }

    /// Sets the current [`NotificationPermission`] returned by `check_permission`.
    pub fn set_permission(&self, permission: NotificationPermission) {
        self.lock().permission = permission;
    }

    /// Configures the [`NotificationPermission`] that `request_permission` transitions to.
    pub fn set_request_permission_result(&self, next: Option<NotificationPermission>) {
        self.lock().request_permission_result = next;
    }

    /// Configures the [`PushRegistration`] returned by `register_push`.
    pub fn set_next_push_registration(&self, registration: PushRegistration) {
        self.lock().next_push_registration = registration;
    }

    /// Binds or clears a Direct-FFI push event sink notified on click/reply/dismiss/push events.
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        self.lock().event_sink = sink;
    }

    /// Returns a snapshot of currently delivered (undismissed, uncancelled) notifications.
    pub fn active_notifications(&self) -> Vec<NotificationRequest> {
        self.lock().active.clone()
    }

    /// Returns a snapshot of currently scheduled pending notifications.
    pub fn pending_notifications(&self) -> Vec<NotificationRequest> {
        self.lock().pending.clone()
    }

    /// Returns a snapshot of registered custom channels.
    pub fn channels(&self) -> Vec<NotificationChannelSpec> {
        self.lock().channels.clone()
    }

    /// Returns the current application badge count.
    pub fn badge_count(&self) -> Option<u32> {
        self.lock().badge_count
    }

    /// Returns the current foreground presentation policy.
    pub fn foreground_presentation(&self) -> ForegroundPresentation {
        self.lock().foreground_presentation
    }

    /// Returns the full chronological history of delivered notifications.
    pub fn delivered_history(&self) -> Vec<NotificationRequest> {
        self.lock().delivered_history.clone()
    }

    /// Returns the list of IDs passed to `cancel_notification`.
    pub fn cancelled_ids(&self) -> Vec<String> {
        self.lock().cancelled_ids.clone()
    }

    /// Returns the number of times owner-scoped `cancel_all` has been invoked.
    pub fn cancel_all_count(&self) -> usize {
        self.lock().cancel_all_count
    }

    /// Returns the number of times package-wide `cancel_all_package` has been invoked.
    pub fn cancel_all_package_count(&self) -> usize {
        self.lock().cancel_all_package_count
    }

    /// Clears recorded delivery and cancellation history while leaving active/pending state untouched.
    pub fn clear_history(&self) {
        let mut st = self.lock();
        st.delivered_history.clear();
        st.cancelled_ids.clear();
        st.cancel_all_count = 0;
        st.cancel_all_package_count = 0;
    }

    /// Simulates a scheduled pending notification firing and moving to `active`.
    pub fn simulate_fire_pending(&self, id: &str) -> Result<bool, NvModStatus> {
        let valid = validate_notification_id(id)?;
        let mut st = self.lock();
        let Some(pos) = st.pending.iter().position(|n| n.id == valid) else {
            return Ok(false);
        };
        let req = if st.pending[pos].trigger.as_ref().is_some_and(|t| t.repeats) {
            st.pending[pos].clone()
        } else {
            st.pending.remove(pos)
        };
        if let Some(slot) = st.active.iter_mut().find(|n| n.id == req.id) {
            *slot = req.clone();
        } else {
            st.active.push(req.clone());
        }
        st.delivered_history.push(req);
        Ok(true)
    }

    /// Simulates a user clicking notification `id` (optionally activating `action_index`),
    /// carrying the delivered notification's `url`, `data`, action identifier, and the action's
    /// `foreground` flag (body clicks are always foreground).
    pub fn simulate_click(&self, id: &str, action_index: Option<u32>) -> Result<(), NvModStatus> {
        self.simulate_interaction(NotificationEventKind::Clicked, id, action_index, None)
    }

    /// Simulates a user submitting an inline text reply on notification `id` (`foreground` follows
    /// the text-input action, `false` by default).
    pub fn simulate_reply(
        &self,
        id: &str,
        action_index: u32,
        reply_text: &str,
    ) -> Result<(), NvModStatus> {
        let reply = validate_notification_reply(reply_text)?;
        self.simulate_interaction(
            NotificationEventKind::Replied,
            id,
            Some(action_index),
            Some(reply),
        )
    }

    /// Simulates a user dismissing notification `id`.
    pub fn simulate_dismiss(&self, id: &str) -> Result<(), NvModStatus> {
        self.simulate_interaction(NotificationEventKind::Dismissed, id, None, None)
    }

    /// Simulates the host delivering an arbitrary interaction `record` (e.g. a remote push tap
    /// with `is_remote = true`): validates and normalizes it into the `poll_events` queue exactly
    /// like OS hosts do, then emits the queued record (`clicked` for clicks/replies, `dismissed`
    /// otherwise) to the bound event sink.
    pub fn simulate_event(&self, record: NotificationEventRecord) -> Result<(), NvModStatus> {
        let emitted = {
            let mut guard = self.lock();
            let st = &mut *guard;
            let stored = st.events.push_record(record)?;
            st.event_sink.map(|sink| (stored.clone(), sink))
        };
        emit_event(emitted);
        Ok(())
    }

    /// Simulates `kind` on delivered notification `id`: the event is validated and normalized by
    /// the queue *before* `id` is removed from `active`, and the sink receives the queued record.
    fn simulate_interaction(
        &self,
        kind: NotificationEventKind,
        id: &str,
        action_index: Option<u32>,
        reply_text: Option<&str>,
    ) -> Result<(), NvModStatus> {
        let valid_id = validate_notification_id(id)?;
        let emitted = {
            let mut guard = self.lock();
            let st = &mut *guard;
            let pos = st.active.iter().position(|n| n.id == valid_id);
            // Dismissals carry only the id (matching OS hosts and the `dismissed` wire event).
            let matched = pos
                .filter(|_| kind != NotificationEventKind::Dismissed)
                .map(|p| &st.active[p]);
            let action = matched
                .zip(action_index)
                .and_then(|(req, idx)| req.actions.get(idx as usize));
            let stored = st.events.push_record(NotificationEventRecord {
                kind,
                id: valid_id.to_owned(),
                action_id: action.map(|a| a.id.clone()),
                action_index,
                reply_text: reply_text.map(str::to_owned),
                url: matched.and_then(|req| req.url.clone()),
                data: matched.map(|req| req.data.clone()).unwrap_or_default(),
                is_remote: false,
                // Untracked actions default to foreground, like OS hosts that cannot tell.
                foreground: action.is_none_or(|a| a.foreground),
            })?;
            let emitted = st.event_sink.map(|sink| (stored.clone(), sink));
            if let Some(p) = pos {
                st.active.remove(p);
            }
            emitted
        };
        emit_event(emitted);
        Ok(())
    }

    /// Simulates a remote push token rotation, updating the cached registration and emitting
    /// `push_token_changed`.
    pub fn simulate_push_token_rotation(&self, registration: PushRegistration) {
        let sink = {
            let mut st = self.lock();
            st.push_registration = Some(registration.clone());
            st.event_sink
        };
        if let Some(sink) = sink {
            let _ = emit_notifications_push_token_changed(sink, SurfaceToken::NULL, registration);
        }
    }

    /// Simulates an inbound remote push message (foreground or silent background).
    pub fn simulate_push_received(&self, msg: PushMessageRecord) -> Result<(), NvModStatus> {
        let emitted = {
            let mut guard = self.lock();
            let st = &mut *guard;
            let stored = st.push_messages.push_message(msg)?;
            st.event_sink.map(|sink| (stored.clone(), sink))
        };
        if let Some((msg, sink)) = emitted {
            let _ = emit_notifications_push_received(sink, SurfaceToken::NULL, msg);
        }
        Ok(())
    }
}

/// Emits a queued interaction record to its sink (`clicked` for clicks/replies, else `dismissed`).
fn emit_event(emitted: Option<(NotificationEventRecord, NvDirectEventSink)>) {
    let Some((record, sink)) = emitted else {
        return;
    };
    let _ = match record.kind {
        NotificationEventKind::Clicked | NotificationEventKind::Replied => {
            emit_notifications_clicked(sink, SurfaceToken::NULL, record)
        }
        NotificationEventKind::Dismissed => {
            emit_notifications_dismissed(sink, SurfaceToken::NULL, &record.id)
        }
    };
}

fn is_scheduled_trigger(req: &NotificationRequest) -> bool {
    req.trigger
        .as_ref()
        .is_some_and(|t| t.kind != NotificationTriggerKind::Immediate)
}

/// Absolute next fire time, known only for `UnixTimestampMs` triggers (`DelaySeconds` is a relative
/// offset and calendar triggers depend on the device time zone).
fn estimate_next_fire_ms(req: &NotificationRequest) -> Option<i64> {
    let trigger = req.trigger.as_ref()?;
    (trigger.kind == NotificationTriggerKind::UnixTimestampMs).then_some(trigger.value_i64)
}

impl NotificationsBackend for MemoryNotifications {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        Ok(self.lock().capabilities)
    }

    fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        Ok(self.lock().permission)
    }

    fn schedule_or_show(&self, request: NotificationRequest) -> Result<(), NvModStatus> {
        let clean = sanitize_notification_request_if_unchecked(request)?;
        let mut st = self.lock();
        if st.permission == NotificationPermission::Denied {
            return Err(NvModStatus::PermissionDenied);
        }
        if let Some(badge) = clean.badge {
            st.badge_count = (badge > 0).then_some(badge);
        }
        if is_scheduled_trigger(&clean) {
            st.active.retain(|n| n.id != clean.id);
            if let Some(slot) = st.pending.iter_mut().find(|n| n.id == clean.id) {
                *slot = clean;
            } else {
                if st.pending.len() >= MAX_NOTIFICATION_PENDING_LIST {
                    let _ = st.pending.remove(0);
                }
                st.pending.push(clean);
            }
        } else {
            st.pending.retain(|n| n.id != clean.id);
            if let Some(slot) = st.active.iter_mut().find(|n| n.id == clean.id) {
                // Enforce monotonic `rev` for live notifications: ignore stale updates.
                if let (Some(prev_live), Some(next_live)) = (slot.live.as_ref(), clean.live.as_ref())
                    && next_live.rev < prev_live.rev
                {
                    return Ok(());
                }
                *slot = clean.clone();
            } else {
                st.active.push(clean.clone());
            }
            st.delivered_history.push(clean);
        }
        Ok(())
    }

    fn cancel_notification(&self, id: &str) -> Result<(), NvModStatus> {
        let valid = validate_notification_id_if_unchecked(id)?;
        let mut st = self.lock();
        st.active.retain(|n| n.id != valid);
        st.pending.retain(|n| n.id != valid);
        st.cancelled_ids.push(valid.to_owned());
        Ok(())
    }

    fn cancel_all(&self) -> Result<(), NvModStatus> {
        let mut st = self.lock();
        st.active.clear();
        st.pending.clear();
        st.cancel_all_count += 1;
        Ok(())
    }

    fn cancel_all_package(&self) -> Result<(), NvModStatus> {
        let mut st = self.lock();
        st.active.clear();
        st.pending.clear();
        st.cancel_all_package_count += 1;
        Ok(())
    }

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        let st = self.lock();
        Ok(st
            .pending
            .iter()
            .map(|req| PendingNotificationInfo {
                id: req.id.clone(),
                title: req.title.clone(),
                channel_id: req.channel_id.clone(),
                next_fire_unix_ms: estimate_next_fire_ms(req),
                repeats: req.trigger.as_ref().is_some_and(|t| t.repeats),
            })
            .collect())
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        Ok(self.lock().active.iter().map(|n| n.id.clone()).collect())
    }

    fn upsert_channel(&self, channel: NotificationChannelSpec) -> Result<(), NvModStatus> {
        let clean = sanitize_notification_channel_if_unchecked(channel)?;
        let mut st = self.lock();
        if let Some(existing) = st.channels.iter_mut().find(|c| c.id == clean.id) {
            *existing = clean;
        } else {
            st.channels.push(clean);
        }
        Ok(())
    }

    fn delete_channel(&self, channel_id: &str) -> Result<(), NvModStatus> {
        let valid = validate_notification_channel_id_if_unchecked(channel_id)?;
        self.lock().channels.retain(|c| c.id != valid);
        Ok(())
    }

    fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus> {
        self.lock().badge_count = count.filter(|&c| c > 0);
        Ok(())
    }

    fn set_foreground_presentation(
        &self,
        policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        self.lock().foreground_presentation = policy;
        Ok(())
    }

    fn current_push_registration(&self) -> Result<Option<PushRegistration>, NvModStatus> {
        Ok(self.lock().push_registration.clone())
    }

    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        Ok(self.lock().events.drain_all())
    }

    fn poll_push_messages(&self) -> Result<Vec<PushMessageRecord>, NvModStatus> {
        Ok(self.lock().push_messages.drain_all())
    }
}

impl NotificationsAsyncBackend for MemoryNotifications {
    fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let next = {
            let mut st = self.lock();
            if let Some(target) = st.request_permission_result {
                st.permission = target;
            }
            st.permission
        };
        on_done(Ok(next));
        None
    }

    fn register_push(
        &self,
        config: PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Err(err) = validate_push_register_config_if_unchecked(&config) {
            on_done(Err(err));
            return None;
        }
        let (reg, sink) = {
            let mut st = self.lock();
            let reg = st.next_push_registration.clone();
            st.push_registration = Some(reg.clone());
            (reg, st.event_sink)
        };
        if let Some(sink) = sink {
            let _ = emit_notifications_push_token_changed(sink, SurfaceToken::NULL, reg.clone());
        }
        on_done(Ok(reg));
        None
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.lock().push_registration = None;
        on_done(Ok(()));
        None
    }
}
