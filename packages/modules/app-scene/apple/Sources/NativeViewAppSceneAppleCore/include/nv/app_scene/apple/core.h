/* Canonical Apple (macOS AppKit NSPanel / NSPopover / NSVisualEffectView / NSApp presence &
 * dockTile badge / NSScreen displays; honest capabilities on iOS/tvOS/watchOS/visionOS) C-ABI
 * app-scene core.
 *
 * Compiled identically by SwiftPM (`NativeViewAppSceneAppleCore`), CMake (`nv_app_scene_apple`),
 * and Cargo (`nativeview-app-scene` `build.rs` with `NV_APP_SCENE_APPLE_RUST_BUILD=1`). */
#ifndef NV_APP_SCENE_APPLE_CORE_H
#define NV_APP_SCENE_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_AS_APPLE_OK_NONE 1
#define NV_AS_APPLE_OK 0
#define NV_AS_APPLE_UNSUPPORTED -2
#define NV_AS_APPLE_INVALID_ARG -4
#define NV_AS_APPLE_NOT_FOUND -5
#define NV_AS_APPLE_INTERNAL_ERROR -8

/* Presence discriminants match `app_scene.nv.rs::AppPresence`. */
#define NV_AS_PRESENCE_STANDARD 1u
#define NV_AS_PRESENCE_ACCESSORY 2u
#define NV_AS_PRESENCE_ADAPTIVE 3u

/* Chrome discriminants match `app_scene.nv.rs::FlyoutChrome`. */
#define NV_AS_CHROME_FLOATING_PANEL 1u
#define NV_AS_CHROME_ATTACHED_POPOVER 2u

/* Material discriminants match `app_scene.nv.rs::SurfaceMaterial`. */
#define NV_AS_MATERIAL_OPAQUE 0u
#define NV_AS_MATERIAL_TRANSPARENT 1u
#define NV_AS_MATERIAL_POPOVER_VIBRANCY 2u
#define NV_AS_MATERIAL_WINDOW_BACKDROP 3u

/* DismissPolicy discriminants match `app_scene.nv.rs::DismissPolicy`. */
#define NV_AS_DISMISS_MANUAL 0u
#define NV_AS_DISMISS_TRANSIENT 1u

/* FlyoutEdge discriminants match `app_scene.nv.rs::FlyoutEdge`. */
#define NV_AS_EDGE_AUTO 0u
#define NV_AS_EDGE_TOP 1u
#define NV_AS_EDGE_BOTTOM 2u
#define NV_AS_EDGE_LEFT 3u
#define NV_AS_EDGE_RIGHT 4u

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_APP_SCENE_APPLE_RUST_BUILD
#define nv_as_apple_capabilities nv_as_apple_rs_capabilities
#define nv_as_apple_core_create nv_as_apple_rs_core_create
#define nv_as_apple_core_set_callbacks nv_as_apple_rs_core_set_callbacks
#define nv_as_apple_core_shutdown nv_as_apple_rs_core_shutdown
#define nv_as_apple_core_destroy nv_as_apple_rs_core_destroy
#define nv_as_apple_set_presence nv_as_apple_rs_set_presence
#define nv_as_apple_activation_policy nv_as_apple_rs_activation_policy
#define nv_as_apple_set_progress nv_as_apple_rs_set_progress
#define nv_as_apple_set_badge nv_as_apple_rs_set_badge
#define nv_as_apple_get_badge nv_as_apple_rs_get_badge
#define nv_as_apple_list_displays nv_as_apple_rs_list_displays
#define nv_as_apple_primary_screen_height nv_as_apple_rs_primary_screen_height
#define nv_as_apple_top_left_to_cocoa_rect nv_as_apple_rs_top_left_to_cocoa_rect
#define nv_as_apple_notify_screen_parameters_changed_for_test \
  nv_as_apple_rs_notify_screen_parameters_changed_for_test
