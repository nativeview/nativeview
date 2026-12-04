//! End-to-end Rust + C ABI + zero-allocation tests for `SurfaceRuntime::traverse_focus`,
//! `RuntimeBuilder::focus_traversal_policy`, `SurfaceRuntime::set_focus_traversal_policy`, and
//! `NvRuntimeApi::focus_traverse`.

use nativeview_abi::{
    FocusMove, NodeId, NvBufferSlice, NvRuntimeConfig, NvRuntimeStatus, SurfaceId,
    NV_FOCUS_DIR_FIRST, NV_FOCUS_DIR_LAST, NV_FOCUS_DIR_NEXT, NV_FOCUS_DIR_PREV,
    NV_FOCUS_TRAVERSE_NONE, NV_FOCUS_TRAVERSE_NO_WRAP, NV_FOCUS_TRAVERSE_OUT_SCROLLED,
    NV_FOCUS_TRAVERSE_OUT_TRAPPED, NV_FOCUS_TRAVERSE_OUT_WRAPPED,
    NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW, NV_RUNTIME_ABI_VERSION,
};
use nativeview_engine::Viewport;
use nativeview_layout::{
    FocusTraversalCtx, FocusTraversalOutcome, FocusTraversalPolicy, FocusTraverseFlags,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, FlexDirection, Interaction, Layout, Overflow,
    Overlay, OverlayFlags, OverlayLayer, Scroll, Visual,
};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime, nv_runtime_get_interface};

nativeview_test_support::install_counting_allocator!();
use nativeview_test_support::count_allocs;

