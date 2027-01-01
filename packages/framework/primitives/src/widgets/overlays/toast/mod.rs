//! Unstyled headless Toast primitive (`toast::{Provider, Viewport, Root, Title, Description,
//! Action, Close, ToastQueue, ToastController, ToastRecord, ToastPriority,
//! DEFAULT_TOAST_DURATION_MS, use_toast_controller}`).
//!
//! Provides a bounded, deterministic toast queue with keyed string IDs + in-place updates,
//! `duration_ms` auto-dismiss timers gated by viewport hover/focus pause (`tick(dt_ms)`),
//! top-layer `OverlayLayer::Toast` mounting (hoisted above `OverlayLayer::Modal`), and WAI-ARIA
//! live regions.

mod components;
pub mod island;
pub mod managed;
pub mod options;
mod queue;
pub mod swipe;
pub mod undo;

pub use components::{
    Action, Close, Description, HOLD_REACH_PX, Provider, Root, Title, Viewport,
    use_toast_controller,
};
pub use island::{
    CUTOUT_AVOIDANCE_MARGIN_PT, IslandToastAnchor, IslandToastFrame, IslandToastGeometry,
    IslandToastPhase, IslandToastPhysics, IslandToastRect, SWIPE_DISMISS_DISTANCE_PT,
    SWIPE_DISMISS_VELOCITY_PT_S, SWIPE_REVERSAL_VELOCITY_PT_S, VIEWPORT_SIDE_MARGIN_PT,
    resolve_island_geometry, should_dismiss_island_swipe,
};
pub use managed::{ManagedToastController, provide_managed_toast, use_managed_toast};
pub use options::{
    ManagedToastQueue, ToastAction, ToastItem, ToastLive, ToastMeta, ToastOptions,
    ToastPresentation, ToastSurface, ToastVariant,
};
pub use queue::{
    DEFAULT_TOAST_DURATION_MS, RESUME_MIN_MS, ToastPriority, ToastQueue, ToastRecord,
};
pub use swipe::{
    CORNER_SWIPE_DISMISS_PX, CORNER_SWIPE_REVERSAL_VELOCITY_PX_S,
    CORNER_SWIPE_RUBBER_BAND_DIM_PX, CORNER_SWIPE_VELOCITY_PX_S, CornerToastSwipePhysics,
    corner_toast_rubber_band_offset, should_dismiss_corner_swipe,
};
pub use undo::{
    DEFAULT_UNDO_TOAST_DURATION_MS, UndoToastBridge, UndoToastConfig, UndoToastHandle,
    UndoToastState,
};

use nativeview_reactive::{Signal, StoredValue};

/// Reactive headless toast queue controller supporting push, keyed upsert, in-place updates,
/// dismiss, clear, pause-on-hover, and deterministic zero-notify `tick(dt_ms)` auto-dismiss
/// (non-expiring ticks never bump reactive subscribers or clone records).
pub struct ToastController<M: 'static = ()> {
    queue: StoredValue<ToastQueue<M>>,
    version: Signal<u64>,
}

impl<M: 'static> Clone for ToastController<M> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<M: 'static> Copy for ToastController<M> {}
impl<M: 'static> PartialEq for ToastController<M> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}
impl<M: 'static> Eq for ToastController<M> {}

