//! Bounded, transactional, burst-coalescing [`UndoRedoStack<T>`], reactive [`UndoRedoHandle<T>`]
//! / [`use_undo_redo`], and IME-aware keyboard helper [`handle_undo_redo_key`].

use std::collections::VecDeque;

use nativeview_abi::event::ValidatedEvent;
use nativeview_abi::xxh64;
use nativeview_reactive::{batch, LocalSignal, ReadSignal, Signal};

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

/// `Copy` reactive handle over [`UndoRedoStack<T>`] exposing flat `Signal<u64>` revision and
/// `Signal<bool>` `can_undo` / `can_redo` / `in_transaction` signals so toolbar buttons and
/// transaction indicators subscribe only to boolean availability changes.
pub struct UndoRedoHandle<T: 'static> {
    stack: LocalSignal<UndoRedoStack<T>>,
    rev: Signal<u64>,
    can_undo: Signal<bool>,
    can_redo: Signal<bool>,
    in_transaction: Signal<bool>,
}

impl<T: 'static> Clone for UndoRedoHandle<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for UndoRedoHandle<T> {}

impl<T: Clone + 'static> UndoRedoHandle<T> {
    fn from_stack(stack: UndoRedoStack<T>) -> Self {
        let init_undo = stack.can_undo();
        let init_redo = stack.can_redo();
        let init_in_tx = stack.in_transaction();
        Self {
            stack: LocalSignal::new(stack),
            rev: Signal::new(0u64),
            can_undo: Signal::new(init_undo),
            can_redo: Signal::new(init_redo),
            in_transaction: Signal::new(init_in_tx),
        }
    }

    fn sync_signals(&self, bump_rev: bool) {
        let (next_undo, next_redo, next_in_tx) = self
            .stack
            .with_untracked(|s| (s.can_undo(), s.can_redo(), s.in_transaction()));
        batch(|| {
            if self.can_undo.peek() != next_undo {
                self.can_undo.set(next_undo);
            }
            if self.can_redo.peek() != next_redo {
                self.can_redo.set(next_redo);
            }
            if self.in_transaction.peek() != next_in_tx {
                self.in_transaction.set(next_in_tx);
            }
            if bump_rev {
                let next_rev = self.rev.peek().wrapping_add(1);
                self.rev.set(next_rev);
            }
        });
    }

    /// Pushes a new committed state (or updates the active transaction working state).
    pub fn push(&self, state: T) {
        self.stack.with_mut(|s| s.push(state));
        self.sync_signals(true);
    }

    /// Pushes a burst-coalesced state tagged with `group_key` and monotonic timestamp `now_ms`.
    pub fn push_coalesced(&self, state: T, group_key: u64, now_ms: u64) {
        self.stack
            .with_mut(|s| s.push_coalesced(state, group_key, now_ms));
        self.sync_signals(true);
    }

    /// Opens a (potentially nested) transaction.
    pub fn begin_transaction(&self) {
        self.stack.with_mut(UndoRedoStack::begin_transaction);
        self.sync_signals(false);
    }

    /// Commits the innermost transaction; returns `false` if none was open.
    pub fn commit_transaction(&self) -> bool {
        let ok = self.stack.with_mut(UndoRedoStack::commit_transaction);
        if ok {
            self.sync_signals(true);
        }
        ok
    }

    /// Aborts the innermost transaction and restores its entry snapshot; returns `false` if none was open.
    pub fn abort_transaction(&self) -> bool {
        let ok = self.stack.with_mut(UndoRedoStack::abort_transaction);
        if ok {
            self.sync_signals(true);
        }
        ok
    }

    /// Undoes one step; returns `true` when the cursor moved.
    pub fn undo(&self) -> bool {
        let moved = self.stack.with_mut(|s| s.undo().is_some());
        if moved {
            self.sync_signals(true);
        }
        moved
    }

    /// Redoes one step; returns `true` when the cursor moved.
    pub fn redo(&self) -> bool {
        let moved = self.stack.with_mut(|s| s.redo().is_some());
        if moved {
            self.sync_signals(true);
        }
        moved
    }

    /// Clears undo/redo history while retaining the current state as the sole baseline.
    pub fn clear_history(&self) {
        self.stack.with_mut(UndoRedoStack::clear_history);
        self.sync_signals(true);
    }

    /// Replaces the baseline state and clears all history and open transactions.
    pub fn reset(&self, state: T) {
        self.stack.with_mut(|s| s.reset(state));
        self.sync_signals(true);
    }

    /// Reactively borrows the current state (tracks `rev`).
    #[inline]
    pub fn with_current<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let _ = self.rev.get();
        self.stack.with_untracked(|s| f(s.current()))
    }

    /// Reactively clones and returns the current state.
    #[inline]
    pub fn current(&self) -> T {
        self.with_current(Clone::clone)
    }

    /// Non-reactively borrows the current state without creating a subscription.
    #[inline]
    pub fn peek_current<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.stack.with_untracked(|s| f(s.current()))
    }

    /// Reactively returns `true` when an undo step is available.
    #[inline]
    pub fn can_undo(&self) -> bool {
        self.can_undo.get()
    }

    /// Reactively returns `true` when a redo step is available.
    #[inline]
    pub fn can_redo(&self) -> bool {
        self.can_redo.get()
    }

    /// Read-only signal tracking whether undo is currently available.
    #[inline]
    pub fn can_undo_signal(&self) -> ReadSignal<bool> {
        self.can_undo.read_only()
    }

    /// Read-only signal tracking whether redo is currently available.
    #[inline]
    pub fn can_redo_signal(&self) -> ReadSignal<bool> {
        self.can_redo.read_only()
    }

    /// Read-only signal tracking whether a transaction is currently open.
    #[inline]
    pub fn in_transaction_signal(&self) -> ReadSignal<bool> {
        self.in_transaction.read_only()
    }

    /// Monotonic revision signal incremented on state/history mutations.
    #[inline]
    pub fn rev_signal(&self) -> ReadSignal<u64> {
        self.rev.read_only()
    }

    /// Reactively returns the number of available undo steps.
    #[inline]
    pub fn undo_len(&self) -> usize {
        let _ = self.rev.get();
        self.stack.with_untracked(UndoRedoStack::undo_len)
    }

    /// Reactively returns the number of available redo steps.
    #[inline]
    pub fn redo_len(&self) -> usize {
        let _ = self.rev.get();
        self.stack.with_untracked(UndoRedoStack::redo_len)
    }

    /// Reactively returns `true` when inside an open transaction without subscribing to `rev`.
    #[inline]
    pub fn in_transaction(&self) -> bool {
        self.in_transaction.get()
    }
}

