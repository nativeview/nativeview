//! Single-source `#[repr(C)]` C ABI contracts, typed handles, cross-host policies, and
//! Direct-FFI runtime primitives for Native View Engine.
//!
//! ![NodeStore & C ABI Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate. Depend on `nativeview-abi` directly when writing foreign hosts (C11/C++20, Swift,
//! Kotlin/Java, Dart, TypeScript/WASM), capability modules, or zero-copy scene/event bridges.
//! Every struct, union, enum, constant, and vtable in this crate derives compile-time schema
//! metadata via `#[derive(NvAbi)]`, driving code generation across all target languages with
//! deterministic compile-time XXH64 schema hashes ([`NV_CORE_ABI_SCHEMA_HASH`] and
//! [`NV_RUNTIME_SCHEMA_HASH`]).
//!
//! ## Quick Start
//!
//! Construct a sealed, cache-line-aligned [`EventBatchBuf`], push typed interaction events, and
//! read them back through the zero-copy [`ValidatedEvents`] ingress view:
//!
//! ```rust
//! use nativeview_abi::{
//!     EventBatchBuf, EventFlags, InteractionEvent, KeyEventInput, NodeId, SurfaceId, TimestampUs,
//! };
//!
//! let mut batch = EventBatchBuf::new();
//! let button = NodeId::new(7, 1);
//! batch.push_press(SurfaceId::ROOT, button, TimestampUs(12_500), 120.0, 48.0);
//! batch.push_key_down(KeyEventInput {
//!     surface: SurfaceId::ROOT,
//!     node: button,
//!     timestamp: TimestampUs(13_000),
//!     key: "Enter",
//!     code: "Enter",
//!     flags: EventFlags::EMPTY,
//!     key_code: 13,
//! });
//!
//! let validated = batch.as_validated();
//! assert_eq!(validated.len(), 2);
//!
//! let press = validated.get(0).expect("press event");
//! assert_eq!(press.interaction(), Some(InteractionEvent::Press));
//! assert_eq!(press.node(), button);
//! assert_eq!((press.x(), press.y()), (120.0, 48.0));
//!
//! let key = validated.get(1).expect("key event");
//! assert_eq!(key.interaction(), Some(InteractionEvent::KeyDown));
//! assert_eq!(key.key(), "Enter");
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - [`ffi`] — Modular `nv_get_interface` vtables (`NvSurfaceApi`, `NvLayoutApi`,
//!   `NvComponentApi`, `NvDevApi`, `NvPointerApi`, `NvFrameApi`, `NvInspectApi`) and
//!   [`DispatchResult`].
//! - [`runtime`] — Zero-copy host runtime C ABI (`NvRuntimeApi`, `NvSceneView`, `NvNodeRow`,
//!   `NvLayoutRect`, `SceneFact`, `NvTickHookVtable`, and `nv_wm_*` window manager records).
//! - [`table`] — Fixed-word `NvTableView` schema descriptors, compile-time first-fit word packing
//!   (`pack_table`), and effect/storage flags.
//! - [`event`] — Cache-line-aligned 64-byte `NvEvent`, `EventSet`, `EventBatchBuf`,
//!   `ValidatedEvents`, pointer extensions, and bounded drag-and-drop payloads.
//! - [`sink`] — Direct-First Hybrid FFI runtime (`NvDirectHostApi`, `DirectHostRegistry`,
//!   `BatchReplyTable`, `DirectBatchBuf`, and wire-to-direct bridges).
//! - [`value`] — Borrowed C `NvValue` / `NvMapRef` trees and (under `feature = "wire"`) compact
//!   binary `BinValueView` / `BinWriter` codecs.
//! - [`external_frame`] — Multi-planar, colorimetry-aware zero-copy `NvVideoFrame` C ABI.
//! - [`id`] & [`schema`] — `#[repr(transparent)]` generational handles (`NodeId`, `SurfaceId`,
//!   `FrameId`, `InterfaceId`) and compile-time ABI reflection descriptors.
//! - [`policy`] — Cross-host policy constant descriptors (`nv_policy!`).
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! |---|---|---|
//! | `wire` | Yes | Enables binary `NvBinValue` codecs (`BinValueView`, `BinWriter`, `NvValueTree`) and the `hybrid` binding runtime (zero `serde`). |
//! | `serde` | Yes | Adds `serde::Serialize` / `serde::Deserialize` derives on handles, events, appearance, and style types. |

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate self as nativeview_abi;

pub mod a11y_action;
pub mod appearance;
pub mod bitflags;
pub(crate) mod box_borders;
pub(crate) mod mask_image;
pub mod display_corners;
pub mod display_cutout;
pub mod document_head;
pub mod event;
pub mod external_frame;
pub mod ffi;
pub mod guest;
pub mod hash;
pub mod host;
pub mod hot_patch;
#[cfg(feature = "wire")]
pub mod hybrid;
pub mod id;
pub mod key_names;
pub mod keyboard;
mod layout_asserts;
pub mod memory_pressure;
pub mod num;
pub mod policy;
pub mod reveal;
pub mod runtime;
pub mod schema;
pub mod semantic_color;
pub mod safe_area;
pub mod sink;
pub mod style_types;
pub mod svg_path;
pub mod table;
pub mod text;
pub mod value;

pub use a11y_action::{char_index_to_byte_offset, A11yAction, ResolvedA11yAction};
pub use appearance::{ColorScheme, ContrastLevel, CssPropertySyntax, DeviceTier, Polarity};
pub use display_corners::{
    infer_browser_viewport_alignment, BrowserViewportAlignment, DisplayCornerRadii,
    DisplayCornerRadii as NvDisplayCornerRadii, FoldableDisplayMode, SafariToolbarMode,
    SafariViewportInput, ScreenOrientationKind,
};
pub use display_cutout::{
    DisplayCutout, DisplayCutoutEdge, DisplayCutoutFlags, DisplayCutoutKind, DisplayCutoutSource,
    NvDisplayCutoutRect, NvDisplayCutoutReport,
};
pub use keyboard::{
    effective_bottom_inset, AnimationDurationMs, KeyboardInsetFlags, KeyboardInsets,
    KeyboardInsets as NvKeyboardInsets, KeyboardMode,
};
pub use reveal::reveal_delta;
pub use safe_area::{SafeAreaEdges, SafeAreaInsets, SafeAreaInsets as NvSafeAreaInsets};
pub use semantic_color::{SemanticColor, TokenId, SEMANTIC_COLOR_COUNT};
pub use event::{
    drag_event_forbids_payload_bytes, DragDropEvent, DragEventInput, DragEventMeta, DragFileEntry,
    DragFileHandle, DragOutcomeFlags, DragPayload, DragSessionId, DragSourceKind, EventBatchBuf,
    EventEnum, EventSet, EventSetIter, EventValidationError, InteractionEvent, KeyEventInput,
    LayoutEvent, LayoutEventInput, MenuInput, MenuSource, NvEvent, NvEventBatch, PointerEventInput, RawEventBytes,
    RawPointerInput, ResolvedPointerTarget, ScrollEvent, ScrollEventInput, ScrubTarget,
    ScrollPrepareEventInput, TableEventInput, ValidatedEvent, ValidatedEvents, ValidatedEventsIter,
    MAX_DRAG_FILES, MAX_DRAG_PAYLOAD_BYTES,
    NV_DRAG_MAX_FILES, NV_DRAG_MAX_PAYLOAD_BYTES, NV_DRAG_OUTCOME_CANCELLED,
    NV_DRAG_OUTCOME_DROPPED, NV_DRAG_SOURCE_EXTERNAL_OS, NV_DRAG_SOURCE_INTERNAL,
    NV_DROP_EFFECT_COPY, NV_DROP_EFFECT_LINK, NV_DROP_EFFECT_MOVE, NV_DROP_EFFECT_NONE,
    NV_EVENT_ALIGN, NV_EVENT_INLINE_KEY_CAP, NV_EVENT_SIZE, NV_EVENT_WIRE_HEADER_SIZE,
    NV_EVENT_WIRE_MAGIC, NV_EVENT_WIRE_VERSION, NV_SCROLL_SNAP_PROXIMITY_MAX_PX,
    NV_SCROLL_SNAP_PROXIMITY_RATIO_DEN, NV_SCROLL_SNAP_PROXIMITY_RATIO_NUM, is_pointer_kind, is_raw_pointer_kind,
    pointer_word3, NvPointerExt, NvPointerSample, NV_POINTER_BUTTONS_MASK, NV_POINTER_EXT_SIZE,
    NV_POINTER_ID_ALL, NV_POINTER_MAX_COALESCED, NV_POINTER_PRIMARY_BIT, NV_POINTER_RESERVED_MASK,
    NV_POINTER_SAMPLE_SIZE, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_SHIFT,
    NV_POINTER_TYPE_TOUCH, NV_TABLE_CUSTOM, NV_TABLE_DRAG_DROP, NV_TABLE_INTERACTION,
    NV_TABLE_LAYOUT, NV_TABLE_SCROLL, target_local_norm, gesture_word0, is_trackpad_kind,
    GestureEventInput, GestureEventKind, NvGesturePhase, NvGestureTouch, NvGestureTouchPhase,
    NvPanExt, NvTrackpadPhase, RawTrackpadInput, NV_GESTURE_MAX_TOUCHES, NV_GESTURE_PHASE_SHIFT,
    NV_GESTURE_POINTERS_SHIFT, NV_GESTURE_SLOT_MASK, NV_GESTURE_TOUCH_SHIFT, NV_GESTURE_TOUCH_SIZE,
    NV_PAN_EXT_SIZE, NV_TABLE_GESTURE,
    compute_viewport_intersection, sanitize_paste_html, PasteEventInput, PasteFileInput,
    PasteFileRef, PasteFilesIter, PastePayloadView, VisibilityChange, VisibilityEventInput,
    VisibilityOptions, MAX_PASTE_FILES, MAX_PASTE_PAYLOAD_BYTES, NV_PASTE_FILE_HEADER_BYTES,
    NV_PASTE_FLAG_HAS_FILES, NV_PASTE_FLAG_HAS_HTML, NV_PASTE_FLAG_HAS_TEXT,
    NV_PASTE_FLAG_TRUNCATED, NV_PASTE_HEADER_BYTES, NV_PASTE_MAX_FILES,
    NV_PASTE_MAX_PAYLOAD_BYTES, NV_PASTE_WIRE_MAGIC, NV_VISIBILITY_FLAG_INITIAL,
    NV_VISIBILITY_FLAG_VISIBLE, NV_VISIBILITY_THRESHOLD_SCALE,
};
pub use memory_pressure::{MemoryPressureLevel, NvMemoryTrimReport, PendingMemoryPressure};
pub use nativeview_abi_macros::{abi_aliases, abi_callbacks, abi_consts, EventEnum, NvAbi, NvCodec, ReprEnum};
pub use num::oklch;
#[cfg(not(target_arch = "wasm32"))]
pub use num::elapsed_ms_u32;
pub use num::{
    alloc_nonzero_u32, cancel_inflight_map, cancel_local_inflight, clear_rev_deque,
    clear_rev_mutex, clone_deque_entries, contains_ignore_ascii_case, count_diff_rgba_pixels,
    count_diff_rgba_pixels_or_max, count_diff_rgba_pixels_or_zero, decode_finite_f32_word,
    diff_rgba_pixel_count, ends_with_ignore_ascii_case, finite_non_neg_f32, format_u32_ascii,
    gated_mod_call, lerp_f32, lock_unpoison,
    lookup_ignore_ascii_case, mod_status_result, norm_zero_f32, normalize_finite_bounds,
    now_epoch_ms, now_epoch_secs, percent_decode_lossy, push_bounded, push_unique,
    sanitize_finite_f32, saturating_u32, set_force_status_mutex, set_forced_http_status,
    set_offline_flag, set_offline_mutex, shutdown_writer_thread, signal_cancel_flag,
    starts_with_ignore_ascii_case, strip_prefix_ignore_ascii_case, valid_http_status,
    with_locked_option, with_weak_ffi_ctx, write_hex_rgb, HandleTable, NetFaultState,
    RevDequeState, RingRecorder, RingRecorderState,
};
pub use nativeview_codec as codec;
pub use nativeview_codec::hex_nibble;
pub use nativeview_codec::html_entity::write_escaped as write_xml_escaped;
pub use nativeview_hash::{const_id, xxh64, xxh64_words, Key64, Xxh64Hasher};

pub use external_frame::{
    ExternalFrameError, ExternalTextureId, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer, NvFrameMapCpuFn, NvFramePlane, NvFrameReleaseFn,
    NvFrameRetainFn, NvFrameUnmapCpuFn, NvMappedPlane, NvVideoFrame,
    NV_FRAME_FLAG_CPU_MAPPABLE, NV_FRAME_FLAG_GPU_BACKED, NV_FRAME_FLAG_MIRRORED,
    NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_SIZE, NV_VIDEO_FRAME_VERSION,
};
pub use ffi::{
    query_interface, query_interface_prefix, slab_ptr, DecodeError, DispatchResult, KeyOutcome, NvAppHandle,
    NvBufferSlice, NvComponentApi, NvDevApi, NvFrameApi, NvGestureDisposition, NvGetInterfaceFn,
    NvInspectApi, NvIntrinsicSize, NvLayoutApi, NvPointerApi, NvPointerCaptureRequest, NvSizeConstraints,
    NvSurfaceApi, NvSurfaceWakeFn, NV_ABI_MAGIC, NV_ABI_VERSION, NV_CORE_ABI_SCHEMA_HASH,
    NV_DISPATCH_RESULT_CLOSE_REQUEST, NV_DISPATCH_RESULT_DEFAULT_PREVENTED, NV_DISPATCH_RESULT_DIRTY,
    NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED,
    NV_DISPATCH_RESULT_UNCONSUMED_KEY,
    NV_IFACE_COMPONENT, NV_IFACE_DEV, NV_IFACE_FRAME, NV_IFACE_HOST, NV_IFACE_LAYOUT, NV_IFACE_TICK_HOOKS,
    NV_IFACE_INSPECT, NV_IFACE_POINTER, NV_IFACE_SURFACE,
};
pub use guest::{
    clear_guest_timer_driver, clear_runtime_color_scheme, clear_runtime_dpr,
    clear_runtime_platform_kind_raw, clear_runtime_platform_os_raw, decode_pointer_captures,
    is_valid_chunk_id, MAX_CHUNK_ID_LEN,
    decode_pointer_captures_with, decode_publish_overrides, decode_publish_overrides_with,
    encode_pointer_captures, encode_publish_overrides, is_guest_timer_driver_registered,
    next_registered_guest_timer_delay_ms, pack_wasm_slice, poll_registered_guest_timers,
    register_guest_timer_driver, replace_thread_platform_kind_raw, replace_thread_platform_os_raw,
    runtime_color_scheme, runtime_dpr, runtime_platform_kind_raw, runtime_platform_os_raw,
    set_runtime_color_scheme, set_runtime_dpr, set_runtime_platform_kind_raw,
    set_runtime_platform_os_raw, set_thread_platform_kind_raw, set_thread_platform_os_raw,
    unpack_wasm_slice, GuestPublishOverridesBatch, GuestResourceOverride, GuestTickDemand, GuestTickResult, ResourceOverrideSlice,
    GuestTimerDriver, NvGuestAbiInfo, DEFAULT_GUEST_MEMORY_BYTES, MAX_GUEST_WASM_BYTES, MAX_HOST_RPC_PAYLOAD_BYTES, NV_GUEST_ABI_INFO_BYTES,
    NV_GUEST_ABI_VERSION, NV_GUEST_DIRECT_MSG_COMPLETION, NV_GUEST_DIRECT_MSG_EVENT,
    NV_GUEST_DIRECT_MSG_HOST_BATCH, NV_GUEST_POINTER_CAPTURE_RECORD_BYTES, NV_GUEST_PROPS_BIN_MAP,
    NV_GUEST_PROPS_COLOR_SCHEME, NV_GUEST_PROPS_RESTORE_STATE, NV_GUEST_STATUS_BUFFER_TOO_SMALL,
    NV_GUEST_TICK_PHASE_FRAME, NV_GUEST_TICK_PHASE_POLL_ASYNC, NV_HOST_CLOCK_MONOTONIC,
    NV_HOST_CLOCK_WALL_UTC, NV_HOST_LOG_DEBUG, NV_HOST_LOG_ERROR, NV_HOST_LOG_INFO,
    NV_HOST_LOG_WARN, NV_SETTLED_ALL_MASK, RUNTIME_ENV_UNSET,
};
pub use host::{
    align8_payload_len, encode_single_push_into, host_batch_padded_record_len,
    single_record_batch_len, HostRequestId, HostServiceId, NvBufReleaseFn, NvHostApi,
    NvHostBatchError, NvHostCallbacks, NvOwnedBuf, NvSharedBytes, OwnedBufGuard,
    NvHostChannelPublishFn, NvHostEventBatchBuilder, NvHostEventBatchHeader,
    NvHostEventBatchIter, NvHostEventBatchRef, NvHostEventKind, NvHostEventRecord,
    NvHostEventRecordHeader, NvHostInvokeFn, NvHostStatus, METHOD_WINDOW_REQUEST_FRAME,
    METHOD_WINDOW_SET_INSPECTOR,
    encode_host_environment, host_environment_batch, HostEnvironmentRef, NV_CHANNEL_FLAG_RETAIN,
    NV_DISPLAY_CUTOUT_REPORT_BYTES, NV_EVENT_WINDOW_COLOR_SCHEME, NV_EVENT_WINDOW_DISPLAY_CORNERS,
    NV_EVENT_WINDOW_DISPLAY_CUTOUT, NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT,
    NV_EVENT_WINDOW_HIGH_CONTRAST, NV_EVENT_WINDOW_HOST_ENVIRONMENT,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_POINTER_KIND, NV_EVENT_WINDOW_PRINTING,
    NV_EVENT_WINDOW_REDUCED_MOTION, NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_EVENT_WINDOW_TEXT_SCALE,
    NV_DISPLAY_CUTOUT_FLAG_SIMULATED,
    NV_DISPLAY_CUTOUT_FLAG_WATERFALL, NV_DISPLAY_CUTOUT_HEADER_BYTES, NV_DISPLAY_CUTOUT_MAX_BYTES,
    NV_DISPLAY_CUTOUT_MAX_RECTS, NV_DISPLAY_CUTOUT_RECT_BYTES, NV_HOST_ENVIRONMENT_HEADER_BYTES,
    NV_HOST_ENVIRONMENT_MAX_TABLES, NV_HOST_CAP_NATIVE_DOCKED_SHEET, NV_HOST_CAP_NATIVE_OVERLAY,
    NV_HOST_CAP_NATIVE_ZOOM_TRANSITION,
    NV_HOST_TOOLKIT_ANDROID_COMPOSE, NV_HOST_TOOLKIT_ANDROID_VIEWS,
    NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_FLUTTER, NV_HOST_TOOLKIT_GTK, NV_HOST_TOOLKIT_HEADLESS,
    NV_HOST_TOOLKIT_QT, NV_HOST_TOOLKIT_SKIA, NV_HOST_TOOLKIT_SWIFTUI, NV_HOST_TOOLKIT_UIKIT,
    NV_HOST_TOOLKIT_WEB_DOM, NV_HOST_TOOLKIT_WIN32, NV_HOST_TOOLKIT_WINUI_FABRIC,
    NV_HOST_BATCH_ALIGN, NV_HOST_BATCH_HEADER_LEN, NV_HOST_BATCH_MAGIC,
    NV_HOST_BATCH_MAX_BYTES, NV_HOST_BATCH_MAX_PAYLOAD, NV_HOST_BATCH_VERSION,
    NV_HOST_RECORD_FLAG_RETAIN, NV_HOST_RECORD_HEADER_LEN,
    NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS, NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE,
    NV_KEYBOARD_INSET_FLAG_VISIBLE, NV_HOST_METHOD_VERIFY_SCHEMA, NV_SERVICE_WINDOW,
    NV_WINDOW_COLOR_SCHEME_BYTES, NV_WINDOW_DISPLAY_CORNERS_BYTES,
    NV_WINDOW_HIGH_CONTRAST_BYTES, NV_WINDOW_KEYBOARD_INSETS_BYTES,
    NV_WINDOW_POINTER_KIND_BYTES, NV_WINDOW_PRINTING_BYTES, NV_WINDOW_REDUCED_MOTION_BYTES,
    NV_WINDOW_SAFE_AREA_INSETS_BYTES, NV_WINDOW_TEXT_SCALE_BYTES, SERVICE_CHANNEL, SERVICE_WINDOW,
    LatchIntercept, WindowStateLatch,
};
pub use hot_patch::{
    attach_place_remap, is_same_file, FilePlaceRemap, HotPatchDecodeError, HotPatchMsg, PlaceHunk,
    PlaceMove, PlaceRemap, RemappedPlace, HOT_PATCH_PROTOCOL_DESC, HOT_PATCH_VERSION,
    HOT_PATCH_WIRE_MAGIC, PLACE_REMAP_META_TAG, STATE_SLOT_HEADER_BYTES, STATE_SLOT_LIVE,
    STATE_SLOT_PERSIST, STATE_SLOT_SCOPE_META, STATE_SLOT_STORAGE_BYTES, STATE_SLOT_VOLATILE,
    STATE_SNAPSHOT_HEADER_BYTES, STATE_SNAPSHOT_MAGIC, STATE_SNAPSHOT_VERSION,
};
pub use table::NV_PRIMARY_SLOT_NONE;
pub use text::{
    format_bytes_preview, has_visible_text, is_single_filename_component,
    is_zero_width_or_invisible_format,
};
pub use runtime::{
    FocusMove, NV_FOCUS_DIR_DOWN, NV_FOCUS_DIR_FIRST, NV_FOCUS_DIR_LAST, NV_FOCUS_DIR_LEFT,
    NV_FOCUS_DIR_NEXT, NV_FOCUS_DIR_PREV, NV_FOCUS_DIR_RIGHT, NV_FOCUS_DIR_UP,
    NV_FOCUS_TRAVERSE_MASK, NV_FOCUS_TRAVERSE_NONE, NV_FOCUS_TRAVERSE_NO_WRAP,
    NV_FOCUS_TRAVERSE_OUT_SCROLLED, NV_FOCUS_TRAVERSE_OUT_TRAPPED, NV_FOCUS_TRAVERSE_OUT_WRAPPED,
    NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
    NvInputDisposition, NV_INPUT_DISPOSITION_CONSUMED,
    NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT, NV_INPUT_DISPOSITION_PASS_THROUGH,
    NvGestureSettings, NvLayoutRect, NvModuleHandle, NvNodeRow, NvOverlayItem, NvParagraphSpan,
    NvPlaceholderLayout, NvRuntimeApi,
    NvRuntimeConfig, NvRuntimeGetInterfaceFn, NvRuntimeHandle, NvRuntimeHitTestParagraphFn,
    NvRuntimeIntrinsicSizeInvalidatedFn, NvRuntimeLayoutParagraphPlaceholdersFn,
    NvRuntimeMeasureParagraphFn, NvRuntimeMetrics,
    NvRuntimeStatus, NvRuntimeWakeFn, NvSceneFact, NvSceneView, NvScrollOffset, NvSurfaceMeasure,
    NvTickOutcome, NV_TICK_DEMAND_AFTER_MS, NV_TICK_DEMAND_IDLE, NV_TICK_DEMAND_NEXT_FRAME,
    SceneFact, SceneFactElem, SceneFactShape, SceneFactSpec, NV_SCENE_FACT_MAX,
    is_close_request_key, CLOSE_KEY_ESCAPE, CLOSE_KEY_GO_BACK, CLOSE_REQUEST_KEYS,
    NvFontSetting, NvTextParagraphView, NvTextRun, ParagraphRunCount, ParagraphRunIndex,
    TextRunFlags, NV_BASE_DIR_AUTO, NV_BASE_DIR_LTR, NV_BASE_DIR_RTL, NV_FONT_SETTING_SIZE,
    NV_LAYOUT_RECT_SIZE, NV_LINE_HEIGHT_AUTO, NV_LINE_HEIGHT_PERCENT, NV_LINE_HEIGHT_POINTS,
    NV_MEASURE_FLAG_DRY_RUN, NV_MEASURE_FLAG_IDEAL, NV_NODE_ROW_FLAG_INLINE,
    NV_NODE_ROW_FLAG_LIVE, NV_NODE_ROW_SIZE, NV_OVERLAY_FLAG_BACKDROP_SCRIM,
    NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE, NV_OVERLAY_FLAG_LIGHT_DISMISS, NV_OVERLAY_FLAG_MASK,
    NV_OVERLAY_FLAG_MODAL, NV_OVERLAY_FLAG_NATIVE, NV_OVERLAY_ITEM_SIZE, NV_OVERLAY_LAYER_MAX,
    NV_OVERLAY_LAYER_MENU, NV_OVERLAY_LAYER_MODAL, NV_OVERLAY_LAYER_POPOVER,
    NV_OVERLAY_LAYER_HINT, NV_OVERLAY_LAYER_TOAST, NV_OVERLAY_PLACEMENT_MAX, NvOverlayFlags,
    NvOverlayLayer,
    NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS,
    NV_PARAGRAPH_FLAG_MULTI_STYLE,
    NvLeafMeasureInput, NvHostEventCallbackFn, NvHostInvokeCompleteFn, NvRuntimeMeasureLeafFn,
    NvRuntimeMeasureLeafTextFn,
    NV_AVAIL_SPACE_DEFINITE, NV_AVAIL_SPACE_MAX_CONTENT, NV_AVAIL_SPACE_MIN_CONTENT,
    NV_BORDER_DOUBLE_MIN_WIDTH_TENTHS, NV_BOX_BORDERS_ANY_SIDE_MASK,
    NV_BOX_BORDERS_BORDER_STYLE_MAX, NV_BOX_BORDERS_DASH_ALIGN_MASK,
    NV_BOX_BORDERS_DASH_ALIGN_SHIFT, NV_BOX_BORDERS_DASH_CAP_MASK, NV_BOX_BORDERS_DASH_WORDS,
    NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, NV_BOX_BORDERS_FLAG_LOGICAL_INLINE,
    NV_BOX_BORDERS_FLAG_RING_COLOR, NV_BOX_BORDERS_FLAG_RING_INSET,
    NV_BOX_BORDERS_FLAG_RING_INSET_SET, NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR,
    NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH, NV_BOX_BORDERS_FLAG_RING_WIDTH,
    NV_BOX_BORDERS_HEADER_WORDS, NV_BOX_BORDERS_MAX_WORDS, NV_BOX_BORDERS_RING_ANY_MASK,
    NV_BOX_BORDERS_RING_WORDS, NV_BOX_BORDERS_SEMANTIC_WORDS, NV_BOX_BORDERS_SIDES_WORDS,
    NV_BOX_BORDERS_SIDE_BOTTOM, NV_BOX_BORDERS_SIDE_COLOR_MASK, NV_BOX_BORDERS_SIDE_COLOR_SHIFT,
    NV_BOX_BORDERS_SIDE_LEFT, NV_BOX_BORDERS_SIDE_RIGHT, NV_BOX_BORDERS_SIDE_STYLE_MASK,
    NV_BOX_BORDERS_SIDE_STYLE_SHIFT, NV_BOX_BORDERS_SIDE_TOP, NV_BOX_BORDERS_SIDE_WIDTH_MASK,
    NV_BOX_BORDERS_SIDE_WIDTH_SHIFT, NV_BOX_BORDERS_STYLE_BITS_PER_SIDE,
    NV_BOX_BORDERS_STYLE_BITS_SHIFT, NV_BOX_BORDERS_STYLE_MASK, NV_DASH_ALIGN_EVEN,
    NV_DASH_ALIGN_MAX, NV_DASH_ALIGN_RAW, NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX,
    NV_MASK_CUTOUT_MAX_SHAPES, NV_MASK_IMAGE_TAG_CONIC, NV_MASK_IMAGE_TAG_CUTOUT,
    NV_MASK_IMAGE_TAG_IMAGE, NV_MASK_IMAGE_TAG_LINEAR, NV_MASK_IMAGE_TAG_RADIAL,
    NV_MASK_MODE_ALPHA, NV_MASK_MODE_LUMINANCE, NV_SEMANTIC_COLOR_COUNT,
    NV_SEMANTIC_SLOT_ALPHA_FLAG, NV_SEMANTIC_SLOT_NONE_RAW, NV_SEMANTIC_SLOT_ROLE_MASK,
    NV_STROKE_CAP_BUTT, NV_STROKE_CAP_MAX, NV_STROKE_CAP_ROUND, NV_STROKE_CAP_SQUARE,
    NV_BLUR_MATERIAL_CHROME, NV_BLUR_MATERIAL_MAX, NV_BLUR_MATERIAL_NONE, NV_BLUR_MATERIAL_REGULAR,
    NV_BLUR_MATERIAL_SYSTEM_MATERIAL, NV_BLUR_MATERIAL_THICK, NV_BLUR_MATERIAL_THIN,
    NV_BLUR_MATERIAL_ULTRA_THIN,
    NV_FILTER_STAGE_BLUR, NV_FILTER_STAGE_DIRECTIONAL_BLUR, NV_FILTER_STAGE_DROP_SHADOW,
    NV_FILTER_STAGE_MATRIX, NV_FILTER_STAGE_MORPHOLOGY,
    NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT, NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT,
    NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN,
    NvAnimKeyframe, NvCommitResourcePayloadFn, NvCommitView, NvCompositorAnimCaps,
    NvCompositorAnimation, NvEmitCompositorAnimationFn, NvEmitParamOverrideFn,
    NvEmitPublishOverrideFn, NvEmitResourceOverrideFn, ResourceOverrideRecord,
    NvEmitSettledOverrideFn, NvParamOverride, NvPublishOverride, NvScrollContainer,
    NvTickHookCollectCompositorAnimsFn, NvTickHookCollectFn, NvTickHookCollectParamOverridesFn,
    NvTickHookCommitFn,
    NvTickHookClockFn, NvTickHookCompositorAnimCapsFn, NvTickHookDemandFn, NvTickHookLayoutFn, NvTickHookQueryFn,
    NvTickHookReducedMotionFn, NvTickHookAddFn, NvTickHookBindWakerFn, NvTickHookRegistrar,
    NvTickHookScrollFn, NvTickHookTickFn, NvTickHookVoidFn, NvTickHookVtable, NvTickHookWakeFn,
    NvTickHooksApi, NV_ANIM_KEYFRAME_SIZE, NV_COMPOSITOR_ANIMATION_SIZE, NV_COMP_ANIM_CAP_ALL,
    NV_COMP_ANIM_CAP_KEYFRAMES_BORDER_RADIUS, NV_COMP_ANIM_CAP_KEYFRAMES_COLOR,
    NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY, NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM,
    NV_COMP_ANIM_CAP_TRANSITION_SPRING, NV_COMP_ANIM_CAP_TRANSITION_TIMED,
    NV_COMP_ANIM_DIR_ALTERNATE, NV_COMP_ANIM_DIR_ALTERNATE_REVERSE, NV_COMP_ANIM_DIR_NORMAL,
    NV_COMP_ANIM_DIR_REVERSE, NV_COMP_ANIM_EASING_CUBIC_BEZIER, NV_COMP_ANIM_EASING_EASE,
    NV_COMP_ANIM_EASING_EASE_IN, NV_COMP_ANIM_EASING_EASE_IN_OUT, NV_COMP_ANIM_EASING_EASE_OUT,
    NV_COMP_ANIM_EASING_LINEAR, NV_COMP_ANIM_FILL_BACKWARDS, NV_COMP_ANIM_FILL_BOTH,
    NV_COMP_ANIM_FILL_FORWARDS, NV_COMP_ANIM_FILL_NONE, NV_COMP_ANIM_KIND_KEYFRAME,
    NV_COMP_ANIM_KIND_SPRING, NV_COMP_ANIM_KIND_TIMED, NV_COMP_ANIM_PLAY_PAUSED,
    NV_COMP_ANIM_PLAY_RUNNING, NV_COMP_ANIM_PROP_BACKGROUND, NV_COMP_ANIM_PROP_BORDER_COLOR,
    NV_COMP_ANIM_PROP_BORDER_RADIUS, NV_COMP_ANIM_PROP_OPACITY, NV_COMP_ANIM_PROP_ROTATE_DEG,
    NV_COMP_ANIM_PROP_SCALE_X, NV_COMP_ANIM_PROP_SCALE_Y, NV_COMP_ANIM_PROP_TRANSLATE_X,
    NV_COMP_ANIM_PROP_TRANSLATE_Y,
    NV_COMMIT_FLAG_SUPPRESS_TRANSITIONS, NV_COMMIT_FLAG_TOKENS_CHANGED, NV_LAYOUT_FLAG_SCROLL_ONLY,
    NV_OVERRIDE_ALL_MASK, NV_OVERRIDE_BACKGROUND,
    NV_OVERRIDE_BORDER_COLOR, NV_OVERRIDE_BORDER_RADIUS, NV_OVERRIDE_MIX_BLEND_MODE,
    NV_OVERRIDE_MIX_BLEND_MODE_MASK, NV_OVERRIDE_MIX_BLEND_MODE_MAX,
    NV_OVERRIDE_MIX_BLEND_MODE_SHIFT, NV_OVERRIDE_RESOURCES, NV_OVERRIDE_RES_BACKDROP_FILTER,
    NV_OVERRIDE_RES_BORDER_SHAPE, NV_OVERRIDE_RES_BOX_BORDERS, NV_OVERRIDE_RES_FIELDS,
    NV_OVERRIDE_RES_FILTER, NV_OVERRIDE_RES_MASK_IMAGE, NV_OVERRIDE_RES_MAX_WORDS,
    NV_OVERRIDE_CLIP_RECT, NV_OVERRIDE_OPACITY, NV_OVERRIDE_PERSPECTIVE, NV_OVERRIDE_RECT,
    NV_OVERRIDE_ROTATE_DEG, NV_OVERRIDE_ROTATE_X, NV_OVERRIDE_ROTATE_Y, NV_OVERRIDE_SCALE_X,
    NV_OVERRIDE_SCALE_Y, NV_OVERRIDE_SKEW_X, NV_OVERRIDE_SKEW_Y, NV_OVERRIDE_TEXT_COLOR,
    NV_OVERRIDE_TOP_LAYER_PROMOTE,
    NV_OVERRIDE_TRANSFORM, NV_OVERRIDE_TRANSFORM_ANY_MASK, NV_OVERRIDE_TRANSFORM_CHANNELS_MASK,
    NV_OVERRIDE_TRANSLATE_X, NV_OVERRIDE_TRANSLATE_Y, NV_OVERRIDE_TRANSLATE_Z,
    NV_OVERRIDE_VISUAL_MASK, NV_TRANSFORM_FLAG_BACKFACE_HIDDEN, NV_TRANSFORM_FLAG_PRESERVE_3D,
    NV_SCROLL_CONTAINER_ALLOW_X, NV_SCROLL_CONTAINER_ALLOW_Y, NV_SCROLL_CONTAINER_RTL,
    NV_PARAM_OVERRIDE_COLOR_RGBA, NV_PARAM_OVERRIDE_F32, NV_PARAM_OVERRIDE_I32,
    NV_PARAM_OVERRIDE_KIND_MAX, NV_PARAM_OVERRIDE_SIZE, NV_PARAM_OVERRIDE_VEC2,
    NV_PARAM_OVERRIDE_VEC3, NV_PARAM_OVERRIDE_VEC4,
    NV_SETTLED_PARAMS, NV_SETTLED_RECT, NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
    NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB, NV_PARAGRAPH_NONE, NV_PARAGRAPH_SPAN_SIZE,
    NV_MAX_TREE_DEPTH, NV_RES_TEXT_MAX_BYTES, NV_RUNTIME_ABI_VERSION, NV_RUNTIME_FLAG_HEADLESS,
    NV_RUNTIME_FLAG_OVERLAY_SCROLLBARS, NV_RUNTIME_SCHEMA_HASH, NV_TEXT_RUN_FLAG_HIDDEN, NV_TEXT_RUN_FLAG_INTERACTIVE, NV_TEXT_RUN_FLAG_NOWRAP,
    NV_TEXT_DECORATION_SET_COLOR, NV_TEXT_DECORATION_SET_OFFSET, NV_TEXT_DECORATION_SET_THICKNESS,
    NV_TEXT_RUN_FLAG_PLACEHOLDER, NV_TEXT_RUN_SIZE, NV_TEXT_WRAP_BALANCE, NV_TEXT_WRAP_NOWRAP,
    NV_TEXT_WRAP_PRETTY, NV_TEXT_WRAP_WRAP, NV_TOP_LAYER_STATE_HIDDEN,
    NV_TOP_LAYER_STATE_HOISTED, NV_TOP_LAYER_STATE_NONE, NV_BOX_KIND_BOX, NV_BOX_KIND_CONTENTS,
    NV_BOX_KIND_FLOW, NV_BOX_KIND_NONE, box_kind_has_box, NV_COLOR_SCHEME_DARK, NV_COLOR_SCHEME_LIGHT, NV_COLOR_SCHEME_NONE,
    NV_FOCUSABLE_HOST_MARK, NV_FOCUSABLE_NONE, NV_FOCUSABLE_OWN_MARK, NV_FOCUS_MOVES_BLUR,
    NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_RTL, NvWmEvent, NvWmOpenDesc, NvWmRect, NvWmStatus, NvWmToggleDebounce,
    NV_WM_ANCHOR_NONE, NV_WM_ANCHOR_SCREEN_RECT, NV_WM_ANCHOR_STATUS_ITEM,
    NV_WM_ANCHOR_SURFACE_RECT, NV_WM_EVENT_CLOSED, NV_WM_EVENT_CLOSE_REQUESTED,
    NV_WM_EVENT_FOCUSED, NV_WM_EVENT_MOVED, NV_WM_EVENT_OPENED, NV_WM_EVENT_RESIZED,
    NV_WM_EVENT_SCENE_STATE_CHANGED, NV_WM_EVENT_STATE_CHANGED, NV_WM_PRES_ANCHORED_FLYOUT,
    NV_WM_PRES_FLOATING_PANEL, NV_WM_PRES_HEADLESS, NV_WM_PRES_PIP, NV_WM_PRES_PRIMARY,
    NV_WM_PRES_SECONDARY, NV_WM_PRES_SHEET,
};
#[cfg(not(target_arch = "wasm32"))]
pub use sink::{
    direct_async_copy_after_start, direct_async_copy_create, direct_async_copy_trampoline,
    direct_async_release_buf,
};
#[cfg(target_arch = "wasm32")]
pub use sink::{
    wasm_async_done_trampoline, wasm_bytes_sink_trampoline, wasm_direct_alloc, wasm_direct_free,
};
pub use sink::{
    batch_err_to_ffi_status, catch_unwind_contained, catch_unwind_with,
    decode_async_opt_payload, decode_async_opt_string_err_payload,
    decode_async_payload, decode_async_string_err_payload, decode_event,
    decode_opt_raw_bytes_event, decode_opt_raw_bytes_ref, decode_opt_raw_str_ref,
    decode_raw_str_event, DirectHandle, HandleGuard,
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
    destroy_boxed_handle, direct_wire_arg, drop_boxed_arc, drop_boxed_async_ctx,
    drop_contained, drop_panic_payload, format_panic_payload, format_panic_payload_or,
    emit_encoded_event, emit_event, emit_opt_raw_event, finish_direct_batch_replies,
    get_direct_host_ops, global_direct_env, into_async_bytes_done, into_boxed_async_ctx,
    into_boxed_sync_ctx, invoke_async_bytes_done, invoke_bytes_sink, is_batch_op_status,
    is_batch_protocol_status, next_batch_gen, read_batch_header, read_validated_wire_slice,
    register_direct_host_ops, register_direct_wire_bridge, register_wire_bridge_for,
    run_boxed_async_batch_op, run_boxed_async_op, run_boxed_async_sync_op,
    run_boxed_async_teardown, run_boxed_cancel, run_boxed_sync_batch_op, run_boxed_sync_op,
    run_boxed_sync_teardown, run_direct_batch_ffi, run_wire_to_direct, send_async_err_code,
    send_async_opt_bytes, send_async_opt_wire, send_async_result, send_async_wire,
    set_current_batch_op, sink_bytes, try_with_bytes_sink, try_with_bytes_sink_once,
    validate_wire_exact, wasm_host_clock_ms, wasm_host_log, wasm_host_wake, wire_decode_empty,
    wire_decode_exact, wire_decode_opt_raw_bytes, wire_decode_raw_str,
    wire_dispatch_async_opt_raw, wire_dispatch_async_raw, wire_dispatch_async_reply,
    wire_dispatch_async_void, wire_dispatch_batch_replies, wire_dispatch_batch_void,
    wire_map_transport_err_string, wire_option_async_done_trampoline, wire_reply_encoded,
    wire_reply_fixed, wire_reply_opt_bytes, wire_to_direct_call_async, wire_to_direct_reply_ok,
    wire_to_direct_sync_status, with_bytes_sink, with_bytes_sink_once, write_batch_header,
    write_wire_batch_err, AsyncBytesDoneGuard, AsyncRouteSlot, BatchError, BatchOpDecode,
    BatchReadError, BatchReplyTable, BatchReplyToken, BatchReplyWriter, BoxedAsyncHost,
    BytesSinkError, DirectAsyncRoute, DirectAsyncSender, DirectAsyncStartScope, DirectBatchBuf,
    DirectBatchIter, DirectClient, DirectClientCore, DirectEvent, DirectHostOps,
    DirectHostRegistry, DirectOpsHeader, DirectOpsHeader as NvDirectOpsHeader,
    DirectStaticAsyncHub, DirectWireBridgeRegistry, HostOpsKeepAlive, HostOpsLease,
    LocalAsyncCallback, LocalAsyncTable, NvAsyncBytesDone, NvBytesSink, NvDirectAllocAsyncFn,
    NvDirectCancelAsyncFn, NvDirectCancelFn, NvDirectEventSink, NvDirectEventSinkFn,
    NvDirectGetHostOpsFn, NvDirectHostApi, NvDirectHostEnv, NvDirectRegisterOpsFn,
    NvDirectRegisterWireBridgeFn, NvDirectSurfaceTeardownFn, NvDirectUnregisterOpsFn,
    NvDirectWakeFn, NvDirectWireBridgeFn, NvModStatus, OwnedBatchReplies, OwnedHostOps,
    RuntimeServiceSlot, RustServiceHandle, RustServiceOps, RustWireResponder,
    StaticAsyncCallback, SurfaceToken, SurfaceToken as NvSurfaceToken, UnregisteredOps,
    WasmHostSyscalls, WasmHostTransport, WasmPushEventFn, WireClientCore,
    borrow_rust_service_state, dispatch_rust_async_wire, dispatch_rust_sync_wire,
    rust_module_event_sink, set_rust_module_event_sink, NV_DIRECT_ABI_VERSION, NV_DIRECT_BATCH_HEADER_SIZE,
    NV_DIRECT_BATCH_MAX_BYTES, NV_DIRECT_BATCH_MAX_OPS, NV_DIRECT_BATCH_NO_OP_INDEX,
    NV_DIRECT_BATCH_VERSION, NV_DIRECT_EVENT_FLAG_RETAINED, NV_DIRECT_METHOD_SUBMIT_BATCH,
    NV_DIRECT_OPS_FLAG_SURFACE_SCOPED, NV_IFACE_DIRECT_HOST, WASM_HOST_REQ_ID_BIT,
    WASM_HOST_SCRATCH_BYTES,
};
pub use style_types::{
    wcag_contrast_ratio, wcag_relative_luminance, ColorRgba, Dimension, EdgeInsets, FlexAlign,
    FlexDirection, FlexJustify, HexCss, HexRgb, StrokeCap,
};
#[cfg(feature = "wire")]
pub use value::{
    encode_bin_value, encode_bin_value_to_vec, BinArrayIter, BinArrayWriter, BinMapIter,
    BinMapWriter, BinValueView, BinWriter, NvValueTree, EMPTY_BIN_MAP,
};
pub use value::{
    NvArrayRef, NvMapEntry, NvMapRef, NvPropsRef, NvStrSlice, NvValue, NvValueArray,
    NvValueData, NvValueMap, NvValueRef, NvValueTag, NV_BIN_VALUE_MAX_DEPTH,
};

/// Compile-time enumerable variant axis (`recipe!`-generated enums, module value enums, UI
/// library variant/size enums, and `bool`).
///
/// Used by Studio's Component Page and runtime variant inspectors to iterate every case of a
/// component prop without runtime reflection or allocations.
pub trait VariantCases: Copy + PartialEq + 'static {
    /// All cases of this axis in declaration order.
    const ALL: &'static [Self];

    /// `true` when this axis is a boolean flag (`false`, `true`).
    const IS_BOOL: bool = false;

    /// Canonical case identifier (e.g. `"Primary"`, `"Sm"`, `"true"`).
    fn case_name(self) -> &'static str;
}

