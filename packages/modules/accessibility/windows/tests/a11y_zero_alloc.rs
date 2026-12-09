//! Zero-allocation guards for `nativeview-accessibility-windows` (`WinA11yBridge` + C ABI):
//! - Inactive mirrors perform 0 heap allocations per `sync_scene` / `mirror_only` / FFI call.
//! - Active mirrors on an unchanged `(scene_epoch, frame_id, focus, scale, title)` perform 0 heap
//!   allocations (including with `scroll_offsets` and `AriaRelations` present).

use core::ffi::c_char;
use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::{NvLayoutRect, NvSceneView, NvScrollOffset};
use nativeview_accessibility_windows::ffi::{
    nv_a11y_win_activate, nv_a11y_win_create, nv_a11y_win_destroy, nv_a11y_win_sync_scene,
};
use nativeview_accessibility_windows::{NoopResources, WinA11yBridge};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{
    core_realization_order, Accessibility, AriaRelations, AriaRole, DebugId, Scroll, ScrollAxes,
};

use nativeview_test_support::{AllocStats, measure_process_allocs};
nativeview_test_support::install_counting_allocator!();

static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[test]
fn counting_alloc_positive_probe() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let ((), AllocStats { allocs, .. }) = measure_process_allocs(|| {
        let v: Vec<u8> = black_box(vec![3u8; 64]);
        black_box(v);
    });
    assert!(allocs >= 1, "CountingAlloc must observe real heap allocations, got {allocs}");
}

#[test]
fn inactive_and_unchanged_scene_sync_and_c_abi_allocate_zero_times() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (focus, scroller) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
        tx.edit::<DebugId>(scroller).id("main-scroll");
        let mut children = Vec::with_capacity(128);
        for i in 0..128usize {
            let n = tx.create();
            tx.edit::<Accessibility>(n)
                .role(Some(AriaRole::Button))
                .label(&format!("Action {i}"));
            if i == 0 {
                tx.edit::<Accessibility>(n).relations(Some(&AriaRelations {
                    controls: "main-scroll".into(),
                    ..AriaRelations::default()
                }));
            }
            children.push(n);
        }
        tx.set_children(scroller, &children);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (children[4], scroller)
    };

    let mut tables = Vec::new();
    let mut dirty_buf = Vec::new();
    store.publish_table_views(&changes, &mut tables, &mut dirty_buf);
    let rows = store.node_rows();
    let rects = vec![
        NvLayoutRect {
            x: 0.0,
            y: 0.0,
            width: 200.0,
            height: 24.0,
        };
        rows.len()
    ];
    let scrolls = [NvScrollOffset {
        node_id: scroller.raw(),
        x: 0.0,
        y: 16.0,
    }];
    let scene = NvSceneView {
        frame_id: 1,
        scene_epoch: 1,
        node_capacity: rows.len() as u32,
        rows: rows.as_ptr().cast(),
        rects: rects.as_ptr(),
        text_slab: store.text_slab().as_ptr(),
        text_slab_len: store.text_slab().len() as u32,
        children_slab: store.children_slab().as_ptr().cast(),
        children_slab_len: store.children_slab().len() as u32,
        tables: tables.as_ptr(),
        table_count: tables.len() as u32,
        scroll_offsets: scrolls.as_ptr(),
        scroll_count: scrolls.len() as u32,
        ..NvSceneView::default()
    };

    let mut inactive = WinA11yBridge::new();
    let ((), AllocStats { allocs: inactive_allocs, .. }) = measure_process_allocs(|| {
        for _ in 0..50 {
            // SAFETY: `scene` references live local slices for this call.
            let upd = unsafe {
                inactive.sync_scene(&scene, &NoopResources, focus.raw(), 1.0, "ZeroAlloc")
            };
            assert!(upd.is_none());
            // SAFETY: `scene` references live local slices for this call.
            assert!(!unsafe {
                inactive.mirror_only(&scene, &NoopResources, focus.raw(), 1.0, "ZeroAlloc")
            });
        }
    });
    assert_eq!(inactive_allocs, 0, "inactive WinA11yBridge must allocate 0 times");

    let mut active = WinA11yBridge::new();
    active.activate();
    // SAFETY: `scene` references live local slices for this call.
    let initial = unsafe { active.sync_scene(&scene, &NoopResources, focus.raw(), 1.0, "ZeroAlloc") };
    assert!(initial.is_some());

    let ((), AllocStats { allocs: unchanged_allocs, .. }) = measure_process_allocs(|| {
        for _ in 0..50 {
            // SAFETY: `scene` references live local slices for this call.
            let upd = unsafe {
                active.sync_scene(&scene, &NoopResources, focus.raw(), 1.0, "ZeroAlloc")
            };
            assert!(upd.is_none());
            // SAFETY: `scene` references live local slices for this call.
            assert!(!unsafe {
                active.mirror_only(&scene, &NoopResources, focus.raw(), 1.0, "ZeroAlloc")
            });
        }
    });
    assert_eq!(
        unchanged_allocs, 0,
        "unchanged active WinA11yBridge frame must allocate 0 times"
    );

    // C-ABI entry point (`nv_a11y_win_sync_scene`) zero-alloc check for both inactive & warm unchanged.
    let title = b"ZeroAlloc\0";
    // SAFETY: portable test handle creation.
    let handle = unsafe { nv_a11y_win_create(core::ptr::null_mut(), 1, None, core::ptr::null_mut()) };
    assert!(!handle.is_null());
    let ((), AllocStats { allocs: ffi_inactive_allocs, .. }) = measure_process_allocs(|| {
        for _ in 0..50 {
            // SAFETY: `handle` and `scene` are live.
            let r = unsafe {
                nv_a11y_win_sync_scene(
                    handle,
                    &scene,
                    None,
                    core::ptr::null_mut(),
                    None,
                    core::ptr::null_mut(),
                    focus.raw(),
                    1.0,
                    title.as_ptr().cast::<c_char>(),
                )
            };
            assert_eq!(r, 0);
        }
    });
    assert_eq!(ffi_inactive_allocs, 0, "inactive C-ABI sync must allocate 0 times");

    // SAFETY: `handle` and `scene` are live.
    unsafe {
        nv_a11y_win_activate(handle);
        let _ = nv_a11y_win_sync_scene(
            handle,
            &scene,
            None,
            core::ptr::null_mut(),
            None,
            core::ptr::null_mut(),
            focus.raw(),
            1.0,
            title.as_ptr().cast::<c_char>(),
        );
    }
    let ((), AllocStats { allocs: ffi_unchanged_allocs, .. }) = measure_process_allocs(|| {
        for _ in 0..50 {
            // SAFETY: `handle` and `scene` are live.
            let r = unsafe {
                nv_a11y_win_sync_scene(
                    handle,
                    &scene,
                    None,
                    core::ptr::null_mut(),
                    None,
                    core::ptr::null_mut(),
                    focus.raw(),
                    1.0,
                    title.as_ptr().cast::<c_char>(),
                )
            };
            assert_eq!(r, 0);
        }
    });
    assert_eq!(
        ffi_unchanged_allocs, 0,
        "warm unchanged C-ABI sync must allocate 0 times"
    );
    // SAFETY: `handle` is owned and destroyed once.
    unsafe { nv_a11y_win_destroy(handle) };
}
