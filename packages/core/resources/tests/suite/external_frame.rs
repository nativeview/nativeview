//! Unit, zero-allocation (`CountingAlloc`), and multi-threaded refcount/backpressure stress tests
//! for `nativeview_resources::external_frame`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameError, ExternalFrameLease, ExternalTextureId, FrameBackingKind,
    FrameSourceId,
    FrameBackpressureGate, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
    LatestFrameSlot, NvFramePlane, NvMappedPlane, NvVideoFrame, NV_FRAME_FLAG_CPU_MAPPABLE,
    NV_FRAME_FLAG_GPU_BACKED, NV_FRAME_FLAG_MIRRORED, NV_VIDEO_FRAME_VERSION,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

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

fn make_raw_frame(counters: &RefCounters, seq: u64) -> NvVideoFrame {
    NvVideoFrame {
        version: NV_VIDEO_FRAME_VERSION,
        plane_count: 2,
        pixel_format: FramePixelFormat::Nv12 as u8,
        color_space: FrameColorSpace::Rec709 as u8,
        transfer: FrameTransfer::Srgb as u8,
        color_range: FrameColorRange::Video as u8,
        flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_MIRRORED,
        _pad0: 0,
        width: 1920,
        height: 1080,
        rotation_deg: 90,
        _pad1: 0,
        source_id: 7,
        timestamp_ns: seq * 16_666_666,
        frame_seq: seq,
        planes: [
            NvFramePlane {
                offset: 0,
                stride_bytes: 1920,
                pixel_stride: 1,
                _pad: 0,
            },
            NvFramePlane {
                offset: 1920 * 1080,
                stride_bytes: 1920,
                pixel_stride: 2,
                _pad: 0,
            },
            NvFramePlane::default(),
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
        _reserved_ptr: std::ptr::null_mut(),
    }
}

#[test]
fn counting_allocator_positive_control_and_thread_isolation() {
    assert_counts_only_this_thread();
    let (len, allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![1u8; 64]);
        v.len()
    });
    assert_eq!(len, 64);
    assert!(allocs > 0, "positive control must observe heap allocation");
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
        source_id: FrameSourceId(3),
        timestamp_ns: 1_000,
        frame_seq: 9,
        planes: [
            NvFramePlane {
                offset: 0,
                stride_bytes: 4,
                pixel_stride: 1,
                _pad: 0,
            },
            NvFramePlane {
                offset: 8,
                stride_bytes: 4,
                pixel_stride: 2,
                _pad: 0,
            },
            NvFramePlane::default(),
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
                    assert_eq!(peeked.frame().flags & NV_FRAME_FLAG_CPU_MAPPABLE, 0);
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

#[test]
fn raw_borrowed_and_owned_safety_and_cpu_mappable_flag_guards() {
    let counters = RefCounters {
        retains: AtomicUsize::new(0),
        releases: AtomicUsize::new(0),
        live: AtomicUsize::new(1),
    };

    // from_raw_borrowed rejects missing lease callbacks (`retain_fn: None, release_fn: None`).
    let mut no_cb = make_raw_frame(&counters, 10);
    no_cb.retain_fn = None;
    no_cb.release_fn = None;
    // SAFETY: descriptor has no callbacks; `from_raw_borrowed` rejects before invoking anything.
    let err = unsafe { ExternalFrameLease::from_raw_borrowed(no_cb) }.unwrap_err();
    assert_eq!(err, ExternalFrameError::MissingLeaseCallbacks);

    // from_raw_borrowed with valid callbacks retains and drops cleanly.
    {
        let raw = make_raw_frame(&counters, 11);
        // SAFETY: `counters` outlives `lease`.
        let lease = unsafe { ExternalFrameLease::from_raw_borrowed(raw) }.unwrap();
        assert_eq!(counters.retains.load(Ordering::Acquire), 1);
        assert_eq!(counters.live.load(Ordering::Acquire), 2);
        drop(lease);
    }
    assert_eq!(counters.releases.load(Ordering::Acquire), 1);
    assert_eq!(counters.live.load(Ordering::Acquire), 1);

    // from_raw_owned must NOT invoke `release_fn` on UnsupportedVersion or AsymmetricLeaseCallbacks.
    let mut bad_ver = make_raw_frame(&counters, 12);
    bad_ver.version = 99;
    // SAFETY: version mismatch must prevent `release_fn` invocation.
    let bad_ver_err = unsafe { ExternalFrameLease::from_raw_owned(bad_ver) }.unwrap_err();
    assert_eq!(bad_ver_err, ExternalFrameError::UnsupportedVersion(99));
    assert_eq!(counters.releases.load(Ordering::Acquire), 1);

    let mut bad_asym = make_raw_frame(&counters, 13);
    bad_asym.retain_fn = None;
    // SAFETY: asymmetric callbacks must prevent `release_fn` invocation.
    let bad_asym_err = unsafe { ExternalFrameLease::from_raw_owned(bad_asym) }.unwrap_err();
    assert_eq!(bad_asym_err, ExternalFrameError::AsymmetricLeaseCallbacks);
    assert_eq!(counters.releases.load(Ordering::Acquire), 1);

    // CPU_MAPPABLE flag without `map_cpu_fn` is rejected at validate().
    let mut bad_cpu = make_raw_frame(&counters, 14);
    bad_cpu.flags |= NV_FRAME_FLAG_CPU_MAPPABLE;
    bad_cpu.map_cpu_fn = None;
    assert_eq!(
        bad_cpu.validate(),
        Err(ExternalFrameError::MissingCpuMapCallback)
    );
}

#[test]
fn odd_dimensions_and_per_plane_chroma_stride_validation() {
    assert_eq!(FramePixelFormat::Nv12.min_plane_stride(0, 0, 1), None);
    assert_eq!(FramePixelFormat::Nv12.min_plane_stride(1, 3, 2), Some(4));
    assert_eq!(FramePixelFormat::P010.min_plane_stride(1, 3, 4), Some(8));
    assert_eq!(
        FramePixelFormat::Yuv420_888.min_plane_stride(1, 3, 1),
        Some(2)
    );
    assert_eq!(
        FramePixelFormat::Yuv420_888.min_plane_stride(2, 3, 2),
        Some(3)
    );
    assert_eq!(FramePixelFormat::Bgra8.min_plane_stride(1, 4, 4), None);

    // 1x1 and 3x3 NV12, P010, and YUV420_888 succeed via from_cpu_buffer + map_cpu.
    for &(w, h) in &[(1u32, 1u32), (3u32, 3u32)] {
        let ch_rows = h.div_ceil(2);
        // NV12: Y stride = w, UV stride = ceil(w/2) * 2
        let uv_stride = w.div_ceil(2) * 2;
        let y_bytes = (w * h) as usize;
        let uv_bytes = (uv_stride * ch_rows) as usize;
        let nv12 = ExternalFrameLease::from_cpu_buffer(
            CpuFrameDesc {
                width: w,
                height: h,
                pixel_format: FramePixelFormat::Nv12,
                color_space: FrameColorSpace::Rec709,
                transfer: FrameTransfer::Srgb,
                color_range: FrameColorRange::Video,
                rotation_deg: 0,
                mirrored: false,
                source_id: FrameSourceId(1),
                timestamp_ns: 1,
                frame_seq: 1,
                planes: [
                    NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 },
                    NvFramePlane {
                        offset: y_bytes as u32,
                        stride_bytes: uv_stride,
                        pixel_stride: 2,
                        _pad: 0,
                    },
                    NvFramePlane::default(),
                ],
            },
            vec![0xABu8; y_bytes + uv_bytes].into_boxed_slice(),
        )
        .unwrap();
        let guard = nv12.map_cpu().unwrap();
        assert_eq!(guard.plane_count(), 2);
        assert_eq!(guard.plane(0).unwrap().len(), y_bytes);
        assert_eq!(guard.plane(1).unwrap().len(), uv_bytes);

        // YUV420_888 (pixel_stride = 2): chroma min stride = (ceil(w/2) - 1) * 2 + 1
        let yuv_c_stride = (w.div_ceil(2) - 1) * 2 + 1;
        let c_bytes = (yuv_c_stride * ch_rows) as usize;
        let yuv = ExternalFrameLease::from_cpu_buffer(
            CpuFrameDesc {
                width: w,
                height: h,
                pixel_format: FramePixelFormat::Yuv420_888,
                color_space: FrameColorSpace::Rec601,
                transfer: FrameTransfer::Srgb,
                color_range: FrameColorRange::Video,
                rotation_deg: 0,
                mirrored: false,
                source_id: FrameSourceId(2),
                timestamp_ns: 2,
                frame_seq: 2,
                planes: [
                    NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 },
                    NvFramePlane {
                        offset: y_bytes as u32,
                        stride_bytes: yuv_c_stride,
                        pixel_stride: 2,
                        _pad: 0,
                    },
                    NvFramePlane {
                        offset: (y_bytes + c_bytes) as u32,
                        stride_bytes: yuv_c_stride,
                        pixel_stride: 2,
                        _pad: 0,
                    },
                ],
            },
            vec![0xCDu8; y_bytes + 2 * c_bytes].into_boxed_slice(),
        )
        .unwrap();
        assert_eq!(yuv.map_cpu().unwrap().plane_count(), 3);
    }

    // Undersized chroma stride rejection across NV12, P010, and YUV420_888.
    let counters = RefCounters {
        retains: AtomicUsize::new(0),
        releases: AtomicUsize::new(0),
        live: AtomicUsize::new(0),
    };
    let mut nv12_bad = make_raw_frame(&counters, 1);
    nv12_bad.width = 3;
    nv12_bad.height = 3;
    nv12_bad.planes[0].stride_bytes = 3;
    nv12_bad.planes[1].stride_bytes = 3; // min is ceil(3/2)*2 = 4
    assert_eq!(
        nv12_bad.validate(),
        Err(ExternalFrameError::InvalidStride { plane: 1, stride: 3 })
    );

    let mut p010_bad = make_raw_frame(&counters, 2);
    p010_bad.pixel_format = FramePixelFormat::P010 as u8;
    p010_bad.width = 3;
    p010_bad.height = 3;
    p010_bad.planes[0].stride_bytes = 6;
    p010_bad.planes[1].stride_bytes = 6; // min is ceil(3/2)*4 = 8
    assert_eq!(
        p010_bad.validate(),
        Err(ExternalFrameError::InvalidStride { plane: 1, stride: 6 })
    );

    let mut yuv_bad = make_raw_frame(&counters, 3);
    yuv_bad.pixel_format = FramePixelFormat::Yuv420_888 as u8;
    yuv_bad.plane_count = 3;
    yuv_bad.width = 3;
    yuv_bad.height = 3;
    yuv_bad.planes[0] = NvFramePlane { offset: 0, stride_bytes: 3, pixel_stride: 1, _pad: 0 };
    yuv_bad.planes[1] = NvFramePlane { offset: 9, stride_bytes: 3, pixel_stride: 2, _pad: 0 };
    yuv_bad.planes[2] = NvFramePlane { offset: 15, stride_bytes: 2, pixel_stride: 2, _pad: 0 }; // min is 3
    assert_eq!(
        yuv_bad.validate(),
        Err(ExternalFrameError::InvalidStride { plane: 2, stride: 2 })
    );
}

