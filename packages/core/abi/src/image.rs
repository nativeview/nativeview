//! Single source of truth for the cross-host image-cache policy (half-octave decode buckets, small
//! icon / synchronous-inline thresholds, pending-decode cap, failed-decode retry backoff). The Rust
//! Skia backend uses these directly; `nve codegen abi` renders [`IMAGE_CACHE_POLICY`] as
//! `NveImageCachePolicy` (Swift `NveHost`, Java `dev.nve.host.generated`) and
//! `nve/generated/nve_image_cache_policy.generated.h` (C/C++), so no host hand-copies them.
//!
//! This is cache *policy*, not ABI: it lives in `nve-abi` only because that is the crate both the
//! code generator and every Rust consumer already depend on. It is not part of the core ABI
//! descriptor, so changing it never moves `NVE_CORE_ABI_SCHEMA_HASH`.

use crate::policy::{PolicyConsumer, PolicyHome, PolicyLang};

crate::nve_policy! {
    /// Cross-host image-cache policy (decode buckets, sync-decode limits, queue cap, retry backoff).
    pub policy IMAGE_CACHE_POLICY = "image-cache" in PolicyHome::Core, consumers [
        PolicyConsumer { lang: PolicyLang::Swift, path: "packages/backends/swiftui/Sources/" },
        PolicyConsumer { lang: PolicyLang::Java, path: "packages/core/host-android/src/main/java/" },
        PolicyConsumer { lang: PolicyLang::C, path: "packages/backends/apple/" },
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
