//! Zero-copy `#[repr(C)]` raw-memory ABI (`nve_get_interface`, `nve_runtime_get_interface`,
//! `NveSceneView`, `NveTableView`,
//! `NveValue`, `NveEventBatch`), plus optional binary wire
//! codecs (`EventRing`, `NveBinValue`) gated behind `feature = "wire"`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

extern crate self as nve_abi;

pub mod appearance;
pub mod bitflags;
pub mod event;
pub mod external_frame;
pub mod ffi;
pub mod hash;
pub mod host;
#[cfg(feature = "wire")]
pub mod hybrid;
pub mod id;
pub mod key_names;
mod layout_asserts;
pub mod memory_pressure;
pub mod num;
pub mod policy;
pub mod runtime;
pub mod schema;
pub mod sink;
pub mod style_types;
pub mod table;
pub mod value;

pub use appearance::{ColorScheme, ContrastLevel};
pub use event::{
    drag_event_forbids_payload_bytes, DragDropEvent, DragEventMeta, DragFileEntry, DragFileHandle,
    DragOutcomeFlags, DragPayload, DragSessionId, DragSourceKind, EventBatchBuf, EventEnum,
    EventSet, EventSetIter, EventValidationError,
    InteractionEvent, LayoutEvent, NveEvent, NveEventBatch, RawEventBytes, ScrollEvent,
    TextInputEvent, ValidatedEvent, ValidatedEvents, ValidatedEventsIter, MAX_DRAG_FILES,
    MAX_DRAG_PAYLOAD_BYTES, NVE_DRAG_MAX_FILES, NVE_DRAG_MAX_PAYLOAD_BYTES,
    NVE_DRAG_OUTCOME_CANCELLED, NVE_DRAG_OUTCOME_DROPPED, NVE_DRAG_SOURCE_EXTERNAL_OS,
    NVE_DRAG_SOURCE_INTERNAL, NVE_DROP_EFFECT_COPY, NVE_DROP_EFFECT_LINK, NVE_DROP_EFFECT_MOVE,
    NVE_DROP_EFFECT_NONE, NVE_EVENT_ALIGN, NVE_EVENT_INLINE_KEY_CAP, NVE_EVENT_SIZE,
    NVE_EVENT_WIRE_HEADER_SIZE, NVE_EVENT_WIRE_MAGIC, NVE_EVENT_WIRE_VERSION,
    NVE_POINTER_TYPE_MOUSE, NVE_POINTER_TYPE_PEN, NVE_POINTER_TYPE_TOUCH, NVE_TABLE_CUSTOM,
    NVE_TABLE_DRAG_DROP, NVE_TABLE_INTERACTION, NVE_TABLE_LAYOUT, NVE_TABLE_SCROLL,
    NVE_TABLE_TEXT_INPUT, target_local_norm,
};
pub use memory_pressure::MemoryPressureLevel;
pub use nve_abi_macros::{abi_aliases, abi_callbacks, abi_consts, EventEnum, NveAbi, NveCodec, ReprEnum};
pub use num::finite_non_neg_f32;
pub use nve_codec as codec;
pub use nve_codec::hex_nibble;
pub use nve_hash::{const_id, xxh64, Key64, Xxh64Hasher};