#define nv_as_apple_status_item_button_window nv_as_apple_rs_status_item_button_window
#define nv_as_apple_status_item_button_view nv_as_apple_rs_status_item_button_view
#define nv_as_apple_flyout_create nv_as_apple_rs_flyout_create
#define nv_as_apple_flyout_set_ignored_window nv_as_apple_rs_flyout_set_ignored_window
#define nv_as_apple_flyout_set_frame nv_as_apple_rs_flyout_set_frame
#define nv_as_apple_flyout_apply_morph nv_as_apple_rs_flyout_apply_morph
#define nv_as_apple_flyout_show nv_as_apple_rs_flyout_show
#define nv_as_apple_flyout_hide nv_as_apple_rs_flyout_hide
#define nv_as_apple_flyout_destroy nv_as_apple_rs_flyout_destroy
#define nv_as_apple_flyout_nswindow nv_as_apple_rs_flyout_nswindow
#define nv_as_apple_flyout_visual_effect_view nv_as_apple_rs_flyout_visual_effect_view
#define nv_as_apple_flyout_nspopover nv_as_apple_rs_flyout_nspopover
#define nv_as_apple_flyout_is_visible nv_as_apple_rs_flyout_is_visible
#define nv_as_apple_flyout_simulate_outside_click_for_test \
  nv_as_apple_rs_flyout_simulate_outside_click_for_test
#define nv_as_apple_flyout_simulate_resign_key_for_test \
  nv_as_apple_rs_flyout_simulate_resign_key_for_test
#define nv_as_apple_configure_nswindow_for_flyout nv_as_apple_rs_configure_nswindow_for_flyout
#define nv_as_apple_set_nswindow_position_top_left nv_as_apple_rs_set_nswindow_position_top_left
#define nv_as_apple_apply_nswindow_morph nv_as_apple_rs_apply_nswindow_morph
#define nv_as_apple_nswindow_from_nsview nv_as_apple_rs_nswindow_from_nsview
#endif

/* Exact 12-byte POD matching `AppSceneCapabilities` in `app_scene.nv.rs`. */
typedef struct NvAsAppleCapabilities {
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
} NvAsAppleCapabilities;

/* Exact 44-byte POD matching `DisplayInfo` in `app_scene.nv.rs`. */
typedef struct NvAsAppleDisplayInfo {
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
} NvAsAppleDisplayInfo;

typedef struct NvAsAppleFlyoutConfig {
  float x;
  float y;
  float width;
  float height;
  uint8_t chrome;              /* NV_AS_CHROME_* */
  uint8_t material;            /* NV_AS_MATERIAL_* */
  uint8_t dismiss_policy;      /* NV_AS_DISMISS_* */
  uint8_t follow_active_space; /* 0 or 1 */
  uint8_t always_on_top;       /* 0 or 1 */
  uint8_t reserved0;
  uint8_t reserved1;
  uint8_t reserved2;
  float corner_radius;
} NvAsAppleFlyoutConfig;

typedef void (*nv_as_apple_str_cb)(void* ctx, const uint8_t* ptr, size_t len);
typedef void (*nv_as_apple_displays_changed_cb)(
    void* ctx,
    const NvAsAppleDisplayInfo* displays,
    size_t count);
typedef void (*nv_as_apple_flyout_dismissed_cb)(
    void* ctx,
    uint32_t surface_id,
    uint8_t has_point,
    float click_x,
    float click_y);

typedef struct NvAsAppleCallbacks {
  void* ctx;
  nv_as_apple_displays_changed_cb on_displays_changed;
  nv_as_apple_flyout_dismissed_cb on_flyout_dismissed;
} NvAsAppleCallbacks;

typedef struct NativeViewAsAppleCore NativeViewAsAppleCore;
typedef struct NvAsAppleFlyout NvAsAppleFlyout;

void nv_as_apple_capabilities(NvAsAppleCapabilities* out);

NativeViewAsAppleCore* nv_as_apple_core_create(NvAsAppleCallbacks callbacks);
void nv_as_apple_core_set_callbacks(NativeViewAsAppleCore* core, NvAsAppleCallbacks callbacks);
void nv_as_apple_core_shutdown(NativeViewAsAppleCore* core);
void nv_as_apple_core_destroy(NativeViewAsAppleCore* core);

/* Updates `NSApp.activationPolicy` (activating on promotion to Regular). */
int32_t nv_as_apple_set_presence(
    NativeViewAsAppleCore* core,
    uint8_t presence,
    uint8_t has_promoting_window);

/* Returns `NSApp.activationPolicy` (0=Regular, 1=Accessory, 2=Prohibited, 255=non-macOS). */
uint8_t nv_as_apple_activation_policy(void);

/* Updates `NSApp.dockTile.badgeLabel` (`has_label == 0` clears badge). */
void nv_as_apple_set_progress(NativeViewAsAppleCore* core, uint8_t visible, uint8_t busy,
                              uint8_t failed, uint8_t paused, uint8_t percent);