/// Creates a reactive [`UndoRedoHandle<T>`] initialized with `initial` using
/// [`DEFAULT_UNDO_MAX_DEPTH`] (100) and [`DEFAULT_COALESCE_WINDOW_MS`] (500 ms).
#[inline]
pub fn use_undo_redo<T: Clone + 'static>(initial: T) -> UndoRedoHandle<T> {
    UndoRedoHandle::from_stack(UndoRedoStack::new(initial))
}

/// Creates a reactive [`UndoRedoHandle<T>`] with explicit `max_depth` and `max_coalesce_window_ms`.
#[inline]
pub fn use_undo_redo_with<T: Clone + 'static>(
    initial: T,
    max_depth: usize,
    max_coalesce_window_ms: u64,
) -> UndoRedoHandle<T> {
    UndoRedoHandle::from_stack(UndoRedoStack::with_config(
        initial,
        max_depth,
        max_coalesce_window_ms,
    ))
}

/// Undo/redo keyboard action matched by [`match_undo_redo_key`] / [`handle_undo_redo_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoRedoKeyAction {
    /// Undo (`Cmd+Z` / `Ctrl+Z`).
    Undo,
    /// Redo (`Cmd+Shift+Z` / `Ctrl+Shift+Z` / `Ctrl+Y`).
    Redo,
}

/// Pure, zero-allocation matcher for standard undo/redo keybindings:
/// - `Cmd+Z` / `Ctrl+Z` (without Shift/Alt) -> [`UndoRedoKeyAction::Undo`]
/// - `Cmd+Shift+Z` / `Ctrl+Shift+Z` / `Ctrl+Y` (without Alt) -> [`UndoRedoKeyAction::Redo`]
/// - Always returns `None` while `is_composing` is `true` so active IME compositions are never
///   corrupted.
#[inline]
pub fn match_undo_redo_key(
    key: &str,
    meta: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
    is_composing: bool,
) -> Option<UndoRedoKeyAction> {
    if is_composing || alt {
        return None;
    }
    let primary = meta ^ ctrl;
    match key {
        "z" | "Z" if primary => Some(if shift {
            UndoRedoKeyAction::Redo
        } else {
            UndoRedoKeyAction::Undo
        }),
        "y" | "Y" if ctrl && !meta && !shift => Some(UndoRedoKeyAction::Redo),
        _ => None,
    }
}

/// Handles a key-down [`ValidatedEvent`] against a reactive [`UndoRedoHandle<T>`], executing
/// `undo()` or `redo()` when matched and respecting `ev.is_composing()`.
///
/// Returns `Some(action)` when a matching undo/redo shortcut executed and moved the history cursor,
/// or `None` when ignored, composing, or at the history boundary.
pub fn handle_undo_redo_key<T: Clone + 'static>(
    handle: UndoRedoHandle<T>,
    ev: &ValidatedEvent<'_>,
) -> Option<UndoRedoKeyAction> {
    let action = match_undo_redo_key(
        ev.key(),
        ev.meta(),
        ev.ctrl(),
        ev.shift(),
        ev.alt(),
        ev.is_composing(),
    )?;
    let moved = match action {
        UndoRedoKeyAction::Undo => handle.undo(),
        UndoRedoKeyAction::Redo => handle.redo(),
    };
    moved.then_some(action)
}
