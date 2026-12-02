use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nve_resources::external_frame::{
    CpuFrameDesc, ExternalFrameHub, ExternalFrameLease, ExternalFrameRegistry, ExternalFrameSource,
    ExternalTextureId, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
    NveFramePlane, NVE_VIDEO_FRAME_MAX_PLANES,
};
use nve_test_support::{assert_counts_only_this_thread, count_allocs};

nve_test_support::install_counting_allocator!();

fn make_bgra_lease(seq: u64, fill: [u8; 4]) -> ExternalFrameLease {
    let w = 8u32;
    let h = 4u32;
    let stride = w * 4;
    let mut bytes = Vec::with_capacity((stride * h) as usize);
    for _ in 0..(w * h) {
        bytes.extend_from_slice(&fill);
    }
    let mut planes = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NveFramePlane {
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
