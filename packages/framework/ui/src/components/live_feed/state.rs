//! Headless [`FeedNavigationState`] and copyable reactive [`FeedNavigationHandle`] /
//! [`use_feed_navigation`].

use std::collections::BTreeSet;

use nativeview_reactive::{Signal, StoredValue};

/// Outcome returned by [`FeedNavigationState::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedNavAction {
    /// Key was ignored or could not advance.
    None,
    /// Active roving index moved to `usize`.
    Moved(usize),
    /// Selection state toggled for `index`.
    ToggledSelect {
        /// Item index whose selection changed.
        index: usize,
        /// New selection state (`true` = selected).
        selected: bool,
    },
}

/// Headless state machine for live-updating feeds supporting roving `J`/`K` navigation,
/// multi-select batch operations, and live-stream pause/buffer flushing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedNavigationState {
    len: usize,
    active_index: Option<usize>,
    selected: BTreeSet<usize>,
    paused: bool,
    buffered_count: usize,
}

impl FeedNavigationState {
    /// Creates a new [`FeedNavigationState`] for a feed of `len` items.
    pub fn new(len: usize) -> Self {
        Self {
            len,
            active_index: None,
            selected: BTreeSet::new(),
            paused: false,
            buffered_count: 0,
        }
    }

    /// Returns the total item count tracked by this feed.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when the feed contains zero items.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Updates the total item count, clamping `active_index` and dropping out-of-bounds selections.
    pub fn set_len(&mut self, len: usize) {
        self.len = len;
        if len == 0 {
            self.active_index = None;
            self.selected.clear();
        } else {
            if let Some(idx) = self.active_index {
                self.active_index = Some(idx.min(len - 1));
            }
            self.selected.retain(|&i| i < len);
        }
    }

    /// Returns the roving active item index, if any.
    #[inline]
    pub const fn active_index(&self) -> Option<usize> {
        self.active_index
    }

    /// Sets the active item index directly when in range.
    pub fn set_active_index(&mut self, index: Option<usize>) {
        self.active_index = index.filter(|&i| i < self.len);
    }

    /// Advances the active index forward (`J` / `ArrowDown`), clamping at `len - 1`.
    #[expect(
        clippy::should_implement_trait,
        reason = "roving focus cursor paired with prev/first/last; not an Iterator"
    )]
    pub fn next(&mut self) -> Option<usize> {
        if self.len == 0 {
            self.active_index = None;
            return None;
        }
        let next = match self.active_index {
            None => 0,
            Some(i) => (i + 1).min(self.len - 1),
        };
        self.active_index = Some(next);
        Some(next)
    }

    /// Moves the active index backward (`K` / `ArrowUp`), clamping at `0`.
    pub fn prev(&mut self) -> Option<usize> {
        if self.len == 0 {
            self.active_index = None;
            return None;
        }
        let prev = match self.active_index {
            None => self.len - 1,
            Some(i) => i.saturating_sub(1),
        };
        self.active_index = Some(prev);
        Some(prev)
    }

    /// Moves the active index to the first item (`0`).
    pub fn first(&mut self) -> Option<usize> {
        if self.len == 0 {
            self.active_index = None;
            return None;
        }
        self.active_index = Some(0);
        Some(0)
    }

    /// Moves the active index to the last item (`len - 1`).
    pub fn last(&mut self) -> Option<usize> {
        if self.len == 0 {
            self.active_index = None;
            return None;
        }
        let idx = self.len - 1;
        self.active_index = Some(idx);
        Some(idx)
    }

    /// Returns `true` if `index` is in the multi-select set.
    #[inline]
    pub fn is_selected(&self, index: usize) -> bool {
        self.selected.contains(&index)
    }

    /// Returns the ordered set of selected item indices.
    #[inline]
    pub fn selected_indices(&self) -> &BTreeSet<usize> {
        &self.selected
    }

    /// Returns the number of selected items.
    #[inline]
    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }

    /// Toggles selection of `index`, returning its new selected state (`false` if out of bounds).
    pub fn toggle_select(&mut self, index: usize) -> bool {
        if index >= self.len {
            return false;
        }
        if self.selected.contains(&index) {
            self.selected.remove(&index);
            false
        } else {
            self.selected.insert(index);
            true
        }
    }

    /// Toggles selection of the currently active index, if one is active.
    pub fn toggle_active_select(&mut self) -> Option<bool> {
        let idx = self.active_index?;
        Some(self.toggle_select(idx))
    }

    /// Selects every item in `0..len`.
    pub fn select_all(&mut self) {
        self.selected = (0..self.len).collect();
    }

    /// Clears all selected indices.
    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    /// Returns whether live stream updates are currently paused.
    #[inline]
    pub const fn paused(&self) -> bool {
        self.paused
    }

    /// Sets the live stream paused flag.
    #[inline]
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Pauses live stream auto-application (for example when the user scrolls away from top).
    #[inline]
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Resumes live stream updates without discarding buffered items.
    #[inline]
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Returns the number of buffered incoming items waiting to be flushed.
    #[inline]
    pub const fn buffered_count(&self) -> usize {
        self.buffered_count
    }

    /// Adds `count` items to the pending buffer (saturating on overflow).
    pub fn push_buffered(&mut self, count: usize) {
        self.buffered_count = self.buffered_count.saturating_add(count);
    }

    /// Records `count` newly arrived items: buffers them when `paused` (returning `true`), or
    /// applies them immediately to `len` when live (returning `false`).
    pub fn record_incoming(&mut self, count: usize) -> bool {
        if self.paused {
            self.push_buffered(count);
            true
        } else {
            self.len = self.len.saturating_add(count);
            false
        }
    }

    /// Flushes all buffered items into the live feed (`len += buffered_count`), resets
    /// `buffered_count` to `0`, clears `paused`, and returns the number of flushed items.
    pub fn flush_buffered(&mut self) -> usize {
        let flushed = self.buffered_count;
        self.buffered_count = 0;
        self.paused = false;
        self.len = self.len.saturating_add(flushed);
        flushed
    }

    /// Dispatches standard feed keyboard shortcuts (`j`/`J`/`ArrowDown`, `k`/`K`/`ArrowUp`,
    /// `x`/`X` toggle active select, `Home`, `End`).
    pub fn handle_key(&mut self, key: &str) -> FeedNavAction {
        match key {
            "j" | "J" | "ArrowDown" => self.next().map_or(FeedNavAction::None, FeedNavAction::Moved),
            "k" | "K" | "ArrowUp" => self.prev().map_or(FeedNavAction::None, FeedNavAction::Moved),
            "Home" => self.first().map_or(FeedNavAction::None, FeedNavAction::Moved),
            "End" => self.last().map_or(FeedNavAction::None, FeedNavAction::Moved),
            "x" | "X" => {
                if let Some(index) = self.active_index {
                    let selected = self.toggle_select(index);
                    FeedNavAction::ToggledSelect { index, selected }
                } else {
                    FeedNavAction::None
                }
            }
            _ => FeedNavAction::None,
        }
    }
}

