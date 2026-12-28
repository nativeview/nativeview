//! Undo snapshot store and reactive [`PullToRefreshHandle`] for pull-to-refresh.

use nativeview_interop::traits::PointerKind;
use nativeview_reactive::{LocalSignal, StoredValue};

use super::{PullDecision, PullPhase, PullToRefreshConfig, PullToRefreshState, RefreshId};

/// Captured pre-refresh list items and vertical scroll offset for one-tap Undo restoration.
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshSnapshot<T> {
    /// Refresh generation this snapshot belongs to.
    pub refresh_id: RefreshId,
    /// Previous items before the refresh replaced or prepended the list.
    pub items: Vec<T>,
    /// Previous vertical scroll offset in logical pixels.
    pub scroll_offset_px: f32,
    /// Monotonic capture timestamp in milliseconds.
    pub captured_at_ms: u64,
}

/// Combined pull-to-refresh gesture state machine and coherent [`RefreshId`]-bound Undo store.
///
/// Retains the previously committed Undo snapshot across aborted or failed replacement pulls,
/// swapping it atomically only when a replacement refresh actually commits.
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshUndoStore<T> {
    state: PullToRefreshState,
    committed_snapshot: Option<RefreshSnapshot<T>>,
    pending_snapshot: Option<RefreshSnapshot<T>>,
}

impl<T> RefreshUndoStore<T> {
    /// Creates a new [`RefreshUndoStore`] with `config`.
    #[inline]
    pub const fn new(config: PullToRefreshConfig) -> Self {
        Self {
            state: PullToRefreshState::new(config),
            committed_snapshot: None,
            pending_snapshot: None,
        }
    }

    /// Borrows the underlying zero-alloc [`PullToRefreshState`].
    #[inline]
    pub const fn state(&self) -> &PullToRefreshState {
        &self.state
    }

    /// Starts a new pull gesture without discarding any previously committed Undo snapshot.
    #[inline]
    pub fn on_pull_start(
        &mut self,
        at_scroll_top: bool,
        pointer_kind: PointerKind,
        event_pointer_type: Option<u8>,
    ) -> bool {
        self.state
            .on_pull_start(at_scroll_top, pointer_kind, event_pointer_type)
    }

    /// Feeds pull displacement during active tracking.
    #[inline]
    pub fn on_pull_delta(&mut self, raw_pull_px: f32) -> PullDecision {
        self.state.on_pull_delta(raw_pull_px)
    }

    /// Completes the pull gesture.
    #[inline]
    pub fn on_pull_end(&mut self) -> PullDecision {
        self.state.on_pull_end()
    }

    /// Cancels an active pull gesture while preserving any prior committed Undo snapshot.
    #[inline]
    pub fn cancel(&mut self) -> bool {
        self.state.cancel()
    }

    /// Stages a pre-refresh snapshot for the active `refresh_id` (committed on `finish_refresh`).
    pub fn capture_snapshot(
        &mut self,
        refresh_id: RefreshId,
        items: Vec<T>,
        scroll_offset_px: f32,
        captured_at_ms: u64,
    ) -> bool {
        if self.state.active_refresh() != Some(refresh_id) {
            return false;
        }
        self.pending_snapshot = Some(RefreshSnapshot {
            refresh_id,
            items,
            scroll_offset_px: if scroll_offset_px.is_finite() && scroll_offset_px >= 0.0 {
                scroll_offset_px
            } else {
                0.0
            },
            captured_at_ms,
        });
        true
    }

    /// Commits `refresh_id` and promotes its staged snapshot into Undo availability.
    pub fn finish_refresh(&mut self, refresh_id: RefreshId, now_ms: u64) -> bool {
        let staged_matches = self
            .pending_snapshot
            .as_ref()
            .is_some_and(|s| s.refresh_id == refresh_id);
        let ok = self
            .state
            .finish_refresh(refresh_id, now_ms, staged_matches);
        if ok {
            self.committed_snapshot = if staged_matches {
                self.pending_snapshot.take()
            } else {
                self.pending_snapshot = None;
                None
            };
        }
        ok
    }

    /// Marks `refresh_id` as failed, dropping only its pending snapshot and preserving any prior
    /// committed Undo snapshot.
    pub fn fail_refresh(&mut self, refresh_id: RefreshId) -> bool {
        let has_prior = self.committed_snapshot.is_some();
        if self.state.fail_refresh(refresh_id, has_prior) {
            self.pending_snapshot = None;
            return true;
        }
        false
    }

    /// Advances the undo expiration clock, dropping an expired snapshot automatically.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        if self.state.tick(now_ms) {
            self.committed_snapshot = None;
            return true;
        }
        false
    }

    /// Undoes the refresh, returning the previous items and scroll offset if still available.
    pub fn undo(&mut self) -> Option<RefreshSnapshot<T>> {
        if self.state.consume_undo() {
            self.committed_snapshot.take()
        } else {
            None
        }
    }
}