impl VariantCases for bool {
    const ALL: &'static [Self] = &[false, true];
    const IS_BOOL: bool = true;

    #[inline]
    fn case_name(self) -> &'static str {
        if self { "true" } else { "false" }
    }
}

/// Marker trait for owned non-`Copy` input types that are safe to clone when Studio's Component
/// Page repeats a mounted `#[component]` (`String`, `Cow<'static, str>`, `StyleSpec`,
/// `TypedStyle`, `ChildrenFn`, and `recipe!`-generated `*Slots` structs).
///
/// Arbitrary unknown non-`Copy` user structs intentionally do NOT implement this trait so dev
/// recording never clones wrappers around `Rc`/`Arc` or perturbs `Rc::try_unwrap`.
pub trait RepeatableInput: Clone + 'static {}

impl RepeatableInput for std::string::String {}
impl RepeatableInput for std::borrow::Cow<'static, str> {}
impl<T: RepeatableInput> RepeatableInput for Option<T> {}

/// Implements [`VariantCases`] for a unit-variant `Copy + PartialEq + 'static` enum.
#[macro_export]
macro_rules! impl_variant_cases {
    ($ty:ty => $($variant:ident),+ $(,)?) => {
        impl $crate::VariantCases for $ty {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            #[inline]
            fn case_name(self) -> &'static str {
                match self {
                    $(Self::$variant => stringify!($variant)),+
                }
            }
        }
    };
}

