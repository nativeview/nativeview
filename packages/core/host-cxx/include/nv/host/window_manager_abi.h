// Single-source C ABI (`nv_wm_*`) function declarations for `WindowManager`, zero-alloc
// `compute_flyout_rect`, `snap_rect_to_scale`, and `ToggleDebounce`
// (`packages/core/runtime/src/wm_c_api/`), exported by `libnv_runtime`.
//
// All POD structs (`NvWmRect`, `NvWmOpenDesc`, `NvWmEvent`, `NvWmToggleDebounce`), status
// enums (`NvWmStatus`), constants (`NV_WM_*`), and layout `NV_STATIC_ASSERT`s are single-sourced
// in `packages/core/abi/src/runtime/wm.rs` and generated into `nv_runtime_abi.generated.h`
// (`[INV:single-source-generated-abi]`).
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nv/generated/nv_runtime_abi.generated.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvWindowManagerHandle NvWindowManager;

NV_RUNTIME_API NvWindowManager* nv_wm_create(void);
NV_RUNTIME_API void nv_wm_destroy(NvWindowManager* wm);

NV_RUNTIME_API int32_t nv_wm_set_presence(NvWindowManager* wm, uint8_t presence);
NV_RUNTIME_API uint8_t nv_wm_effective_presence(const NvWindowManager* wm);
NV_RUNTIME_API uint8_t nv_wm_should_exit_on_last_window_closed(const NvWindowManager* wm);

NV_RUNTIME_API int32_t nv_wm_open_window(
    NvWindowManager* wm,
    uint32_t surface_id,
    const NvWmOpenDesc* desc,
    const uint8_t* title_ptr,
    size_t title_len);

NV_RUNTIME_API int32_t nv_wm_close_window(
    NvWindowManager* wm,
    uint32_t surface_id,
    uint32_t* out_closed_ids,
    size_t cap,
    size_t* out_count);

NV_RUNTIME_API int32_t nv_wm_request_close(
    NvWindowManager* wm,
    uint32_t surface_id,
    uint8_t* out_emitted);

NV_RUNTIME_API int32_t nv_wm_respond_close_request(
    NvWindowManager* wm,
    uint32_t surface_id,
    uint8_t allow,
    uint32_t* out_closed_ids,
    size_t cap,
    size_t* out_count);

NV_RUNTIME_API int32_t nv_wm_focus_window(
    NvWindowManager* wm,
    uint32_t surface_id,
    uint32_t* out_modal_blocker);

NV_RUNTIME_API uint32_t nv_wm_active_modal_blocker(
    const NvWindowManager* wm,
    uint32_t surface_id);

NV_RUNTIME_API int32_t nv_wm_set_bounds(
    NvWindowManager* wm,
    uint32_t surface_id,
    NvWmRect rect,
    float scale);

NV_RUNTIME_API int32_t nv_wm_set_title(
    NvWindowManager* wm,
    uint32_t surface_id,
    const uint8_t* title_ptr,
    size_t title_len);

NV_RUNTIME_API int32_t nv_wm_set_scene_state(
    NvWindowManager* wm,
    uint32_t surface_id,
    uint8_t state);

NV_RUNTIME_API uint32_t nv_wm_focused_window(const NvWindowManager* wm);
NV_RUNTIME_API uint32_t nv_wm_primary_window(const NvWindowManager* wm);
NV_RUNTIME_API size_t nv_wm_open_count(const NvWindowManager* wm);
NV_RUNTIME_API size_t nv_wm_visible_count(const NvWindowManager* wm);

NV_RUNTIME_API int32_t nv_wm_drain_events(
    NvWindowManager* wm,
    NvWmEvent* out_events,
    size_t cap,
    size_t* out_count);

NV_RUNTIME_API uint8_t nv_wm_compute_flyout_rect(
    NvWmRect anchor,
    float content_width,
    float content_height,
    NvWmRect work_area,
    uint8_t preferred_edge,
    uint8_t bar_edge,
    float anchor_gap,
    float clamp_margin,
    NvWmRect* out_rect,
    uint8_t* out_resolved_edge,
    uint8_t* out_flipped);

NV_RUNTIME_API uint8_t nv_wm_snap_rect_to_scale(
    NvWmRect rect,
    NvWmRect work_area,
    float scale_factor,
    NvWmRect* out_rect);

NV_RUNTIME_API void nv_wm_toggle_debounce_init(
    NvWmToggleDebounce* debounce,
    uint64_t window_ms);
NV_RUNTIME_API void nv_wm_toggle_debounce_record(
    NvWmToggleDebounce* debounce,
    uint64_t now_ns,
    uint8_t has_anchor,
    NvWmRect anchor);
NV_RUNTIME_API uint8_t nv_wm_toggle_debounce_should_suppress(
    NvWmToggleDebounce* debounce,
    uint64_t now_ns,
    uint8_t has_point,
    float px,
    float py,
    uint8_t consume);
NV_RUNTIME_API void nv_wm_toggle_debounce_clear(NvWmToggleDebounce* debounce);

#ifdef __cplusplus
}  // extern "C"
#endif
