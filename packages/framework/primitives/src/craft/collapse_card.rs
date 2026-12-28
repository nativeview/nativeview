//! Headless state machine for the "Collapse, not Close" announcement/What's New card pattern.
//!
//! Dismissible announcements collapse into a reopenable pill/header rather than looking
//! permanently destroyed, preserving unread counts and letting users re-expand at any time.

use nativeview_reactive::LocalSignal;

/// Presentation phase of a [`CollapseCardState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollapseCardPhase {
    /// Full announcement card is expanded and readable.
    #[default]
    Expanded,
    /// Card is tucked into a compact reopenable pill/header.
    Collapsed,
}

/// Pure, `Copy`, zero-allocation state machine for a reopenable collapsible announcement card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollapseCardState {
    phase: CollapseCardPhase,
    unread_count: u32,
    toggle_count: u32,
}

impl Default for CollapseCardState {
    #[inline]
    fn default() -> Self {
        Self::new(true)
    }
}

impl CollapseCardState {
    /// Creates a new [`CollapseCardState`], expanded when `default_expanded` is `true`.
    #[inline]
    pub const fn new(default_expanded: bool) -> Self {
        Self {
            phase: if default_expanded {
                CollapseCardPhase::Expanded
            } else {
                CollapseCardPhase::Collapsed
            },
            unread_count: 0,
            toggle_count: 0,
        }
    }

    /// Attaches an initial unread count shown on the collapsed reopen pill.
    #[inline]
    pub const fn with_unread_count(mut self, count: u32) -> Self {
        self.unread_count = count;
        self
    }

    /// Returns the active [`CollapseCardPhase`].
    #[inline]
    pub const fn phase(&self) -> CollapseCardPhase {
        self.phase
    }

    /// Returns `true` when the card is expanded.
    #[inline]
    pub const fn is_expanded(&self) -> bool {
        matches!(self.phase, CollapseCardPhase::Expanded)
    }

    /// Returns `true` when the card is collapsed into its reopenable pill.
    #[inline]
    pub const fn is_collapsed(&self) -> bool {
        matches!(self.phase, CollapseCardPhase::Collapsed)
    }

    /// Returns the unread announcement count displayed while collapsed.
    #[inline]
    pub const fn unread_count(&self) -> u32 {
        self.unread_count
    }

    /// Returns how many times the card has been collapsed or re-expanded.
    #[inline]
    pub const fn toggle_count(&self) -> u32 {
        self.toggle_count
    }

    /// Updates the unread announcement badge count.
    #[inline]
    pub fn set_unread_count(&mut self, count: u32) {
        self.unread_count = count;
    }

    /// Collapses the card into its reopenable pill without discarding content or unread metadata.
    /// Returns `true` if the phase changed.
    #[inline]
    pub fn collapse(&mut self) -> bool {
        if self.phase == CollapseCardPhase::Collapsed {
            return false;
        }
        self.phase = CollapseCardPhase::Collapsed;
        self.toggle_count = self.toggle_count.saturating_add(1);
        true
    }

    /// Re-expands the card from its pill. Returns `true` if the phase changed.
    #[inline]
    pub fn expand(&mut self) -> bool {
        if self.phase == CollapseCardPhase::Expanded {
            return false;
        }
        self.phase = CollapseCardPhase::Expanded;
        self.toggle_count = self.toggle_count.saturating_add(1);
        true
    }

    /// Toggles between [`CollapseCardPhase::Expanded`] and [`CollapseCardPhase::Collapsed`],
    /// returning the new expanded state.
    #[inline]
    pub fn toggle(&mut self) -> bool {
        if self.is_expanded() {
            self.collapse();
            false
        } else {
            self.expand();
            true
        }
    }
}

/// Copyable reactive handle owning a [`CollapseCardState`].
#[derive(Clone, Copy)]
pub struct CollapseCardHandle {
    state: LocalSignal<CollapseCardState>,
}

/// Allocates a scope-owned [`CollapseCardHandle`].
pub fn use_collapse_card(default_expanded: bool) -> CollapseCardHandle {
    CollapseCardHandle {
        state: LocalSignal::new(CollapseCardState::new(default_expanded)),
    }
}

impl CollapseCardHandle {
    /// Tracks and returns whether the card is expanded.
    #[inline]
    pub fn is_expanded(self) -> bool {
        self.state.get().is_expanded()
    }

    /// Tracks and returns the current phase.
    #[inline]
    pub fn phase(self) -> CollapseCardPhase {
        self.state.get().phase()
    }

    /// Tracks and returns the unread count.
    #[inline]
    pub fn unread_count(self) -> u32 {
        self.state.get().unread_count()
    }

    /// Updates the unread count.
    pub fn set_unread_count(self, count: u32) {
        let mut next = self.state.peek();
        if next.unread_count() != count {
            next.set_unread_count(count);
            self.state.set(next);
        }
    }

    /// Collapses into the reopenable pill.
    pub fn collapse(self) -> bool {
        let mut next = self.state.peek();
        let changed = next.collapse();
        if changed {
            self.state.set(next);
        }
        changed
    }

    /// Re-expands the card.
    pub fn expand(self) -> bool {
        let mut next = self.state.peek();
        let changed = next.expand();
        if changed {
            self.state.set(next);
        }
        changed
    }

    /// Toggles collapsed/expanded state and returns the new expanded state.
    pub fn toggle(self) -> bool {
        let mut next = self.state.peek();
        let expanded = next.toggle();
        self.state.set(next);
        expanded
    }
}