/// Copyable reactive handle owning a [`FeedNavigationState`].
#[derive(Clone, Copy)]
pub struct FeedNavigationHandle {
    state: StoredValue<FeedNavigationState>,
    rev: Signal<u64>,
}

/// Allocates a scope-owned [`FeedNavigationHandle`] initialized with `len` items.
pub fn use_feed_navigation(len: usize) -> FeedNavigationHandle {
    FeedNavigationHandle {
        state: StoredValue::new(FeedNavigationState::new(len)),
        rev: Signal::new(0),
    }
}

impl FeedNavigationHandle {
    fn bump(&self) {
        self.rev.set(self.rev.peek().wrapping_add(1));
    }

    /// Subscribes to revisions and borrows the underlying [`FeedNavigationState`].
    pub fn with_state<R>(&self, f: impl FnOnce(&FeedNavigationState) -> R) -> R {
        let _ = self.rev.get();
        self.state.with(f)
    }

    /// Mutates the underlying [`FeedNavigationState`] and notifies subscribers.
    pub fn with_state_mut<R>(&self, f: impl FnOnce(&mut FeedNavigationState) -> R) -> R {
        let out = self.state.with_mut(f);
        self.bump();
        out
    }

    /// Returns the active roving index.
    pub fn active_index(&self) -> Option<usize> {
        self.with_state(FeedNavigationState::active_index)
    }

    /// Advances to the next item.
    pub fn next(&self) -> Option<usize> {
        self.with_state_mut(FeedNavigationState::next)
    }

    /// Steps to the previous item.
    pub fn prev(&self) -> Option<usize> {
        self.with_state_mut(FeedNavigationState::prev)
    }

    /// Toggles selection for `index`.
    pub fn toggle_select(&self, index: usize) -> bool {
        self.with_state_mut(|s| s.toggle_select(index))
    }

    /// Selects all items.
    pub fn select_all(&self) {
        self.with_state_mut(FeedNavigationState::select_all);
    }

    /// Clears all selections.
    pub fn clear_selection(&self) {
        self.with_state_mut(FeedNavigationState::clear_selection);
    }

    /// Returns the number of selected items.
    pub fn selected_count(&self) -> usize {
        self.with_state(FeedNavigationState::selected_count)
    }

    /// Returns whether live updates are paused.
    pub fn paused(&self) -> bool {
        self.with_state(FeedNavigationState::paused)
    }

    /// Sets the paused flag.
    pub fn set_paused(&self, paused: bool) {
        self.with_state_mut(|s| s.set_paused(paused));
    }

    /// Returns the buffered incoming item count.
    pub fn buffered_count(&self) -> usize {
        self.with_state(FeedNavigationState::buffered_count)
    }

    /// Pushes `count` items into the buffer.
    pub fn push_buffered(&self, count: usize) {
        self.with_state_mut(|s| s.push_buffered(count));
    }

    /// Flushes all buffered items and returns the flushed count.
    pub fn flush_buffered(&self) -> usize {
        self.with_state_mut(FeedNavigationState::flush_buffered)
    }
}
