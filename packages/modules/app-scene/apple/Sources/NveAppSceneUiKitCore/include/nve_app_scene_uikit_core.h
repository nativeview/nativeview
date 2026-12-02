#ifndef NVE_APP_SCENE_UIKIT_CORE_H
#define NVE_APP_SCENE_UIKIT_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes matching `NveModStatus` (`nve_abi.generated.h`). */
#define NVE_APP_SCENE_UIKIT_OK 0
#define NVE_APP_SCENE_UIKIT_UNSUPPORTED (-2)
#define NVE_APP_SCENE_UIKIT_PERMISSION_DENIED (-3)
#define NVE_APP_SCENE_UIKIT_INVALID_ARG (-4)
#define NVE_APP_SCENE_UIKIT_NOT_FOUND (-5)
#define NVE_APP_SCENE_UIKIT_IO_ERROR (-7)
#define NVE_APP_SCENE_UIKIT_INTERNAL_ERROR (-8)

/* Flyout edge discriminants matching `FlyoutEdge` (`app_scene.nve.rs`). */
#define NVE_APP_SCENE_EDGE_AUTO 0u
#define NVE_APP_SCENE_EDGE_TOP 1u
#define NVE_APP_SCENE_EDGE_BOTTOM 2u
#define NVE_APP_SCENE_EDGE_LEFT 3u
#define NVE_APP_SCENE_EDGE_RIGHT 4u

/* Opaque host-scoped token owning all presented popovers/sheets for one `UiKitAppSceneHost`. */
typedef struct NveAppSceneUiKitHost NveAppSceneUiKitHost;

typedef struct NveAppSceneUiKitCapabilities {
  bool supports_multi_surface;
  bool supports_accessory_mode;
  bool supports_anchored_flyout;
  bool supports_status_item_anchor;
  bool supports_global_positioning;
  bool supports_sheet;
  bool supports_pip;
  bool supports_backdrop_material;
  bool supports_app_badge;
} NveAppSceneUiKitCapabilities;

typedef struct NveAppSceneUiKitDisplayInfo {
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
  bool is_primary;
} NveAppSceneUiKitDisplayInfo;

typedef struct NveAppSceneUiKitRect {
  float x;
  float y;
  float width;
  float height;
} NveAppSceneUiKitRect;

typedef void (*nve_app_scene_uikit_dismiss_cb)(void* ctx, uint32_t surface_id);

/* Allocates an owned per-host presentation registry token (released with `host_destroy`). */
NveAppSceneUiKitHost* nve_app_scene_uikit_host_create(void);

/* Synchronously detaches all dismiss callbacks and schedules dismissal of active presentations. */
void nve_app_scene_uikit_host_destroy(NveAppSceneUiKitHost* host);

/* Queries live UIKit/iPadOS/visionOS scene capabilities honestly. */
void nve_app_scene_uikit_capabilities(NveAppSceneUiKitCapabilities* out_caps);

/* Sets or clears the Home Screen / app badge via `UNUserNotificationCenter.setBadgeCount`.
 * Pass `label_utf8 == NULL` or `label_len == 0` to clear (`0`). */
int32_t nve_app_scene_uikit_set_badge(const char* label_utf8, size_t label_len);

/* Enumerates connected `UIWindowScene` / `UIScreen` displays into `out_buf` (up to `cap`).
 * Writes total discovered count into `*out_count` (capped at `cap`). */
int32_t nve_app_scene_uikit_list_displays(
    NveAppSceneUiKitDisplayInfo* out_buf, size_t cap, size_t* out_count);

/* Requests a new iPadOS Stage Manager / visionOS scene via `requestSceneSessionActivation`. */
int32_t nve_app_scene_uikit_request_secondary_scene(
    const char* surface_key_utf8, size_t surface_key_len, uint32_t surface_id);

/* Presents a native `UIPopoverPresentationController` anchored to `anchor_rect` in the active
 * foreground `UIWindowScene`'s root view controller (iPadOS / visionOS). */
int32_t nve_app_scene_uikit_present_popover(
    NveAppSceneUiKitHost* host,
    uint32_t surface_id,
    NveAppSceneUiKitRect anchor_rect,
    float width,
    float height,
    uint8_t preferred_edge,
    bool transient_dismiss,
    nve_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx);

/* Updates the anchor rect / arrow direction of an already presented popover owned by `host`. */
int32_t nve_app_scene_uikit_reanchor_popover(
    NveAppSceneUiKitHost* host,
    uint32_t surface_id,
    NveAppSceneUiKitRect anchor_rect,
    uint8_t preferred_edge);

/* Presents a native `UISheetPresentationController` modal sheet on the active root VC. */
int32_t nve_app_scene_uikit_present_sheet(
    NveAppSceneUiKitHost* host,
    uint32_t surface_id,
    const char* title_utf8,
    size_t title_len,
    float width,
    float height,
    bool transient_dismiss,
    nve_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx);

/* Synchronously detaches dismiss callback and dismisses a presented popover or sheet by `surface_id`. */
int32_t nve_app_scene_uikit_dismiss_presented(NveAppSceneUiKitHost* host, uint32_t surface_id);

/* Brings the scene/window associated with `surface_id` (or key window) to the foreground. */
int32_t nve_app_scene_uikit_focus_surface(uint32_t surface_id);

#ifdef __cplusplus
}
#endif

#endif /* NVE_APP_SCENE_UIKIT_CORE_H */