#[test]
fn map_cpu_rejects_bad_count_null_data_and_oversized_len_and_unmaps() {
    struct MapHarness {
        mode: u8,
        unmaps: AtomicUsize,
        buf: [u8; 8],
    }

    unsafe extern "C" fn h_retain(_: *mut c_void) {}
    unsafe extern "C" fn h_release(_: *mut c_void) {}
    unsafe extern "C" fn h_unmap(ctx: *mut c_void) {
        // SAFETY: `ctx` points to live `MapHarness`.
        let h = unsafe { &*(ctx as *const MapHarness) };
        h.unmaps.fetch_add(1, Ordering::AcqRel);
    }
    unsafe extern "C" fn h_map(
        ctx: *mut c_void,
        out_planes: *mut NvMappedPlane,
        _max_planes: u32,
        out_count: *mut u32,
    ) -> bool {
        // SAFETY: `ctx` points to live `MapHarness`.
        let h = unsafe { &*(ctx as *const MapHarness) };
        // SAFETY: `out_planes` has capacity 3 and `out_count` is a valid out pointer.
        unsafe {
            match h.mode {
                0 => {
                    // Wrong plane count (1 != frame.plane_count == 2)
                    *out_planes = NvMappedPlane {
                        data: h.buf.as_ptr(),
                        len: 4,
                        stride_bytes: 4,
                        pixel_stride: 1,
                        _pad: 0,
                    };
                    *out_count = 1;
                }
                1 => {
                    // Null data pointer with non-zero length
                    *out_planes = NvMappedPlane {
                        data: std::ptr::null(),
                        len: 4,
                        stride_bytes: 4,
                        pixel_stride: 1,
                        _pad: 0,
                    };
                    *out_planes.add(1) = NvMappedPlane {
                        data: h.buf.as_ptr(),
                        len: 4,
                        stride_bytes: 4,
                        pixel_stride: 2,
                        _pad: 0,
                    };
                    *out_count = 2;
                }
                2 => {
                    // Oversized len (> isize::MAX)
                    *out_planes = NvMappedPlane {
                        data: h.buf.as_ptr(),
                        len: (isize::MAX as usize) + 1,
                        stride_bytes: 4,
                        pixel_stride: 1,
                        _pad: 0,
                    };
                    *out_planes.add(1) = NvMappedPlane {
                        data: h.buf.as_ptr(),
                        len: 4,
                        stride_bytes: 4,
                        pixel_stride: 2,
                        _pad: 0,
                    };
                    *out_count = 2;
                }
                _ => {
                    // Valid: plane 0 empty (null allowed when len == 0), plane 1 normal
                    *out_planes = NvMappedPlane {
                        data: std::ptr::null(),
                        len: 0,
                        stride_bytes: 4,
                        pixel_stride: 1,
                        _pad: 0,
                    };
                    *out_planes.add(1) = NvMappedPlane {
                        data: h.buf.as_ptr(),
                        len: 4,
                        stride_bytes: 4,
                        pixel_stride: 2,
                        _pad: 0,
                    };
                    *out_count = 2;
                }
            }
        }
        true
    }

    for mode in 0u8..=3 {
        let harness = MapHarness {
            mode,
            unmaps: AtomicUsize::new(0),
            buf: [7u8; 8],
        };
        let raw = NvVideoFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count: 2,
            pixel_format: FramePixelFormat::Nv12 as u8,
            color_space: FrameColorSpace::Rec709 as u8,
            transfer: FrameTransfer::Srgb as u8,
            color_range: FrameColorRange::Video as u8,
            flags: NV_FRAME_FLAG_CPU_MAPPABLE,
            _pad0: 0,
            width: 4,
            height: 2,
            rotation_deg: 0,
            _pad1: 0,
            source_id: 1,
            timestamp_ns: 0,
            frame_seq: u64::from(mode),
            planes: [
                NvFramePlane { offset: 0, stride_bytes: 4, pixel_stride: 1, _pad: 0 },
                NvFramePlane { offset: 8, stride_bytes: 4, pixel_stride: 2, _pad: 0 },
                NvFramePlane::default(),
            ],
            backing_kind: FrameBackingKind::CpuBuffer as u8,
            _pad2: [0; 3],
            raw_handle: 0,
            aux_handle: 0,
            lease_ctx: (&harness as *const MapHarness).cast_mut().cast(),
            retain_fn: Some(h_retain),
            release_fn: Some(h_release),
            map_cpu_fn: Some(h_map),
            unmap_cpu_fn: Some(h_unmap),
            _reserved_ptr: std::ptr::null_mut(),
        };
        // SAFETY: `harness` outlives `lease`.
        let lease = unsafe { ExternalFrameLease::from_raw_owned(raw) }.unwrap();
        let mapped = lease.map_cpu();
        if mode < 3 {
            assert!(mapped.is_none(), "mode {mode} must be rejected");
            assert_eq!(
                harness.unmaps.load(Ordering::Acquire),
                1,
                "mode {mode} must invoke unmap_cpu_fn on rejection"
            );
        } else {
            let guard = mapped.expect("mode 3 valid");
            assert_eq!(guard.plane(0), Some(&[][..]));
            assert_eq!(guard.plane(1), Some(&[7, 7, 7, 7][..]));
            drop(guard);
            assert_eq!(harness.unmaps.load(Ordering::Acquire), 1);
        }
    }
}

#[test]
fn multithreaded_cpu_frame_backing_clone_map_and_drop_stress() {
    let base = ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: 16,
            height: 16,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(9),
            timestamp_ns: 42,
            frame_seq: 77,
            planes: [
                NvFramePlane { offset: 0, stride_bytes: 64, pixel_stride: 4, _pad: 0 },
                NvFramePlane::default(),
                NvFramePlane::default(),
            ],
        },
        vec![0x5Au8; 16 * 64].into_boxed_slice(),
    )
    .unwrap();
    let slot = Arc::new(LatestFrameSlot::new());
    let mut threads = Vec::new();
    for _ in 0..8 {
        let seed = base.clone();
        let slot = Arc::clone(&slot);
        threads.push(thread::spawn(move || {
            for _ in 0..2_000 {
                let c = seed.clone();
                {
                    let g = c.map_cpu().unwrap();
                    assert_eq!(g.plane(0).unwrap()[0], 0x5A);
                }
                slot.publish(c);
                if let Some(p) = slot.peek_latest() {
                    assert_eq!(p.frame().frame_seq, 77);
                }
                let _ = slot.take_latest();
            }
        }));
    }
    drop(base);
    for t in threads {
        t.join().unwrap();
    }
    slot.clear();
}
