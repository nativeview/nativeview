// Single-source C ABI (`nve_wm_*`) function declarations for `WindowManager`, zero-alloc
// `compute_flyout_rect`, `snap_rect_to_scale`, and `ToggleDebounce`
// (`packages/core/runtime/src/wm_c_api/`), exported by `libnve_runtime`.
//
// All POD structs (`NveWmRect`, `NveWmOpenDesc`, `NveWmEvent`, `NveWmToggleDebounce`), status
// enums (`NveWmStatus`), constants (`NVE_WM_*`), and layout `NVE_STATIC_ASSERT`s are single-sourced
// in `packages/core/abi/src/runtime/wm.rs` and generated into `nve_runtime_abi.generated.h`
// (`[INV:single-source-generated-abi]`).
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nve/generated/nve_runtime_abi.generated.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NveWindowManagerHandle NveWindowManager;

NVE_RUNTIME_API NveWindowManager* nve_wm_create(void);
NVE_RUNTIME_API void nve_wm_destroy(NveWindowManager* wm);

NVE_RUNTIME_API int32_t nve_wm_set_presence(NveWindowManager* wm, uint8_t presence);
NVE_RUNTIME_API uint8_t nve_wm_effective_presence(const NveWindowManager* wm);
NVE_RUNTIME_API uint8_t nve_wm_should_exit_on_last_window_closed(const NveWindowManager* wm);

NVE_RUNTIME_API int32_t nve_wm_open_window(
    NveWindowManager* wm,
    uint32_t surface_id,
    const NveWmOpenDesc* desc,
    const uint8_t* title_ptr,
    size_t title_len);

NVE_RUNTIME_API int32_t nve_wm_close_window(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint32_t* out_closed_ids,
    size_t cap,
    size_t* out_count);

NVE_RUNTIME_API int32_t nve_wm_request_close(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint8_t* out_emitted);

NVE_RUNTIME_API int32_t nve_wm_respond_close_request(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint8_t allow,
    uint32_t* out_closed_ids,
    size_t cap,
    size_t* out_count);

NVE_RUNTIME_API int32_t nve_wm_focus_window(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint32_t* out_modal_blocker);

NVE_RUNTIME_API uint32_t nve_wm_active_modal_blocker(
    const NveWindowManager* wm,
    uint32_t surface_id);

NVE_RUNTIME_API int32_t nve_wm_set_bounds(
    NveWindowManager* wm,
    uint32_t surface_id,
    NveWmRect rect,
    float scale);

NVE_RUNTIME_API int32_t nve_wm_set_title(
    NveWindowManager* wm,
    uint32_t surface_id,
    const uint8_t* title_ptr,
    size_t title_len);

NVE_RUNTIME_API int32_t nve_wm_set_scene_state(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint8_t state);

NVE_RUNTIME_API uint32_t nve_wm_focused_window(const NveWindowManager* wm);
NVE_RUNTIME_API uint32_t nve_wm_primary_window(const NveWindowManager* wm);
NVE_RUNTIME_API size_t nve_wm_open_count(const NveWindowManager* wm);
NVE_RUNTIME_API size_t nve_wm_visible_count(const NveWindowManager* wm);

NVE_RUNTIME_API int32_t nve_wm_drain_events(
    NveWindowManager* wm,
    NveWmEvent* out_events,
    size_t cap,
    size_t* out_count);

NVE_RUNTIME_API uint8_t nve_wm_compute_flyout_rect(
    NveWmRect anchor,
    float content_width,
    float content_height,
    NveWmRect work_area,
    uint8_t preferred_edge,
    uint8_t bar_edge,
    float anchor_gap,
    float clamp_margin,
    NveWmRect* out_rect,
    uint8_t* out_resolved_edge,
    uint8_t* out_flipped);

NVE_RUNTIME_API uint8_t nve_wm_snap_rect_to_scale(
    NveWmRect rect,
    NveWmRect work_area,
    float scale_factor,
    NveWmRect* out_rect);

NVE_RUNTIME_API void nve_wm_toggle_debounce_init(
    NveWmToggleDebounce* debounce,
    uint64_t window_ms);
NVE_RUNTIME_API void nve_wm_toggle_debounce_record(
    NveWmToggleDebounce* debounce,
    uint64_t now_ns,
    uint8_t has_anchor,
    NveWmRect anchor);
NVE_RUNTIME_API uint8_t nve_wm_toggle_debounce_should_suppress(
    NveWmToggleDebounce* debounce,
    uint64_t now_ns,
    uint8_t has_point,
    float px,
    float py,
    uint8_t consume);
NVE_RUNTIME_API void nve_wm_toggle_debounce_clear(NveWmToggleDebounce* debounce);

#ifdef __cplusplus
}  // extern "C"
#endif
