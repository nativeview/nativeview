//! Route retention policies (`Unmount`, `KeepStack`, `KeepTabs`, `KeepAlive`) and the
//! [`RetainedOutlet`] built on `nativeview_view`'s shared [`RetainSet`](nativeview_view::RetainSet).

mod outlet;

use nativeview_view::{MemoryPressurePolicy, RetainPolicy};

pub(crate) use outlet::RetainedOutlet;

/// Default number of mounted route entries (active included) for [`RetentionPolicy::KeepStack`].
pub const DEFAULT_KEEP_STACK_MAX_ALIVE: usize = 8;

/// Controls whether route entries the user navigates away from stay mounted (hidden with
/// `display: none`, suspended scope, `aria-hidden`) or are disposed with their `StateSlab` state
/// saved for Back/Forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionPolicy {
    /// Dispose inactive route entries immediately, saving their state so Back/Forward resumes
    /// state and scroll position.
    Unmount,
    /// Keep up to `max_alive` most recently active route entries mounted, disposing older ones
    /// with their state saved.
    KeepStack {
        /// Mounted route entries including the active one (`< 1` clamps to `1`).
        max_alive: usize,
    },
    /// Keep every visited tab's top route entry mounted when switching tabs; other entries are
    /// disposed with their state saved.
    KeepTabs,
    /// Retain inactive route entries under a full [`RetainPolicy`].
    KeepAlive(RetainPolicy),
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

    /// Bounds of the outlet's hidden route entries under this policy.
    #[inline]
    pub(crate) const fn retain_policy(self) -> RetainPolicy {
        match self {
            Self::Unmount => RetainPolicy::new(0).memory_pressure(MemoryPressurePolicy::Ignore),
            Self::KeepStack { max_alive } => {
                RetainPolicy::new(if max_alive > 1 { max_alive - 1 } else { 0 })
            }
            Self::KeepTabs => RetainPolicy::new(usize::MAX),
            Self::KeepAlive(policy) => policy,
        }
    }
}
