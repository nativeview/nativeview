//! C ABI contract & zero-allocation tests for `NvRuntimeApi::set_leaf_measurer`.

use std::ffi::c_void;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{
    NvBufferSlice, NvLeafMeasureInput, NvRuntimeConfig, NvRuntimeStatus, NvSceneView,
    NvSizeConstraints, NvStrSlice, NvSurfaceMeasure, NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN,
    NV_MEASURE_FLAG_DRY_RUN, NV_RUNTIME_FLAG_HEADLESS,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Str};
use nativeview_tables::tables::{AlignItems, Layout};
use nativeview_test_support::count_allocs;

use super::get_api;

#[derive(NvTable)]
#[nv_table(name = "nv.test.custom_leaf", storage = "sparse", flags = "publish", priority = 80)]
#[allow(dead_code)]
struct CustomLeaf {
    #[effect(measure, paint)]
    label: Str,
    #[effect(measure)]
    height_px: u32,
}

unsafe extern "C" fn measure_custom_leaf(
    ctx: *mut c_void,
    input: *const NvLeafMeasureInput,
    out_w: *mut f32,
    out_h: *mut f32,
) -> u32 {
    if !ctx.is_null() {
        // SAFETY: tests pass either null or a pointer to a live stack-owned `AtomicUsize`.
        let calls = unsafe { &*(ctx.cast::<AtomicUsize>()) };
        calls.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: runtime invokes leaf measurer callbacks with a valid `NvLeafMeasureInput` pointer.
    let inp = unsafe { &*input };
    if (inp.flags & NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN) != 0 {
        return 0;
    }
    if inp.row_words.is_null() || inp.row_word_count < 3 {
        return 0;
    }
    // SAFETY: `row_words` is non-null and valid for `row_word_count` u32 words during this callback.
    let words = unsafe { std::slice::from_raw_parts(inp.row_words, inp.row_word_count as usize) };
    let (off, len) = (words[0] as usize, words[1] as usize);
    let mut text_w = 0.0f32;
    let mut text_h = 0.0f32;
    if let Some(mt) = inp.measure_text
        && len > 0
        && !inp.text_slab.ptr.is_null()
        && off + len <= inp.text_slab.len
    {
        let slice = NvStrSlice {
            // SAFETY: `off + len <= inp.text_slab.len` and `text_slab.ptr` is non-null.
            ptr: unsafe { inp.text_slab.ptr.add(off) },
            len,
        };
        // SAFETY: `measure_text` and `measure_text_ctx` are valid for the duration of this callback.
        unsafe {
            mt(
                inp.measure_text_ctx,
                slice,
                14.0,
                600,
                f32::INFINITY,
                &mut text_w,
                &mut text_h,
            )
        };
    }
    let h_px = words[2] as f32;
    // SAFETY: runtime provides valid writable `out_w` and `out_h` pointers.
    unsafe {
        *out_w = (text_w + 24.0).max(40.0);
        *out_h = h_px.max(text_h);
    }
    1
}

unsafe extern "C" fn measure_replacement_leaf(
    ctx: *mut c_void,
    input: *const NvLeafMeasureInput,
    out_w: *mut f32,
    out_h: *mut f32,
) -> u32 {
    if !ctx.is_null() {
        // SAFETY: tests pass either null or a pointer to a live stack-owned `AtomicUsize`.
        let calls = unsafe { &*(ctx.cast::<AtomicUsize>()) };
        calls.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: runtime invokes leaf measurer callbacks with a valid `NvLeafMeasureInput` pointer.
    let inp = unsafe { &*input };
    if (inp.flags & NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN) != 0 {
        return 0;
    }
    // Exercise invalid UTF-8 and oversized `NvStrSlice` guard inside `measure_text` trampoline.
    if let Some(mt) = inp.measure_text {
        let bad_utf8 = [0xFFu8, 0xFE];
        let mut bw = 9.0f32;
        let mut bh = 9.0f32;
        // SAFETY: `measure_text` validates UTF-8 safely before reading and writes `bw`/`bh`.
        unsafe {
            mt(
                inp.measure_text_ctx,
                NvStrSlice { ptr: bad_utf8.as_ptr(), len: bad_utf8.len() },
                14.0,
                400,
                f32::INFINITY,
                &mut bw,
                &mut bh,
            );
        }
        assert_eq!((bw, bh), (0.0, 0.0));

        let mut ow = 9.0f32;
        let mut oh = 9.0f32;
        // SAFETY: `measure_text` rejects oversized slice lengths before dereferencing `ptr`.
        unsafe {
            mt(
                inp.measure_text_ctx,
                NvStrSlice { ptr: bad_utf8.as_ptr(), len: usize::MAX },
                14.0,
                400,
                f32::INFINITY,
                &mut ow,
                &mut oh,
            );
        }
        assert_eq!((ow, oh), (0.0, 0.0));
    }
    // SAFETY: runtime provides valid writable `out_w` and `out_h` pointers.
    unsafe {
        *out_w = 111.0;
        *out_h = 55.0;
    }
    1
}

unsafe extern "C" fn count_wake(ctx: *mut c_void) {
    // SAFETY: registered with a pointer to a live stack-owned `AtomicUsize` cleared before destroy.
    let n = unsafe { &*(ctx.cast::<AtomicUsize>()) };
    n.fetch_add(1, Ordering::Relaxed);
}

#[test]
fn set_leaf_measurer_binds_dynamic_tables_measures_text_replaces_and_clears_cleanly() {
    let api = get_api();
    let cfg = NvRuntimeConfig {
        surface_id: 42,
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: `cfg` is a valid initialized `NvRuntimeConfig` pointer.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());

    // Reject zero table key.
    assert_eq!(
        // SAFETY: `h` is a live runtime handle owned by this thread.
        unsafe { (api.set_leaf_measurer)(h, 0, Some(measure_custom_leaf), std::ptr::null_mut()) },
        NvRuntimeStatus::InvalidArg.as_i32()
    );

    // Clearing an absent key must succeed without firing wake/intrinsic-size callbacks.
    let wakes = AtomicUsize::new(0);
    let intrinsic_invalidations = AtomicUsize::new(0);
    // SAFETY: `h` is live on the owner thread and callback contexts outlive their registrations.
    unsafe {
        assert_eq!(
            (api.set_wake_callback)(h, Some(count_wake), (&raw const wakes).cast_mut().cast()),
            NvRuntimeStatus::Ok.as_i32()
        );
        assert_eq!(
            (api.set_intrinsic_size_invalidated_callback)(
                h,
                Some(count_wake),
                (&raw const intrinsic_invalidations).cast_mut().cast(),
            ),
            NvRuntimeStatus::Ok.as_i32()
        );
        assert_eq!(
            (api.set_leaf_measurer)(h, CustomLeaf::KEY.0, None, std::ptr::null_mut()),
            NvRuntimeStatus::Ok.as_i32()
        );
    }
    assert_eq!(wakes.load(Ordering::Relaxed), 0);
    assert_eq!(intrinsic_invalidations.load(Ordering::Relaxed), 0);

    // Non-owner thread is rejected with `InvalidArg`.
    let raw_h = h as usize;
    let other_status = std::thread::spawn(move || {
        // SAFETY: `h` stays alive until this thread joins; cross-thread call tests owner check.
        unsafe {
            let api = get_api();
            (api.set_leaf_measurer)(
                raw_h as *mut c_void,
                CustomLeaf::KEY.0,
                Some(measure_custom_leaf),
                std::ptr::null_mut(),
            )
        }
    })
    .join()
    .expect("thread join");
    assert_eq!(other_status, NvRuntimeStatus::InvalidArg.as_i32());

    // Register BEFORE submitting any NV02 wire frame carrying the table.
    let calls = AtomicUsize::new(0);
    assert_eq!(
        // SAFETY: `h` is live on the owner thread and `calls` outlives the hook registration.
        unsafe {
            (api.set_leaf_measurer)(
                h,
                CustomLeaf::KEY.0,
                Some(measure_custom_leaf),
                (&raw const calls).cast_mut().cast(),
            )
        },
        NvRuntimeStatus::Ok.as_i32()
    );
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert_eq!(intrinsic_invalidations.load(Ordering::Relaxed), 1);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (leaf_id, parent_id) = {
        let mut tx = store.tx();
        let leaf = tx.create();
        let composite = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .align_items(AlignItems::FlexStart);
        tx.edit::<CustomLeaf>(leaf).label("Hello World").height_px(38);
        tx.edit::<CustomLeaf>(composite).label("Ignored").height_px(38);
        tx.edit::<Layout>(child)
            .width(Length::points(22.0))
            .height(Length::points(14.0));
        tx.set_children(composite, &[child]);
        tx.set_children(NodeId::ROOT, &[leaf, composite]);
        tx.commit_into(&mut changes);
        (leaf, composite)
    };
    let mut nv02 = Vec::new();
    WireEncoder::default().encode_full(&store, &mut nv02);

    let mut view = NvSceneView::default();
    // SAFETY: `h` is live, `nv02` is valid, and `view.rects` stays valid until `scene_release`.
    unsafe {
        assert_eq!(
            (api.submit_nv02)(h, NvBufferSlice::from_slice(&nv02)),
            NvRuntimeStatus::Ok.as_i32()
        );
        assert_eq!((api.scene_acquire)(h, &mut view), NvRuntimeStatus::Ok.as_i32());
        let rects = std::slice::from_raw_parts(view.rects, view.node_capacity as usize);
        let lr = rects[leaf_id.index()];
        let cr = rects[parent_id.index()];
        assert!(lr.width > 40.0 && (lr.height - 38.0).abs() < 0.01, "leaf rect={lr:?}");
        assert!(
            (cr.width - 22.0).abs() < 0.01 && (cr.height - 14.0).abs() < 0.01,
            "composite rect={cr:?}"
        );
        assert_eq!((api.scene_release)(h), NvRuntimeStatus::Ok.as_i32());
    }
    assert!(calls.load(Ordering::Relaxed) >= 1);

    // `measure_surface` dry-run honors the registered leaf measurer.
    let mut measure_out = NvSurfaceMeasure::default();
    let constraints = NvSizeConstraints {
        min_w: 0.0,
        max_w: 400.0,
        min_h: 0.0,
        max_h: 300.0,
    };
    // SAFETY: `h`, `constraints`, and `measure_out` are valid pointers on the owner thread.
    unsafe {
        assert_eq!(
            (api.measure_surface)(h, &constraints, NV_MEASURE_FLAG_DRY_RUN, &mut measure_out),
            NvRuntimeStatus::Ok.as_i32()
        );
    }
    assert!(measure_out.width >= 40.0 && measure_out.height >= 38.0, "measure={measure_out:?}");

    // Replacing the hook stops calling the old callback and installs the new dimensions.
    let calls_before_replace = calls.load(Ordering::Relaxed);
    let replacement_calls = AtomicUsize::new(0);
    let mut changed = 0u32;
    // SAFETY: `h` is live on the owner thread, `replacement_calls` outlives its registration, and
    // `view.rects` stays valid until `scene_release`.
    unsafe {
        assert_eq!(
            (api.set_leaf_measurer)(
                h,
                CustomLeaf::KEY.0,
                Some(measure_replacement_leaf),
                (&raw const replacement_calls).cast_mut().cast(),
            ),
            NvRuntimeStatus::Ok.as_i32()
        );
        assert_eq!((api.tick)(h, 0.0, &mut changed), NvRuntimeStatus::Ok.as_i32());
        assert_eq!(changed, 1);
        assert_eq!((api.scene_acquire)(h, &mut view), NvRuntimeStatus::Ok.as_i32());
        let rects = std::slice::from_raw_parts(view.rects, view.node_capacity as usize);
        let lr = rects[leaf_id.index()];
        assert!((lr.width - 111.0).abs() < 0.01 && (lr.height - 55.0).abs() < 0.01, "replaced={lr:?}");
        assert_eq!((api.scene_release)(h), NvRuntimeStatus::Ok.as_i32());
    }
    assert_eq!(calls.load(Ordering::Relaxed), calls_before_replace);
    assert!(replacement_calls.load(Ordering::Relaxed) >= 1);

    // Clearing with NULL unregisters and collapses the unstyled leaf back to 0x0 on next tick.
    // SAFETY: `h` is live on the owner thread and destroyed once at the end after clearing callbacks.
    unsafe {
        assert_eq!(
            (api.set_leaf_measurer)(h, CustomLeaf::KEY.0, None, std::ptr::null_mut()),
            NvRuntimeStatus::Ok.as_i32()
        );
        assert_eq!((api.tick)(h, 0.0, &mut changed), NvRuntimeStatus::Ok.as_i32());
        assert_eq!(changed, 1);
        assert_eq!((api.scene_acquire)(h, &mut view), NvRuntimeStatus::Ok.as_i32());
        let rects = std::slice::from_raw_parts(view.rects, view.node_capacity as usize);
        assert_eq!(rects[leaf_id.index()].height, 0.0);
        assert_eq!((api.scene_release)(h), NvRuntimeStatus::Ok.as_i32());
        assert_eq!((api.set_wake_callback)(h, None, std::ptr::null_mut()), NvRuntimeStatus::Ok.as_i32());
        assert_eq!(
            (api.set_intrinsic_size_invalidated_callback)(h, None, std::ptr::null_mut()),
            NvRuntimeStatus::Ok.as_i32()
        );
        (api.destroy)(h);
    }
}

#[test]
fn set_leaf_measurer_rejects_headless_surface() {
    let api = get_api();
    let cfg = NvRuntimeConfig {
        surface_id: 43,
        width: 0.0,
        height: 0.0,
        scale_factor: 1.0,
        flags: NV_RUNTIME_FLAG_HEADLESS,
        _reserved: 0,
    };
    // SAFETY: `cfg` is a valid initialized `NvRuntimeConfig` pointer.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());
    assert_eq!(
        // SAFETY: `h` is a live runtime handle owned by this thread.
        unsafe {
            (api.set_leaf_measurer)(h, CustomLeaf::KEY.0, Some(measure_custom_leaf), std::ptr::null_mut())
        },
        NvRuntimeStatus::Unsupported.as_i32()
    );
    // SAFETY: `h` was returned by `api.create` and is destroyed once here.
    unsafe { (api.destroy)(h) };
}

#[test]
fn set_leaf_measurer_steady_state_relayout_is_zero_alloc() {
    // Positive control: prove `CountingAlloc` detects allocations on this thread.
    let (_, probe_allocs) = count_allocs(|| black_box(Vec::<u64>::with_capacity(16)));
    assert!(probe_allocs >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let api = get_api();
    let cfg = NvRuntimeConfig {
        surface_id: 44,
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: `cfg` is a valid initialized `NvRuntimeConfig` pointer.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());
    assert_eq!(
        // SAFETY: `h` is live on the owner thread and ctx is null.
        unsafe {
            (api.set_leaf_measurer)(h, CustomLeaf::KEY.0, Some(measure_custom_leaf), std::ptr::null_mut())
        },
        NvRuntimeStatus::Ok.as_i32()
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let leaf_id = {
        let mut tx = store.tx();
        let leaf = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .align_items(AlignItems::FlexStart);
        tx.edit::<CustomLeaf>(leaf).label("Steady").height_px(32);
        tx.set_children(NodeId::ROOT, &[leaf]);
        tx.commit_into(&mut changes);
        leaf
    };
    let mut enc = WireEncoder::default();
    let mut frame_a = Vec::new();
    let mut frame_b = Vec::new();
    enc.encode(&store, &changes, &mut frame_a);
    // SAFETY: `h` is live and `frame_a` is a valid NV02 slice.
    unsafe {
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&frame_a)), NvRuntimeStatus::Ok.as_i32());
    }

    // Prepare two alternating NV02 delta frames outside the measured zero-alloc region.
    {
        let mut tx = store.tx();
        tx.edit::<CustomLeaf>(leaf_id).height_px(48);
        tx.commit_into(&mut changes);
    }
    frame_a.clear();
    enc.encode(&store, &changes, &mut frame_a);
    {
        let mut tx = store.tx();
        tx.edit::<CustomLeaf>(leaf_id).height_px(32);
        tx.commit_into(&mut changes);
    }
    frame_b.clear();
    enc.encode(&store, &changes, &mut frame_b);

    // Warm up internal publish/layout scratch buffers once with both deltas.
    let mut view = NvSceneView::default();
    for buf in [&frame_a, &frame_b] {
        // SAFETY: `h` is live and `scene_acquire`/`scene_release` are paired on the owner thread.
        unsafe {
            assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(buf)), NvRuntimeStatus::Ok.as_i32());
            assert_eq!((api.scene_acquire)(h, &mut view), NvRuntimeStatus::Ok.as_i32());
            assert_eq!((api.scene_release)(h), NvRuntimeStatus::Ok.as_i32());
        }
    }

    // Measure 16 steady-state leaf-measurer relayout + scene_acquire/release cycles: strictly 0 allocs.
    let (_, allocs) = count_allocs(|| {
        for i in 0..16u32 {
            let (buf, want_h) = if i % 2 == 0 { (&frame_a, 48.0f32) } else { (&frame_b, 32.0f32) };
            // SAFETY: `h` is live, `buf` is valid, and `view.rects` stays valid until `scene_release`.
            unsafe {
                assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(buf)), NvRuntimeStatus::Ok.as_i32());
                assert_eq!((api.scene_acquire)(h, &mut view), NvRuntimeStatus::Ok.as_i32());
                let rects = std::slice::from_raw_parts(view.rects, view.node_capacity as usize);
                assert!((rects[leaf_id.index()].height - want_h).abs() < 0.01);
                assert_eq!((api.scene_release)(h), NvRuntimeStatus::Ok.as_i32());
            }
        }
    });
    assert_eq!(allocs, 0, "steady-state C ABI leaf-measurer relayout must perform 0 heap allocations");
    // SAFETY: `h` was returned by `api.create` and is destroyed once here.
    unsafe { (api.destroy)(h) };
}
