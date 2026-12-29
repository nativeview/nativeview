/* Canonical Win32 + portable C11 app-scene OS core:
 * - UI-thread-owned hidden `HWND_MESSAGE` window for synchronous UI marshaling (`SendMessageW`),
 *   coalesced headless wake posting (`PostMessageW`), and 0-window residency
 * - UI-thread-marshaled `ITaskbarList3::SetOverlayIcon` app badge with COM thread affinity
 * - `EnumDisplayMonitors` + `INIT_ONCE`-cached `GetDpiForMonitor` -> non-overlapping stitched
 *   logical DIP displays and bijective logical <-> physical coordinate conversion
 * - Borderless `WS_POPUP` + `WS_EX_TOOLWINDOW | WS_EX_TOPMOST` flyout + DWM rounded corners.
 *
 * Strictly C11 (`/std:c11` MSVC `/W4 /WX` and MinGW `-std=gnu11 -Wall -Wextra -Werror` clean:
 * zero compound literals, zero non-constant aggregate initializers). */
#ifndef NV_APP_SCENE_WIN_CORE_H
#define NV_APP_SCENE_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_AS_WIN_OK_NONE 1
#define NV_AS_WIN_OK 0
#define NV_AS_WIN_UNSUPPORTED -2
#define NV_AS_WIN_INVALID_ARG -4
#define NV_AS_WIN_NOT_FOUND -5
#define NV_AS_WIN_CANCELLED -6
#define NV_AS_WIN_INTERNAL_ERROR -8

/* Presence discriminants match `app_scene.nv.rs::AppPresence`. */
#define NV_AS_WIN_PRESENCE_STANDARD 1u
#define NV_AS_WIN_PRESENCE_ACCESSORY 2u
#define NV_AS_WIN_PRESENCE_ADAPTIVE 3u

/* Material discriminants match `app_scene.nv.rs::SurfaceMaterial`. */
#define NV_AS_WIN_MATERIAL_OPAQUE 0u
#define NV_AS_WIN_MATERIAL_TRANSPARENT 1u
#define NV_AS_WIN_MATERIAL_POPOVER_VIBRANCY 2u
#define NV_AS_WIN_MATERIAL_WINDOW_BACKDROP 3u

/* Custom Win32 messages on the UI-thread message window (`WM_APP + 0x4F1` / `0x4F2`). */
#define NV_AS_WIN_WM_INVOKE 0x84F1u
#define NV_AS_WIN_WM_WAKE 0x84F2u

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NV_APP_SCENE_WIN_RUST_BUILD
#define nv_as_win_core_create nv_as_win_rs_core_create
#define nv_as_win_core_destroy nv_as_win_rs_core_destroy
#define nv_as_win_capabilities nv_as_win_rs_capabilities
#define nv_as_win_set_owner_hwnd nv_as_win_rs_set_owner_hwnd
#define nv_as_win_owner_hwnd nv_as_win_rs_owner_hwnd
#define nv_as_win_set_presence nv_as_win_rs_set_presence
#define nv_as_win_presence nv_as_win_rs_presence
#define nv_as_win_residency_hwnd nv_as_win_rs_residency_hwnd
#define nv_as_win_invoke_on_ui nv_as_win_rs_invoke_on_ui
#define nv_as_win_set_wake_callback nv_as_win_rs_set_wake_callback
#define nv_as_win_post_wake nv_as_win_rs_post_wake
#define nv_as_win_set_progress nv_as_win_rs_set_progress
#define nv_as_win_set_app_badge nv_as_win_rs_set_app_badge
#define nv_as_win_badge_copy nv_as_win_rs_badge_copy
#define nv_as_win_convert_monitor_rect nv_as_win_rs_convert_monitor_rect
#define nv_as_win_list_displays nv_as_win_rs_list_displays
#define nv_as_win_logical_rect_to_physical nv_as_win_rs_logical_rect_to_physical
#define nv_as_win_apply_flyout_style nv_as_win_rs_apply_flyout_style
#define nv_as_win_apply_flyout_morph nv_as_win_rs_apply_flyout_morph
#define nv_as_win_apply_tool_window_style nv_as_win_rs_apply_tool_window_style
#endif

typedef struct NvAsWinCapabilities {
  uint8_t supports_multi_surface;
  uint8_t supports_accessory_mode;
  uint8_t supports_anchored_flyout;
  uint8_t supports_status_item_anchor;
  uint8_t supports_global_positioning;
  uint8_t supports_sheet;
  uint8_t supports_pip;
  uint8_t supports_backdrop_material;
  uint8_t supports_app_badge;
  uint8_t reserved0;
  uint8_t reserved1;
  uint8_t reserved2;
} NvAsWinCapabilities;

