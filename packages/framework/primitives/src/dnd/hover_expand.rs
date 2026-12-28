//! Zero-allocation hover-hold auto-expand timer for collapsed folders, tree nodes, and Kanban lanes.

use nativeview_abi::Key64;

/// Default hover-hold duration in milliseconds before auto-expanding a collapsed target.
pub const DEFAULT_HOVER_EXPAND_DELAY_MS: u32 = 500;

/// Zero-allocation, `Copy` dwell timer triggering auto-expand after hovering a collapsible target
/// continuously for `delay_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoverExpandState {
    delay_ms: u32,
    target: Option<Key64>,
    entered_ms: u64,
    expanded: bool,
}

impl Default for HoverExpandState {
    fn default() -> Self {
        Self::new(DEFAULT_HOVER_EXPAND_DELAY_MS)
    }
}

impl HoverExpandState {
    /// Creates an idle hover-expand timer with `delay_ms` (`0` disables auto-expand).
    #[inline]
    pub const fn new(delay_ms: u32) -> Self {
        Self {
            delay_ms,
            target: None,
            entered_ms: 0,
            expanded: false,
        }
    }

    /// Returns the configured auto-expand delay in milliseconds.
    #[inline]
    pub const fn delay_ms(&self) -> u32 {
        self.delay_ms
    }

    /// Updates the auto-expand delay in milliseconds (`0` disables auto-expand).
    #[inline]
    pub fn set_delay_ms(&mut self, delay_ms: u32) {
        self.delay_ms = delay_ms;
    }

    /// Returns the currently tracked collapsible target, if any.
    #[inline]
    pub const fn current_target(&self) -> Option<Key64> {
        self.target
    }

    /// Returns `true` when the current target has already fired its expand event.
    #[inline]
    pub const fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// Clears all pending dwell state.
    #[inline]
    pub fn reset(&mut self) {
        self.target = None;
        self.entered_ms = 0;
        self.expanded = false;
    }

    /// Updates the hovered collapsible target at `now_ms`.
    ///
    /// Moving onto a different target (or leaving) resets the dwell clock; staying over the same
    /// target preserves elapsed dwell time.
    #[inline]
    pub fn update(&mut self, target: Option<Key64>, now_ms: u64) {
        if self.target != target {
            self.target = target;
            self.entered_ms = now_ms;
            self.expanded = false;
        }
    }

    /// Returns the next frame-clock deadline (`now_ms`) when auto-expand should fire.
    #[inline]
    pub const fn next_deadline_ms(&self) -> Option<u64> {
        if self.delay_ms == 0 || self.expanded {
            return None;
        }
        match self.target {
            Some(_) => Some(self.entered_ms.saturating_add(self.delay_ms as u64)),
            None => None,
        }
    }

    /// Checks whether the hover-hold timer has matured at `now_ms`.
    ///
    /// Fires at most once per continuous hover visit, returning the target key to expand.
    #[inline]
    pub fn tick(&mut self, now_ms: u64) -> Option<Key64> {
        let target = self.target?;
        if self.delay_ms == 0 || self.expanded {
            return None;
        }
        if now_ms.saturating_sub(self.entered_ms) >= self.delay_ms as u64 {
            self.expanded = true;
            Some(target)
        } else {
            None
        }
    }
}