/// Copyable reactive handle owning a [`RefreshUndoStore<T>`].
pub struct PullToRefreshHandle<T: 'static> {
    store: StoredValue<RefreshUndoStore<T>>,
    phase: LocalSignal<PullPhase>,
    pull_px: LocalSignal<f32>,
    progress: LocalSignal<f32>,
}

impl<T: 'static> Clone for PullToRefreshHandle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for PullToRefreshHandle<T> {}

/// Allocates a scope-owned [`PullToRefreshHandle<T>`].
pub fn use_pull_to_refresh<T: 'static>(config: PullToRefreshConfig) -> PullToRefreshHandle<T> {
    PullToRefreshHandle {
        store: StoredValue::new(RefreshUndoStore::new(config)),
        phase: LocalSignal::new(PullPhase::Idle),
        pull_px: LocalSignal::new(0.0),
        progress: LocalSignal::new(0.0),
    }
}

impl<T: 'static> PullToRefreshHandle<T> {
    fn sync_signals(self) {
        let (phase, pull_px, progress) = self.store.with(|s| {
            let st = s.state();
            (st.phase(), st.pull_px(), st.progress())
        });
        if self.phase.peek() != phase {
            self.phase.set(phase);
        }
        if (self.pull_px.peek() - pull_px).abs() > 1e-4 {
            self.pull_px.set(pull_px);
        }
        if (self.progress.peek() - progress).abs() > 1e-4 {
            self.progress.set(progress);
        }
    }

    /// Tracks and returns the current [`PullPhase`].
    #[inline]
    pub fn phase(self) -> PullPhase {
        self.phase.get()
    }

    /// Tracks and returns the damped pull distance (`px`).
    #[inline]
    pub fn pull_px(self) -> f32 {
        self.pull_px.get()
    }

    /// Tracks and returns normalized progress (`0.0..=1.0+`).
    #[inline]
    pub fn progress(self) -> f32 {
        self.progress.get()
    }

    /// Tracks whether Undo is currently available.
    #[inline]
    pub fn can_undo(self) -> bool {
        self.phase.get() == PullPhase::UndoAvailable
    }

    /// Starts a pull gesture with pointer-kind gating.
    pub fn on_pull_start(
        self,
        at_scroll_top: bool,
        pointer_kind: PointerKind,
        event_pointer_type: Option<u8>,
    ) -> bool {
        let ok = self
            .store
            .with_mut(|s| s.on_pull_start(at_scroll_top, pointer_kind, event_pointer_type));
        self.sync_signals();
        ok
    }

    /// Updates the active pull distance.
    pub fn on_pull_delta(self, raw_pull_px: f32) -> PullDecision {
        let decision = self.store.with_mut(|s| s.on_pull_delta(raw_pull_px));
        self.sync_signals();
        decision
    }

    /// Ends the pull gesture.
    pub fn on_pull_end(self) -> PullDecision {
        let decision = self.store.with_mut(RefreshUndoStore::on_pull_end);
        self.sync_signals();
        decision
    }

    /// Cancels an active pull gesture and notifies reactive subscribers.
    pub fn cancel(self) -> bool {
        let cancelled = self.store.with_mut(RefreshUndoStore::cancel);
        if cancelled {
            self.sync_signals();
        }
        cancelled
    }

    /// Captures a pre-refresh Undo snapshot bound to `refresh_id`.
    pub fn capture_snapshot(
        self,
        refresh_id: RefreshId,
        items: Vec<T>,
        scroll_offset_px: f32,
        captured_at_ms: u64,
    ) -> bool {
        self.store
            .with_mut(|s| s.capture_snapshot(refresh_id, items, scroll_offset_px, captured_at_ms))
    }

    /// Finishes the active refresh if `refresh_id` matches and promotes its Undo snapshot.
    pub fn finish_refresh(self, refresh_id: RefreshId, now_ms: u64) -> bool {
        let ok = self
            .store
            .with_mut(|s| s.finish_refresh(refresh_id, now_ms));
        if ok {
            self.sync_signals();
        }
        ok
    }

    /// Marks the active refresh as failed if `refresh_id` matches.
    pub fn fail_refresh(self, refresh_id: RefreshId) -> bool {
        let ok = self.store.with_mut(|s| s.fail_refresh(refresh_id));
        if ok {
            self.sync_signals();
        }
        ok
    }

    /// Expires the Undo banner if its window elapsed.
    pub fn tick(self, now_ms: u64) -> bool {
        let expired = self.store.with_mut(|s| s.tick(now_ms));
        if expired {
            self.sync_signals();
        }
        expired
    }

    /// Consumes and returns the Undo snapshot, restoring previous items + scroll offset.
    pub fn undo(self) -> Option<RefreshSnapshot<T>> {
        let snap = self.store.with_mut(RefreshUndoStore::undo);
        self.sync_signals();
        snap
    }
}