int32_t nv_as_apple_set_badge(
    NativeViewAsAppleCore* core,
    uint8_t has_label,
    const uint8_t* label,
    size_t label_len);

/* Reads current `NSApp.dockTile.badgeLabel` (returns 1 if non-empty, 0 otherwise). */
uint8_t nv_as_apple_get_badge(nv_as_apple_str_cb cb, void* ctx);

/* Lists all active displays in top-left logical coordinates; returns total display count. */
size_t nv_as_apple_list_displays(NvAsAppleDisplayInfo* out_buf, size_t cap);

double nv_as_apple_primary_screen_height(void);

void nv_as_apple_top_left_to_cocoa_rect(
    float x,
    float y,
    float width,
    float height,
    double primary_height,
    double* out_x,
    double* out_y,
    double* out_w,
    double* out_h);

void nv_as_apple_notify_screen_parameters_changed_for_test(NativeViewAsAppleCore* core);

/* Extracts `statusItem.button.window` and `statusItem.button` from an `NSStatusItem*`. */
void* nv_as_apple_status_item_button_window(void* ns_status_item);
void* nv_as_apple_status_item_button_view(void* ns_status_item);

/* Borderless non-activating `NSPanel` (`NSVisualEffectView`) or `NSPopover` flyout lifecycle. */
NvAsAppleFlyout* nv_as_apple_flyout_create(
    NativeViewAsAppleCore* core,
    uint32_t surface_id,
    const NvAsAppleFlyoutConfig* cfg,
    void* content_nsview,
    void* ignored_status_window);

void nv_as_apple_flyout_set_ignored_window(
    NvAsAppleFlyout* flyout,
    void* ignored_status_window);

void nv_as_apple_flyout_set_frame(NvAsAppleFlyout* flyout, float x, float y, float width, float height);
void nv_as_apple_flyout_apply_morph(NvAsAppleFlyout* flyout, float x, float y, float width, float height, float corner_radius, float vibrancy_alpha);

int32_t nv_as_apple_flyout_show(
    NvAsAppleFlyout* flyout,
    void* positioning_nsview,
    float rel_x,
    float rel_y,
    float rel_w,
    float rel_h,
    uint8_t preferred_edge);

void nv_as_apple_flyout_hide(NvAsAppleFlyout* flyout);
void nv_as_apple_flyout_destroy(NvAsAppleFlyout* flyout);

void* nv_as_apple_flyout_nswindow(const NvAsAppleFlyout* flyout);
void* nv_as_apple_flyout_visual_effect_view(const NvAsAppleFlyout* flyout);
void* nv_as_apple_flyout_nspopover(const NvAsAppleFlyout* flyout);
uint8_t nv_as_apple_flyout_is_visible(const NvAsAppleFlyout* flyout);

/* Deterministic test hooks exercising the production click-outside and resign-key dismiss paths. */
uint8_t nv_as_apple_flyout_simulate_outside_click_for_test(
    NvAsAppleFlyout* flyout,
    float top_left_x,
    float top_left_y,
    void* clicked_nswindow);
uint8_t nv_as_apple_flyout_simulate_resign_key_for_test(NvAsAppleFlyout* flyout);

/* Configures an existing `NSWindow*` (e.g. `winit` window in `skia-shell`) for flyout/panel use:
 * level, collectionBehavior (CanJoinAllSpaces | FullScreenAuxiliary | Transient), hidesOnDeactivate,
 * and optional `NSVisualEffectView` vibrancy backdrop. */
void nv_as_apple_configure_nswindow_for_flyout(
    void* ns_window,
    uint8_t material,
    uint8_t follow_active_space,
    uint8_t is_floating_panel);

void nv_as_apple_set_nswindow_position_top_left(void* ns_window, float x, float y, float width, float height);
void nv_as_apple_apply_nswindow_morph(void* ns_window, float x, float y, float width, float height, float corner_radius, float vibrancy_alpha);

/* Resolves the owning `NSWindow*` (borrowed, non-owning) for an `NSView*` (e.g. `AppKitWindowHandle`). */
void* nv_as_apple_nswindow_from_nsview(void* ns_view);

#ifdef __cplusplus
}
#endif

#endif /* NV_APP_SCENE_APPLE_CORE_H */