typedef struct NvAsWinDisplayInfo {
  uint32_t display_id;
  float bounds_x;
  float bounds_y;
  float bounds_width;
  float bounds_height;
  float work_x;
  float work_y;
  float work_width;
  float work_height;
  float scale_factor;
  uint8_t is_primary;
  uint8_t reserved0;
  uint8_t reserved1;
  uint8_t reserved2;
} NvAsWinDisplayInfo;

typedef void (*nv_as_win_invoke_cb)(void* ctx);
typedef void (*nv_as_win_wake_cb)(void* ctx);

typedef struct NvAsWinCore NvAsWinCore;

NvAsWinCore* nv_as_win_core_create(void);
void nv_as_win_core_destroy(NvAsWinCore* core);

void nv_as_win_capabilities(const NvAsWinCore* core, NvAsWinCapabilities* out);

void nv_as_win_set_owner_hwnd(NvAsWinCore* core, void* hwnd);
void* nv_as_win_owner_hwnd(const NvAsWinCore* core);

int32_t nv_as_win_set_presence(NvAsWinCore* core, uint8_t presence);
uint8_t nv_as_win_presence(const NvAsWinCore* core);
void* nv_as_win_residency_hwnd(const NvAsWinCore* core);

/* Synchronously invokes `cb(ctx)` on the UI thread that created `core` (runs inline if already
 * on that thread). Safe to call from any thread. */
int32_t nv_as_win_invoke_on_ui(NvAsWinCore* core, nv_as_win_invoke_cb cb, void* ctx);

/* Registers and posts a coalesced async wake callback onto the UI thread (headless Surface 1). */
void nv_as_win_set_wake_callback(NvAsWinCore* core, nv_as_win_wake_cb cb, void* ctx);
uint8_t nv_as_win_post_wake(NvAsWinCore* core);

void nv_as_win_set_progress(NvAsWinCore* core, uint8_t visible, uint8_t busy,
                            uint8_t failed, uint8_t paused, uint8_t percent);

int32_t nv_as_win_set_app_badge(
    NvAsWinCore* core,
    const uint8_t* utf8_label,
    size_t label_len,
    uint8_t has_label);

size_t nv_as_win_badge_copy(const NvAsWinCore* core, uint8_t* out_buf, size_t cap);

/* Pure single-monitor physical -> logical DIP helper (portable + Win32 tests). */
void nv_as_win_convert_monitor_rect(
    int32_t mon_left,
    int32_t mon_top,
    int32_t mon_right,
    int32_t mon_bottom,
    int32_t work_left,
    int32_t work_top,
    int32_t work_right,
    int32_t work_bottom,
    uint32_t dpi,
    uint8_t is_primary,
    uint32_t display_id,
    NvAsWinDisplayInfo* out);

/* Enumerates active displays in coherent non-overlapping stitched logical DIP coordinates. */
size_t nv_as_win_list_displays(
    const NvAsWinCore* core,
    NvAsWinDisplayInfo* out,
    size_t cap);

/* Converts a stitched logical DIP rectangle back to physical virtual-screen pixels + target DPI
 * for `AdjustWindowRectExForDpi` + `SetWindowPos`. */
void nv_as_win_logical_rect_to_physical(
    float lx,
    float ly,
    float lw,
    float lh,
    int32_t* out_x,
    int32_t* out_y,
    int32_t* out_w,
    int32_t* out_h,
    uint32_t* out_dpi);

/* Configures `hwnd` as a borderless `WS_POPUP` + `WS_EX_TOOLWINDOW` (omitting `WS_EX_APPWINDOW`)
 * flyout with optional `WS_EX_TOPMOST` and Win11 rounded corners (`DWMWCP_ROUND`). */
int32_t nv_as_win_apply_flyout_style(void* hwnd, uint8_t material, uint8_t always_on_top, uint8_t rounded);
int32_t nv_as_win_apply_flyout_morph(void* hwnd, float lx, float ly, float lw, float lh, float corner_radius, float vibrancy_alpha);
int32_t nv_as_win_apply_tool_window_style(void* hwnd, uint8_t always_on_top);

#ifdef __cplusplus
}
#endif

#endif /* NV_APP_SCENE_WIN_CORE_H */
