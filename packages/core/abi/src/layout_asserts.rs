//! Unconditional compile-time ABI layout verification for every `#[repr(C)]` vtable,
//! POD struct, union, and FFI enum in `nativeview-abi`.
//!
//! Mirrors the C11/C++20 `NV_STATIC_ASSERT` checks emitted into `nv_abi.generated.h`
//! and `nv_runtime_abi.generated.h` so any Rust/C layout divergence fails compilation
//! immediately across both 32-bit and 64-bit targets.

use core::mem::{align_of, offset_of, size_of};

use crate::display_corners::DisplayCornerRadii;
use crate::event::{
    DragDropEvent, InteractionEvent, LayoutEvent, NvEvent, NvEventBatch, RawEventBytes,
    ScrollEvent, NV_EVENT_ALIGN, NV_EVENT_SIZE,
};
use crate::external_frame::{
    FrameBackingKind, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
    NvFramePlane, NvMappedPlane, NvVideoFrame, NV_VIDEO_FRAME_SIZE,
};
use crate::ffi::{NvBufferSlice, NvGestureDisposition, NvIntrinsicSize, NvSizeConstraints};
use crate::memory_pressure::{MemoryPressureLevel, NvMemoryTrimReport};
use crate::host::{
    NvHostCallbacks, NvHostEventBatchHeader, NvHostEventRecordHeader, NvHostStatus, NvOwnedBuf,
};
use crate::runtime::{
    NvLayoutRect, NvNodeRow, NvOverlayItem, NvParagraphSpan, NvRuntimeConfig,
    NvRuntimeMetrics, NvRuntimeStatus, NvSceneFact, NvSceneView, NvScrollOffset,
    NvFontSetting, NvSurfaceMeasure, NvTextParagraphView, NvTextRun,
    NV_FONT_SETTING_SIZE, NV_LAYOUT_RECT_SIZE, NV_NODE_ROW_SIZE,
    NV_OVERLAY_ITEM_SIZE, NV_PARAGRAPH_SPAN_SIZE, NV_TEXT_RUN_SIZE,
};
use crate::sink::SurfaceToken;
use crate::value::{
    NvMapEntry, NvStrSlice, NvValue, NvValueArray, NvValueData, NvValueMap, NvValueTag,
};

const PTR_SIZE: usize = size_of::<*const ()>();
const PTR_ALIGN: usize = align_of::<*const ()>();

