//! Reactive [`UndoRedoHandle<T>`] over an [`UndoRedoStack<T>`].

use nativeview_reactive::{batch, LocalSignal, ReadSignal, Signal};

use super::UndoRedoStack;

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
