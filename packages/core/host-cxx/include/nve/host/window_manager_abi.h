// Single-source C ABI (`nve_wm_*`) for `WindowManager`, zero-alloc `compute_flyout_rect`, and
// `ToggleDebounce` (`packages/core/runtime/src/wm_c_api.rs`), exported by `libnve_runtime`.
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nve/host/api.h"

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NVE_WM_OK = 0,
  NVE_WM_NOT_FOUND = 1,
  NVE_WM_ALREADY_EXISTS = 2,
  NVE_WM_PARENT_NOT_FOUND = 3,
  NVE_WM_INVALID_ARG = 4,
  NVE_WM_BLOCKED_BY_MODAL = 5,
  NVE_WM_NOT_CLOSE_PENDING = 6,
  NVE_WM_ALREADY_CLOSED = 7,
  NVE_WM_PANIC = 8,
};

enum {
  NVE_WM_PRES_HEADLESS = 1,
  NVE_WM_PRES_PRIMARY = 2,
  NVE_WM_PRES_SECONDARY = 3,
  NVE_WM_PRES_FLOATING_PANEL = 4,
  NVE_WM_PRES_PIP = 5,
  NVE_WM_PRES_SHEET = 6,
  NVE_WM_PRES_ANCHORED_FLYOUT = 7,
};

enum {
  NVE_WM_ANCHOR_NONE = 0,
  NVE_WM_ANCHOR_STATUS_ITEM = 1,
  NVE_WM_ANCHOR_SURFACE_RECT = 2,
  NVE_WM_ANCHOR_SCREEN_RECT = 3,
};

enum {
  NVE_WM_EVENT_OPENED = 1,
  NVE_WM_EVENT_CLOSE_REQUESTED = 2,
  NVE_WM_EVENT_CLOSED = 3,
  NVE_WM_EVENT_FOCUSED = 4,
  NVE_WM_EVENT_MOVED = 5,
  NVE_WM_EVENT_RESIZED = 6,
  NVE_WM_EVENT_STATE_CHANGED = 7,
  NVE_WM_EVENT_SCENE_STATE_CHANGED = 8,
};

typedef struct NveWindowManagerHandle NveWindowManager;

typedef struct NveWmRect {
  float x;
  float y;
  float width;
  float height;
} NveWmRect;

typedef struct NveWmOpenDesc {
  uint8_t presentation_kind;
  uint8_t modal;
  uint8_t always_on_top;
  uint8_t follow_active_space;
  uint32_t parent_surface_id;
  uint32_t flags;
  uint8_t state;
  uint8_t anchor_kind;
  uint8_t preferred_edge;
  uint8_t chrome;
  uint8_t sizing;
  uint8_t dismiss;
  uint8_t material;
  uint8_t has_anchor_rect;
  uint32_t anchor_id;
  NveWmRect bounds;
  NveWmRect anchor_rect;
  uint32_t _reserved;
} NveWmOpenDesc;

typedef struct NveWmEvent {
  uint8_t kind;
  uint8_t state;
  uint8_t _reserved[2];
  uint32_t surface_id;
  float x;
  float y;
  float width;
  float height;
  float scale_factor;
} NveWmEvent;

typedef struct NveWmToggleDebounce {
  uint64_t last_dismissed_ns;
  uint64_t window_ns;
  NveWmRect anchor_rect;
  uint8_t has_dismissal;
  uint8_t has_anchor_rect;
  uint8_t _reserved[6];
} NveWmToggleDebounce;

NveWindowManager* nve_wm_create(void);
void nve_wm_destroy(NveWindowManager* wm);

int32_t nve_wm_set_presence(NveWindowManager* wm, uint8_t presence);
uint8_t nve_wm_effective_presence(const NveWindowManager* wm);
uint8_t nve_wm_should_exit_on_last_window_closed(const NveWindowManager* wm);

int32_t nve_wm_open_window(
    NveWindowManager* wm,
    uint32_t surface_id,
    const NveWmOpenDesc* desc,
    const uint8_t* title_ptr,
    size_t title_len);

int32_t nve_wm_close_window(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint32_t* out_closed_ids,
    size_t cap,
    size_t* out_count);

int32_t nve_wm_request_close(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint8_t* out_emitted);

int32_t nve_wm_respond_close_request(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint8_t allow,
    uint32_t* out_closed_ids,
    size_t cap,
    size_t* out_count);

int32_t nve_wm_focus_window(
    NveWindowManager* wm,
    uint32_t surface_id,
    uint32_t* out_modal_blocker);

uint32_t nve_wm_active_modal_blocker(const NveWindowManager* wm, uint32_t surface_id);

int32_t nve_wm_set_bounds(
    NveWindowManager* wm,
    uint32_t surface_id,
    NveWmRect rect,
    float scale);

int32_t nve_wm_set_title(
    NveWindowManager* wm,
    uint32_t surface_id,
    const uint8_t* title_ptr,
    size_t title_len);

int32_t nve_wm_set_scene_state(NveWindowManager* wm, uint32_t surface_id, uint8_t state);

uint32_t nve_wm_focused_window(const NveWindowManager* wm);
uint32_t nve_wm_primary_window(const NveWindowManager* wm);
size_t nve_wm_open_count(const NveWindowManager* wm);
size_t nve_wm_visible_count(const NveWindowManager* wm);

int32_t nve_wm_drain_events(
    NveWindowManager* wm,
    NveWmEvent* out_events,
    size_t cap,
    size_t* out_count);

uint8_t nve_wm_compute_flyout_rect(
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

void nve_wm_toggle_debounce_init(NveWmToggleDebounce* debounce, uint64_t window_ms);
void nve_wm_toggle_debounce_record(
    NveWmToggleDebounce* debounce,
    uint64_t now_ns,
    uint8_t has_anchor,
    NveWmRect anchor);
uint8_t nve_wm_toggle_debounce_should_suppress(
    NveWmToggleDebounce* debounce,
    uint64_t now_ns,
    uint8_t has_point,
    float px,
    float py,
    uint8_t consume);
void nve_wm_toggle_debounce_clear(NveWmToggleDebounce* debounce);

#ifdef __cplusplus
}  // extern "C"
#endif

NVE_STATIC_ASSERT(sizeof(NveWmRect) == 16, "NveWmRect size");
NVE_STATIC_ASSERT(sizeof(NveWmOpenDesc) == 60, "NveWmOpenDesc size");
NVE_STATIC_ASSERT(offsetof(NveWmOpenDesc, parent_surface_id) == 4, "NveWmOpenDesc.parent_surface_id");
NVE_STATIC_ASSERT(offsetof(NveWmOpenDesc, bounds) == 24, "NveWmOpenDesc.bounds");
NVE_STATIC_ASSERT(offsetof(NveWmOpenDesc, anchor_rect) == 40, "NveWmOpenDesc.anchor_rect");
NVE_STATIC_ASSERT(sizeof(NveWmEvent) == 28, "NveWmEvent size");
NVE_STATIC_ASSERT(offsetof(NveWmEvent, surface_id) == 4, "NveWmEvent.surface_id");
NVE_STATIC_ASSERT(offsetof(NveWmEvent, scale_factor) == 24, "NveWmEvent.scale_factor");
NVE_STATIC_ASSERT(sizeof(NveWmToggleDebounce) == 40, "NveWmToggleDebounce size");
NVE_STATIC_ASSERT(offsetof(NveWmToggleDebounce, anchor_rect) == 16, "NveWmToggleDebounce.anchor_rect");
NVE_STATIC_ASSERT(offsetof(NveWmToggleDebounce, has_dismissal) == 32, "NveWmToggleDebounce.has_dismissal");