// Pointer-width-aware assertions (compile-checked on both 32-bit and 64-bit targets).
const _: () = {
    // ---- Repr enums ----
    assert!(size_of::<NvGestureDisposition>() == 1);
    assert!(align_of::<NvGestureDisposition>() == 1);
    assert!(size_of::<InteractionEvent>() == 1);
    assert!(align_of::<InteractionEvent>() == 1);
    assert!(size_of::<ScrollEvent>() == 1);
    assert!(align_of::<ScrollEvent>() == 1);
    assert!(size_of::<LayoutEvent>() == 1);
    assert!(align_of::<LayoutEvent>() == 1);
    assert!(size_of::<DragDropEvent>() == 1);
    assert!(align_of::<DragDropEvent>() == 1);
    assert!(size_of::<NvHostStatus>() == 4);
    assert!(align_of::<NvHostStatus>() == 4);
    assert!(size_of::<NvValueTag>() == 4);
    assert!(align_of::<NvValueTag>() == 4);
    assert!(size_of::<FramePixelFormat>() == 1 && align_of::<FramePixelFormat>() == 1);
    assert!(size_of::<FrameColorSpace>() == 1 && align_of::<FrameColorSpace>() == 1);
    assert!(size_of::<FrameTransfer>() == 1 && align_of::<FrameTransfer>() == 1);
    assert!(size_of::<FrameColorRange>() == 1 && align_of::<FrameColorRange>() == 1);
    assert!(size_of::<FrameBackingKind>() == 1 && align_of::<FrameBackingKind>() == 1);
    assert!(size_of::<MemoryPressureLevel>() == 1 && align_of::<MemoryPressureLevel>() == 1);
    assert!(size_of::<NvMemoryTrimReport>() == 24);
    assert!(align_of::<NvMemoryTrimReport>() == align_of::<u64>());
    assert!(offset_of!(NvMemoryTrimReport, participants_notified) == 0);
    assert!(offset_of!(NvMemoryTrimReport, _pad) == 4);
    assert!(offset_of!(NvMemoryTrimReport, bytes_freed) == 8);
    assert!(offset_of!(NvMemoryTrimReport, entries_evicted) == 16);

    // ---- Core POD structs (ffi.rs) ----
    assert!(size_of::<NvBufferSlice>() == 2 * PTR_SIZE);
    assert!(align_of::<NvBufferSlice>() == PTR_ALIGN);
    assert!(offset_of!(NvBufferSlice, ptr) == 0);
    assert!(offset_of!(NvBufferSlice, len) == PTR_SIZE);

    assert!(size_of::<NvSizeConstraints>() == 16);
    assert!(align_of::<NvSizeConstraints>() == 4);
    assert!(offset_of!(NvSizeConstraints, min_w) == 0);
    assert!(offset_of!(NvSizeConstraints, min_h) == 4);
    assert!(offset_of!(NvSizeConstraints, max_w) == 8);
    assert!(offset_of!(NvSizeConstraints, max_h) == 12);

    assert!(size_of::<NvIntrinsicSize>() == 8);
    assert!(align_of::<NvIntrinsicSize>() == 4);
    assert!(offset_of!(NvIntrinsicSize, width) == 0);
    assert!(offset_of!(NvIntrinsicSize, height) == 4);

    assert!(size_of::<DisplayCornerRadii>() == 20);
    assert!(align_of::<DisplayCornerRadii>() == 4);
    assert!(offset_of!(DisplayCornerRadii, top_left) == 0);
    assert!(offset_of!(DisplayCornerRadii, top_right) == 4);
    assert!(offset_of!(DisplayCornerRadii, bottom_right) == 8);
    assert!(offset_of!(DisplayCornerRadii, bottom_left) == 12);
    assert!(offset_of!(DisplayCornerRadii, continuous) == 16);

    assert!(size_of::<SurfaceToken>() == 8);
    assert!(align_of::<SurfaceToken>() == 4);
    assert!(offset_of!(SurfaceToken, surface_id) == 0);
    assert!(offset_of!(SurfaceToken, reload_gen) == 4);

    // ---- Host capability structs (vtable slots locked by #[derive(NvAbi)]) ----
    assert!(size_of::<NvOwnedBuf>() == 4 * PTR_SIZE);
    assert!(align_of::<NvOwnedBuf>() == PTR_ALIGN);
    assert!(offset_of!(NvOwnedBuf, ptr) == 0);
    assert!(offset_of!(NvOwnedBuf, len) == PTR_SIZE);
    assert!(offset_of!(NvOwnedBuf, release) == 2 * PTR_SIZE);
    assert!(offset_of!(NvOwnedBuf, release_ctx) == 3 * PTR_SIZE);

    assert!(size_of::<NvHostCallbacks>() == 3 * PTR_SIZE);
    assert!(align_of::<NvHostCallbacks>() == PTR_ALIGN);
    assert!(offset_of!(NvHostCallbacks, host_ctx) == 0);
    assert!(offset_of!(NvHostCallbacks, invoke) == PTR_SIZE);
    assert!(offset_of!(NvHostCallbacks, channel_publish) == 2 * PTR_SIZE);

    assert!(size_of::<NvHostEventBatchHeader>() == 8);
    assert!(offset_of!(NvHostEventBatchHeader, magic) == 0);
    assert!(offset_of!(NvHostEventBatchHeader, version) == 4);
    assert!(offset_of!(NvHostEventBatchHeader, count) == 6);
    assert!(size_of::<NvHostEventRecordHeader>() == 32);
    assert!(align_of::<NvHostEventRecordHeader>() == 8);
    assert!(offset_of!(NvHostEventRecordHeader, kind) == 0);
    assert!(offset_of!(NvHostEventRecordHeader, flags) == 1);
    assert!(offset_of!(NvHostEventRecordHeader, _pad) == 2);
    assert!(offset_of!(NvHostEventRecordHeader, status) == 4);
    assert!(offset_of!(NvHostEventRecordHeader, service_id) == 8);
    assert!(offset_of!(NvHostEventRecordHeader, method_or_event_or_channel) == 12);
    assert!(offset_of!(NvHostEventRecordHeader, request_id) == 16);
    assert!(offset_of!(NvHostEventRecordHeader, len) == 24);
    assert!(offset_of!(NvHostEventRecordHeader, _pad2) == 28);

    // ---- Direct FFI value & event types (value/ffi_types.rs) ----
    assert!(size_of::<NvStrSlice>() == 2 * PTR_SIZE);
    assert!(align_of::<NvStrSlice>() == PTR_ALIGN);
    assert!(offset_of!(NvStrSlice, ptr) == 0);
    assert!(offset_of!(NvStrSlice, len) == PTR_SIZE);

    assert!(size_of::<NvValueArray>() == 2 * PTR_SIZE);
    assert!(align_of::<NvValueArray>() == PTR_ALIGN);
    assert!(offset_of!(NvValueArray, ptr) == 0);
    assert!(offset_of!(NvValueArray, len) == PTR_SIZE);

    assert!(size_of::<NvValueMap>() == 2 * PTR_SIZE);
    assert!(align_of::<NvValueMap>() == PTR_ALIGN);
    assert!(offset_of!(NvValueMap, ptr) == 0);
    assert!(offset_of!(NvValueMap, len) == PTR_SIZE);

    assert!(offset_of!(NvValueData, bool_val) == 0);
    assert!(offset_of!(NvValueData, i64_val) == 0);
    assert!(offset_of!(NvValueData, f64_val) == 0);
    assert!(offset_of!(NvValueData, str_val) == 0);
    assert!(offset_of!(NvValueData, bytes_val) == 0);
    assert!(offset_of!(NvValueData, array_val) == 0);
    assert!(offset_of!(NvValueData, map_val) == 0);

    assert!(offset_of!(NvValue, tag) == 0);
    assert!(offset_of!(NvValue, data) == align_of::<NvValueData>());
    assert!(
        size_of::<NvValue>()
            == (align_of::<NvValueData>() + size_of::<NvValueData>()).next_multiple_of(align_of::<NvValue>())
    );

    assert!(offset_of!(NvMapEntry, key) == 0);
    assert!(offset_of!(NvMapEntry, value) == size_of::<NvStrSlice>().next_multiple_of(align_of::<NvValue>()));
    assert!(
        size_of::<NvMapEntry>()
            == (offset_of!(NvMapEntry, value) + size_of::<NvValue>()).next_multiple_of(align_of::<NvMapEntry>())
    );

    assert!(size_of::<RawEventBytes>() == 8);
    assert!(align_of::<RawEventBytes>() == 4);
    assert!(offset_of!(RawEventBytes, offset) == 0);
    assert!(offset_of!(RawEventBytes, len) == 4);

    assert!(size_of::<NvEvent>() == NV_EVENT_SIZE);
    assert!(align_of::<NvEvent>() == NV_EVENT_ALIGN);
    assert!(offset_of!(NvEvent, timestamp) == 0);
    assert!(offset_of!(NvEvent, table) == 8);
    assert!(offset_of!(NvEvent, surface) == 16);
    assert!(offset_of!(NvEvent, node) == 20);
    assert!(offset_of!(NvEvent, event) == 24);
    assert!(offset_of!(NvEvent, flags) == 28);
    assert!(offset_of!(NvEvent, payload) == 32);
    assert!(offset_of!(NvEvent, bytes) == 56);

    assert!(offset_of!(NvEventBatch, events) == 0);
    assert!(offset_of!(NvEventBatch, bytes) == PTR_SIZE);
    assert!(offset_of!(NvEventBatch, event_count) == 2 * PTR_SIZE);
    assert!(offset_of!(NvEventBatch, bytes_len) == 2 * PTR_SIZE + 4);
    assert!(align_of::<NvEventBatch>() == PTR_ALIGN);
    assert!(size_of::<NvEventBatch>() == 2 * PTR_SIZE + 8);

    // ---- Word-table view (table.rs) ----
    assert!(offset_of!(crate::table::NvTableView, key_lo) == 0);
    assert!(offset_of!(crate::table::NvTableView, key_hi) == 4);
    assert!(offset_of!(crate::table::NvTableView, slot) == 8);
    assert!(offset_of!(crate::table::NvTableView, words) == 12);
    assert!(offset_of!(crate::table::NvTableView, row_count) == 16);
    assert!(offset_of!(crate::table::NvTableView, dirty_count) == 20);
    assert!(offset_of!(crate::table::NvTableView, detached_count) == 24);
    assert!(offset_of!(crate::table::NvTableView, row_index_dir_len) == 28);
    assert!(offset_of!(crate::table::NvTableView, row_index_page_count) == 32);
    assert!(offset_of!(crate::table::NvTableView, _pad0) == 36);
    assert!(offset_of!(crate::table::NvTableView, rows) == 40);
    assert!(offset_of!(crate::table::NvTableView, owners) == 40 + PTR_SIZE);
    assert!(offset_of!(crate::table::NvTableView, dirty_owners) == 40 + 2 * PTR_SIZE);
    assert!(offset_of!(crate::table::NvTableView, detached_owners) == 40 + 3 * PTR_SIZE);
    assert!(offset_of!(crate::table::NvTableView, row_index_dir) == 40 + 4 * PTR_SIZE);
    assert!(offset_of!(crate::table::NvTableView, row_index_pages) == 40 + 5 * PTR_SIZE);
    assert!(
        size_of::<crate::table::NvTableView>()
            == (40 + 6 * PTR_SIZE).next_multiple_of(align_of::<crate::table::NvTableView>())
    );

    // ---- Zero-copy runtime ABI types (runtime.rs) ----
    assert!(size_of::<NvRuntimeStatus>() == 4);
    assert!(align_of::<NvRuntimeStatus>() == 4);

    assert!(size_of::<NvLayoutRect>() == NV_LAYOUT_RECT_SIZE);
    assert!(align_of::<NvLayoutRect>() == 4);
    assert!(offset_of!(NvLayoutRect, x) == 0);
    assert!(offset_of!(NvLayoutRect, y) == 4);
    assert!(offset_of!(NvLayoutRect, width) == 8);
    assert!(offset_of!(NvLayoutRect, height) == 12);

    assert!(size_of::<NvSurfaceMeasure>() == 16);
    assert!(align_of::<NvSurfaceMeasure>() == 4);
    assert!(offset_of!(NvSurfaceMeasure, width) == 0);
    assert!(offset_of!(NvSurfaceMeasure, height) == 4);
    assert!(offset_of!(NvSurfaceMeasure, first_baseline) == 8);
    assert!(offset_of!(NvSurfaceMeasure, last_baseline) == 12);

    assert!(size_of::<NvNodeRow>() == NV_NODE_ROW_SIZE);
    assert!(align_of::<NvNodeRow>() == 4);
    assert!(offset_of!(NvNodeRow, table_set) == 0);
    assert!(offset_of!(NvNodeRow, parent) == 16);
    assert!(offset_of!(NvNodeRow, child_off) == 20);
    assert!(offset_of!(NvNodeRow, child_len) == 24);
    assert!(offset_of!(NvNodeRow, generation) == 28);
    assert!(offset_of!(NvNodeRow, primary_slot) == 29);
    assert!(offset_of!(NvNodeRow, effects) == 30);
    assert!(offset_of!(NvNodeRow, flags) == 31);

    assert!(size_of::<NvRuntimeConfig>() == 24);
    assert!(align_of::<NvRuntimeConfig>() == 4);
    assert!(offset_of!(NvRuntimeConfig, surface_id) == 0);
    assert!(offset_of!(NvRuntimeConfig, width) == 4);
    assert!(offset_of!(NvRuntimeConfig, height) == 8);
    assert!(offset_of!(NvRuntimeConfig, scale_factor) == 12);
    assert!(offset_of!(NvRuntimeConfig, flags) == 16);
    assert!(offset_of!(NvRuntimeConfig, _reserved) == 20);

    assert!(size_of::<NvRuntimeMetrics>() == 64);
    assert!(align_of::<NvRuntimeMetrics>() == align_of::<u64>()); // 4 on i386 System V
    assert!(offset_of!(NvRuntimeMetrics, frame_id) == 0);
    assert!(offset_of!(NvRuntimeMetrics, reconcile_us) == 8);
    assert!(offset_of!(NvRuntimeMetrics, layout_us) == 16);
    assert!(offset_of!(NvRuntimeMetrics, publish_us) == 24);
    assert!(offset_of!(NvRuntimeMetrics, wire_bytes_rx) == 32);
    assert!(offset_of!(NvRuntimeMetrics, wire_bytes_tx) == 40);
    assert!(offset_of!(NvRuntimeMetrics, live_nodes) == 48);
    assert!(offset_of!(NvRuntimeMetrics, dirty_nodes) == 52);
    assert!(offset_of!(NvRuntimeMetrics, pair_connected) == 56);
    assert!(offset_of!(NvRuntimeMetrics, _reserved) == 60);

    assert!(offset_of!(NvSceneView, schema_hash) == 0);
    assert!(offset_of!(NvSceneView, frame_id) == 8);
    assert!(offset_of!(NvSceneView, node_capacity) == 16);
    assert!(offset_of!(NvSceneView, dirty_count) == 20);
    assert!(offset_of!(NvSceneView, removed_count) == 24);
    assert!(offset_of!(NvSceneView, text_slab_len) == 28);
    assert!(offset_of!(NvSceneView, children_slab_len) == 32);
    assert!(offset_of!(NvSceneView, table_count) == 36);
    assert!(offset_of!(NvSceneView, scroll_count) == 40);
    assert!(offset_of!(NvSceneView, scene_epoch) == 44);
    assert!(size_of::<NvFontSetting>() == NV_FONT_SETTING_SIZE);
    assert!(align_of::<NvFontSetting>() == 4);
    assert!(offset_of!(NvFontSetting, tag) == 0);
    assert!(offset_of!(NvFontSetting, value) == 4);

    assert!(size_of::<NvTextRun>() == NV_TEXT_RUN_SIZE);
    assert!(align_of::<NvTextRun>() == 4);
    assert!(offset_of!(NvTextRun, text_off) == 0);
    assert!(offset_of!(NvTextRun, text_len) == 4);
    assert!(offset_of!(NvTextRun, node_id) == 8);
    assert!(offset_of!(NvTextRun, color) == 12);
    assert!(offset_of!(NvTextRun, background) == 16);
    assert!(offset_of!(NvTextRun, font_size) == 20);
    assert!(offset_of!(NvTextRun, letter_spacing) == 24);
    assert!(offset_of!(NvTextRun, line_height) == 28);
    assert!(offset_of!(NvTextRun, font_family_off) == 32);
    assert!(offset_of!(NvTextRun, font_family_len) == 36);
    assert!(offset_of!(NvTextRun, font_weight) == 40);
    assert!(offset_of!(NvTextRun, line_height_unit) == 42);
    assert!(offset_of!(NvTextRun, font_style) == 43);
    assert!(offset_of!(NvTextRun, text_decoration) == 44);
    assert!(offset_of!(NvTextRun, run_flags) == 45);
    assert!(offset_of!(NvTextRun, text_decoration_style) == 46);
    assert!(offset_of!(NvTextRun, text_decoration_set) == 47);
    assert!(offset_of!(NvTextRun, font_variations) == 48);
    assert!(offset_of!(NvTextRun, font_var_off) == 52);
    assert!(offset_of!(NvTextRun, font_var_len) == 54);
    assert!(offset_of!(NvTextRun, font_features) == 56);
    assert!(offset_of!(NvTextRun, font_feat_off) == 60);
    assert!(offset_of!(NvTextRun, font_feat_len) == 62);
    assert!(offset_of!(NvTextRun, baseline_shift) == 64);
    assert!(offset_of!(NvTextRun, font_family) == 68);
    assert!(offset_of!(NvTextRun, text_decoration_color) == 72);
    assert!(offset_of!(NvTextRun, text_decoration_thickness) == 76);
    assert!(offset_of!(NvTextRun, text_underline_offset) == 80);

    assert!(size_of::<NvParagraphSpan>() == NV_PARAGRAPH_SPAN_SIZE);
    assert!(align_of::<NvParagraphSpan>() == 4);
    assert!(offset_of!(NvParagraphSpan, owner_node_id) == 0);
    assert!(offset_of!(NvParagraphSpan, text_off) == 4);
    assert!(offset_of!(NvParagraphSpan, text_len) == 8);
    assert!(offset_of!(NvParagraphSpan, run_off) == 12);
    assert!(offset_of!(NvParagraphSpan, run_len) == 16);
    assert!(offset_of!(NvParagraphSpan, max_lines) == 20);
    assert!(offset_of!(NvParagraphSpan, text_align) == 24);
    assert!(offset_of!(NvParagraphSpan, white_space) == 25);
    assert!(offset_of!(NvParagraphSpan, word_break) == 26);
    assert!(offset_of!(NvParagraphSpan, overflow_wrap) == 27);
    assert!(offset_of!(NvParagraphSpan, base_direction) == 28);
    assert!(offset_of!(NvParagraphSpan, flags) == 29);
    assert!(offset_of!(NvParagraphSpan, text_wrap) == 30);
    assert!(offset_of!(NvParagraphSpan, _reserved) == 31);
    assert!(offset_of!(NvParagraphSpan, full_text_off) == 32);
    assert!(offset_of!(NvParagraphSpan, full_text_len) == 36);

    assert!(offset_of!(NvTextParagraphView, max_lines) == 0);
    assert!(offset_of!(NvTextParagraphView, run_count) == 4);
    assert!(offset_of!(NvTextParagraphView, text_align) == 8);
    assert!(offset_of!(NvTextParagraphView, white_space) == 9);
    assert!(offset_of!(NvTextParagraphView, word_break) == 10);
    assert!(offset_of!(NvTextParagraphView, overflow_wrap) == 11);
    assert!(offset_of!(NvTextParagraphView, base_direction) == 12);
    assert!(offset_of!(NvTextParagraphView, flags) == 13);
    assert!(offset_of!(NvTextParagraphView, text_wrap) == 14);
    assert!(offset_of!(NvTextParagraphView, _reserved) == 15);
    assert!(offset_of!(NvTextParagraphView, text) == 16);
    assert!(offset_of!(NvTextParagraphView, font_families_slab) == 16 + 2 * PTR_SIZE);
    assert!(offset_of!(NvTextParagraphView, runs) == 16 + 4 * PTR_SIZE);
    assert!(offset_of!(NvTextParagraphView, font_settings) == 16 + 5 * PTR_SIZE);
    assert!(offset_of!(NvTextParagraphView, font_setting_count) == 16 + 6 * PTR_SIZE);
    assert!(offset_of!(NvTextParagraphView, _pad) == 20 + 6 * PTR_SIZE);
    assert!(size_of::<NvTextParagraphView>() == 24 + 6 * PTR_SIZE);

    assert!(offset_of!(NvSceneView, dirty_resource_count) == 48);
    assert!(offset_of!(NvSceneView, moved_count) == 52);
    assert!(offset_of!(NvSceneView, paragraph_count) == 56);
    assert!(offset_of!(NvSceneView, paragraph_run_count) == 60);
    assert!(offset_of!(NvSceneView, paragraph_text_len) == 64);
    assert!(size_of::<NvOverlayItem>() == NV_OVERLAY_ITEM_SIZE);
    assert!(align_of::<NvOverlayItem>() == 4);
    assert!(offset_of!(NvOverlayItem, node_id) == 0);
    assert!(offset_of!(NvOverlayItem, x) == 4);
    assert!(offset_of!(NvOverlayItem, y) == 8);
    assert!(offset_of!(NvOverlayItem, width) == 12);
    assert!(offset_of!(NvOverlayItem, height) == 16);
    assert!(offset_of!(NvOverlayItem, flags) == 20);
    assert!(offset_of!(NvOverlayItem, layer) == 22);
    assert!(offset_of!(NvOverlayItem, placement) == 23);
    assert!(offset_of!(NvOverlayItem, backdrop_color) == 24);
    assert!(offset_of!(NvOverlayItem, anchor_node_id) == 28);

    assert!(offset_of!(NvSceneView, overlay_count) == 68);
    assert!(offset_of!(NvSceneView, text_slab_epoch) == 72);
    assert!(offset_of!(NvSceneView, paragraph_epoch) == 80);
    assert!(offset_of!(NvSceneView, rows) == 88);
    assert!(offset_of!(NvSceneView, rects) == 88 + PTR_SIZE);
    assert!(offset_of!(NvSceneView, text_slab) == 88 + 2 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, children_slab) == 88 + 3 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, dirty_indices) == 88 + 4 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, removed_ids) == 88 + 5 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, tables) == 88 + 6 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, scroll_offsets) == 88 + 7 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, dirty_resources) == 88 + 8 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, moved_indices) == 88 + 9 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, node_to_paragraph) == 88 + 10 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, paragraphs) == 88 + 11 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, paragraph_runs) == 88 + 12 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, paragraph_text) == 88 + 13 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, overlays) == 88 + 14 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, facts) == 88 + 15 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, fact_count) == 88 + 16 * PTR_SIZE);
    assert!(offset_of!(NvSceneView, compositor_animation_count) == 88 + 16 * PTR_SIZE + 4);
    assert!(offset_of!(NvSceneView, compositor_animations) == 88 + 16 * PTR_SIZE + 8);
    assert!(offset_of!(NvSceneView, anim_keyframes) == 88 + 17 * PTR_SIZE + 8);
    assert!(offset_of!(NvSceneView, anim_keyframe_count) == 88 + 18 * PTR_SIZE + 8);
    assert!(offset_of!(NvSceneView, param_override_count) == 88 + 18 * PTR_SIZE + 12);
    assert!(offset_of!(NvSceneView, param_overrides) == 88 + 18 * PTR_SIZE + 16);
    assert!(size_of::<NvSceneView>().is_multiple_of(8));
    assert!(size_of::<NvSceneView>() == (88 + 19 * PTR_SIZE + 16).next_multiple_of(8));
    assert!(size_of::<crate::runtime::NvParamOverride>() == crate::runtime::NV_PARAM_OVERRIDE_SIZE);
    assert!(align_of::<crate::runtime::NvParamOverride>() == 8);
    assert!(offset_of!(NvSceneFact, fact_id) == 0);
    assert!(offset_of!(NvSceneFact, stride) == 8);
    assert!(offset_of!(NvSceneFact, count) == 12);
    assert!(offset_of!(NvSceneFact, data) == 16);
    assert!(size_of::<NvSceneFact>() == 24);
    assert!(size_of::<NvScrollOffset>() == 12);
    assert!(offset_of!(NvScrollOffset, node_id) == 0);
    assert!(offset_of!(NvScrollOffset, x) == 4);
    assert!(offset_of!(NvScrollOffset, y) == 8);

    // ---- External frame ABI structs (fixed & 64-bit offsets/sizes locked by `#[derive(NvAbi)]`) ----
    assert!(align_of::<NvFramePlane>() == 4);
    assert!(align_of::<NvMappedPlane>() == PTR_ALIGN);
    assert!(offset_of!(NvMappedPlane, len) == PTR_SIZE);
    assert!(offset_of!(NvMappedPlane, stride_bytes) == 2 * PTR_SIZE);
    assert!(offset_of!(NvMappedPlane, pixel_stride) == 2 * PTR_SIZE + 4);
    assert!(offset_of!(NvMappedPlane, _pad) == 2 * PTR_SIZE + 6);
    assert!(size_of::<NvMappedPlane>() == 2 * PTR_SIZE + 8);

    assert!(align_of::<NvVideoFrame>() == align_of::<u64>());
    assert!(offset_of!(NvVideoFrame, retain_fn) == 96 + PTR_SIZE);
    assert!(offset_of!(NvVideoFrame, release_fn) == 96 + 2 * PTR_SIZE);
    assert!(offset_of!(NvVideoFrame, map_cpu_fn) == 96 + 3 * PTR_SIZE);
    assert!(offset_of!(NvVideoFrame, unmap_cpu_fn) == 96 + 4 * PTR_SIZE);
    assert!(offset_of!(NvVideoFrame, _reserved_ptr) == 96 + 5 * PTR_SIZE);
    assert!(size_of::<NvVideoFrame>() == NV_VIDEO_FRAME_SIZE);

    // `NvRuntimeApi` slots & ILP32-aligned size are locked by `#[derive(NvAbi)]` in `runtime/vtable.rs`.
};

