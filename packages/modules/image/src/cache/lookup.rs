//! Draw-time quantized lookup / enqueue for [`ImageCache`]: aspect-aware buckets clamped to the
//! byte budget, hysteresis and placeholder reuse, unknown-dimension request coalescing, a
//! per-generation failure table, and lazy inline `EncodedBytes` re-hydration.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use nativeview_media_fit::ImageFit;

use crate::policy::{
    clamp_decode_bucket_to_budget, clamp_resize_multiplier, compute_decode_bucket,
    quantize_decode_bucket,
};
use super::state::{BestBucketLookup, ImageCacheCore};
use super::data_uri::{is_tiny_inline_source, peek_image_dimensions};
use super::worker::{enqueue, DecodeJob};
use super::{
    image_key_hash_from_src_hash, image_src_hash, DecodeMode, ImageCache, ImageKeyHash, ImageLookup,
    UNKNOWN_DIMENSIONS_BUCKET,
};

/// One draw-time request.
#[derive(Clone, Copy)]
struct Request<'s> {
    src: &'s str,
    src_hash: u64,
    dst_w_px: f32,
    dst_h_px: f32,
    fit: ImageFit,
    allow_async: bool,
}

/// Everything a miss needs, captured under one cache lock.
struct Miss {
    needed_bucket: u16,
    known_dims: bool,
    request_key: ImageKeyHash,
    placeholder: Option<(super::ImageSlotHandle, Arc<super::DecodedImage>)>,
    generation: nativeview_resources::ResourceGeneration,
    registered_bytes: Option<Arc<[u8]>>,
    /// Inside a failure backoff: the clock time (ms) it ends.
    retry_at_ms: Option<u64>,
}

