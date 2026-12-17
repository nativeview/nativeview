//! Unified 3-state route scope lifecycle (`Active`, `Suspended`, `Dehydrated`), bounded
//! `StateSlab` snapshot LRU, reusable [`KeepAliveSwitch`], and [`RetainedOutlet`].

mod outlet;
mod switch;

use std::collections::VecDeque;

use nativeview_abi::MemoryPressureLevel;

pub use crate::route::RouteKeepAlive;
pub(crate) use outlet::RetainedOutlet;
pub use switch::KeepAliveSwitch;

/// Default maximum number of dehydrated `StateSlab` route snapshots retained in memory.
pub const DEFAULT_SNAPSHOT_LRU_CAPACITY: usize = 256;

/// Default maximum number of simultaneously mounted `Active` + `Suspended` route scopes for
/// [`RetentionPolicy::KeepStack`] and [`KeepAlivePolicy`].
pub const DEFAULT_KEEP_STACK_MAX_ALIVE: usize = 8;

/// How suspended keep-alive slots are hidden in layout/paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SuspendedHideMode {
    /// Hide suspended slots with `display: none` (eliminates resize layout thrash on hidden
    /// routes; `ScrollProps` automatically restores scroll offsets on `on_activate`).
    #[default]
    DisplayNone,
    /// Hide suspended slots with `position: absolute; visibility: hidden; pointer-events: none`
    /// so layout geometry and native scroll containers stay attached.
    VisibilityHidden,
}

/// How keep-alive caches respond to OS [`MemoryPressureLevel`] notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemoryPressurePolicy {
    /// Ignore OS memory-pressure broadcasts.
    Ignore,
    /// On `Background` / `Moderate`, dehydrate and evict the oldest half of suspended non-pinned
    /// slots; on `Critical`, evict all suspended non-pinned slots.
    #[default]
    EvictHalfOnModerateAllOnCritical,
    /// Dehydrate and evict all suspended non-pinned slots on any memory-pressure level.
    EvictAllOnAny,
}

impl MemoryPressurePolicy {
    /// Computes how many suspended non-pinned slots should be evicted for `level`.
    #[inline]
    pub(crate) fn evict_count(self, level: MemoryPressureLevel, suspended_evictable: usize) -> usize {
        if suspended_evictable == 0 {
            return 0;
        }
        match self {
            Self::Ignore => 0,
            Self::EvictAllOnAny => suspended_evictable,
            Self::EvictHalfOnModerateAllOnCritical => match level {
                MemoryPressureLevel::Background | MemoryPressureLevel::Moderate => {
                    suspended_evictable.div_ceil(2)
                }
                MemoryPressureLevel::Critical => suspended_evictable,
            },
        }
    }
}

/// Configuration for [`KeepAliveSwitch`] and [`RetentionPolicy::KeepAlive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlivePolicy {
    /// Maximum simultaneously mounted `Active` + `Suspended` slots (`< 1` clamps to `1`).
    pub max_entries: usize,
    /// Maximum dehydrated `StateSlab` snapshots retained in the LRU (`0` disables snapshots).
    pub max_snapshots: usize,
    /// Whether keys/routes with [`RouteKeepAlive::Inherit`] are kept alive by default.
    pub default_keep: bool,
    /// How suspended slots are hidden (`DisplayNone` by default).
    pub hide_mode: SuspendedHideMode,
    /// How suspended non-pinned slots are evicted on OS memory pressure.
    pub memory_pressure: MemoryPressurePolicy,
}