// Exact 64-bit ABI verification matching the checked-in C/Swift/Dart/TS/Java artifacts.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<NvBufferSlice>() == 16);
    assert!(align_of::<NvBufferSlice>() == 8);
    assert!(size_of::<NvStrSlice>() == 16);
    assert!(align_of::<NvStrSlice>() == 8);
    assert!(size_of::<NvValueArray>() == 16);
    assert!(align_of::<NvValueArray>() == 8);
    assert!(size_of::<NvValueMap>() == 16);
    assert!(align_of::<NvValueMap>() == 8);
    assert!(size_of::<NvValueData>() == 16);
    assert!(align_of::<NvValueData>() == 8);

    assert!(size_of::<NvValue>() == 24);
    assert!(align_of::<NvValue>() == 8);
    assert!(offset_of!(NvValue, data) == 8);

    assert!(size_of::<NvMapEntry>() == 40);
    assert!(align_of::<NvMapEntry>() == 8);
    assert!(offset_of!(NvMapEntry, value) == 16);

    assert!(size_of::<NvEvent>() == 64);
    assert!(align_of::<NvEvent>() == 64);
    assert!(size_of::<NvEventBatch>() == 24);
    assert!(align_of::<NvEventBatch>() == 8);
    assert!(offset_of!(NvEventBatch, bytes) == 8);
    assert!(offset_of!(NvEventBatch, event_count) == 16);
    assert!(offset_of!(NvEventBatch, bytes_len) == 20);

    assert!(size_of::<NvHostCallbacks>() == 24);

    assert!(size_of::<crate::table::NvTableView>() == 88);
    assert!(align_of::<crate::table::NvTableView>() == 8);

    assert!(size_of::<NvTextParagraphView>() == 72);
    assert!(align_of::<NvTextParagraphView>() == 8);
    assert!(size_of::<NvSceneView>() == 256);
    assert!(size_of::<NvSceneFact>() == 24);
    assert!(align_of::<NvSceneView>() == 8);
    assert!(align_of::<NvMappedPlane>() == 8);
    assert!(align_of::<NvVideoFrame>() == 8);
    assert!(size_of::<crate::runtime::NvLeafMeasureInput>() == 96);
    assert!(align_of::<crate::runtime::NvLeafMeasureInput>() == 8);
    assert!(size_of::<crate::runtime::NvFrame0Environment>() == 80);
    assert!(align_of::<crate::runtime::NvFrame0Environment>() == 8);
    assert!(offset_of!(crate::runtime::NvFrame0Environment, launch_props) == 48);
    assert!(offset_of!(crate::runtime::NvFrame0Environment, viewport_width) == 60);
    assert!(offset_of!(crate::runtime::NvFrame0Environment, color_scheme) == 76);
    assert!(offset_of!(crate::runtime::NvFrame0Environment, reserved) == 78);
    assert!(size_of::<crate::runtime::NvPlaceholderLayout>() == 20);
    assert!(align_of::<crate::runtime::NvPlaceholderLayout>() == 4);
    assert!(size_of::<crate::runtime::NvRuntimeApi>() == 16 + 66 * 8);
    assert!(align_of::<crate::runtime::NvRuntimeApi>() == 8);
};
