/* Canonical Win32 + portable C11 app-scene OS core:
 * - Hidden `HWND_MESSAGE` residency window (keeps message loop alive at 0 visible windows)
 * - `ITaskbarList3::SetOverlayIcon` app badge (graceful Unsupported when unavailable)
 * - `EnumDisplayMonitors` + `GetMonitorInfoW` + `GetDpiForMonitor` physical -> logical DIPs
 * - Borderless `WS_POPUP` + `WS_EX_TOOLWINDOW | WS_EX_TOPMOST` flyout + DWM rounded corners &
 *   Windows 11 Acrylic (`DWMSBT_TRANSIENTWINDOW`) / Mica (`DWMSBT_MAINWINDOW`) backdrop.
 *
 * Strictly C11 (`/std:c11` MSVC `/W4 /WX` and MinGW `-std=gnu11 -Wall -Wextra -Werror` clean:
 * zero compound literals, zero non-constant aggregate initializers). */
#ifndef NVE_APP_SCENE_WIN_CORE_H
#define NVE_APP_SCENE_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_AS_WIN_OK_NONE 1
#define NVE_AS_WIN_OK 0
#define NVE_AS_WIN_UNSUPPORTED -2
#define NVE_AS_WIN_INVALID_ARG -4
#define NVE_AS_WIN_NOT_FOUND -5
#define NVE_AS_WIN_CANCELLED -6
#define NVE_AS_WIN_INTERNAL_ERROR -8

/* Presence discriminants match `app_scene.nve.rs::AppPresence`. */
#define NVE_AS_WIN_PRESENCE_STANDARD 1u
#define NVE_AS_WIN_PRESENCE_ACCESSORY 2u
#define NVE_AS_WIN_PRESENCE_ADAPTIVE 3u

/* Material discriminants match `app_scene.nve.rs::SurfaceMaterial`. */
#define NVE_AS_WIN_MATERIAL_OPAQUE 0u
#define NVE_AS_WIN_MATERIAL_TRANSPARENT 1u
#define NVE_AS_WIN_MATERIAL_POPOVER_VIBRANCY 2u
#define NVE_AS_WIN_MATERIAL_WINDOW_BACKDROP 3u

/* Custom Win32 message (`WM_APP + 0x4F1`) used to marshal async OS realization onto UI thread. */
#define NVE_AS_WIN_WM_REALIZE 0x84F1u

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NVE_APP_SCENE_WIN_RUST_BUILD
#define nve_as_win_core_create nve_as_win_rs_core_create
#define nve_as_win_core_destroy nve_as_win_rs_core_destroy
#define nve_as_win_capabilities nve_as_win_rs_capabilities
#define nve_as_win_set_owner_hwnd nve_as_win_rs_set_owner_hwnd
#define nve_as_win_owner_hwnd nve_as_win_rs_owner_hwnd
#define nve_as_win_set_presence nve_as_win_rs_set_presence
#define nve_as_win_presence nve_as_win_rs_presence
#define nve_as_win_residency_hwnd nve_as_win_rs_residency_hwnd
#define nve_as_win_set_realize_callback nve_as_win_rs_set_realize_callback
#define nve_as_win_post_realize nve_as_win_rs_post_realize
#define nve_as_win_set_app_badge nve_as_win_rs_set_app_badge
#define nve_as_win_badge_copy nve_as_win_rs_badge_copy
#define nve_as_win_convert_monitor_rect nve_as_win_rs_convert_monitor_rect
#define nve_as_win_list_displays nve_as_win_rs_list_displays
#define nve_as_win_apply_flyout_style nve_as_win_rs_apply_flyout_style
#define nve_as_win_apply_tool_window_style nve_as_win_rs_apply_tool_window_style
#endif

typedef struct NveAsWinCapabilities {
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
} NveAsWinCapabilities;

typedef struct NveAsWinDisplayInfo {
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
} NveAsWinDisplayInfo;

typedef void (*nve_as_win_realize_cb)(void* ctx);

typedef struct NveAsWinCore NveAsWinCore;

NveAsWinCore* nve_as_win_core_create(void);
void nve_as_win_core_destroy(NveAsWinCore* core);

void nve_as_win_capabilities(const NveAsWinCore* core, NveAsWinCapabilities* out);

void nve_as_win_set_owner_hwnd(NveAsWinCore* core, void* hwnd);
void* nve_as_win_owner_hwnd(const NveAsWinCore* core);

int32_t nve_as_win_set_presence(NveAsWinCore* core, uint8_t presence);
uint8_t nve_as_win_presence(const NveAsWinCore* core);
void* nve_as_win_residency_hwnd(const NveAsWinCore* core);

void nve_as_win_set_realize_callback(NveAsWinCore* core, nve_as_win_realize_cb cb, void* ctx);
uint8_t nve_as_win_post_realize(NveAsWinCore* core);

int32_t nve_as_win_set_app_badge(
    NveAsWinCore* core,
    const uint8_t* utf8_label,
    size_t label_len,
    uint8_t has_label);

size_t nve_as_win_badge_copy(const NveAsWinCore* core, uint8_t* out_buf, size_t cap);

/* Pure physical-pixel -> logical-DIP conversion helper (exercised by portable + Win32 tests). */
void nve_as_win_convert_monitor_rect(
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
    NveAsWinDisplayInfo* out);

/* Enumerates active displays; returns total display count (fills up to `cap` entries). */
size_t nve_as_win_list_displays(
    const NveAsWinCore* core,
    NveAsWinDisplayInfo* out,
    size_t cap);

/* Configures `hwnd` as a borderless `WS_POPUP` + `WS_EX_TOOLWINDOW` (omitting `WS_EX_APPWINDOW`)
 * flyout with optional `WS_EX_TOPMOST`, Win11 rounded corners (`DWMWCP_ROUND`), and
 * Acrylic (`DWMSBT_TRANSIENTWINDOW`) / Mica (`DWMSBT_MAINWINDOW`) system backdrop. */
int32_t nve_as_win_apply_flyout_style(
    void* hwnd,
    uint8_t material,
    uint8_t always_on_top,
    uint8_t rounded);

/* Configures `hwnd` with `WS_EX_TOOLWINDOW` (omitting `WS_EX_APPWINDOW`) for floating panels/PiP. */
int32_t nve_as_win_apply_tool_window_style(void* hwnd, uint8_t always_on_top);

#ifdef __cplusplus
}
#endif

#endif /* NVE_APP_SCENE_WIN_CORE_H */