fn build_nv02_scene(with_modal: bool) -> (Vec<u8>, NodeId, NodeId, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (a, b, modal_btn) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(scroller);

        let a = tx.create();
        tx.edit::<Layout>(a)
            .width(Length::points(180.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(a).focusable(true);

        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(180.0))
            .height(Length::points(260.0))
            .flex_shrink(0.0);

        let b = tx.create();
        tx.edit::<Layout>(b)
            .width(Length::points(180.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(b).focusable(true);

        tx.set_children(scroller, &[a, spacer, b]);

        let modal_btn = if with_modal {
            let modal = tx.create();
            tx.edit::<Layout>(modal)
                .width(Length::points(180.0))
                .height(Length::points(120.0));
            tx.edit::<Overlay>(modal)
                .layer(OverlayLayer::Modal)
                .options(OverlayFlags::OPEN);
            let m = tx.create();
            tx.edit::<Layout>(m)
                .width(Length::points(80.0))
                .height(Length::points(40.0));
            tx.edit::<Interaction>(m).focusable(true);
            tx.set_children(modal, &[m]);
            tx.set_children(NodeId::ROOT, &[scroller, modal]);
            m
        } else {
            tx.set_children(NodeId::ROOT, &[scroller]);
            NodeId::NULL
        };

        tx.commit_into(&mut changes);
        (a, b, modal_btn)
    };
    let mut bytes = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut bytes);
    (bytes, a, b, modal_btn)
}

struct FixedTargetPolicy(NodeId);

impl FocusTraversalPolicy for FixedTargetPolicy {
    fn traverse(
        &mut self,
        _ctx: &mut FocusTraversalCtx<'_>,
        _current: Option<NodeId>,
        _direction: FocusMove,
        _flags: FocusTraverseFlags,
    ) -> FocusTraversalOutcome {
        FocusTraversalOutcome {
            target: Some(self.0),
            trapped: false,
            scrolled: false,
            wrapped: false,
        }
    }
}

#[test]
fn builder_setter_and_headless_runtime_traverse_focus() {
    let (bytes, a, b, _) = build_nv02_scene(false);

    // Headless surface returns empty outcome without error.
    let mut headless = RuntimeBuilder::new().headless(true).build();
    headless
        .set_focus_traversal_policy(Box::new(FixedTargetPolicy(a)))
        .expect("headless setter ok");
    assert_eq!(
        headless
            .traverse_focus(None, FocusMove::Next, FocusTraverseFlags::NONE)
            .expect("headless traverse ok"),
        FocusTraversalOutcome::default()
    );

    // RuntimeBuilder installs custom policy.
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .focus_traversal_policy(Box::new(FixedTargetPolicy(b)))
        .build();
    rt.submit_nv02(&bytes).expect("submit");
    rt.tick(0.0).expect("tick");
    assert_eq!(
        rt.traverse_focus(None, FocusMove::Next, FocusTraverseFlags::NONE)
            .expect("traverse")
            .target,
        Some(b)
    );

    // Runtime setter swaps policy live.
    rt.set_focus_traversal_policy(Box::new(FixedTargetPolicy(a)))
        .expect("set policy");
    assert_eq!(
        rt.traverse_focus(None, FocusMove::Next, FocusTraverseFlags::NONE)
            .expect("traverse")
            .target,
        Some(a)
    );
}

#[test]
fn c_abi_focus_traverse_validates_args_owner_thread_and_scrolls() {
    let api_ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    assert!(!api_ptr.is_null());
    // SAFETY: `nv_runtime_get_interface` returns a static `NvRuntimeApi` vtable for matching ABI version.
    let api = unsafe { &*api_ptr };

    let cfg = NvRuntimeConfig {
        surface_id: 1,
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: `cfg` is a valid initialized `NvRuntimeConfig`; returned handle is destroyed below.
    let handle = unsafe { (api.create)(&cfg) };
    assert!(!handle.is_null());

    let (bytes, a, b, _) = build_nv02_scene(false);
    let slice = NvBufferSlice {
        ptr: bytes.as_ptr(),
        len: bytes.len(),
    };
    // SAFETY: `handle` is live on the owner thread and `slice` borrows `bytes` for the call.
    let st_submit = unsafe { (api.submit_nv02)(handle, slice) };
    assert_eq!(st_submit, NvRuntimeStatus::Ok as i32);
    let mut changed = 0u32;
    // SAFETY: `handle` is live on the owner thread and `changed` is a valid out slot.
    let st_tick = unsafe { (api.tick)(handle, 0.0, &mut changed) };
    assert_eq!(st_tick, NvRuntimeStatus::Ok as i32);

    let call = |h, cur, dir, flags, out_t: *mut NodeId, out_f: *mut u32| -> i32 {
        // SAFETY: Every caller below passes either null (tested for rejection/optionality) or stack slots.
        unsafe { (api.focus_traverse)(h, cur, dir, flags, out_t, out_f) }
    };

    // Validation errors: null handle, null out_target, invalid direction, unknown flags.
    let mut target = NodeId::NULL;
    let mut out_flags = 0u32;
    assert_eq!(
        call(
            std::ptr::null_mut(),
            NodeId::NULL,
            NV_FOCUS_DIR_NEXT,
            NV_FOCUS_TRAVERSE_NONE,
            &mut target,
            &mut out_flags,
        ),
        NvRuntimeStatus::InvalidArg as i32
    );
    assert_eq!(
        call(
            handle,
            NodeId::NULL,
            NV_FOCUS_DIR_NEXT,
            NV_FOCUS_TRAVERSE_NONE,
            std::ptr::null_mut(),
            &mut out_flags,
        ),
        NvRuntimeStatus::InvalidArg as i32
    );
    assert_eq!(
        call(
            handle,
            NodeId::NULL,
            99,
            NV_FOCUS_TRAVERSE_NONE,
            &mut target,
            &mut out_flags,
        ),
        NvRuntimeStatus::InvalidArg as i32
    );
    assert_eq!(
        call(
            handle,
            NodeId::NULL,
            NV_FOCUS_DIR_NEXT,
            1 << 16,
            &mut target,
            &mut out_flags,
        ),
        NvRuntimeStatus::InvalidArg as i32
    );

    // Owner-thread check fails off the creating thread.
    let raw_addr = handle as usize;
    let focus_fn = api.focus_traverse;
    let off_thread_status = std::thread::spawn(move || {
        let mut t = NodeId::NULL;
        let mut f = 0u32;
        // SAFETY: Handle remains live until `join()` completes; runtime rejects cross-thread call.
        unsafe {
            focus_fn(
                raw_addr as *mut std::ffi::c_void,
                NodeId::NULL,
                NV_FOCUS_DIR_NEXT,
                NV_FOCUS_TRAVERSE_NONE,
                &mut t,
                &mut f,
            )
        }
    })
    .join()
    .expect("join");
    assert_eq!(off_thread_status, NvRuntimeStatus::InvalidArg as i32);

    // Normal traversal + SCROLL_INTO_VIEW + optional null out_flags.
    assert_eq!(
        call(
            handle,
            NodeId::NULL,
            NV_FOCUS_DIR_FIRST,
            NV_FOCUS_TRAVERSE_NONE,
            &mut target,
            std::ptr::null_mut(),
        ),
        NvRuntimeStatus::Ok as i32
    );
    assert_eq!(target, a);

    assert_eq!(
        call(
            handle,
            a,
            NV_FOCUS_DIR_NEXT,
            NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
            &mut target,
            &mut out_flags,
        ),
        NvRuntimeStatus::Ok as i32
    );
    assert_eq!(target, b);
    assert_ne!(out_flags & NV_FOCUS_TRAVERSE_OUT_SCROLLED, 0);

    // Wrapping + NO_WRAP flags.
    assert_eq!(
        call(
            handle,
            b,
            NV_FOCUS_DIR_NEXT,
            NV_FOCUS_TRAVERSE_NO_WRAP,
            &mut target,
            &mut out_flags,
        ),
        NvRuntimeStatus::Ok as i32
    );
    assert_eq!(target, NodeId::NULL);
    assert_eq!(out_flags, 0);

    assert_eq!(
        call(
            handle,
            b,
            NV_FOCUS_DIR_NEXT,
            NV_FOCUS_TRAVERSE_NONE,
            &mut target,
            &mut out_flags,
        ),
        NvRuntimeStatus::Ok as i32
    );
    assert_eq!(target, a);
    assert_ne!(out_flags & NV_FOCUS_TRAVERSE_OUT_WRAPPED, 0);

    // Modal traps and ignores NO_WRAP.
    let (modal_bytes, _, _, modal_btn) = build_nv02_scene(true);
    let m_slice = NvBufferSlice {
        ptr: modal_bytes.as_ptr(),
        len: modal_bytes.len(),
    };
    // SAFETY: `handle` is live on the owner thread and `m_slice` borrows `modal_bytes`.
    let st_modal = unsafe { (api.submit_nv02)(handle, m_slice) };
    assert_eq!(st_modal, NvRuntimeStatus::Ok as i32);
    // SAFETY: `handle` is live on the owner thread and `changed` is a valid out slot.
    let st_modal_tick = unsafe { (api.tick)(handle, 0.0, &mut changed) };
    assert_eq!(st_modal_tick, NvRuntimeStatus::Ok as i32);
    assert_eq!(
        call(
            handle,
            modal_btn,
            NV_FOCUS_DIR_LAST,
            NV_FOCUS_TRAVERSE_NO_WRAP,
            &mut target,
            &mut out_flags,
        ),
        NvRuntimeStatus::Ok as i32
    );
    assert_eq!(target, modal_btn);
    assert_ne!(out_flags & NV_FOCUS_TRAVERSE_OUT_TRAPPED, 0);
    assert_eq!(
        call(
            handle,
            modal_btn,
            NV_FOCUS_DIR_PREV,
            NV_FOCUS_TRAVERSE_NO_WRAP,
            &mut target,
            &mut out_flags,
        ),
        NvRuntimeStatus::Ok as i32
    );
    assert_eq!(target, modal_btn);
    assert_ne!(out_flags & NV_FOCUS_TRAVERSE_OUT_TRAPPED, 0);
    assert_ne!(out_flags & NV_FOCUS_TRAVERSE_OUT_WRAPPED, 0);

    // SAFETY: `handle` is destroyed once on its owner thread with no active scene locks.
    unsafe { (api.destroy)(handle) };
}

#[test]
fn warm_surface_runtime_traverse_focus_is_zero_alloc() {
    let (bytes, a, _b, _) = build_nv02_scene(false);
    let mut rt = SurfaceRuntime::new(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    rt.submit_nv02(&bytes).expect("submit");
    rt.tick(0.0).expect("tick");

    // Warm up scratch buffers.
    let mut cur = Some(a);
    for _ in 0..8 {
        cur = rt
            .traverse_focus(cur, FocusMove::Next, FocusTraverseFlags::SCROLL_INTO_VIEW)
            .expect("warm")
            .target;
    }

    let (ok_count, allocs) = count_allocs(|| {
        let mut c = cur;
        let mut n = 0usize;
        for i in 0..200 {
            let dir = if i % 2 == 0 {
                FocusMove::Next
            } else {
                FocusMove::Prev
            };
            let out = rt
                .traverse_focus(c, dir, FocusTraverseFlags::SCROLL_INTO_VIEW)
                .expect("traverse");
            if out.target.is_some() {
                n += 1;
                c = out.target;
            }
        }
        n
    });
    assert_eq!(ok_count, 200);
    assert_eq!(
        allocs, 0,
        "warm SurfaceRuntime::traverse_focus must perform 0 heap allocations"
    );
}
