//! Copyable reactive [`VersionTimelineHandle`] and [`use_version_timeline`] hook.
//!
//! Separates stop-collection invalidation (`stops_rev`) from selection/mode invalidation
//! (`selection_rev`) so changing selection never re-runs the rail's `For` list or clones the
//! `Vec<RevisionStop>` and its owned strings.

use nativeview_reactive::{Signal, StoredValue};

use crate::components::version_timeline::state::{
    RevisionStop, VersionTimelineAction, VersionTimelineMode, VersionTimelineState,
};

/// Copyable reactive handle owning a [`VersionTimelineState`].
#[derive(Clone, Copy)]
pub struct VersionTimelineHandle {
    state: StoredValue<VersionTimelineState>,
    stops_rev: Signal<u64>,
    selection_rev: Signal<u64>,
}

/// Allocates a scope-owned [`VersionTimelineHandle`] initialized with `stops`.
pub fn use_version_timeline(stops: Vec<RevisionStop>) -> VersionTimelineHandle {
    VersionTimelineHandle {
        state: StoredValue::new(VersionTimelineState::new(stops)),
        stops_rev: Signal::new(0),
        selection_rev: Signal::new(0),
    }
}

impl VersionTimelineHandle {
    #[inline]
    fn bump_stops(&self) {
        self.stops_rev.set(self.stops_rev.peek().wrapping_add(1));
    }

    #[inline]
    fn bump_selection(&self) {
        self.selection_rev
            .set(self.selection_rev.peek().wrapping_add(1));
    }

    /// Subscribes to both stop-list and selection revisions and borrows [`VersionTimelineState`].
    pub fn with_state<R>(&self, f: impl FnOnce(&VersionTimelineState) -> R) -> R {
        let _ = self.stops_rev.get();
        let _ = self.selection_rev.get();
        self.state.with(f)
    }

    /// Subscribes ONLY to stop-collection revisions (`set_stops` / `with_state_mut`) without
    /// re-running on selection or mode changes.
    pub fn with_stops<R>(&self, f: impl FnOnce(&[RevisionStop]) -> R) -> R {
        let _ = self.stops_rev.get();
        self.state.with(|s| f(s.stops()))
    }

    /// Mutates the underlying [`VersionTimelineState`] and notifies all reactive subscribers.
    pub fn with_state_mut<R>(&self, f: impl FnOnce(&mut VersionTimelineState) -> R) -> R {
        let out = self.state.with_mut(f);
        self.bump_stops();
        self.bump_selection();
        out
    }

    /// Replaces the stops while keeping selection stable by ID.
    pub fn set_stops(&self, stops: Vec<RevisionStop>) {
        self.state.with_mut(|s| s.set_stops(stops));
        self.bump_stops();
        self.bump_selection();
    }

    /// Returns a cloned snapshot of all revision stops, subscribing ONLY to stop-collection edits
    /// (so selection changes never clone the `Vec` or its owned strings).
    pub fn stops(&self) -> Vec<RevisionStop> {
        self.with_stops(|s| s.to_vec())
    }

    /// Returns the active [`VersionTimelineMode`].
    pub fn mode(&self) -> VersionTimelineMode {
        let _ = self.selection_rev.get();
        self.state.with(VersionTimelineState::mode)
    }

    /// Returns the currently selected active stop index.
    pub fn selected_index(&self) -> Option<usize> {
        let _ = self.selection_rev.get();
        self.state.with(VersionTimelineState::selected_index)
    }

    /// Returns the comparison baseline stop index, if comparing.
    pub fn compare_index(&self) -> Option<usize> {
        let _ = self.selection_rev.get();
        self.state.with(VersionTimelineState::compare_index)
    }

    /// Returns the ordered `(earlier, later)` comparison pair, if comparing.
    pub fn ordered_compare_pair(&self) -> Option<(usize, usize)> {
        let _ = self.selection_rev.get();
        self.state.with(VersionTimelineState::ordered_compare_pair)
    }

    /// Resolves the stop covering `iso_date`.
    pub fn stop_at_date(&self, iso_date: &str) -> Option<usize> {
        let _ = self.stops_rev.get();
        self.state.with(|s| s.stop_at_date(iso_date))
    }

    /// Applies a [`VersionTimelineAction`], returning `true` when state changed (does NOT
    /// invalidate `stops_rev`).
    pub fn apply(&self, action: VersionTimelineAction) -> bool {
        let changed = self.state.with_mut(|s| s.apply(action));
        if changed {
            self.bump_selection();
        }
        changed
    }

    /// Sets the comparison baseline stop directly (does NOT invalidate `stops_rev`).
    pub fn select_compare(&self, index: usize) -> bool {
        let changed = self.state.with_mut(|s| s.select_compare(index));
        if changed {
            self.bump_selection();
        }
        changed
    }

    /// Handles a keyboard key event honoring `rtl` layout direction (does NOT invalidate
    /// `stops_rev`).
    pub fn handle_key(&self, key: &str, rtl: bool) -> Option<VersionTimelineAction> {
        let action = self.state.with_mut(|s| s.handle_key(key, rtl));
        if action.is_some() {
            self.bump_selection();
        }
        action
    }
}