impl ImageCache {
    /// Quantized draw-time lookup honoring [`DecodeMode`], aspect-aware [`ImageFit`] buckets,
    /// hysteresis reuse, placeholder retention, and lazy inline `EncodedBytes` re-hydration.
    pub fn lookup_or_enqueue_for_draw<'a>(
        &self,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        inline_bytes: impl FnOnce() -> Option<&'a [u8]>,
    ) -> ImageLookup {
        self.lookup_or_enqueue_for_draw_scaled(src, dst_w_px, dst_h_px, fit, 1.0, inline_bytes)
    }

    /// Quantized draw-time lookup with an opt-in `resize_multiplier` (e.g. `2.0` for zoomable
    /// images) clamped to policy bounds before selecting the half-octave decode bucket.
    pub fn lookup_or_enqueue_for_draw_scaled<'a>(
        &self,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        resize_multiplier: f32,
        inline_bytes: impl FnOnce() -> Option<&'a [u8]>,
    ) -> ImageLookup {
        let mult = clamp_resize_multiplier(resize_multiplier);
        let use_async = match self.decode_mode() {
            DecodeMode::Sync => false,
            DecodeMode::Async => true,
            DecodeMode::Auto => self.core.pool.has_wake_sink(),
        };
        self.lookup_or_enqueue_inner(
            src,
            dst_w_px * mult,
            dst_h_px * mult,
            fit,
            inline_bytes,
            use_async,
        )
    }

    /// Explicitly asynchronous quantized lookup/enqueue (always uses the bounded worker pool for
    /// non-tiny / `file://` / `http(s)://` sources even if no wake sink is installed).
    pub fn lookup_or_enqueue_async<'a>(
        &self,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        inline_bytes: impl FnOnce() -> Option<&'a [u8]>,
    ) -> ImageLookup {
        self.lookup_or_enqueue_inner(src, dst_w_px, dst_h_px, fit, inline_bytes, true)
    }

    /// Enqueues an off-UI prefetch of `src` aligned to the exact half-octave decode bucket that
    /// [`Self::lookup_or_enqueue_for_draw_scaled`] will query for `(dst_w_px, dst_h_px, fit,
    /// resize_multiplier)`, warming both any attached disk cache and the in-memory bucket LRU.
    pub fn prefetch(
        &self,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        resize_multiplier: f32,
    ) -> ImageLookup {
        let mult = clamp_resize_multiplier(resize_multiplier);
        self.lookup_or_enqueue_inner(src, dst_w_px * mult, dst_h_px * mult, fit, || None, true)
    }

    fn lookup_or_enqueue_inner<'a>(
        &self,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        inline_bytes_fn: impl FnOnce() -> Option<&'a [u8]>,
        allow_async: bool,
    ) -> ImageLookup {
        if src.is_empty() {
            return ImageLookup::Failed;
        }
        let req = Request {
            src,
            src_hash: image_src_hash(src),
            dst_w_px,
            dst_h_px,
            fit,
            allow_async,
        };
        let miss = match self.lookup_locked(&req) {
            Ok(hit) => return hit,
            Err(miss) => miss,
        };
        let inline_slice = if miss.registered_bytes.is_none() {
            inline_bytes_fn()
        } else {
            None
        };
        self.resolve_miss(&req, miss, inline_slice)
    }

    fn resolve_miss(&self, req: &Request<'_>, miss: Miss, inline_slice: Option<&[u8]>) -> ImageLookup {
        let placeholder = || miss.placeholder.clone().map(|(h, img)| (Some(h), img));
        if let Some(retry_at_ms) = miss.retry_at_ms {
            self.core.pool.schedule_wake_at(retry_at_ms);
            return match placeholder() {
                Some(ph) => ImageLookup::Pending { placeholder: Some(ph) },
                None => ImageLookup::Failed,
            };
        }
        let bytes_for_size = miss.registered_bytes.as_deref().or(inline_slice);
        if !miss.known_dims
            && let Some((nat_w, nat_h)) = bytes_for_size.and_then(peek_image_dimensions)
        {
            self.core
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record_dimensions(req.src_hash, nat_w, nat_h);
            return match self.lookup_locked(req) {
                Ok(hit) => hit,
                Err(known) => self.resolve_miss(req, known, inline_slice),
            };
        }

        let explicit = miss.known_dims.then_some(miss.needed_bucket);
        if !req.allow_async || is_tiny_inline_source(req.src, bytes_for_size) {
            let decoded = self
                .core
                .decode_job(bytes_for_size, req.src, req.dst_w_px, req.dst_h_px, req.fit, explicit)
                .map(|(img, bucket)| (Arc::new(img), bucket));
            let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
            return match self.core.store_decoded_locked(&mut guard, miss.request_key, Arc::from(req.src), req.src_hash, decoded) {
                Some((handle, image)) => ImageLookup::Hit { handle, image, exact: true },
                None => ImageLookup::Failed,
            };
        }

        let job = DecodeJob {
            src: Arc::from(req.src),
            src_hash: req.src_hash,
            inline_bytes: miss
                .registered_bytes
                .clone()
                .or_else(|| inline_slice.map(Arc::from)),
            dst_w_px: req.dst_w_px,
            dst_h_px: req.dst_h_px,
            fit: req.fit,
            explicit_bucket: explicit,
        };
        let frame_epoch = self.core.frame_epoch.load(Ordering::Relaxed);
        if enqueue(&self.core.pool, miss.request_key, miss.generation, frame_epoch, job) {
            ImageLookup::Pending {
                placeholder: placeholder(),
            }
        } else {
            ImageLookup::Failed
        }
    }

    fn lookup_locked(&self, req: &Request<'_>) -> Result<ImageLookup, Miss> {
        let Request {
            src,
            src_hash,
            dst_w_px,
            dst_h_px,
            fit,
            ..
        } = *req;
        let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        let dims = guard.dimensions.peek(&src_hash).copied();
        let needed_bucket = match dims {
            Some((nw, nh)) => clamp_decode_bucket_to_budget(
                nw,
                nh,
                compute_decode_bucket(nw, nh, dst_w_px, dst_h_px, fit),
                guard.res.lru().max_bytes(),
            ),
            None if fit == ImageFit::None => 0,
            None => quantize_decode_bucket(dst_w_px.max(dst_h_px).ceil().max(1.0) as u32),
        };
        match ImageCacheCore::lookup_best_locked(&mut guard, src, src_hash, needed_bucket) {
            BestBucketLookup::Hit {
                handle,
                image,
                exact,
            } => Ok(ImageLookup::Hit {
                handle: Some(handle),
                image,
                exact,
            }),
            BestBucketLookup::Miss(placeholder) => {
                let request_key = image_key_hash_from_src_hash(
                    src_hash,
                    if dims.is_some() {
                        needed_bucket
                    } else {
                        UNKNOWN_DIMENSIONS_BUCKET
                    },
                );
                let generation = guard.res.generation();
                let retry_at_ms = guard.res.retry_at_ms(&request_key, self.core.pool.now_ms());
                drop(guard);
                let registered_bytes = self.core.lookup_registered_bytes(src);
                Err(Miss {
                    needed_bucket,
                    known_dims: dims.is_some(),
                    request_key,
                    placeholder,
                    generation,
                    registered_bytes,
                    retry_at_ms,
                })
            }
        }
    }
}
