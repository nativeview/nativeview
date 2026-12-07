//! Deterministic in-memory [`NotificationsBackend`] for unit tests, headless runners, and SSR.

use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::contract::{
    sanitize_notification_request_if_unchecked, validate_notification_id,
    validate_notification_id_if_unchecked, PendingNotificationEventQueue,
};
use crate::spec::{
    emit_notifications_clicked, emit_notifications_dismissed, NotificationEventKind,
    NotificationEventRecord, NotificationPermission, NotificationRequest, NotificationsAsyncBackend,
    NotificationsBackend,
};

struct MemoryNotificationsState {
    permission: NotificationPermission,
    request_permission_result: Option<NotificationPermission>,
    active: Vec<NotificationRequest>,
    delivered_history: Vec<NotificationRequest>,
    cancelled_ids: Vec<String>,
    cancel_all_count: usize,
    events: PendingNotificationEventQueue,
    event_sink: Option<NvDirectEventSink>,
}

/// Deterministic in-memory [`NotificationsBackend`] recording delivered/cancelled notifications,
/// permission transitions, and simulated click/dismiss events.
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
                permission: NotificationPermission::NotDetermined,
                request_permission_result: Some(NotificationPermission::Granted),
                active: Vec::new(),
                delivered_history: Vec::new(),
                cancelled_ids: Vec::new(),
                cancel_all_count: 0,
                events: PendingNotificationEventQueue::default(),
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

    /// Sets the current [`NotificationPermission`] returned by `check_permission`.
    pub fn set_permission(&self, permission: NotificationPermission) {
        self.lock().permission = permission;
    }

    /// Configures the [`NotificationPermission`] that `request_permission` transitions to when called.
    /// Passing `None` causes `request_permission` to keep the current permission state.
    pub fn set_request_permission_result(&self, next: Option<NotificationPermission>) {
        self.lock().request_permission_result = next;
    }

    /// Binds or clears a Direct-FFI push event sink notified whenever simulated clicks/dismissals occur.
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        self.lock().event_sink = sink;
    }

    /// Returns a snapshot of currently active (undismissed, uncancelled) notifications.
    pub fn active_notifications(&self) -> Vec<NotificationRequest> {
        self.lock().active.clone()
    }

    /// Returns the full chronological history of delivered notifications.
    pub fn delivered_history(&self) -> Vec<NotificationRequest> {
        self.lock().delivered_history.clone()
    }

    /// Returns the list of IDs passed to `cancel`.
    pub fn cancelled_ids(&self) -> Vec<String> {
        self.lock().cancelled_ids.clone()
    }

    /// Returns the number of times `cancel_all` has been invoked.
    pub fn cancel_all_count(&self) -> usize {
        self.lock().cancel_all_count
    }

    /// Clears recorded delivery and cancellation history while leaving active notifications and
    /// queued events untouched (prevents unbounded growth in long-running loops and benchmarks).
    pub fn clear_history(&self) {
        let mut st = self.lock();
        st.delivered_history.clear();
        st.cancelled_ids.clear();
        st.cancel_all_count = 0;
    }

    /// Simulates a user clicking notification `id` (optionally clicking action button `action_index`).
    ///
    /// Removes `id` from `active`, appends the event to the poll queue, and emits a Direct-FFI
    /// `clicked` push event if an event sink is bound.
    pub fn simulate_click(
        &self,
        id: &str,
        action_index: Option<u32>,
    ) -> Result<(), NvModStatus> {
        let valid_id = validate_notification_id(id)?;
        let sink = {
            let mut st = self.lock();
            st.active.retain(|n| n.id != valid_id);
            st.events
                .push_event(NotificationEventKind::Clicked, valid_id, action_index)?;
            st.event_sink
        };
        if let Some(sink) = sink {
            let _ = emit_notifications_clicked(sink, SurfaceToken::NULL, valid_id, action_index);
        }
        Ok(())
    }

    /// Simulates a user dismissing notification `id`.
    ///
    /// Removes `id` from `active`, appends the event to the poll queue, and emits a Direct-FFI
    /// `dismissed` push event if an event sink is bound.
    pub fn simulate_dismiss(&self, id: &str) -> Result<(), NvModStatus> {
        let valid_id = validate_notification_id(id)?;
        let sink = {
            let mut st = self.lock();
            st.active.retain(|n| n.id != valid_id);
            st.events
                .push_event(NotificationEventKind::Dismissed, valid_id, None)?;
            st.event_sink
        };
        if let Some(sink) = sink {
            let _ = emit_notifications_dismissed(sink, SurfaceToken::NULL, valid_id);
        }
        Ok(())
    }
}

impl NotificationsBackend for MemoryNotifications {
    fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        Ok(self.lock().permission)
    }

    fn schedule_or_show(&self, request: NotificationRequest) -> Result<(), NvModStatus> {
        let clean = sanitize_notification_request_if_unchecked(request)?;
        let mut st = self.lock();
        if st.permission == NotificationPermission::Denied {
            return Err(NvModStatus::PermissionDenied);
        }
        if let Some(slot) = st.active.iter_mut().find(|n| n.id == clean.id) {
            *slot = clean.clone();
        } else {
            st.active.push(clean.clone());
        }
        st.delivered_history.push(clean);
        Ok(())
    }

    fn cancel_notification(&self, id: &str) -> Result<(), NvModStatus> {
        let valid = validate_notification_id_if_unchecked(id)?;
        let mut st = self.lock();
        st.active.retain(|n| n.id != valid);
        st.cancelled_ids.push(valid.to_owned());
        Ok(())
    }

    fn cancel_all(&self) -> Result<(), NvModStatus> {
        let mut st = self.lock();
        st.active.clear();
        st.cancel_all_count += 1;
        Ok(())
    }

    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        Ok(self.lock().events.drain_all())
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
}
