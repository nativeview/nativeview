//! Unit, zero-allocation (`CountingAlloc`), and multi-threaded refcount/backpressure stress tests
//! for `nve_resources::external_frame`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use nve_resources::external_frame::{
    CpuFrameDesc, ExternalFrameError, ExternalFrameLease, ExternalTextureId, FrameBackingKind,
    FrameBackpressureGate, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
    LatestFrameSlot, NveFramePlane, NveVideoFrame, NVE_FRAME_FLAG_CPU_MAPPABLE,
    NVE_FRAME_FLAG_GPU_BACKED, NVE_FRAME_FLAG_MIRRORED, NVE_VIDEO_FRAME_VERSION,
};
use nve_test_support::count_allocs;

nve_test_support::install_counting_allocator!();

struct RefCounters {
    retains: AtomicUsize,
    releases: AtomicUsize,
    live: AtomicUsize,
}

unsafe extern "C" fn test_retain(ctx: *mut c_void) {
    // SAFETY: `ctx` points to a live `RefCounters` outliving every lease in these tests.
    let c = unsafe { &*(ctx as *const RefCounters) };
    c.retains.fetch_add(1, Ordering::Relaxed);
    c.live.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn test_release(ctx: *mut c_void) {
    // SAFETY: `ctx` points to a live `RefCounters` outliving every lease in these tests.
    let c = unsafe { &*(ctx as *const RefCounters) };
    c.releases.fetch_add(1, Ordering::Relaxed);
    let prev = c.live.fetch_sub(1, Ordering::AcqRel);
    assert!(prev > 0, "double-release detected!");
}

fn make_raw_frame(counters: &RefCounters, seq: u64) -> NveVideoFrame {
    NveVideoFrame {
        version: NVE_VIDEO_FRAME_VERSION,
        plane_count: 2,
        pixel_format: FramePixelFormat::Nv12 as u8,
        color_space: FrameColorSpace::Rec709 as u8,
        transfer: FrameTransfer::Srgb as u8,
        color_range: FrameColorRange::Video as u8,
        flags: NVE_FRAME_FLAG_GPU_BACKED | NVE_FRAME_FLAG_MIRRORED,
        _pad0: 0,
        width: 1920,
        height: 1080,
        rotation_deg: 90,
        _pad1: 0,
        source_id: 7,
        timestamp_ns: seq * 16_666_666,
        frame_seq: seq,
        planes: [
            NveFramePlane {
                offset: 0,
                stride_bytes: 1920,
                pixel_stride: 1,
                _pad: 0,
            },
            NveFramePlane {
                offset: 1920 * 1080,
                stride_bytes: 1920,
                pixel_stride: 2,
                _pad: 0,
            },
            NveFramePlane::default(),
        ],
        backing_kind: FrameBackingKind::Iosurface as u8,
        _pad2: [0; 3],
        raw_handle: 0xDEAD_BEEF,
        aux_handle: 0,
        lease_ctx: (counters as *const RefCounters).cast_mut().cast(),
        retain_fn: Some(test_retain),
        release_fn: Some(test_release),
        map_cpu_fn: None,
        unmap_cpu_fn: None,
    }
}

#[test]
fn external_texture_id_and_cpu_frame_mapping_work() {
    assert!(!ExternalTextureId::NONE.is_valid());
    let id = ExternalTextureId::new(42);
    assert!(id.is_valid());
    assert_eq!(id.raw(), 42);

    // 4x2 NV12 frame: Y plane (4*2=8 bytes) + UV plane (4*1=4 bytes) = 12 bytes.
    let buf: Box<[u8]> = vec![1, 2, 3, 4, 5, 6, 7, 8, 10, 20, 30, 40].into_boxed_slice();
    let desc = CpuFrameDesc {
        width: 4,
        height: 2,
        pixel_format: FramePixelFormat::Nv12,
        color_space: FrameColorSpace::Rec709,
        transfer: FrameTransfer::Srgb,
        color_range: FrameColorRange::Video,
        rotation_deg: 0,
        mirrored: true,
        source_id: 3,
        timestamp_ns: 1_000,
        frame_seq: 9,
        planes: [
            NveFramePlane {
                offset: 0,
                stride_bytes: 4,
                pixel_stride: 1,
                _pad: 0,
            },
            NveFramePlane {
                offset: 8,
                stride_bytes: 4,
                pixel_stride: 2,
                _pad: 0,
            },
            NveFramePlane::default(),
        ],
    };
    let lease = ExternalFrameLease::from_cpu_buffer(desc, buf).unwrap();
    assert!(lease.frame().is_cpu_mappable());
    assert!(lease.frame().is_mirrored());
    assert!(!lease.frame().is_gpu_backed());

    let ((), map_allocs) = count_allocs(|| {
        let guard = lease.map_cpu().expect("cpu mapping");
        assert_eq!(guard.plane_count(), 2);
        assert_eq!(guard.plane(0).unwrap(), &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(guard.plane(1).unwrap(), &[10, 20, 30, 40]);
        assert_eq!(guard.plane(2), None);
        assert_eq!(guard.plane_stride(0), Some(4));
    });
    assert_eq!(map_allocs, 0, "map_cpu must allocate 0 bytes");
}

#[test]
fn invalid_frame_descriptors_are_rejected_and_owned_releases_on_error() {
    let counters = RefCounters {
        retains: AtomicUsize::new(0),
        releases: AtomicUsize::new(0),
        live: AtomicUsize::new(1),
    };
    let mut bad = make_raw_frame(&counters, 1);
    bad.rotation_deg = 45;
    // SAFETY: `counters` outlives the call and owns 1 retain count transferred to `from_raw_owned`.
    let err = unsafe { ExternalFrameLease::from_raw_owned(bad) }.unwrap_err();
    assert_eq!(err, ExternalFrameError::InvalidRotation(45));
    assert_eq!(counters.releases.load(Ordering::Acquire), 1);
    assert_eq!(counters.live.load(Ordering::Acquire), 0);

    let mut bad_planes = make_raw_frame(&counters, 2);
    bad_planes.plane_count = 1; // Nv12 requires 2 planes
    assert_eq!(
        bad_planes.validate(),
        Err(ExternalFrameError::InvalidPlaneCount(1))
    );

    let mut bad_asym = make_raw_frame(&counters, 3);
    bad_asym.release_fn = None;
    assert_eq!(
        bad_asym.validate(),
        Err(ExternalFrameError::AsymmetricLeaseCallbacks)
    );
}

#[test]
fn lease_clone_drop_slot_and_backpressure_allocate_zero_bytes() {
    let counters = RefCounters {
        retains: AtomicUsize::new(1),
        releases: AtomicUsize::new(0),
        live: AtomicUsize::new(1),
    };
    // SAFETY: `counters` outlives `base` and transfers 1 retain count.
    let base = unsafe { ExternalFrameLease::from_raw_owned(make_raw_frame(&counters, 1)) }.unwrap();
    let wakes = Arc::new(AtomicU64::new(0));
    let wakes_clone = Arc::clone(&wakes);
    let slot = LatestFrameSlot::with_waker(Arc::new(move || {
        wakes_clone.fetch_add(1, Ordering::Relaxed);
    }));
    let gate = Arc::new(FrameBackpressureGate::new(3));

    let ((), allocs) = count_allocs(|| {
        for _ in 0..128 {
            let p1 = gate.try_acquire().unwrap();
            let p2 = gate.try_acquire_owned().unwrap();
            let p3 = gate.try_acquire().unwrap();
            assert!(gate.try_acquire().is_none());

            let c1 = base.clone();
            let c2 = c1.clone();
            slot.publish(c1);
            slot.publish(c2); // overwrites c1, dropping it outside lock
            let peeked = slot.peek_latest().unwrap();
            assert_eq!(peeked.frame().frame_seq, 1);
            drop(peeked);
            let taken = slot.take_latest().unwrap();
            assert_eq!(taken.frame().frame_seq, 1);
            assert!(slot.take_latest().is_none());
            drop(taken);

            drop(p1);
            drop(p2);
            drop(p3);
        }
    });
    assert_eq!(
        allocs, 0,
        "FrameLease clone/drop, LatestFrameSlot publish/peek/take, and FrameBackpressureGate must allocate 0 bytes"
    );
    assert_eq!(gate.in_flight(), 0);
    assert_eq!(gate.dropped_frames(), 128);
    assert_eq!(wakes.load(Ordering::Relaxed), 256);
    assert_eq!(slot.published_count(), 256);
    assert_eq!(slot.overwritten_count(), 128);

    drop(base);
    assert_eq!(counters.live.load(Ordering::Acquire), 0);
    assert_eq!(
        counters.retains.load(Ordering::Acquire),
        counters.releases.load(Ordering::Acquire)
    );
}

#[test]
fn multithreaded_refcount_and_backpressure_stress_zero_leaks() {
    let counters = Arc::new(RefCounters {
        retains: AtomicUsize::new(0),
        releases: AtomicUsize::new(0),
        live: AtomicUsize::new(0),
    });
    let slot = Arc::new(LatestFrameSlot::new());
    let gate = Arc::new(FrameBackpressureGate::new(3));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let produced = Arc::new(AtomicU64::new(0));
    let consumed = Arc::new(AtomicU64::new(0));

    let mut handles = Vec::new();
    for tid in 0..4u64 {
        let counters = Arc::clone(&counters);
        let slot = Arc::clone(&slot);
        let gate = Arc::clone(&gate);
        let produced = Arc::clone(&produced);
        handles.push(thread::spawn(move || {
            for i in 0..2_000u64 {
                if let Some(_permit) = gate.try_acquire() {
                    counters.retains.fetch_add(1, Ordering::Relaxed);
                    counters.live.fetch_add(1, Ordering::Relaxed);
                    let raw = make_raw_frame(&counters, tid * 10_000 + i + 1);
                    // SAFETY: `counters` (`Arc`) outlives all leases; 1 retain count was just added.
                    let lease = unsafe { ExternalFrameLease::from_raw_owned(raw) }.unwrap();
                    slot.publish(lease);
                    produced.fetch_add(1, Ordering::Relaxed);
                }
            }
        }));
    }

    let mut consumers = Vec::new();
    for _ in 0..4 {
        let slot = Arc::clone(&slot);
        let done = Arc::clone(&done);
        let consumed = Arc::clone(&consumed);
        consumers.push(thread::spawn(move || {
            while !done.load(Ordering::Acquire) || slot.has_frame() {
                if let Some(peeked) = slot.peek_latest() {
                    assert_eq!(peeked.frame().flags & NVE_FRAME_FLAG_CPU_MAPPABLE, 0);
                    drop(peeked);
                }
                if let Some(taken) = slot.take_latest() {
                    assert!(taken.frame().frame_seq > 0);
                    consumed.fetch_add(1, Ordering::Relaxed);
                    drop(taken);
                } else {
                    thread::yield_now();
                }
            }
        }));
    }

    for h in handles {
        h.join().unwrap();
    }
    done.store(true, Ordering::Release);
    for c in consumers {
        c.join().unwrap();
    }
    slot.clear();

    assert_eq!(gate.in_flight(), 0);
    assert_eq!(
        produced.load(Ordering::Relaxed) + gate.dropped_frames(),
        8_000
    );
    assert_eq!(counters.live.load(Ordering::Acquire), 0);
    assert_eq!(
        counters.retains.load(Ordering::Acquire),
        counters.releases.load(Ordering::Acquire)
    );
}
