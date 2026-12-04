//! Single source of truth for the cross-host image-cache policy (half-octave decode buckets, small
//! icon / synchronous-inline thresholds, pending-decode cap, failed-decode retry backoff). The Rust
//! Skia backend uses these directly; `nve codegen abi` renders [`IMAGE_CACHE_POLICY`] as
//! `NveImageCachePolicy` (Swift `NveHost`, Java `dev.nve.host.generated`) and
//! `nve/generated/nve_image_cache_policy.generated.h` (C/C++), so no host hand-copies them.
//!
//! This is cache *policy*, not ABI: it lives in `nve-abi` only because that is the crate both the
//! code generator and every Rust consumer already depend on. It is not part of the core ABI
//! descriptor, so changing it never moves `NVE_CORE_ABI_SCHEMA_HASH`.

use core::fmt;

use nve_abi_macros::{NveAbi, ReprEnum};

use crate::policy::{PolicyConsumer, PolicyHome, PolicyLang};

/// Strict monotonically ordered OS memory-pressure severity levels.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, ReprEnum, NveAbi)]
#[nve_abi(name = "NveMemoryPressureLevel", c_prefix = "NVE_MEMORY_PRESSURE_")]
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

crate::nve_policy! {
    /// Cross-host image-cache policy (decode buckets, sync-decode limits, queue cap, retry backoff).
    pub policy IMAGE_CACHE_POLICY = "image-cache" in PolicyHome::Core, consumers [
        PolicyConsumer { lang: PolicyLang::Swift, path: "packages/modules/image/swiftui/Sources/" },
        PolicyConsumer { lang: PolicyLang::Java, path: "packages/modules/image/android/src/main/java/" },
        PolicyConsumer { lang: PolicyLang::C, path: "packages/modules/image/apple/" },
    ];
    /// Ascending half-octave max-edge decode buckets (physical px), eliminating resize thrash.
    pub const IMAGE_DECODE_BUCKETS: [u16; 13] = [32, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 4096];
    /// Sources whose natural max edge is `<=` this are never downscaled (no double resampling).
    pub const SMALL_ICON_NATURAL_THRESHOLD_PX: u32 = 256;
    /// Encoded payloads up to this size (that also declare small dimensions) decode synchronously.
    pub const SYNC_INLINE_DECODE_MAX_BYTES: usize = 4096;
    /// Maximum queued off-thread decode requests per cache.
    pub const MAX_PENDING_DECODE_JOBS: usize = 64;
    /// Milliseconds a failed decode (unreadable / corrupt source, or a buffer the cache cannot
    /// hold) is not attempted again before it is retried (the file may have been fixed).
    pub const FAILED_DECODE_RETRY_MS: u32 = 2000;
}

const _: () = {
    let mut i = 1;
    while i < IMAGE_DECODE_BUCKETS.len() {
        assert!(IMAGE_DECODE_BUCKETS[i - 1] < IMAGE_DECODE_BUCKETS[i], "buckets must ascend");
        i += 1;
    }
};
