//! Cross-host OS memory-pressure severity levels ([`MemoryPressureLevel`]).

use core::fmt;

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
