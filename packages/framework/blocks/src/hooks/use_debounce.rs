//! Copy-in reactive hook: monotonic debounce controller (`use-debounce`).

use nativeview_reactive::LocalSignal;

/// Debounced reactive state tracking a pending draft value and a committed value.
///
/// Call [`DebouncedState::push`] on every input change (with the current monotonic timestamp in ms)
/// and call [`DebouncedState::flush_if_ready`] from your tick/timer callback once `delay_ms` has
/// elapsed since the latest edit.
pub struct DebouncedState<T: Clone + 'static> {
    latest: LocalSignal<T>,
    committed: LocalSignal<T>,
    last_edit_ms: LocalSignal<u64>,
    delay_ms: u64,
}

impl<T: Clone + 'static> Clone for DebouncedState<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + 'static> Copy for DebouncedState<T> {}

impl<T: Clone + PartialEq + 'static> DebouncedState<T> {
    /// Creates a new debounced signal pair with `initial` and `delay_ms`.
    #[must_use]
    pub fn new(initial: T, delay_ms: u64) -> Self {
        Self {
            latest: LocalSignal::new(initial.clone()),
            committed: LocalSignal::new(initial),
            last_edit_ms: LocalSignal::new(0),
            delay_ms,
        }
    }

    /// Records a new draft value at `now_ms`.
    pub fn push(&self, value: T, now_ms: u64) {
        self.latest.set(value);
        self.last_edit_ms.set(now_ms);
    }

    /// Commits the pending draft value if at least `delay_ms` have elapsed since the last edit.
    pub fn flush_if_ready(&self, now_ms: u64) -> bool {
        let elapsed = now_ms.saturating_sub(self.last_edit_ms.get());
        if elapsed >= self.delay_ms {
            let next = self.latest.get();
            if self.committed.get() != next {
                self.committed.set(next);
                return true;
            }
        }
        false
    }

    /// Returns the currently committed (debounced) value.
    #[must_use]
    pub fn value(&self) -> T {
        self.committed.get()
    }

    /// Returns the un-debounced latest draft value.
    #[must_use]
    pub fn draft(&self) -> T {
        self.latest.get()
    }
}

/// Constructs a [`DebouncedState`] with `initial` and `delay_ms`.
#[must_use]
pub fn use_debounce<T: Clone + PartialEq + 'static>(initial: T, delay_ms: u64) -> DebouncedState<T> {
    DebouncedState::new(initial, delay_ms)
}
