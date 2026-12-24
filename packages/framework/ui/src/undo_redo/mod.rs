//! Bounded, transactional, burst-coalescing [`UndoRedoStack<T>`], reactive [`UndoRedoHandle<T>`]
//! / [`use_undo_redo`], and IME-aware keyboard helper [`handle_undo_redo_key`].

mod handle;
mod keys;

pub use handle::{use_undo_redo, use_undo_redo_with, UndoRedoHandle};
pub use keys::{handle_undo_redo_key, match_undo_redo_key, UndoRedoKeyAction};

use std::collections::VecDeque;

use nativeview_abi::xxh64;

/// Default maximum number of undo steps retained beyond the current state.
pub const DEFAULT_UNDO_MAX_DEPTH: usize = 100;

/// Default burst-coalescing time window in milliseconds for [`UndoRedoStack::push_coalesced`].
pub const DEFAULT_COALESCE_WINDOW_MS: u64 = 500;

/// Deterministically hashes a human-readable group name into a zero-allocation `u64` coalesce key
/// using `const fn xxh64`.
#[inline]
pub const fn coalesce_key(name: &str) -> u64 {
    xxh64(name.as_bytes(), 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CoalesceMeta {
    group_key: u64,
    timestamp_ms: u64,
}

#[derive(Debug, Clone)]
struct TransactionFrame<T> {
    snapshot: T,
    had_changes: bool,
}

/// Generic bounded undo/redo history stack supporting:
/// - Configurable bounded depth (`max_depth` undo steps, default [`DEFAULT_UNDO_MAX_DEPTH`] = 100),
///   evicting the oldest entry before inserting once full so steady-state operations allocate 0 bytes.
/// - Burst coalescing ([`Self::push_coalesced`]) collapsing consecutive edits with the same `u64`
///   `group_key` inside `max_coalesce_window_ms` (default [`DEFAULT_COALESCE_WINDOW_MS`] = 500ms)
///   into a single undo step without duplicating entries.
/// - Nested transaction grouping ([`Self::begin_transaction`] / [`Self::commit_transaction`] /
///   [`Self::abort_transaction`]) collapsing intermediate pushes into one atomic undo step or
///   rolling back cleanly on abort.
///
/// # Examples
///
/// ```
/// use nativeview_ui::UndoRedoStack;
///
/// let mut history = UndoRedoStack::new("draft".to_string());
/// history.push("draft v2".to_string());
/// assert_eq!(history.undo().map(String::as_str), Some("draft"));
/// assert_eq!(history.redo().map(String::as_str), Some("draft v2"));
/// ```
#[derive(Debug, Clone)]
pub struct UndoRedoStack<T> {
    entries: VecDeque<T>,
    cursor: usize,
    max_depth: usize,
    max_coalesce_window_ms: u64,
    last_coalesce: Option<CoalesceMeta>,
    transactions: Vec<TransactionFrame<T>>,
    pending_tx_state: Option<T>,
}

impl<T: Clone> UndoRedoStack<T> {
    /// Creates a new stack initialized with `initial` using [`DEFAULT_UNDO_MAX_DEPTH`] (100) and
    /// [`DEFAULT_COALESCE_WINDOW_MS`] (500 ms).
    pub fn new(initial: T) -> Self {
        Self::with_config(initial, DEFAULT_UNDO_MAX_DEPTH, DEFAULT_COALESCE_WINDOW_MS)
    }

    /// Creates a new stack initialized with `initial` and explicit `max_depth` (undo steps) and
    /// `max_coalesce_window_ms`.
    pub fn with_config(initial: T, max_depth: usize, max_coalesce_window_ms: u64) -> Self {
        let max_entries = max_depth.saturating_add(1);
        let mut entries = VecDeque::with_capacity(max_entries.min(128));
        entries.push_back(initial);
        Self {
            entries,
            cursor: 0,
            max_depth,
            max_coalesce_window_ms,
            last_coalesce: None,
            transactions: Vec::new(),
            pending_tx_state: None,
        }
    }

    /// Configures `max_depth` (maximum retained undo steps), evicting oldest entries if needed.
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = max_depth;
        self.evict_excess();
        self
    }

    /// Configures `max_coalesce_window_ms` for [`Self::push_coalesced`].
    #[inline]
    pub fn with_coalesce_window_ms(mut self, max_coalesce_window_ms: u64) -> Self {
        self.max_coalesce_window_ms = max_coalesce_window_ms;
        self
    }

    /// Maximum number of undo steps retained beyond the current state.
    #[inline]
    pub fn max_depth(&self) -> usize {
        self.max_depth
    }

    /// Configured coalescing window in milliseconds for [`Self::push_coalesced`].
    #[inline]
    pub fn max_coalesce_window_ms(&self) -> u64 {
        self.max_coalesce_window_ms
    }

    /// Total number of committed snapshots currently retained (`undo_len() + 1 + redo_len()`).
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no entries exist (always `false` because a baseline snapshot is always held).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of undo steps currently available.
    #[inline]
    pub fn undo_len(&self) -> usize {
        self.cursor
    }

    /// Number of redo steps currently available.
    #[inline]
    pub fn redo_len(&self) -> usize {
        self.entries.len().saturating_sub(self.cursor + 1)
    }

    /// Returns `true` when an undo step can be performed (disabled while inside an open transaction).
    #[inline]
    pub fn can_undo(&self) -> bool {
        self.transactions.is_empty() && self.cursor > 0
    }

    /// Returns `true` when a redo step can be performed (disabled while inside an open transaction).
    #[inline]
    pub fn can_redo(&self) -> bool {
        self.transactions.is_empty() && self.cursor + 1 < self.entries.len()
    }

    /// Returns `true` when one or more transactions are currently open.
    #[inline]
    pub fn in_transaction(&self) -> bool {
        !self.transactions.is_empty()
    }

    /// Current nesting depth of open transactions (`0` when outside any transaction).
    #[inline]
    pub fn transaction_depth(&self) -> usize {
        self.transactions.len()
    }

    /// Returns the active state (the live uncommitted state while inside a transaction, or the
    /// snapshot at the current history cursor otherwise).
    #[inline]
    pub fn current(&self) -> &T {
        if let Some(ref pending) = self.pending_tx_state { pending } else { &self.entries[self.cursor] }
    }

    /// Mutably borrows the active state (live uncommitted state inside a transaction, or the
    /// snapshot at the current history cursor otherwise).
    #[inline]
    pub fn current_mut(&mut self) -> &mut T {
        if let Some(ref mut pending) = self.pending_tx_state { pending } else { &mut self.entries[self.cursor] }
    }

    /// Returns `true` if [`Self::push_coalesced`] with `(group_key, now_ms)` would coalesce into
    /// the current entry rather than pushing a new undo step.
    #[inline]
    pub fn will_coalesce(&self, group_key: u64, now_ms: u64) -> bool {
        self.transactions.is_empty()
            && self.cursor > 0
            && self.cursor + 1 == self.entries.len()
            && self.last_coalesce.is_some_and(|meta| {
                meta.group_key == group_key
                    && now_ms >= meta.timestamp_ms
                    && now_ms - meta.timestamp_ms <= self.max_coalesce_window_ms
            })
    }

    /// Pushes a new committed state, truncating any redo branch and evicting the oldest entry if
    /// `max_depth` would be exceeded. Inside an open transaction, updates the uncommitted working
    /// state instead.
    pub fn push(&mut self, state: T) {
        if let Some(frame) = self.transactions.last_mut() {
            self.pending_tx_state = Some(state);
            frame.had_changes = true;
            return;
        }
        self.last_coalesce = None;
        self.commit_entry(state);
    }

    /// Pushes a state that coalesces into the current history entry when:
    /// - No transaction is open,
    /// - The previous push was also coalesced with the same `group_key`,
    /// - `now_ms >= prev_timestamp_ms` and `now_ms - prev_timestamp_ms <= max_coalesce_window_ms`,
    /// - The cursor is past the baseline (`cursor > 0`) with no redo branch.
    ///
    /// Otherwise starts a fresh history entry (truncating any redo branch) tagged with
    /// `(group_key, now_ms)`.
    pub fn push_coalesced(&mut self, state: T, group_key: u64, now_ms: u64) {
        if !self.transactions.is_empty() {
            self.push(state);
            return;
        }

        if self.will_coalesce(group_key, now_ms) {
            self.entries[self.cursor] = state;
            if let Some(ref mut meta) = self.last_coalesce {
                meta.timestamp_ms = now_ms;
            }
        } else {
            self.commit_entry(state);
            self.last_coalesce = Some(CoalesceMeta {
                group_key,
                timestamp_ms: now_ms,
            });
        }
    }

    /// Begins a transaction (supports arbitrary nesting). All [`Self::push`] and
    /// [`Self::push_coalesced`] calls until the matching outermost [`Self::commit_transaction`]
    /// collapse into a single atomic undo step.
    pub fn begin_transaction(&mut self) {
        self.last_coalesce = None;
        let snapshot = self.current().clone();
        self.transactions.push(TransactionFrame {
            snapshot,
            had_changes: false,
        });
    }

    /// Commits the innermost transaction. Returns `false` if no transaction is open.
    ///
    /// Nested commits merge into their parent transaction; committing the outermost transaction
    /// records a single undoable entry if at least one push occurred inside the transaction.
    pub fn commit_transaction(&mut self) -> bool {
        let Some(frame) = self.transactions.pop() else {
            return false;
        };
        if let Some(parent) = self.transactions.last_mut() {
            parent.had_changes |= frame.had_changes;
            return true;
        }
        let pending = self.pending_tx_state.take();
        if frame.had_changes
            && let Some(final_state) = pending
        {
            self.last_coalesce = None;
            self.commit_entry(final_state);
        }
        true
    }

    /// Aborts the innermost transaction and restores the state captured when that transaction
    /// began. Returns `false` if no transaction is open.
    pub fn abort_transaction(&mut self) -> bool {
        let Some(frame) = self.transactions.pop() else {
            return false;
        };
        if self.transactions.is_empty() {
            self.pending_tx_state = None;
        } else {
            self.pending_tx_state = Some(frame.snapshot);
        }
        true
    }

    /// Ends the current burst: the next [`Self::push_coalesced`] starts a step of its own, whatever
    /// its key and time. For a caret move, or the end of a word.
    #[inline]
    pub fn end_burst(&mut self) {
        self.last_coalesce = None;
    }

    /// The state [`Self::undo`] would return, without moving.
    #[inline]
    pub fn peek_undo(&self) -> Option<&T> {
        self.can_undo().then(|| &self.entries[self.cursor - 1])
    }

    /// The state [`Self::redo`] would return, without moving.
    #[inline]
    pub fn peek_redo(&self) -> Option<&T> {
        self.can_redo().then(|| &self.entries[self.cursor + 1])
    }

    /// Moves one step backward in history and returns the restored state, or `None` if no undo
    /// step is available (or a transaction is open). Performs zero heap allocations.
    #[inline]
    pub fn undo(&mut self) -> Option<&T> {
        if !self.can_undo() {
            return None;
        }
        self.cursor -= 1;
        self.last_coalesce = None;
        self.entries.get(self.cursor)
    }

    /// Moves one step forward in history and returns the restored state, or `None` if no redo
    /// step is available (or a transaction is open). Performs zero heap allocations.
    #[inline]
    pub fn redo(&mut self) -> Option<&T> {
        if !self.can_redo() {
            return None;
        }
        self.cursor += 1;
        self.last_coalesce = None;
        self.entries.get(self.cursor)
    }

    /// Discards all undo/redo history and open transactions while keeping the current state as the
    /// sole baseline entry.
    pub fn clear_history(&mut self) {
        let current = if let Some(pending) = self.pending_tx_state.take() {
            pending
        } else if let Some(cur) = self.entries.remove(self.cursor) {
            cur
        } else {
            return;
        };
        self.entries.clear();
        self.entries.push_back(current);
        self.cursor = 0;
        self.last_coalesce = None;
        self.transactions.clear();
    }

    /// Resets the stack to a single baseline `state`, discarding all history and open transactions.
    pub fn reset(&mut self, state: T) {
        self.entries.clear();
        self.entries.push_back(state);
        self.cursor = 0;
        self.last_coalesce = None;
        self.transactions.clear();
        self.pending_tx_state = None;
    }

    fn max_entries(&self) -> usize {
        self.max_depth.saturating_add(1)
    }

    fn evict_excess(&mut self) {
        let max_entries = self.max_entries();
        while self.cursor > 0 && self.entries.len() > max_entries {
            self.entries.pop_front();
            self.cursor -= 1;
        }
        while self.entries.len() > max_entries {
            self.entries.pop_back();
        }
    }

    fn commit_entry(&mut self, state: T) {
        let keep_len = self.cursor + 1;
        while self.entries.len() > keep_len {
            self.entries.pop_back();
        }
        let max_entries = self.max_entries();
        // Pop before pushing when already at capacity so `VecDeque` never reallocates once warm.
        while self.entries.len() >= max_entries {
            self.entries.pop_front();
            self.cursor = self.cursor.saturating_sub(1);
        }
        self.entries.push_back(state);
        self.cursor = self.entries.len() - 1;
    }
}
