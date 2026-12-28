//! Cross-host image-cache policy (`IMAGE_CACHE_POLICY`) and quantized decode-bucket selection.

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_media_fit::{compute_scaled_dimensions, ImageFit};

nativeview_abi::nv_policy! {
    /// Cross-host image-cache policy (decode buckets, sync-decode limits, queue cap, retry backoff).
    pub policy IMAGE_CACHE_POLICY = "image-cache" in PolicyHome::Module("image"), consumers [
        PolicyConsumer { lang: PolicyLang::Swift, path: "packages/modules/image/watchos/Sources/" },
        PolicyConsumer { lang: PolicyLang::Java, path: "packages/modules/image/android/src/main/java/" },
        PolicyConsumer { lang: PolicyLang::C, path: "packages/modules/image/apple/" },
        PolicyConsumer { lang: PolicyLang::Dart, path: "packages/modules/image/dart/lib/src/" },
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
    /// Maximum UTF-8 byte length of an `ImageSrc::Url` payload (`256 KiB`).
    pub const MAX_IMAGE_URL_BYTES: usize = 256 * 1024;
}

nativeview_abi::nv_policy! {
    /// Cross-host responsive image `srcset` / `sizes` / URL bounds shared by Rust and Web JS/TS.
    pub policy IMAGE_RESPONSIVE_POLICY = "image-responsive" in PolicyHome::Module("image"), consumers [
        PolicyConsumer { lang: PolicyLang::TypeScript, path: "packages/modules/image/js/" },
    ];
    /// Maximum byte length of an author `Image::srcset` string (`64 KiB`).
    pub const MAX_IMAGE_SRCSET_BYTES: usize = 64 * 1024;
    /// Maximum byte length of an author `Image::sizes` attribute string (`4 KiB`).
    pub const MAX_IMAGE_SIZES_ATTR_BYTES: usize = 4 * 1024;
    /// Maximum UTF-8 byte length of a responsive image candidate or placeholder URL (`256 KiB`).
    pub const MAX_IMAGE_RESPONSIVE_URL_BYTES: usize = MAX_IMAGE_URL_BYTES;
}

/// Alias for [`MAX_IMAGE_SIZES_ATTR_BYTES`] (`4 KiB`).
pub const MAX_IMAGE_SIZES_BYTES: usize = MAX_IMAGE_SIZES_ATTR_BYTES;

/// Minimum opt-in `resize_multiplier` scaled by 100 (`0.25x`).
pub const MIN_RESIZE_MULTIPLIER_X100: u32 = 25;
/// Maximum opt-in `resize_multiplier` scaled by 100 (`4.0x`, e.g. zoomable images).
pub const MAX_RESIZE_MULTIPLIER_X100: u32 = 400;
/// Default on-disk encoded image cache byte budget (`128 MiB`).
pub const DEFAULT_DISK_CACHE_MAX_BYTES: usize = 128 * 1024 * 1024;
/// Default on-disk encoded image cache entry budget (`512` files).
pub const DEFAULT_DISK_CACHE_MAX_ENTRIES: usize = 512;
/// Default TCP/HTTP connect timeout in milliseconds (`10 s`).
pub const HTTP_CONNECT_TIMEOUT_MS: u32 = 10_000;
/// Default HTTP response read timeout in milliseconds (`15 s`).
pub const HTTP_READ_TIMEOUT_MS: u32 = 15_000;
/// Maximum HTTP 3xx redirect hops followed per image fetch (`5`).
pub const MAX_HTTP_REDIRECTS: u32 = 5;

const _: () = {
    let mut i = 1;
    while i < IMAGE_DECODE_BUCKETS.len() {
        assert!(IMAGE_DECODE_BUCKETS[i - 1] < IMAGE_DECODE_BUCKETS[i], "buckets must ascend");
        i += 1;
    }
};

/// Largest decode bucket `<= bucket` (`0` = natural size) whose scaled RGBA buffer fits
/// `max_bytes`, so a source is never decoded into a buffer the cache must reject (which would
/// otherwise repaint, miss, and re-decode forever). Falls back to the smallest bucket.
pub fn clamp_decode_bucket_to_budget(nat_w: u32, nat_h: u32, bucket: u16, max_bytes: usize) -> u16 {
    let fits = |b: u16| {
        let (w, h) = compute_scaled_dimensions(nat_w, nat_h, u32::from(b));
        (w as usize).saturating_mul(h as usize).saturating_mul(4) <= max_bytes
    };
    if fits(bucket) {
        return bucket;
    }
    let nat_max = nat_w.max(nat_h);
    IMAGE_DECODE_BUCKETS
        .iter()
        .rev()
        .copied()
        .filter(|&b| (bucket == 0 || b < bucket) && u32::from(b) < nat_max)
        .find(|&b| fits(b))
        .unwrap_or(IMAGE_DECODE_BUCKETS[0])
}

/// Snaps `max_edge_px` up to the smallest half-octave bucket in [`IMAGE_DECODE_BUCKETS`], or `0`
/// (natural/uncapped) when `max_edge_px > 4096`.
#[inline]
pub const fn quantize_decode_bucket(max_edge_px: u32) -> u16 {
    if max_edge_px == 0 {
        return IMAGE_DECODE_BUCKETS[0];
    }
    let mut i = 0;
    while i < IMAGE_DECODE_BUCKETS.len() {
        let b = IMAGE_DECODE_BUCKETS[i];
        if (b as u32) >= max_edge_px {
            return b;
        }
        i += 1;
    }
    0
}

/// Maps a quantized bucket (`0` or an entry of [`IMAGE_DECODE_BUCKETS`]) to its bit index `0..=13`.
#[inline]
pub const fn bucket_bit_index(bucket_px: u16) -> u32 {
    if bucket_px == 0 {
        return 0;
    }
    let mut i = 0;
    while i < IMAGE_DECODE_BUCKETS.len() {
        if IMAGE_DECODE_BUCKETS[i] == bucket_px {
            return (i + 1) as u32;
        }
        i += 1;
    }
    0
}

/// Maps bit index `0..=13` back to its bucket value (`0` = natural).
#[inline]
pub const fn bucket_from_bit_index(bit: u32) -> u16 {
    if bit == 0 || (bit as usize) > IMAGE_DECODE_BUCKETS.len() {
        0
    } else {
        IMAGE_DECODE_BUCKETS[(bit - 1) as usize]
    }
}

/// Clamps an optional `resize_multiplier` (for zoomable images) into the policy range
/// `[MIN_RESIZE_MULTIPLIER_X100 / 100, MAX_RESIZE_MULTIPLIER_X100 / 100]`, falling back to `1.0`
/// for non-finite or non-positive values.
#[inline]
pub fn clamp_resize_multiplier(mult: f32) -> f32 {
    if !mult.is_finite() || mult <= 0.0 {
        return 1.0;
    }
    let min = MIN_RESIZE_MULTIPLIER_X100 as f32 / 100.0;
    let max = MAX_RESIZE_MULTIPLIER_X100 as f32 / 100.0;
    mult.clamp(min, max)
}

/// Computes the quantized max-edge bucket (`0` = natural size) required to draw a `(nat_w, nat_h)`
/// image into physical destination box `(dst_w_px, dst_h_px)` under `fit`.
#[inline]
pub fn compute_decode_bucket(
    nat_w: u32,
    nat_h: u32,
    dst_w_px: f32,
    dst_h_px: f32,
    fit: ImageFit,
) -> u16 {
    compute_decode_bucket_scaled(nat_w, nat_h, dst_w_px, dst_h_px, fit, 1.0)
}

/// Computes the quantized max-edge bucket (`0` = natural size) with an opt-in `resize_multiplier`
/// (e.g. `2.0` for pinch-to-zoom images) clamped to policy bounds before half-octave quantization.
#[inline]
pub fn compute_decode_bucket_scaled(
    nat_w: u32,
    nat_h: u32,
    dst_w_px: f32,
    dst_h_px: f32,
    fit: ImageFit,
    resize_multiplier: f32,
) -> u16 {
    if nat_w == 0
        || nat_h == 0
        || !dst_w_px.is_finite()
        || !dst_h_px.is_finite()
        || dst_w_px <= 0.0
        || dst_h_px <= 0.0
    {
        return 0;
    }
    let mult = clamp_resize_multiplier(resize_multiplier);
    let eff_w = dst_w_px * mult;
    let eff_h = dst_h_px * mult;
    let nat_max = nat_w.max(nat_h);
    if nat_max <= SMALL_ICON_NATURAL_THRESHOLD_PX {
        return 0;
    }
    let nw = nat_w as f32;
    let nh = nat_h as f32;
    let scale = match fit {
        ImageFit::None => 1.0,
        ImageFit::Cover | ImageFit::Fill => (eff_w / nw).max(eff_h / nh).min(1.0),
        ImageFit::Contain | ImageFit::ScaleDown => (eff_w / nw).min(eff_h / nh).min(1.0),
    };
    if scale >= 1.0 {
        return 0;
    }
    let needed_max = (nat_max as f32 * scale).ceil().max(1.0) as u32;
    if needed_max >= nat_max {
        return 0;
    }
    let bucket = quantize_decode_bucket(needed_max);
    if bucket == 0 || (bucket as u32) >= nat_max {
        0
    } else {
        bucket
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_and_bucket_quantization_invariants() {
        assert_eq!(IMAGE_CACHE_POLICY.family, "image-cache");
        assert_eq!(IMAGE_CACHE_POLICY.home, PolicyHome::Module("image"));
        assert_eq!(quantize_decode_bucket(0), 32);
        assert_eq!(quantize_decode_bucket(32), 32);
        assert_eq!(quantize_decode_bucket(33), 64);
        assert_eq!(quantize_decode_bucket(4096), 4096);
        assert_eq!(quantize_decode_bucket(4097), 0);

        for &b in &IMAGE_DECODE_BUCKETS {
            assert_eq!(bucket_from_bit_index(bucket_bit_index(b)), b);
        }
        assert_eq!(bucket_bit_index(0), 0);
        assert_eq!(bucket_from_bit_index(0), 0);

        // Small icons <= 256px never downscale.
        assert_eq!(compute_decode_bucket(256, 256, 32.0, 32.0, ImageFit::Contain), 0);
        // Large 4000x2000 into 200x200 Contain -> needed max edge 200 -> bucket 256.
        assert_eq!(compute_decode_bucket(4000, 2000, 200.0, 200.0, ImageFit::Contain), 256);
        // Budget clamp drops natural 1024x1024 (4 MiB) into 64 KiB budget -> 128x128 (64 KiB).
        assert_eq!(clamp_decode_bucket_to_budget(1024, 1024, 0, 64 * 1024), 128);
    }
}
