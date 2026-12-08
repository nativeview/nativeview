//! C ABI contract tests for `NvRuntimeApi::set_leaf_measurer`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{
    NvBufferSlice, NvLeafMeasureInput, NvRuntimeConfig, NvRuntimeStatus, NvSceneView, NvStrSlice,
    NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Str};
use nativeview_tables::tables::{AlignItems, Layout};

use super::get_api;

#[test]
fn set_leaf_measurer_binds_dynamic_tables_measures_text_and_clears_cleanly() {
    #[derive(NvTable)]
    #[nv_table(name = "nv.test.custom_leaf", storage = "sparse", flags = "publish", priority = 80)]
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
        let calls = unsafe { &*(ctx.cast::<AtomicUsize>()) };
        calls.fetch_add(1, Ordering::Relaxed);
        let inp = unsafe { &*input };
        if (inp.flags & NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN) != 0 {
            return 0;
        }
        if inp.row_words.is_null() || inp.row_word_count < 3 {
            return 0;
        }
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
                ptr: unsafe { inp.text_slab.ptr.add(off) },
                len,
            };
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
        unsafe {
            *out_w = (text_w + 24.0).max(40.0);
            *out_h = h_px.max(text_h);
        }
        1
    }

    let api = get_api();
    let cfg = NvRuntimeConfig {
        surface_id: 42,
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());

    // Reject zero table key.
    assert_eq!(
        unsafe { (api.set_leaf_measurer)(h, 0, Some(measure_custom_leaf), std::ptr::null_mut()) },
        NvRuntimeStatus::InvalidArg.as_i32()
    );

    // Register BEFORE submitting any NV02 wire frame carrying the table.
    let calls = AtomicUsize::new(0);
    assert_eq!(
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

    // Clearing with NULL unregisters and collapses the unstyled leaf back to 0x0 on next tick.
    let mut changed = 0u32;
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
        (api.destroy)(h);
    }
}
