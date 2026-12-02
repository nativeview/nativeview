//! Shared resource cache, bounded LRU image state machine, pure-Rust fallback decoders,
//! pluggable [`ImageDecodeHook`], and X9 inbound C ABI (`nve_image_cache_*`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::atomic::{AtomicU64, Ordering};

pub mod c_api;
pub mod external_frame;
pub mod image;
pub mod loader;

pub use loader::{register_image_decoder, ImageDecodeHook};

/// Strict monotonically ordered OS memory-pressure severity levels.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, nve_abi::ReprEnum)]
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

impl std::fmt::Display for MemoryPressureLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Atomically allocates the next non-zero `u64` identifier, skipping `0` on wrap-around.
#[inline]
pub fn next_nonzero_u64(counter: &AtomicU64) -> u64 {
    loop {
        let prev = counter.fetch_add(1, Ordering::Relaxed);
        if prev != 0 {
            return prev;
        }
    }
}
