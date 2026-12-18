//! Retention: keeping views mounted but hidden instead of disposing them.
//!
//! A retained view keeps its reactive scope, signals, and `NodeStore` nodes while it is out of
//! sight. Its scope is [`ScopeActivity::Suspended`](nativeview_reactive::ScopeActivity), so its
//! effects run no work until it is shown again. Showing it re-activates the scope and moves its
//! existing nodes back into place instead of mounting them again.
//!
//! - [`RetainSet`] is the shared core: a bounded LRU of hidden slots with suspension, eviction,
//!   `StateSlab` snapshots of evicted slots, and memory-pressure trimming.
//! - [`RetainPolicy`] bounds it; [`KeepAlive`] classifies single keys.
//! - [`KeepAliveSwitch`] shows one keyed view at a time and retains the others.
//! - [`crate::For::retain`] and [`crate::ForKeyed::retain`] retain list rows that leave the list.

mod lru;
mod set;
mod switch;

use nativeview_abi::MemoryPressureLevel;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Visibility};

pub use set::{RetainSet, RetainSlot};
pub use switch::KeepAliveSwitch;

/// Default number of hidden views a [`RetainPolicy`] keeps mounted.
pub const DEFAULT_MAX_HIDDEN: usize = 7;

/// Default number of `StateSlab` snapshots a [`RetainPolicy`] keeps for evicted views.
pub const DEFAULT_MAX_SNAPSHOTS: usize = 256;

/// Bounds of a [`RetainSet`]: how many hidden views stay mounted, how many evicted views keep a
/// state snapshot, and how OS memory pressure trims them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetainPolicy {
    /// Hidden views kept mounted; beyond it the least recently hidden one is evicted. Pinned
    /// views ([`KeepAlive::Pin`]) do not count.
    pub max_hidden: usize,
    /// `StateSlab` snapshots kept for evicted views (`0` disables snapshots). A view mounted
    /// again under the same key resumes its persisted state from the snapshot.
    pub max_snapshots: usize,
    /// How OS memory-pressure notifications evict hidden views.
    pub memory_pressure: MemoryPressurePolicy,
}

impl RetainPolicy {
    /// Keeps up to `max_hidden` hidden views mounted, with default snapshot and memory-pressure
    /// settings.
    #[inline]
    pub const fn new(max_hidden: usize) -> Self {
        Self {
            max_hidden,
            max_snapshots: DEFAULT_MAX_SNAPSHOTS,
            memory_pressure: MemoryPressurePolicy::EvictHalfOnModerateAllOnCritical,
        }
    }

    /// Sets the number of hidden views kept mounted.
    #[inline]
    pub const fn max_hidden(mut self, max_hidden: usize) -> Self {
        self.max_hidden = max_hidden;
        self
    }

    /// Sets the number of snapshots kept for evicted views (`0` disables snapshots).
    #[inline]
    pub const fn max_snapshots(mut self, max_snapshots: usize) -> Self {
        self.max_snapshots = max_snapshots;
        self
    }

    /// Sets the memory-pressure eviction policy.
    #[inline]
    pub const fn memory_pressure(mut self, memory_pressure: MemoryPressurePolicy) -> Self {
        self.memory_pressure = memory_pressure;
        self
    }
}

impl Default for RetainPolicy {
    #[inline]
    fn default() -> Self {
        Self::new(DEFAULT_MAX_HIDDEN)
    }
}

/// How a [`RetainSet`] responds to OS [`MemoryPressureLevel`] notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemoryPressurePolicy {
    /// Ignore memory-pressure notifications.
    Ignore,
    /// On `Background` / `Moderate`, evict the least recently hidden half of the unpinned hidden
    /// views; on `Critical`, evict all of them.
    #[default]
    EvictHalfOnModerateAllOnCritical,
    /// Evict every unpinned hidden view on any memory-pressure level.
    EvictAllOnAny,
}

impl MemoryPressurePolicy {
    /// Number of the `evictable` hidden views to evict for `level`.
    #[inline]
    pub(crate) fn evict_count(self, level: MemoryPressureLevel, evictable: usize) -> usize {
        match self {
            Self::Ignore => 0,
            Self::EvictAllOnAny => evictable,
            Self::EvictHalfOnModerateAllOnCritical => match level {
                MemoryPressureLevel::Background | MemoryPressureLevel::Moderate => {
                    evictable.div_ceil(2)
                }
                MemoryPressureLevel::Critical => evictable,
            },
        }
    }
}

/// Per-key retention override for a view leaving the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeepAlive {
    /// Retain under the container's [`RetainPolicy`].
    #[default]
    Inherit,
    /// Dispose immediately (saving a snapshot when the policy keeps snapshots).
    Unmount,
    /// Retain and exempt from LRU and memory-pressure eviction.
    Pin,
}

/// How a retained view with a wrapper node ([`KeepAliveSwitch`], router outlets) is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SuspendedHideMode {
    /// `display: none`: no layout, paint, hit testing, or accessibility. The nodes stay in the
    /// tree, so embedded documents (iframes, web views) keep their loaded state.
    #[default]
    DisplayNone,
    /// `position: absolute; visibility: hidden; pointer-events: none`: keeps the hidden view laid
    /// out at its last size so native scroll containers stay attached.
    VisibilityHidden,
}

impl SuspendedHideMode {
    /// Style of a hidden wrapper node in this mode.
    pub fn hidden_style(self) -> TypedStyle {
        match self {
            Self::DisplayNone => TypedStyle::new().display(Display::None).pointer_events_none(),
            Self::VisibilityHidden => TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .visibility(Visibility::Hidden)
                .pointer_events_none(),
        }
    }
}