impl KeepAlivePolicy {
    /// Creates a [`KeepAlivePolicy`] with `max_entries` mounted slots and sensible defaults.
    #[inline]
    pub const fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            max_snapshots: DEFAULT_SNAPSHOT_LRU_CAPACITY,
            default_keep: true,
            hide_mode: SuspendedHideMode::DisplayNone,
            memory_pressure: MemoryPressurePolicy::EvictHalfOnModerateAllOnCritical,
        }
    }

    /// Sets the maximum simultaneously mounted entries.
    #[inline]
    pub const fn max_entries(mut self, max_entries: usize) -> Self {
        self.max_entries = max_entries;
        self
    }

    /// Sets the maximum dehydrated snapshot count (`0` disables snapshot retention).
    #[inline]
    pub const fn max_snapshots(mut self, max_snapshots: usize) -> Self {
        self.max_snapshots = max_snapshots;
        self
    }

    /// Sets whether [`RouteKeepAlive::Inherit`] keeps entries mounted by default.
    #[inline]
    pub const fn default_keep(mut self, default_keep: bool) -> Self {
        self.default_keep = default_keep;
        self
    }

    /// Sets how suspended slots are hidden (`DisplayNone` vs `VisibilityHidden`).
    #[inline]
    pub const fn hide_mode(mut self, hide_mode: SuspendedHideMode) -> Self {
        self.hide_mode = hide_mode;
        self
    }

    /// Sets the memory-pressure eviction policy.
    #[inline]
    pub const fn memory_pressure(mut self, memory_pressure: MemoryPressurePolicy) -> Self {
        self.memory_pressure = memory_pressure;
        self
    }
}

impl Default for KeepAlivePolicy {
    #[inline]
    fn default() -> Self {
        Self::new(DEFAULT_KEEP_STACK_MAX_ALIVE)
    }
}

/// Controls how inactive route entries transition between `Active`, `Suspended` (mounted but
/// hidden & inert), and `Dehydrated` (disposed with `StateSlab` subtree snapshot saved in LRU).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionPolicy {
    /// Dispose inactive route scopes immediately, saving their `StateSlab` subtree snapshot into
    /// the bounded LRU so Back/Forward rehydrates state and scroll position cleanly.
    Unmount,
    /// Keep up to `max_alive` most recently active route entries mounted as `Suspended`
    /// (`display: none`, suspended reactive scope, `aria-hidden`), dehydrating older entries
    /// into the snapshot LRU.
    KeepStack {
        /// Maximum simultaneously mounted route entries (including the active one; `< 1` clamps to `1`).
        max_alive: usize,
    },
    /// Keep every visited tab's active route entry mounted as `Suspended` when switching tabs,
    /// dehydrating non-top entries into the snapshot LRU.
    KeepTabs,
    /// Full keep-alive policy configuring LRU capacity, hide mode, snapshot budget, and OS
    /// memory-pressure eviction.
    KeepAlive(KeepAlivePolicy),
}

impl RetentionPolicy {
    /// Default retention policy for [`super::RouterProvider`]:
    /// `KeepStack { max_alive: 8 }` on native platforms, `Unmount` on `wasm32`.
    #[inline]
    pub const fn default_for_router() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self::Unmount
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::KeepStack {
                max_alive: DEFAULT_KEEP_STACK_MAX_ALIVE,
            }
        }
    }

    /// Default retention policy for [`super::Tabs`]: [`Self::KeepTabs`] on all platforms.
    #[inline]
    pub const fn default_for_tabs() -> Self {
        Self::KeepTabs
    }

    #[inline]
    pub(crate) const fn effective_keep_alive(self) -> KeepAlivePolicy {
        match self {
            Self::Unmount => KeepAlivePolicy {
                max_entries: 1,
                max_snapshots: DEFAULT_SNAPSHOT_LRU_CAPACITY,
                default_keep: false,
                hide_mode: SuspendedHideMode::DisplayNone,
                memory_pressure: MemoryPressurePolicy::Ignore,
            },
            Self::KeepStack { max_alive } => KeepAlivePolicy::new(max_alive),
            Self::KeepTabs => KeepAlivePolicy::new(usize::MAX),
            Self::KeepAlive(policy) => policy,
        }
    }
}

/// Bounded LRU cache of dehydrated `StateSlab` subtree snapshots keyed by `K`.
#[derive(Debug, Clone)]
pub(crate) struct SnapshotLru<K = u64> {
    capacity: usize,
    entries: VecDeque<(K, Vec<u8>)>,
}

impl<K: PartialEq> SnapshotLru<K> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::new(),
        }
    }

    pub(crate) fn insert(&mut self, key: K, bytes: Vec<u8>) {
        if self.capacity == 0 {
            return;
        }
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(pos);
        }
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((key, bytes));
    }

    pub(crate) fn take(&mut self, key: &K) -> Option<Vec<u8>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        self.entries.remove(pos).map(|(_, bytes)| bytes)
    }

    pub(crate) fn peek(&self, key: &K) -> Option<&[u8]> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, bytes)| bytes.as_slice())
    }
}
