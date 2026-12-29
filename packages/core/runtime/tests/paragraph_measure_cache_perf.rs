//! Headless benchmark & `CountingAlloc` regression test for Slice 3:
//! Bounded 0-alloc content-keyed `ParagraphMeasureCache` in `HostParagraphMeasurer`.

nativeview_test_support::install_counting_allocator!();

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use nativeview_abi::{
    FrameId, NodeId, NvRuntimeHandle, NvTextParagraphView, SurfaceId, ValidatedEvents,
    NV_RUNTIME_ABI_VERSION,
};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout, TextContent, Typography};
use nativeview_test_support::count_allocs;
use nv_runtime::{nv_runtime_get_interface, AppFrame, RuntimeApp, SurfaceRuntime};

unsafe extern "C" fn counting_host_measure(
    ctx: *mut c_void,
    paragraph: *const NvTextParagraphView,
    max_width: f32,
    out_w: *mut f32,
    out_h: *mut f32,
) {
    // SAFETY: `ctx` points to an `AtomicUsize` living for the duration of the test.
    let counter = unsafe { &*(ctx as *const AtomicUsize) };
    counter.fetch_add(1, Ordering::Relaxed);
    // SAFETY: `paragraph`, `out_w`, `out_h` are valid pointers passed by `HostParagraphMeasurer`.
    let view = unsafe { &*paragraph };
    let w = (view.text.len as f32 * 8.0).min(max_width);
    let h = if max_width.is_finite() && max_width > 0.0 {
        ((view.text.len as f32 * 8.0) / max_width).ceil().max(1.0) * 18.0
    } else {
        18.0
    };
    // SAFETY: `out_w` and `out_h` are valid writable pointers supplied by `HostParagraphMeasurer`.
    unsafe {
        *out_w = w;
        *out_h = h;
    }
}

struct RepeatedTextApp {
    store: NodeStore,
    changes: ChangeSet,
    initial_pending: bool,
    relayout_pending: bool,
    width_toggle: bool,
}

impl RepeatedTextApp {
    fn new(node_count: usize, distinct_labels: usize) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.set(NodeId::ROOT, Layout::WIDTH, Length::points(600.0));
        tx.set(NodeId::ROOT, Layout::HEIGHT, Length::points(2000.0));
        tx.set(NodeId::ROOT, Layout::FLEX_DIRECTION, FlexDirection::Column);

        for i in 0..node_count {
            let n = tx.create();
            let label = format!("Repeated item label #{:02}", i % distinct_labels);
            tx.set_str(n, TextContent::TEXT, &label);
            tx.set(n, Typography::FONT_SIZE, 14.0);
            tx.append_child(NodeId::ROOT, n);
        }
        tx.commit_into(&mut changes);
        Self {
            store,
            changes,
            initial_pending: true,
            relayout_pending: false,
            width_toggle: false,
        }
    }
}

impl RuntimeApp for RepeatedTextApp {
    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn poll_async_work(&mut self) -> bool {
        self.initial_pending || self.relayout_pending
    }

    fn render_frame(&mut self, _frame: FrameId) -> AppFrame<'_> {
        if self.initial_pending {
            self.initial_pending = false;
            return AppFrame::Direct {
                changes: &self.changes,
            };
        }
        if self.relayout_pending {
            self.relayout_pending = false;
            self.width_toggle = !self.width_toggle;
            let mut tx = self.store.tx();
            tx.set(
                NodeId::ROOT,
                Layout::WIDTH,
                Length::points(if self.width_toggle { 599.0 } else { 600.0 }),
            );
            tx.commit_into(&mut self.changes);
            return AppFrame::Direct {
                changes: &self.changes,
            };
        }
        AppFrame::Clean
    }
}

