//! Cross-host OS memory-pressure severity levels ([`MemoryPressureLevel`]) and trim telemetry
//! ([`NvMemoryTrimReport`]).

use core::fmt;
use core::sync::atomic::{AtomicU8, Ordering};
use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::{NvAbi, ReprEnum};

/// Strict monotonically ordered OS memory-pressure severity levels.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(name = "NvMemoryPressureLevel", c_prefix = "NV_MEMORY_PRESSURE_")]
pub enum MemoryPressureLevel {
    /// Trim ~50% of caches and perform deferred GPU scratch cleanup.
    Moderate = 1,
    /// App entered background / occluded: release GPU resources and trim CPU caches.
    Background = 2,
    /// Purge 100% of evictable CPU/GPU caches immediately to avoid OS termination.
    Critical = 3,
}

impl MemoryPressureLevel {
    /// Human-readable label for logs and telemetry.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Moderate => "moderate",
            Self::Background => "background",
            Self::Critical => "critical",
        }
    }

    /// Target retained byte budget for a cache with `max_bytes` capacity under this pressure level.
    #[inline]
    pub const fn trim_target_bytes(self, max_bytes: usize) -> usize {
        match self {
            Self::Moderate => max_bytes / 2,
            Self::Background => {
                if cfg!(target_os = "ios") {
                    0
                } else {
                    max_bytes / 4
                }
            }
            Self::Critical => 0,
        }
    }
}

impl fmt::Display for MemoryPressureLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lock-free `Send + Sync` slot holding the highest [`MemoryPressureLevel`] raised since it was last
/// taken: an OS notification thread raises, the surface's owner thread drains.
#[derive(Debug, Default)]
pub struct PendingMemoryPressure(AtomicU8);

impl PendingMemoryPressure {
    /// An empty slot.
    #[inline]
    pub const fn new() -> Self {
        Self(AtomicU8::new(0))
    }

    /// Records `level`, keeping the highest severity raised until [`Self::take`].
    #[inline]
    pub fn raise(&self, level: MemoryPressureLevel) {
        self.0.fetch_max(level as u8, Ordering::AcqRel);
    }

    /// Returns `true` while a raised level awaits [`Self::take`].
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    /// Atomically takes the highest raised level, if any.
    #[inline]
    pub fn take(&self) -> Option<MemoryPressureLevel> {
        MemoryPressureLevel::try_from_u8(self.0.swap(0, Ordering::AcqRel))
    }
}

/// 24-byte aggregate trim telemetry written by [`crate::runtime::NvRuntimeApi::notify_memory_pressure`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 24)]
pub struct NvMemoryTrimReport {
    /// Number of registered participants notified during this pressure broadcast.
    #[nativeview_abi(offset = 0)]
    pub participants_notified: u32,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset = 4)]
    pub _pad: u32,
    /// Saturating total bytes reclaimed across all notified participants.
    #[nativeview_abi(offset = 8)]
    pub bytes_freed: u64,
    /// Saturating total cache entries evicted across all notified participants.
    #[nativeview_abi(offset = 16)]
    pub entries_evicted: u64,
}

const _: () = {
    assert!(size_of::<NvMemoryTrimReport>() == 24);
    // 8 on every data model except i386 System V, where `u64` fields are 4-byte aligned.
    assert!(align_of::<NvMemoryTrimReport>() == align_of::<u64>());
    assert!(offset_of!(NvMemoryTrimReport, participants_notified) == 0);
    assert!(offset_of!(NvMemoryTrimReport, _pad) == 4);
    assert!(offset_of!(NvMemoryTrimReport, bytes_freed) == 8);
    assert!(offset_of!(NvMemoryTrimReport, entries_evicted) == 16);
};
