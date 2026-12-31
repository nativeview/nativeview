//! Reactive access to the editor and its non-reactive caret.

use nativeview_reactive::{LocalSignal, StoredValue};

use super::{
    InputMaskState, MaskEditResult, MaskPattern, MaskSelection, MaskValidationState, byte_to_char,
};

/// Disposed-scope-safe reactive `Copy` handle wrapping [`InputMaskState`].
///
/// Tracks cursor/selection inside a non-reactive [`StoredValue`] so caret movements never trigger
/// reactive re-renders or controlled-value sync effects while still informing the next edit diff.
#[derive(Clone, Copy)]
pub struct InputMaskHandle {
    state: LocalSignal<InputMaskState>,
    selection: StoredValue<MaskSelection>,
}

impl InputMaskHandle {
    /// Creates a new reactive handle for `pattern`.
    #[must_use]
    pub fn new(pattern: MaskPattern) -> Self {
        let initial = InputMaskState::new(pattern);
        let sel = initial.selection();
        Self {
            state: LocalSignal::new(initial),
            selection: StoredValue::new(sel),
        }
    }

    /// Creates a reactive handle initialized with `initial` value.
    #[must_use]
    pub fn with_initial(pattern: MaskPattern, initial: &str) -> Self {
        let st = InputMaskState::with_initial(pattern, initial);
        let sel = st.selection();
        Self {
            state: LocalSignal::new(st),
            selection: StoredValue::new(sel),
        }
    }

    /// Returns `true` while the owning reactive scope is alive.
    #[inline]
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.state.try_with_untracked(|_| ()).is_ok()
    }

    /// Reads the underlying state reactively (returning `None` if disposed).
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&InputMaskState) -> R) -> Option<R> {
        self.state.try_with(f).ok()
    }

    /// Reads the underlying state without subscribing (returning `None` if disposed).
    #[inline]
    pub fn with_untracked<R>(&self, f: impl FnOnce(&InputMaskState) -> R) -> Option<R> {
        self.state.try_with_untracked(f).ok()
    }

    /// Mutates the underlying state safely (returning `None` if disposed), syncing the tracked
    /// non-reactive selection into and back out of [`InputMaskState`] and advancing `write_epoch`.
    #[inline]
    pub fn write<R>(&self, f: impl FnOnce(&mut InputMaskState) -> R) -> Option<R> {
        let tracked_sel = self.selection.try_with(|v| *v).ok();
        let out = self
            .state
            .try_write(|s| {
                let next_epoch = s.write_epoch.wrapping_add(1);
                if let Some(sel) = tracked_sel {
                    s.selection = sel;
                }
                let r = f(s);
                s.write_epoch = next_epoch;
                let _ = self.selection.try_set(s.selection);
                r
            })
            .ok()?;
        Some(out)
    }

    /// Returns the monotonic write counter incremented on every [`Self::write`] without subscribing.
    #[inline]
    #[must_use]
    pub fn write_epoch(&self) -> u64 {
        self.with_untracked(InputMaskState::write_epoch)
            .unwrap_or(0)
    }

    /// Records the latest host selection in UTF-8 byte offsets without triggering reactive
    /// subscribers on `formatted()` / `raw()`.
    pub fn set_selection_bytes(&self, anchor_byte: usize, focus_byte: usize) {
        let sel = self.with_untracked(|s| {
            let a = byte_to_char(s.formatted(), anchor_byte);
            let b = byte_to_char(s.formatted(), focus_byte);
            MaskSelection::range(a, b)
        });
        if let Some(next) = sel {
            let _ = self.selection.try_set(next);
        }
    }

    /// Returns the latest tracked [`MaskSelection`] without subscribing reactively.
    #[inline]
    #[must_use]
    pub fn selection(&self) -> MaskSelection {
        self.selection.try_with(|v| *v).unwrap_or_default()
    }

    /// Current formatted display string.
    #[must_use]
    pub fn formatted(&self) -> String {
        self.with(|s| s.formatted().to_owned()).unwrap_or_default()
    }

    /// Current raw unmasked string.
    #[must_use]
    pub fn raw(&self) -> String {
        self.with(|s| s.raw().to_owned()).unwrap_or_default()
    }

    /// Current validation status.
    #[must_use]
    pub fn validation(&self) -> MaskValidationState {
        self.with(InputMaskState::validation)
            .unwrap_or(MaskValidationState::Empty)
    }

    /// Applies a text-change event safely.
    pub fn apply_change(&self, next_display: &str) -> Option<MaskEditResult> {
        self.write(|s| s.apply_change(next_display))
    }

    /// Ends IME composition while re-normalizing the existing buffer safely.
    pub fn finish_composition(&self) -> Option<MaskEditResult> {
        self.write(InputMaskState::finish_composition)
    }

    /// Sets the value directly from raw or formatted text.
    pub fn set_value(&self, value: &str) -> Option<MaskEditResult> {
        self.write(|s| s.set_value(value))
    }
}

/// Creates a scoped [`InputMaskHandle`] for `pattern`.
#[inline]
#[must_use]
pub fn use_input_mask(pattern: MaskPattern) -> InputMaskHandle {
    InputMaskHandle::new(pattern)
}