#[test]
fn host_paragraph_measurer_caches_repeated_probes_with_zero_alloc_hits() {
    const NODES: usize = 1_000;
    const DISTINCT: usize = 20;

    let ffi_calls = Box::new(AtomicUsize::new(0));
    let ffi_ptr = (&*ffi_calls as *const AtomicUsize) as *mut c_void;

    let iface = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    assert!(!iface.is_null(), "nv_runtime_get_interface returned null");
    let mut rt = SurfaceRuntime::new(
        SurfaceId::ROOT,
        Viewport {
            width: 600.0,
            height: 2000.0,
            scale_factor: 1.0,
        },
    );
    let handle: NvRuntimeHandle = (&mut rt as *mut SurfaceRuntime).cast();
    // SAFETY: `handle` is a live `SurfaceRuntime` pointer and `ffi_ptr` outlives `rt`.
    let rc = unsafe {
        ((*iface).set_paragraph_measurer)(handle, Some(counting_host_measure), None, ffi_ptr)
    };
    assert_eq!(rc, 0, "set_paragraph_measurer failed");

    rt.attach_app(Box::new(RepeatedTextApp::new(NODES, DISTINCT)))
        .expect("attach");

    let t0 = Instant::now();
    let _ = rt.tick(0.016).expect("initial layout tick");
    let initial_elapsed = t0.elapsed();
    let calls_initial = ffi_calls.load(Ordering::Relaxed);

    // Without caching, 1,000 text nodes trigger 1,000..3,000+ FFI calls.
    // With 20 distinct labels and <= 3 Taffy probes per label, FFI calls must stay <= DISTINCT * 4.
    assert!(
        calls_initial > 0 && calls_initial <= DISTINCT * 4,
        "expected <= {} FFI calls for {NODES} nodes with {DISTINCT} distinct labels, got {calls_initial}",
        DISTINCT * 4,
    );

    // Re-trigger viewport width flip back and forth (same 600px width already cached!) and verify
    // cache hits do 0 allocations and 0 extra FFI calls on cached width.
    let _ = rt
        .set_viewport(Viewport {
            width: 500.0,
            height: 2000.0,
            scale_factor: 1.0,
        })
        .expect("set_viewport 500");
    let _ = rt.tick(0.016).expect("tick 500");
    let calls_after_500 = ffi_calls.load(Ordering::Relaxed);

    let t_cached = Instant::now();
    let (_, allocs) = count_allocs(|| {
        let _ = rt
            .set_viewport(Viewport {
                width: 600.0,
                height: 2000.0,
                scale_factor: 1.0,
            })
            .expect("set_viewport 600");
        let _ = rt.tick(0.016).expect("tick 600");
    });
    let cached_elapsed = t_cached.elapsed();
    let calls_after_cached = ffi_calls.load(Ordering::Relaxed);

    assert_eq!(
        calls_after_cached, calls_after_500,
        "returning to already-cached width must produce 0 new FFI calls"
    );
    assert_eq!(
        allocs, 0,
        "cached paragraph layout pass must perform 0 heap allocations (got {allocs})"
    );

    // Changing DPR (`scale_factor`) must clear the cache so re-measuring an already-cached width
    // (500.0) invokes the host measurer at the new DPI.
    let _ = rt
        .set_viewport(Viewport {
            width: 500.0,
            height: 2000.0,
            scale_factor: 2.0,
        })
        .expect("set_viewport 2x");
    let _ = rt.tick(0.016).expect("tick 2x");
    let calls_after_dpr = ffi_calls.load(Ordering::Relaxed);
    assert!(
        calls_after_dpr > calls_after_cached,
        "scale_factor change must clear cache and invoke host measurer"
    );

    eprintln!(
        "[bench:slice3] {NODES} text nodes ({DISTINCT} distinct): initial={:.2}ms ({calls_initial} FFI calls vs >= {NODES} uncached), cached_resize={:.2}ms (0 FFI calls, 0 allocs)",
        initial_elapsed.as_secs_f64() * 1000.0,
        cached_elapsed.as_secs_f64() * 1000.0,
    );

    // Clear measurer before `ffi_calls` drops.
    // SAFETY: `iface` and `handle` are live; clearing callbacks before `ffi_calls` drops.
    unsafe {
        let _ = ((*iface).set_paragraph_measurer)(handle, None, None, core::ptr::null_mut());
    }
}