impl<M: 'static> ToastController<M> {
    /// Creates a new [`ToastController`] keeping at most `max_visible` active toasts.
    #[must_use]
    pub fn new(max_visible: usize) -> Self {
        Self {
            queue: StoredValue::new(ToastQueue::new(max_visible)),
            version: Signal::new(0),
        }
    }
    #[inline]
    fn bump(&self) {
        if let Ok(cur) = self.version.try_peek() {
            let _ = self.version.try_set(cur.wrapping_add(1));
        }
    }
    #[inline]
    fn track(&self) {
        let _ = self.version.get();
    }

    /// Enqueues a toast with explicit `duration_ms` and metadata `meta`, returning its ID.
    pub fn push_with_meta(
        &self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> u64 {
        if !self.is_alive() {
            return 0;
        }
        let id = self
            .queue
            .with_mut(|q| q.push_record(title, description, priority, duration_ms, meta));
        self.bump();
        id
    }

    /// Upserts a toast with optional string `key` and returns `(id, revision, removed_records)`.
    pub fn push_keyed_with_meta_removed(
        &self,
        key: Option<String>,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> (u64, u64, Vec<ToastRecord<M>>) {
        if !self.is_alive() {
            return (0, 0, Vec::new());
        }
        let out = self.queue.with_mut(|q| {
            q.push_keyed_record_with_removed(key, title, description, priority, duration_ms, meta)
        });
        self.bump();
        out
    }

    /// Upserts a toast with optional string `key`: updates in-place if an active toast shares
    /// `key`, otherwise pushes a new record. Returns the toast's numeric ID.
    pub fn push_keyed_with_meta(
        &self,
        key: Option<String>,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> u64 {
        self.push_keyed_with_meta_removed(key, title, description, priority, duration_ms, meta)
            .0
    }

    /// Updates an active toast by numeric `id` (optionally guarded by `expected_rev`), returning
    /// `Some((new_revision, previous_record))` if matched.
    #[allow(clippy::too_many_arguments)]
    pub fn update_with_meta_checked(
        &self,
        id: u64,
        expected_rev: Option<u64>,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> Option<(u64, ToastRecord<M>)> {
        if !self.is_alive() {
            return None;
        }
        let out = self.queue.with_mut(|q| {
            q.update_record_checked(
                id,
                expected_rev,
                title,
                description,
                priority,
                duration_ms,
                meta,
            )
        });
        if out.is_some() {
            self.bump();
        }
        out
    }

    /// Updates an active toast by numeric `id` in-place; returns `true` if found.
    pub fn update_with_meta(
        &self,
        id: u64,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> bool {
        self.update_with_meta_checked(id, None, title, description, priority, duration_ms, meta)
            .is_some()
    }

    /// Updates an active toast matching string `key` in-place, returning
    /// `Some((id, new_revision, previous_record))` if found.
    pub fn update_by_key_with_meta_checked(
        &self,
        key: &str,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> Option<(u64, u64, ToastRecord<M>)> {
        if !self.is_alive() {
            return None;
        }
        let out = self.queue.with_mut(|q| {
            q.update_by_key_checked(key, title, description, priority, duration_ms, meta)
        });
        if out.is_some() {
            self.bump();
        }
        out
    }

    /// Updates an active toast matching string `key` in-place; returns its ID if found.
    pub fn update_by_key_with_meta(
        &self,
        key: &str,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> Option<u64> {
        self.update_by_key_with_meta_checked(key, title, description, priority, duration_ms, meta)
            .map(|(id, _, _)| id)
    }

    /// Dismisses the toast matching `id` (and optional `expected_rev`), returning its record.
    pub fn dismiss_record(&self, id: u64, expected_rev: Option<u64>) -> Option<ToastRecord<M>> {
        if !self.is_alive() {
            return None;
        }
        let out = self.queue.with_mut(|q| q.dismiss_record(id, expected_rev));
        if out.is_some() {
            self.bump();
        }
        out
    }
    /// Dismisses the toast with `id`; returns `true` if found.
    pub fn dismiss(&self, id: u64) -> bool {
        self.dismiss_record(id, None).is_some()
    }
    /// Dismisses the toast matching string `key`, returning its record.
    pub fn dismiss_by_key_record(&self, key: &str) -> Option<ToastRecord<M>> {
        if !self.is_alive() {
            return None;
        }
        let out = self.queue.with_mut(|q| q.dismiss_by_key_record(key));
        if out.is_some() {
            self.bump();
        }
        out
    }
    /// Dismisses the toast matching string `key`; returns `true` if found.
    pub fn dismiss_by_key(&self, key: &str) -> bool {
        self.dismiss_by_key_record(key).is_some()
    }
    /// Returns the numeric ID of an active toast matching string `key`, if any.
    pub fn find_id_by_key(&self, key: &str) -> Option<u64> {
        if !self.is_alive() {
            return None;
        }
        self.track();
        self.queue.with(|q| q.find_by_key(key).map(|t| t.id))
    }
    /// Clears all queued toasts and returns the removed records.
    pub fn clear_records(&self) -> Vec<ToastRecord<M>> {
        if !self.is_alive() {
            return Vec::new();
        }
        let out = self.queue.with_mut(ToastQueue::clear_records);
        if !out.is_empty() {
            self.bump();
        }
        out
    }
    /// Clears all queued toasts.
    pub fn clear(&self) {
        if !self.is_alive() {
            return;
        }
        let had = self.queue.with(|q| !q.is_empty());
        self.queue.with_mut(ToastQueue::clear);
        if had {
            self.bump();
        }
    }
    /// Advances auto-dismiss timers by `dt_ms` (no-op while paused) and returns expired records.
    /// Does NOT notify reactive subscribers when nothing expires (0 allocs, 0 re-renders).
    pub fn tick_records(&self, dt_ms: u64) -> Vec<ToastRecord<M>> {
        if !self.is_alive() {
            return Vec::new();
        }
        let expired = self.queue.with_mut(|q| q.tick_records(dt_ms));
        if !expired.is_empty() {
            self.bump();
        }
        expired
    }
    /// Advances auto-dismiss timers by `dt_ms` (no-op while paused) and returns expired IDs.
    pub fn tick(&self, dt_ms: u64) -> Vec<u64> {
        if !self.is_alive() {
            return Vec::new();
        }
        let expired = self.queue.with_mut(|q| q.tick(dt_ms));
        if !expired.is_empty() {
            self.bump();
        }
        expired
    }
    /// Returns `true` when at least one active toast has a finite `duration_ms` (zero allocations).
    #[inline]
    pub fn has_timed_items(&self) -> bool {
        self.is_alive() && {
            self.track();
            self.queue.with(ToastQueue::has_timed_items)
        }
    }
    /// Snapshot of currently active toasts (subscribing reactively to queue changes).
    #[must_use]
    pub fn items(&self) -> Vec<ToastRecord<M>>
    where
        M: Clone,
    {
        if !self.is_alive() {
            return Vec::new();
        }
        self.track();
        self.queue.with(|q| q.items().to_vec())
    }
    /// Returns the number of currently active toasts (subscribing reactively).
    #[inline]
    pub fn len(&self) -> usize {
        if !self.is_alive() {
            return 0;
        }
        self.track();
        self.queue.with(ToastQueue::len)
    }
    /// Returns `true` when no toasts are currently active (subscribing reactively).
    #[inline]
    pub fn is_empty(&self) -> bool {
        !self.is_alive() || {
            self.track();
            self.queue.with(ToastQueue::is_empty)
        }
    }
    /// Whether auto-dismiss timers are currently paused (e.g. pointer hovering viewport).
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.is_alive() && {
            self.track();
            self.queue.with(ToastQueue::is_paused)
        }
    }
    /// Returns `true` while the controller's reactive storage is still mounted in the active runtime.
    #[inline]
    pub fn is_alive(&self) -> bool {
        self.version.try_peek().is_ok()
    }
    /// Fallibly probes the controller's reactive storage status (`Ok(())`, `Disposed`,
    /// `WrongRuntime`, or `NoCurrentRuntime`) without panicking.
    #[inline]
    pub fn storage_status(&self) -> Result<(), nativeview_reactive::ReactiveError> {
        self.version.try_peek().map(|_| ())
    }
    /// Updates pause state without bumping subscribers if unchanged.
    #[inline]
    pub fn set_paused(&self, paused: bool) {
        if !self.is_alive() {
            return;
        }
        let already = self.queue.with(ToastQueue::is_paused);
        if already != paused {
            self.queue.with_mut(|q| q.set_paused(paused));
            self.bump();
        }
    }
}

impl ToastController<()> {
    /// Pushes a headless toast with explicit `duration_ms` (`None` = sticky) and returns its ID.
    pub fn push(
        &self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
    ) -> u64 {
        self.push_with_meta(title, description, priority, duration_ms, ())
    }

    /// Pushes a headless toast with [`DEFAULT_TOAST_DURATION_MS`] auto-dismiss and returns its ID.
    pub fn push_default(
        &self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
    ) -> u64 {
        self.push(
            title,
            description,
            priority,
            Some(DEFAULT_TOAST_DURATION_MS),
        )
    }
}

#[cfg(test)]
mod hold_tests;
#[cfg(test)]
mod tests;
