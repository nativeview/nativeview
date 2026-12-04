use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameHub, ExternalFrameLease, ExternalFrameRegistry, ExternalFrameSource,
    ExternalTextureId, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
    NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

fn make_bgra_lease(seq: u64, fill: [u8; 4]) -> ExternalFrameLease {
    let w = 8u32;
    let h = 4u32;
    let stride = w * 4;
    let mut bytes = Vec::with_capacity((stride * h) as usize);
    for _ in 0..(w * h) {
        bytes.extend_from_slice(&fill);
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: stride,
        pixel_stride: 4,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: 1,
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        bytes.into_boxed_slice(),
    )
    .expect("valid CPU BGRA8 lease")
}

#[test]
fn counting_allocator_positive_control_and_thread_isolation() {
    assert_counts_only_this_thread();
    let (len, allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![7u8; 64]);
        v.len()
    });
    assert_eq!(len, 64);
    assert!(allocs > 0, "positive control must observe heap allocation");
}

#[test]
fn registry_and_hub_acquire_latest_are_zero_alloc_on_hit_and_miss() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_clone = Arc::clone(&wake_count);
    let hub = Arc::new(ExternalFrameHub::new());
    hub.bind_waker(Some(Arc::new(move || {
        wake_clone.fetch_add(1, Ordering::Relaxed);
    })));

    let registry = ExternalFrameRegistry::new();
    let handle = registry.register(Arc::clone(&hub) as Arc<dyn ExternalFrameSource>);
    assert_eq!(registry.len(), 1);

    let id_a = ExternalTextureId::new(101);
    let id_missing = ExternalTextureId::new(999);

    // Cold publish creates the slot once; subsequent warm publish + acquire_latest are 0-alloc.
    assert!(hub.publish(id_a, make_bgra_lease(1, [10, 20, 30, 255])));
    assert_eq!(wake_count.load(Ordering::Relaxed), 1);

    let warm_lease = make_bgra_lease(2, [40, 50, 60, 255]);
    let (published, pub_allocs) = count_allocs(|| hub.publish(id_a, warm_lease));
    assert!(published);
    assert_eq!(pub_allocs, 0, "warm ExternalFrameHub::publish must be 0-alloc");
    assert_eq!(wake_count.load(Ordering::Relaxed), 2);

    let (hit_seq, hit_allocs) = count_allocs(|| {
        let lease = registry.acquire_latest(id_a)?;
        Some(lease.frame().frame_seq)
    });
    assert_eq!(hit_seq, Some(2));
    assert_eq!(hit_allocs, 0, "ExternalFrameRegistry::acquire_latest hit must be 0-alloc");

    let (miss, miss_allocs) = count_allocs(|| registry.acquire_latest(id_missing));
    assert!(miss.is_none());
    assert_eq!(miss_allocs, 0, "ExternalFrameRegistry::acquire_latest miss must be 0-alloc");

    let (none_res, none_allocs) = count_allocs(|| registry.acquire_latest(ExternalTextureId::NONE));
    assert!(none_res.is_none());
    assert_eq!(none_allocs, 0, "invalid ExternalTextureId::NONE lookup must be 0-alloc");

    // Repeated peek retains latest frame without draining it.
    assert_eq!(
        registry.acquire_latest(id_a).map(|l| l.frame().frame_seq),
        Some(2)
    );

    assert!(hub.remove(id_a));
    assert!(registry.acquire_latest(id_a).is_none());

    assert!(registry.unregister(handle));
    assert!(registry.is_empty());
}

#[test]
fn hub_bind_waker_concurrent_ordering_and_drop_outside_lock() {
    use std::sync::Barrier;

    // 1. Verify old wakers are dropped strictly OUTSIDE hub and slot locks: a waker whose Drop
    //    re-enters `hub.publish` and `hub.acquire_latest` would deadlock if dropped under lock.
    struct ReentrantDropWaker {
        hub: Arc<ExternalFrameHub>,
        dropped: Arc<AtomicUsize>,
    }
    impl Drop for ReentrantDropWaker {
        fn drop(&mut self) {
            let _ = self.hub.acquire_latest(ExternalTextureId::new(42));
            let _ = self.hub.publish(ExternalTextureId::new(42), make_bgra_lease(99, [1, 2, 3, 255]));
            self.dropped.fetch_add(1, Ordering::AcqRel);
        }
    }

    let hub = Arc::new(ExternalFrameHub::new());
    let dropped = Arc::new(AtomicUsize::new(0));
    let guard = ReentrantDropWaker {
        hub: Arc::clone(&hub),
        dropped: Arc::clone(&dropped),
    };
    hub.bind_waker(Some(Arc::new(move || {
        let _ = &guard;
    })));
    assert!(hub.publish(ExternalTextureId::new(42), make_bgra_lease(1, [9, 8, 7, 255])));
    assert_eq!(dropped.load(Ordering::Acquire), 0);
    hub.bind_waker(None);
    assert_eq!(
        dropped.load(Ordering::Acquire),
        1,
        "previous waker must drop cleanly outside hub/slot locks"
    );

    // 2. Concurrent `bind_waker` + `publish` + `get_or_create_slot` storm leaves hub & all slots
    //    consistent with the final waker state (no lost/stale slot waker).
    let storm_hub = Arc::new(ExternalFrameHub::new());
    for id in 1..=8u64 {
        let _ = storm_hub.get_or_create_slot(ExternalTextureId::new(id));
    }
    let barrier = Arc::new(Barrier::new(4));
    let mut threads = Vec::new();
    for tid in 0..4u64 {
        let h = Arc::clone(&storm_hub);
        let b = Arc::clone(&barrier);
        threads.push(std::thread::spawn(move || {
            b.wait();
            for iter in 0..64u64 {
                if tid % 2 == 0 {
                    let c = Arc::new(AtomicUsize::new(0));
                    let c2 = Arc::clone(&c);
                    h.bind_waker(Some(Arc::new(move || {
                        c2.fetch_add(1, Ordering::Relaxed);
                    })));
                    if iter % 3 == 0 {
                        h.bind_waker(None);
                    }
                } else {
                    let tex = ExternalTextureId::new(1 + (iter % 12));
                    let _ = h.publish(tex, make_bgra_lease(iter + 1, [0, 0, 0, 255]));
                }
            }
        }));
    }
    for t in threads {
        t.join().expect("thread finished");
    }

    // Install one final sentinel waker and verify EVERY slot invokes it on publish.
    let final_hits = Arc::new(AtomicUsize::new(0));
    let fh = Arc::clone(&final_hits);
    storm_hub.bind_waker(Some(Arc::new(move || {
        fh.fetch_add(1, Ordering::Relaxed);
    })));
    for id in 1..=12u64 {
        assert!(storm_hub.publish(ExternalTextureId::new(id), make_bgra_lease(1000 + id, [1, 1, 1, 255])));
    }
    assert_eq!(
        final_hits.load(Ordering::Acquire),
        12,
        "every slot must observe the final serialized bind_waker"
    );
}
