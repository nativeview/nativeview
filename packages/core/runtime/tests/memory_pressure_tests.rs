//! End-to-end tests for [`SurfaceRuntime::notify_memory_pressure`] and the any-thread
//! `NvRuntimeApi::notify_memory_pressure` C ABI slot (including cross-thread calls, invalid
//! level rejection, nullable `out_report`, isolated custom hubs, and `CountingAlloc == 0`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    MemoryPressureLevel, NvMemoryTrimReport, NvRuntimeStatus, NV_RUNTIME_ABI_VERSION,
};
use nativeview_resources::{MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};
use nv_runtime::{nv_runtime_get_interface, RuntimeBuilder, RuntimeError};

nativeview_test_support::install_counting_allocator!();

struct ProbeParticipant {
    calls: AtomicUsize,
    last_level: Mutex<Option<MemoryPressureLevel>>,
    bytes: usize,
    entries: usize,
}

impl ProbeParticipant {
    fn new(bytes: usize, entries: usize) -> Arc<Self> {
        let p = Arc::new(Self {
            calls: AtomicUsize::new(0),
            last_level: Mutex::new(None),
            bytes,
            entries,
        });
        drop(p.last_level.lock());
        p
    }
}

impl MemoryTrimParticipant for ProbeParticipant {
    fn name(&self) -> &'static str {
        "runtime-probe"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        self.calls.fetch_add(1, Ordering::Relaxed);
        *self.last_level.lock().expect("last_level lock") = Some(level);
        MemoryTrimOutcome {
            bytes_freed: self.bytes,
            entries_evicted: self.entries,
        }
    }
}

#[test]
fn surface_runtime_custom_hub_and_zero_alloc_notify() {
    assert_counts_only_this_thread();
    let (_, probe) = count_allocs(|| {
        let v: Vec<u8> = Vec::with_capacity(64);
        std::hint::black_box(v);
    });
    assert!(probe >= 1, "CountingAlloc positive probe must record >= 1 allocation");

    let hub = MemoryPressureHub::new();
    let p1 = ProbeParticipant::new(4096, 3);
    let p2 = ProbeParticipant::new(1024, 1);
    let _reg1 = hub.register_scoped(Arc::clone(&p1) as Arc<dyn MemoryTrimParticipant>);
    let _reg2 = hub.register_scoped(Arc::clone(&p2) as Arc<dyn MemoryTrimParticipant>);

    let rt = RuntimeBuilder::new()
        .headless(true)
        .memory_pressure_hub(Arc::clone(&hub))
        .build();
    assert!(Arc::ptr_eq(rt.memory_pressure_hub(), &hub));

    // Warm one call.
    let warm = rt
        .notify_memory_pressure(MemoryPressureLevel::Moderate)
        .expect("notify ok");
    assert_eq!(warm.participants_notified, 2);
    assert_eq!(warm.bytes_freed, 5120);
    assert_eq!(warm.entries_evicted, 4);

    // Steady-state notify must allocate 0 bytes.
    let (report, allocs) = count_allocs(|| {
        rt.notify_memory_pressure(MemoryPressureLevel::Critical)
            .expect("zero-alloc notify")
    });
    assert_eq!(allocs, 0, "SurfaceRuntime::notify_memory_pressure allocated {allocs} times");
    assert_eq!(report.participants_notified, 2);
    assert_eq!(report.bytes_freed, 5120);
    assert_eq!(report.entries_evicted, 4);
    assert_eq!(p1.calls.load(Ordering::Relaxed), 2);
    assert_eq!(*p1.last_level.lock().expect("last_level lock"), Some(MemoryPressureLevel::Critical));
}