pub use external_frame::{
    ExternalFrameError, ExternalTextureId, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer, NveFrameMapCpuFn, NveFramePlane, NveFrameReleaseFn,
    NveFrameRetainFn, NveFrameUnmapCpuFn, NveMappedPlane, NveVideoFrame,
    NVE_FRAME_FLAG_CPU_MAPPABLE, NVE_FRAME_FLAG_GPU_BACKED, NVE_FRAME_FLAG_MIRRORED,
    NVE_VIDEO_FRAME_MAX_PLANES, NVE_VIDEO_FRAME_SIZE, NVE_VIDEO_FRAME_VERSION,
};
pub use ffi::{
    slab_ptr, DecodeError, DispatchResult, NveAppHandle, NveBufferSlice, NveComponentApi, NveDevApi,
    NveGestureDisposition, NveGetInterfaceFn, NveIntrinsicSize, NveLayoutApi, NveSizeConstraints,
    NveSurfaceApi, NVE_ABI_MAGIC, NVE_ABI_VERSION, NVE_CORE_ABI_SCHEMA_HASH,
    NVE_DISPATCH_RESULT_CLOSE_REQUEST, NVE_DISPATCH_RESULT_DIRTY, NVE_IFACE_COMPONENT,
    NVE_IFACE_DEV, NVE_IFACE_HOST, NVE_IFACE_LAYOUT, NVE_IFACE_SURFACE,
};
pub use host::{
    align8_payload_len, encode_single_push_into, host_batch_padded_record_len,
    single_record_batch_len, HostRequestId, HostServiceId, NveHostApi, NveHostBatchError,
    NveHostCallbacks,
    NveHostChannelPublishFn, NveHostEventBatchBuilder, NveHostEventBatchHeader,
    NveHostEventBatchIter, NveHostEventBatchRef, NveHostEventKind, NveHostEventRecord,
    NveHostEventRecordHeader, NveHostInvokeFn, NveHostStatus, METHOD_WINDOW_REQUEST_FRAME,
    METHOD_WINDOW_SET_INSPECTOR,
    NVE_CHANNEL_FLAG_RETAIN, NVE_EVENT_WINDOW_KEYBOARD_INSETS, NVE_EVENT_WINDOW_SAFE_AREA_INSETS,
    NVE_HOST_BATCH_ALIGN, NVE_HOST_BATCH_HEADER_LEN, NVE_HOST_BATCH_MAGIC,
    NVE_HOST_BATCH_MAX_BYTES, NVE_HOST_BATCH_MAX_PAYLOAD, NVE_HOST_BATCH_VERSION,
    NVE_HOST_RECORD_FLAG_RETAIN, NVE_HOST_RECORD_HEADER_LEN,
    NVE_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS, NVE_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE,
    NVE_KEYBOARD_INSET_FLAG_VISIBLE, NVE_SERVICE_WINDOW, NVE_WINDOW_KEYBOARD_INSETS_BYTES,
    NVE_WINDOW_SAFE_AREA_INSETS_BYTES, SERVICE_CHANNEL, SERVICE_WINDOW,
};
pub use table::NVE_PRIMARY_SLOT_NONE;
pub use runtime::{
    NveLayoutRect, NveModuleHandle, NveNodeRow, NveOverlayItem, NveParagraphSpan, NveRuntimeApi,
    NveRuntimeConfig, NveRuntimeGetInterfaceFn, NveRuntimeHandle, NveRuntimeHitTestParagraphFn,
    NveRuntimeIntrinsicSizeInvalidatedFn, NveRuntimeMeasureParagraphFn, NveRuntimeMetrics,
    NveRuntimeStatus, NveRuntimeWakeFn, NveSceneFact, NveSceneView, NveScrollOffset, NveSurfaceMeasure,
    SceneFact, SceneFactElem, SceneFactShape, SceneFactSpec, NVE_SCENE_FACT_MAX,
    is_close_request_key, CLOSE_KEY_ESCAPE, CLOSE_KEY_GO_BACK, CLOSE_REQUEST_KEYS,
    NveTextParagraphView, NveTextRun, ParagraphRunCount, ParagraphRunIndex,
    TextRunFlags, NVE_BASE_DIR_AUTO, NVE_BASE_DIR_LTR, NVE_BASE_DIR_RTL, NVE_LAYOUT_RECT_SIZE,
    NVE_LINE_HEIGHT_AUTO, NVE_LINE_HEIGHT_PERCENT, NVE_LINE_HEIGHT_POINTS,
    NVE_MEASURE_FLAG_DRY_RUN, NVE_MEASURE_FLAG_IDEAL, NVE_NODE_ROW_FLAG_INLINE,
    NVE_NODE_ROW_FLAG_LIVE, NVE_NODE_ROW_SIZE, NVE_OVERLAY_FLAG_BACKDROP_SCRIM,
    NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE, NVE_OVERLAY_FLAG_LIGHT_DISMISS, NVE_OVERLAY_FLAG_MASK,
    NVE_OVERLAY_FLAG_MODAL, NVE_OVERLAY_ITEM_SIZE, NVE_OVERLAY_LAYER_MAX,
    NVE_OVERLAY_LAYER_MENU, NVE_OVERLAY_LAYER_MODAL, NVE_OVERLAY_LAYER_POPOVER,
    NVE_OVERLAY_LAYER_TOOLTIP, NveOverlayFlags, NveOverlayLayer,
    NVE_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS, NVE_PARAGRAPH_FLAG_MULTI_STYLE,
    NVE_PARAGRAPH_FLAG_STORE_TEXT_SLAB, NVE_PARAGRAPH_NONE, NVE_PARAGRAPH_SPAN_SIZE,
    NVE_RUNTIME_ABI_VERSION, NVE_RUNTIME_FLAG_HEADLESS, NVE_RUNTIME_SCHEMA_HASH,
    NVE_TEXT_RUN_FLAG_HIDDEN, NVE_TEXT_RUN_FLAG_INTERACTIVE, NVE_TEXT_RUN_FLAG_LINK,
    NVE_TEXT_RUN_FLAG_NOWRAP, NVE_TEXT_RUN_SIZE, NVE_TOP_LAYER_STATE_HIDDEN,
    NVE_TOP_LAYER_STATE_HOISTED, NVE_TOP_LAYER_STATE_NONE, NVE_BOX_KIND_BOX, NVE_BOX_KIND_CONTENTS,
    NVE_BOX_KIND_NONE, NveWmEvent, NveWmOpenDesc, NveWmRect, NveWmStatus, NveWmToggleDebounce,
    NVE_WM_ANCHOR_NONE, NVE_WM_ANCHOR_SCREEN_RECT, NVE_WM_ANCHOR_STATUS_ITEM,
    NVE_WM_ANCHOR_SURFACE_RECT, NVE_WM_EVENT_CLOSED, NVE_WM_EVENT_CLOSE_REQUESTED,
    NVE_WM_EVENT_FOCUSED, NVE_WM_EVENT_MOVED, NVE_WM_EVENT_OPENED, NVE_WM_EVENT_RESIZED,
    NVE_WM_EVENT_SCENE_STATE_CHANGED, NVE_WM_EVENT_STATE_CHANGED, NVE_WM_PRES_ANCHORED_FLYOUT,
    NVE_WM_PRES_FLOATING_PANEL, NVE_WM_PRES_HEADLESS, NVE_WM_PRES_PIP, NVE_WM_PRES_PRIMARY,
    NVE_WM_PRES_SECONDARY, NVE_WM_PRES_SHEET,
};
#[cfg(not(target_arch = "wasm32"))]
pub use sink::{
    direct_async_copy_after_start, direct_async_copy_create, direct_async_copy_free_bytes,
    direct_async_copy_trampoline,
};
#[cfg(target_arch = "wasm32")]
pub use sink::{
    wasm_async_done_trampoline, wasm_bytes_sink_trampoline, wasm_direct_alloc, wasm_direct_free,
};
pub use sink::{
    batch_err_to_ffi_status,
    decode_async_opt_payload, decode_async_opt_string_err_payload, decode_async_payload,
    decode_async_string_err_payload, decode_event, decode_opt_raw_bytes_event,
    decode_opt_raw_bytes_ref, decode_opt_raw_str_ref, decode_raw_str_event,
    decode_wire_batch_reply, deliver_sync_bytes, deliver_sync_err_string, deliver_sync_opt_bytes,
    deliver_sync_opt_pod, deliver_sync_opt_wire, deliver_sync_pod, deliver_sync_result,
    deliver_sync_wire,
    direct_bool_arg, direct_bytes_arg, direct_call_batch_raw_replies,
    direct_call_batch_raw_replies_string_err, direct_call_batch_replies,
    direct_call_batch_replies_string_err, direct_call_batch_void,
    direct_call_batch_void_string_err, direct_call_bytes_sink, direct_call_opt_bytes_sink,
    direct_call_opt_string_err_bytes_sink, direct_call_string_err_bytes_sink,
    direct_call_string_err_status, direct_check_opt_status, direct_check_status,
    direct_opt_bytes_arg, direct_opt_str_arg, direct_static_async_done, direct_str_arg,
    destroy_boxed_handle, direct_wire_arg, drop_boxed_arc, drop_boxed_async_ctx, emit_encoded_event, emit_event,
    emit_opt_raw_event, finish_direct_batch_replies, get_direct_host_ops, into_async_bytes_done,
    into_boxed_async_ctx, into_boxed_sync_ctx, invoke_async_bytes_done, invoke_bytes_sink,
    is_batch_op_status, is_batch_protocol_status, next_batch_gen, read_batch_header,
    read_validated_wire_slice, register_direct_host_ops,
    register_direct_wire_bridge, register_wire_bridge_for, run_boxed_async_batch_op,
    run_boxed_async_op, run_boxed_async_sync_op, run_boxed_async_teardown, run_boxed_cancel,
    run_boxed_sync_batch_op, run_boxed_sync_op, run_boxed_sync_teardown, run_direct_batch_ffi,
    run_wire_to_direct, send_async_err_code, send_async_opt_bytes, send_async_opt_wire,
    send_async_result, send_async_wire, set_current_batch_op, sink_bytes, try_with_bytes_sink,
    try_with_bytes_sink_once, validate_wire_exact, wire_decode_empty, wire_decode_exact,
    wire_decode_opt_raw_bytes,
    wire_decode_raw_str, wire_dispatch_async_opt_raw, wire_dispatch_async_raw,
    wire_dispatch_async_reply, wire_dispatch_async_void, wire_dispatch_batch_replies,
    wire_dispatch_batch_void, wire_map_transport_err_string, wire_option_async_done_trampoline,
    wire_reply_encoded, wire_reply_fixed, wire_reply_opt_bytes, wire_to_direct_call_async,
    wire_to_direct_reply_ok, wire_to_direct_sync_status, with_bytes_sink, with_bytes_sink_once,
    write_batch_header, write_wire_batch_err, AsyncBytesDoneGuard, AsyncRouteSlot, BatchError,
    BatchOpDecode, BatchReadError, BatchReplyTable, BatchReplyToken, BatchReplyWriter,
    BoxedAsyncHost, BytesSinkError, DirectAsyncRoute, DirectAsyncSender, DirectAsyncStartScope,
    DirectBatchBuf, DirectBatchIter, DirectClientCore, DirectEvent, DirectHostOps,
    DirectHostRegistry, DirectOpsHeader, DirectOpsHeader as NveDirectOpsHeader,
    DirectStaticAsyncHub, DirectWireBridgeRegistry, HostOpsKeepAlive, HostOpsLease,
    LocalAsyncCallback, LocalAsyncTable, NveAsyncBytesDone, NveBytesSink, NveDirectAllocAsyncFn,
    NveDirectCancelAsyncFn, NveDirectCancelFn, NveDirectEventSink, NveDirectEventSinkFn,
    NveDirectGetHostOpsFn, NveDirectHostApi, NveDirectHostEnv, NveDirectRegisterOpsFn,
    NveDirectRegisterWireBridgeFn, NveDirectSurfaceTeardownFn, NveDirectUnregisterOpsFn,
    NveDirectWakeFn, NveDirectWireBridgeFn, NveModStatus, OwnedBatchReplies, OwnedHostOps,
    StaticAsyncCallback, SurfaceToken, SurfaceToken as NveSurfaceToken, WireClientCore,
    NVE_DIRECT_ABI_VERSION,
    NVE_DIRECT_BATCH_HEADER_SIZE, NVE_DIRECT_BATCH_MAX_BYTES, NVE_DIRECT_BATCH_MAX_OPS,
    NVE_DIRECT_BATCH_NO_OP_INDEX, NVE_DIRECT_BATCH_VERSION, NVE_DIRECT_EVENT_FLAG_RETAINED,
    NVE_DIRECT_METHOD_SUBMIT_BATCH, NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED, NVE_IFACE_DIRECT_HOST,
};
pub use style_types::{ColorRgba, Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify};
#[cfg(feature = "wire")]
pub use value::{
    encode_bin_value, encode_bin_value_to_vec, BinArrayIter, BinArrayWriter, BinMapIter,
    BinMapWriter, BinValueView, BinWriter, NveValueTree,
};
pub use value::{
    NveArrayRef, NveMapEntry, NveMapRef, NvePropsRef, NveStrSlice, NveValue, NveValueArray,
    NveValueData, NveValueMap, NveValueRef, NveValueTag, NVE_BIN_VALUE_MAX_DEPTH,
};

pub use id::{
    ArenaOffset, ByteLen, DurationMs, DurationUs, EventFlags, EventId, FrameId, InterfaceId,
    NodeId, NodeIndex, PrimarySlot, ShortLen, SurfaceId, TimestampMs, TimestampUs,
    ZIndex, ROOT_NODE_ID,
};
