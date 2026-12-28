//! Image decode worker pool delegating directly to
//! [`nativeview_resources::pipeline::ResourceWorkerPool`] on native targets (and a minimal
//! single-threaded stub on `wasm32`).

use std::sync::{Arc, Weak};

use nativeview_media_fit::ImageFit;

use super::state::ImageCacheCore;
use super::ImageKeyHash;

/// Maximum pending off-thread decode requests; when full, the oldest `frame_epoch` request
/// (queued or incoming) is dropped, so scrolling back immediately re-enqueues it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const MAX_DECODE_QUEUE_CAP: usize = crate::policy::MAX_PENDING_DECODE_JOBS;

/// Off-thread decode request; wasm32 has no worker pool, so its `enqueue` discards jobs.
#[cfg_attr(
    target_arch = "wasm32",
    expect(dead_code, reason = "constructed by cache pipeline and discarded by wasm32 no-op enqueue")
)]
pub(crate) struct DecodeJob {
    pub(crate) src: Arc<str>,
    pub(crate) src_hash: u64,
    pub(crate) inline_bytes: Option<Arc<[u8]>>,
    pub(crate) dst_w_px: f32,
    pub(crate) dst_h_px: f32,
    pub(crate) fit: ImageFit,
    pub(crate) explicit_bucket: Option<u16>,
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::*;
    use nativeview_resources::pipeline::{
        EnqueueOutcome, ResourceGeneration, ResourceWorkerConfig, ResourceWorkerJob, ResourceWorkerPool,
    };
    use nativeview_resources::ResourceClock;
    use nativeview_store::lru::IdentityU64BuildHasher;

    /// The image decode pool: a [`ResourceWorkerPool`] whose handler decodes through the cache's
    /// pipeline and completes into the cache (generation-fenced).
    pub(crate) type ImageDecoderPool = ResourceWorkerPool<ImageKeyHash, DecodeJob, IdentityU64BuildHasher>;

    pub(crate) fn new_decoder_pool(core_weak: Weak<ImageCacheCore>, clock: ResourceClock) -> ImageDecoderPool {
        ResourceWorkerPool::with_hasher(
            ResourceWorkerConfig {
                name_prefix: "nv-img-decode",
                max_queue_cap: MAX_DECODE_QUEUE_CAP,
                worker_count: None,
            },
            IdentityU64BuildHasher,
            clock,
            move |worker_job: ResourceWorkerJob<ImageKeyHash, DecodeJob>| {
                let Some(core) = core_weak.upgrade() else {
                    return false;
                };
                let job = worker_job.payload;
                let decoded = core.decode_job(job.inline_bytes.as_deref(), &job.src, job.dst_w_px, job.dst_h_px, job.fit, job.explicit_bucket);
                core.complete_async_decode(
                    job.src,
                    job.src_hash,
                    worker_job.key,
                    worker_job.generation,
                    decoded.map(|(img, bucket)| (Arc::new(img), bucket)),
                )
            },
        )
    }

    pub(crate) const fn supports_async_decode() -> bool {
        true
    }

    /// Queues `job`; `true` while the image is pending: the job is accepted (runs or already
    /// runs), or [`EnqueueOutcome::DroppedAsOldest`] refused it for newer frames' jobs and a wake
    /// is scheduled so the next frame requests it again. `false` once the pool is closed.
    pub(crate) fn enqueue(
        pool: &ImageDecoderPool,
        key: ImageKeyHash,
        generation: ResourceGeneration,
        frame_epoch: u64,
        job: DecodeJob,
    ) -> bool {
        let outcome = pool.enqueue(ResourceWorkerJob { key, generation, frame_epoch, payload: job });
        if outcome == EnqueueOutcome::DroppedAsOldest {
            // Not queued: wake the next frame so it requests the image again even when every
            // queued job is fenced or purged (their completions fire no wake).
            pool.schedule_wake_at(pool.now_ms());
        }
        outcome.is_accepted() || outcome == EnqueueOutcome::DroppedAsOldest
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;
    use nativeview_resources::external_frame::FrameWakeFn;
    use nativeview_resources::pipeline::ResourceGeneration;
    use nativeview_resources::{CoalescedWake, ResourceClock};
    use std::sync::RwLock;

    /// `wasm32` has no decode threads: misses decode synchronously, so the pool only keeps the
    /// wake sink and the failure-backoff clock.
    #[derive(Debug)]
    pub(crate) struct ImageDecoderPool {
        wake: CoalescedWake,
        clock: RwLock<ResourceClock>,
    }

    impl ImageDecoderPool {
        #[inline]
        pub(crate) fn now_ms(&self) -> u64 {
            self.clock.read().unwrap_or_else(|e| e.into_inner()).now_ms()
        }
        pub(crate) fn set_clock(&self, clock: ResourceClock) {
            *self.clock.write().unwrap_or_else(|e| e.into_inner()) = clock;
        }
        pub(crate) fn notify_time_advanced(&self) {}
        pub(crate) fn schedule_wake_at(&self, _deadline_ms: u64) {}
        #[inline]
        pub(crate) fn has_wake_sink(&self) -> bool {
            self.wake.has_sink()
        }
        pub(crate) fn set_wake_sink(&self, sink: Option<FrameWakeFn>) {
            self.wake.set(sink);
        }
        #[inline]
        pub(crate) fn clear_wake_pending(&self) {
            self.wake.clear_pending();
        }
        pub(crate) fn notify_wake_coalesced(&self) {
            self.wake.notify();
        }
        pub(crate) fn clear_older_than(&self, _min_gen: ResourceGeneration) {}
        pub(crate) fn in_flight_count(&self) -> usize {
            0
        }
        pub(crate) fn active_count(&self) -> usize {
            0
        }
        pub(crate) fn drain(&self) {}
        pub(crate) fn hold(&self, _held: bool) {}
        pub(crate) fn shutdown(&self) {
            self.wake.set(None);
        }
    }

    pub(crate) fn new_decoder_pool(_core_weak: Weak<ImageCacheCore>, clock: ResourceClock) -> ImageDecoderPool {
        ImageDecoderPool { wake: CoalescedWake::default(), clock: RwLock::new(clock) }
    }

    pub(crate) const fn supports_async_decode() -> bool {
        false
    }

    pub(crate) fn enqueue(
        _pool: &ImageDecoderPool,
        _key: ImageKeyHash,
        _generation: ResourceGeneration,
        _frame_epoch: u64,
        _job: DecodeJob,
    ) -> bool {
        false
    }
}

pub(crate) use imp::{enqueue, new_decoder_pool, supports_async_decode, ImageDecoderPool};
