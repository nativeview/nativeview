//! Single source of truth for the cross-host image-cache policy (half-octave decode buckets, small
//! icon / synchronous-inline thresholds, pending-decode cap). The Rust Skia backend uses these
//! directly; `nve-cli codegen abi` emits them for Swift (`NveHost`), Java (`dev.nve.host.generated`)
//! and C/C++ (`nve/generated/nve_image_cache.generated.h`) so no host hand-copies them.

/// Thirteen half-octave max-edge physical pixel buckets eliminating resize/animation thrash.
pub const IMAGE_DECODE_BUCKETS: [u16; 13] = [
    32, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 4096,
];
/// Small UI icons (`max(nat_w, nat_h) <= 256 px`) are never downscaled (no double resampling).
pub const SMALL_ICON_NATURAL_THRESHOLD_PX: u32 = 256;
/// Encoded payloads `<= 4 KiB` (that also declare `<= 256 px`) may decode synchronously on first hit.
pub const SYNC_INLINE_DECODE_MAX_BYTES: usize = 4096;
/// Maximum queued off-thread decode requests per cache.
pub const MAX_PENDING_DECODE_JOBS: usize = 64;

const _: () = {
    let mut i = 1;
    while i < IMAGE_DECODE_BUCKETS.len() {
        assert!(IMAGE_DECODE_BUCKETS[i - 1] < IMAGE_DECODE_BUCKETS[i], "buckets must ascend");
        i += 1;
    }
};