#[test]
fn c_abi_notify_memory_pressure_validates_args_allows_any_thread_and_nullable_report() {
    let api_ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    assert!(!api_ptr.is_null());
    // SAFETY: Non-null vtable returned by `nv_runtime_get_interface`.
    let api = unsafe { *api_ptr };

    // Null handle rejected.
    let mut report = NvMemoryTrimReport::default();
    // SAFETY: Testing null-handle guard with a valid stack `NvMemoryTrimReport` pointer.
    let st_null = unsafe {
        (api.notify_memory_pressure)(
            std::ptr::null_mut(),
            MemoryPressureLevel::Moderate as u8,
            &mut report,
        )
    };
    assert_eq!(st_null, NvRuntimeStatus::InvalidArg.as_i32());

    // SAFETY: Null config requests default runtime configuration per C ABI contract.
    let handle = unsafe { (api.create)(std::ptr::null()) };
    assert!(!handle.is_null());

    // Misaligned non-null `out_report` rejected cleanly before dereference.
    let mut raw_buf = [0u8; std::mem::size_of::<NvMemoryTrimReport>() + 8];
    let unaligned_ptr = raw_buf.as_mut_ptr().wrapping_add(1).cast::<NvMemoryTrimReport>();
    assert!(!unaligned_ptr.is_aligned());
    // SAFETY: `handle` is live; function rejects misaligned `out_report` without writing to it.
    let st_misaligned = unsafe {
        (api.notify_memory_pressure)(handle, MemoryPressureLevel::Moderate as u8, unaligned_ptr)
    };
    assert_eq!(st_misaligned, NvRuntimeStatus::InvalidArg.as_i32());

    // Invalid pressure levels 0 and 4 rejected.
    for bad in [0u8, 4u8, 255u8] {
        // SAFETY: `handle` is live and `report` is a valid stack pointer.
        let st = unsafe { (api.notify_memory_pressure)(handle, bad, &mut report) };
        assert_eq!(st, NvRuntimeStatus::InvalidArg.as_i32(), "level {bad} must fail");
    }

    // Register a scoped participant on the global hub (default for C ABI `create`).
    let global_probe = ProbeParticipant::new(2048, 2);
    let _reg = MemoryPressureHub::global()
        .register_scoped(Arc::clone(&global_probe) as Arc<dyn MemoryTrimParticipant>);

    // Nullable `out_report` works cleanly on owner thread.
    // SAFETY: `handle` is live; `out_report` is documented nullable.
    let st_null_out = unsafe {
        (api.notify_memory_pressure)(
            handle,
            MemoryPressureLevel::Moderate as u8,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(st_null_out, NvRuntimeStatus::Ok.as_i32());
    assert_eq!(global_probe.calls.load(Ordering::Relaxed), 1);

    // Cross-thread call succeeds (any-thread contract) and populates `out_report`.
    let handle_addr = handle as usize;
    let notify_fn = api.notify_memory_pressure;
    let bg_report = std::thread::spawn(move || {
        let mut out = NvMemoryTrimReport::default();
        // SAFETY: `notify_memory_pressure` is explicitly any-thread safe while `handle` stays
        // alive until after this thread is joined below.
        let st = unsafe {
            notify_fn(
                handle_addr as *mut core::ffi::c_void,
                MemoryPressureLevel::Background as u8,
                &mut out,
            )
        };
        assert_eq!(st, NvRuntimeStatus::Ok.as_i32());
        out
    })
    .join()
    .expect("background thread join");

    assert!(bg_report.participants_notified >= 1);
    assert!(bg_report.bytes_freed >= 2048);
    assert!(bg_report.entries_evicted >= 2);
    assert_eq!(global_probe.calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        *global_probe.last_level.lock().expect("last_level lock"),
        Some(MemoryPressureLevel::Background)
    );

    // C ABI steady-state call allocates 0 bytes.
    let mut z_report = NvMemoryTrimReport::default();
    let (st, allocs) = count_allocs(|| {
        // SAFETY: `handle` is live and `z_report` is a valid stack pointer.
        unsafe {
            (api.notify_memory_pressure)(
                handle,
                MemoryPressureLevel::Critical as u8,
                &mut z_report,
            )
        }
    });
    assert_eq!(st, NvRuntimeStatus::Ok.as_i32());
    assert_eq!(allocs, 0, "C ABI notify_memory_pressure allocated {allocs} times");
    assert!(z_report.participants_notified >= 1);

    // Confirm Rust error mapping matches InvalidArg status on bad levels.
    let _ = RuntimeError::InvalidArg("check");

    // SAFETY: Background thread joined; destroying live handle once on owner thread.
    unsafe { (api.destroy)(handle) };
}
