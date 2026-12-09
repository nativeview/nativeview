//! Runtime ABI v6 measurement, intrinsic-size invalidation, and Frame-0 save/boot contract tests.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    FrameId, InterfaceId, NvBufferSlice, NvEventBatch, NvHostCallbacks, NvIntrinsicSize,
    NvLayoutApi, NvRuntimeApi, NvRuntimeConfig, NvRuntimeHandle, NvRuntimeStatus,
    NvSceneView, NvSizeConstraints, NvStrSlice, NvSurfaceApi, NvSurfaceMeasure, SurfaceId,
    ValidatedEvents, NV_IFACE_LAYOUT, NV_IFACE_SURFACE, NV_MEASURE_FLAG_DRY_RUN,
    NV_MEASURE_FLAG_IDEAL, NV_RUNTIME_ABI_VERSION,
};
use nativeview_engine::persistence::{Frame0File, Frame0Footer, Frame0Meta, FRAME0_FOOTER_SIZE};
use nativeview_engine::{AppFrame, FrameTickHook, RuntimeApp, Viewport};
use nativeview_layout::{HeuristicTextMeasurer, SizeConstraints, TaffyStoreLayout};
use nv_runtime::{nv_runtime_get_interface, RuntimeBuilder, RuntimeError, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, Transaction};
use nativeview_tables::tables::{
    core_tables_schema_hash, AlignItems, FlexDirection, Layout, TextContent, Visual,
};

const OK: i32 = NvRuntimeStatus::Ok as i32;
const INVALID: i32 = NvRuntimeStatus::InvalidArg as i32;
const NOT_FOUND: i32 = NvRuntimeStatus::NotFound as i32;
const BUSY: i32 = NvRuntimeStatus::Busy as i32;

fn get_api() -> NvRuntimeApi {
    let ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    assert!(!ptr.is_null());
    // SAFETY: Static vtable for matching Runtime ABI v6.
    unsafe { *ptr }
}

fn str_slice(path: &Path) -> NvStrSlice {
    NvStrSlice::from_str(path.to_str().expect("UTF-8 test path"))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nv-v6-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn create_handle(api: &NvRuntimeApi, w: f32, h: f32) -> NvRuntimeHandle {
    let cfg = NvRuntimeConfig {
        surface_id: 1,
        width: w,
        height: h,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: Stack config outlives `create`.
    let handle = unsafe { (api.create)(&cfg) };
    assert!(!handle.is_null());
    handle
}

fn build_card_tree(card_w: f32, card_h: f32, label_text: &str) -> (NodeStore, NodeId, NodeId, Vec<u8>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, label) = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(card_w))
            .height(Length::points(card_h));
        tx.edit::<Visual>(card).background(Rgba::rgb(20, 30, 40));
        let label = tx.create();
        tx.edit::<TextContent>(label).text(label_text);
        tx.set_children(card, &[label]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, label)
    };
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    enc.encode(&store, &changes, &mut buf);
    (store, card, label, buf)
}

unsafe extern "C" fn layout_app_create(_: SurfaceId) -> *mut c_void {
    Box::into_raw(Box::new(1u32)).cast()
}
unsafe extern "C" fn layout_app_destroy(h: *mut c_void) {
    if !h.is_null() {
        // SAFETY: Allocated by `layout_app_create`.
        drop(unsafe { Box::from_raw(h.cast::<u32>()) });
    }
}
unsafe extern "C" fn layout_app_render(_: *mut c_void, _: FrameId) -> NvBufferSlice {
    NvBufferSlice::EMPTY
}
unsafe extern "C" fn layout_app_dispatch(_: *mut c_void, _: NvEventBatch) -> u32 {
    0
}
unsafe extern "C" fn layout_app_measure(_: *mut c_void, c: NvSizeConstraints) -> NvIntrinsicSize {
    NvIntrinsicSize {
        width: 333.0f32.clamp(c.min_w, c.max_w),
        height: 77.0f32.clamp(c.min_h, c.max_h),
    }
}
unsafe extern "C" fn layout_app_hit_test(_: *mut c_void, _: f32, _: f32, _: u8) -> u8 {
    0
}
static LAYOUT_SURFACE_API: NvSurfaceApi = NvSurfaceApi {
    create: layout_app_create,
    destroy: layout_app_destroy,
    render: layout_app_render,
    dispatch_events: layout_app_dispatch,
    poll_work: None,
    set_wake_callback: None,
};
static LAYOUT_LAYOUT_API: NvLayoutApi = NvLayoutApi {
    measure: layout_app_measure,
    hit_test: layout_app_hit_test,
};
unsafe extern "C" fn layout_app_get_interface(id: InterfaceId) -> *const c_void {
    match id {
        NV_IFACE_SURFACE => (&raw const LAYOUT_SURFACE_API).cast(),
        NV_IFACE_LAYOUT => (&raw const LAYOUT_LAYOUT_API).cast(),
        _ => std::ptr::null(),
    }
}


mod sizing;
mod snapshot;