/// Implements canonical `status(self) -> NvModStatus` and `From<NvModStatus>` conversions for a
/// standard 7-variant module error enum (`Validation`, `Unsupported`, `PermissionDenied`,
/// `Cancelled`, `Io`, `Internal`, `Status(NvModStatus)`).
#[macro_export]
macro_rules! impl_standard_mod_error {
    ($err:ident) => {
        impl $err {
            /// Converts this error back into its canonical [`NvModStatus`]($crate::NvModStatus).
            #[must_use]
            #[inline]
            pub const fn status(self) -> $crate::NvModStatus {
                match self {
                    Self::Validation => $crate::NvModStatus::InvalidArg,
                    Self::Unsupported => $crate::NvModStatus::Unsupported,
                    Self::PermissionDenied => $crate::NvModStatus::PermissionDenied,
                    Self::Cancelled => $crate::NvModStatus::Cancelled,
                    Self::Io => $crate::NvModStatus::IoError,
                    Self::Internal => $crate::NvModStatus::InternalError,
                    Self::Status(st) => st,
                }
            }
        }

        impl From<$crate::NvModStatus> for $err {
            #[inline]
            fn from(status: $crate::NvModStatus) -> Self {
                match status {
                    $crate::NvModStatus::InvalidArg => Self::Validation,
                    $crate::NvModStatus::Unsupported => Self::Unsupported,
                    $crate::NvModStatus::PermissionDenied => Self::PermissionDenied,
                    $crate::NvModStatus::Cancelled => Self::Cancelled,
                    $crate::NvModStatus::IoError => Self::Io,
                    $crate::NvModStatus::InternalError => Self::Internal,
                    other => Self::Status(other),
                }
            }
        }
    };
}

pub use id::{
    hybrid_module_interface_id, ArenaOffset, ByteLen, DurationMs, DurationUs, EventFlags, EventId,
    FrameId, InterfaceId, NodeId, NodeIndex, PrimarySlot, ShortLen, SurfaceId, TimestampMs,
    TimestampUs, ZIndex, NV_HYBRID_INTERFACE_ID_BASE, NV_HYBRID_INTERFACE_ID_MASK, ROOT_NODE_ID,
};
