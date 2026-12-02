/* Canonical Apple (macOS AppKit NSPanel / NSPopover / NSVisualEffectView / NSApp presence &
 * dockTile badge / NSScreen displays; honest capabilities on iOS/tvOS/watchOS/visionOS) C-ABI
 * app-scene core.
 *
 * Compiled identically by SwiftPM (`NveAppSceneAppleCore`), CMake (`nve_app_scene_apple`),
 * and Cargo (`nve-app-scene` `build.rs` with `NVE_APP_SCENE_APPLE_RUST_BUILD=1`). */
#ifndef NVE_APP_SCENE_APPLE_CORE_H
#define NVE_APP_SCENE_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_AS_APPLE_OK_NONE 1
#define NVE_AS_APPLE_OK 0
#define NVE_AS_APPLE_UNSUPPORTED -2
#define NVE_AS_APPLE_INVALID_ARG -4
#define NVE_AS_APPLE_NOT_FOUND -5
#define NVE_AS_APPLE_INTERNAL_ERROR -8

/* Presence discriminants match `app_scene.nve.rs::AppPresence`. */
#define NVE_AS_PRESENCE_STANDARD 1u
#define NVE_AS_PRESENCE_ACCESSORY 2u
#define NVE_AS_PRESENCE_ADAPTIVE 3u

/* Chrome discriminants match `app_scene.nve.rs::FlyoutChrome`. */
#define NVE_AS_CHROME_FLOATING_PANEL 1u
#define NVE_AS_CHROME_ATTACHED_POPOVER 2u

/* Material discriminants match `app_scene.nve.rs::SurfaceMaterial`. */
#define NVE_AS_MATERIAL_OPAQUE 0u
#define NVE_AS_MATERIAL_TRANSPARENT 1u
#define NVE_AS_MATERIAL_POPOVER_VIBRANCY 2u
#define NVE_AS_MATERIAL_WINDOW_BACKDROP 3u

/* DismissPolicy discriminants match `app_scene.nve.rs::DismissPolicy`. */
#define NVE_AS_DISMISS_MANUAL 0u
#define NVE_AS_DISMISS_TRANSIENT 1u

/* FlyoutEdge discriminants match `app_scene.nve.rs::FlyoutEdge`. */
#define NVE_AS_EDGE_AUTO 0u
#define NVE_AS_EDGE_TOP 1u
#define NVE_AS_EDGE_BOTTOM 2u
#define NVE_AS_EDGE_LEFT 3u
#define NVE_AS_EDGE_RIGHT 4u

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NVE_APP_SCENE_APPLE_RUST_BUILD
#define nve_as_apple_capabilities nve_as_apple_rs_capabilities
#define nve_as_apple_core_create nve_as_apple_rs_core_create
#define nve_as_apple_core_set_callbacks nve_as_apple_rs_core_set_callbacks
#define nve_as_apple_core_shutdown nve_as_apple_rs_core_shutdown
#define nve_as_apple_core_destroy nve_as_apple_rs_core_destroy
#define nve_as_apple_set_presence nve_as_apple_rs_set_presence
#define nve_as_apple_activation_policy nve_as_apple_rs_activation_policy
#define nve_as_apple_set_badge nve_as_apple_rs_set_badge
#define nve_as_apple_get_badge nve_as_apple_rs_get_badge
#define nve_as_apple_list_displays nve_as_apple_rs_list_displays
#define nve_as_apple_primary_screen_height nve_as_apple_rs_primary_screen_height
#define nve_as_apple_top_left_to_cocoa_rect nve_as_apple_rs_top_left_to_cocoa_rect
#define nve_as_apple_notify_screen_parameters_changed_for_test \
  nve_as_apple_rs_notify_screen_parameters_changed_for_test
#define nve_as_apple_status_item_button_window nve_as_apple_rs_status_item_button_window
#define nve_as_apple_status_item_button_view nve_as_apple_rs_status_item_button_view
#define nve_as_apple_flyout_create nve_as_apple_rs_flyout_create
#define nve_as_apple_flyout_set_ignored_window nve_as_apple_rs_flyout_set_ignored_window
#define nve_as_apple_flyout_set_frame nve_as_apple_rs_flyout_set_frame
#define nve_as_apple_flyout_show nve_as_apple_rs_flyout_show
#define nve_as_apple_flyout_hide nve_as_apple_rs_flyout_hide
#define nve_as_apple_flyout_destroy nve_as_apple_rs_flyout_destroy
#define nve_as_apple_flyout_nswindow nve_as_apple_rs_flyout_nswindow
#define nve_as_apple_flyout_visual_effect_view nve_as_apple_rs_flyout_visual_effect_view
#define nve_as_apple_flyout_nspopover nve_as_apple_rs_flyout_nspopover
#define nve_as_apple_flyout_is_visible nve_as_apple_rs_flyout_is_visible
#define nve_as_apple_flyout_simulate_outside_click_for_test \
  nve_as_apple_rs_flyout_simulate_outside_click_for_test
#define nve_as_apple_flyout_simulate_resign_key_for_test \
  nve_as_apple_rs_flyout_simulate_resign_key_for_test
#define nve_as_apple_configure_nswindow_for_flyout nve_as_apple_rs_configure_nswindow_for_flyout
#define nve_as_apple_set_nswindow_position_top_left nve_as_apple_rs_set_nswindow_position_top_left
#define nve_as_apple_nswindow_from_nsview nve_as_apple_rs_nswindow_from_nsview
#endif

/* Exact 12-byte POD matching `AppSceneCapabilities` in `app_scene.nve.rs`. */
typedef struct NveAsAppleCapabilities {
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
} NveAsAppleCapabilities;

/* Exact 44-byte POD matching `DisplayInfo` in `app_scene.nve.rs`. */
typedef struct NveAsAppleDisplayInfo {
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
} NveAsAppleDisplayInfo;

typedef struct NveAsAppleFlyoutConfig {
  float x;
  float y;
  float width;
  float height;
  uint8_t chrome;              /* NVE_AS_CHROME_* */
  uint8_t material;            /* NVE_AS_MATERIAL_* */
  uint8_t dismiss_policy;      /* NVE_AS_DISMISS_* */
  uint8_t follow_active_space; /* 0 or 1 */
  uint8_t always_on_top;       /* 0 or 1 */
  uint8_t reserved0;
  uint8_t reserved1;
  uint8_t reserved2;
  float corner_radius;
} NveAsAppleFlyoutConfig;

typedef void (*nve_as_apple_str_cb)(void* ctx, const uint8_t* ptr, size_t len);
typedef void (*nve_as_apple_displays_changed_cb)(
    void* ctx,
    const NveAsAppleDisplayInfo* displays,
    size_t count);
typedef void (*nve_as_apple_flyout_dismissed_cb)(
    void* ctx,
    uint32_t surface_id,
    uint8_t has_point,
    float click_x,
    float click_y);

typedef struct NveAsAppleCallbacks {
  void* ctx;
  nve_as_apple_displays_changed_cb on_displays_changed;
  nve_as_apple_flyout_dismissed_cb on_flyout_dismissed;
} NveAsAppleCallbacks;

typedef struct NveAsAppleCore NveAsAppleCore;
typedef struct NveAsAppleFlyout NveAsAppleFlyout;

void nve_as_apple_capabilities(NveAsAppleCapabilities* out);

NveAsAppleCore* nve_as_apple_core_create(NveAsAppleCallbacks callbacks);
void nve_as_apple_core_set_callbacks(NveAsAppleCore* core, NveAsAppleCallbacks callbacks);
void nve_as_apple_core_shutdown(NveAsAppleCore* core);
void nve_as_apple_core_destroy(NveAsAppleCore* core);

/* Updates `NSApp.activationPolicy` (activating on promotion to Regular). */
int32_t nve_as_apple_set_presence(
    NveAsAppleCore* core,
    uint8_t presence,
    uint8_t has_promoting_window);

/* Returns `NSApp.activationPolicy` (0=Regular, 1=Accessory, 2=Prohibited, 255=non-macOS). */
uint8_t nve_as_apple_activation_policy(void);

/* Updates `NSApp.dockTile.badgeLabel` (`has_label == 0` clears badge). */
int32_t nve_as_apple_set_badge(
    NveAsAppleCore* core,
    uint8_t has_label,
    const uint8_t* label,
    size_t label_len);

/* Reads current `NSApp.dockTile.badgeLabel` (returns 1 if non-empty, 0 otherwise). */
uint8_t nve_as_apple_get_badge(nve_as_apple_str_cb cb, void* ctx);

/* Lists all active displays in top-left logical coordinates; returns total display count. */
size_t nve_as_apple_list_displays(NveAsAppleDisplayInfo* out_buf, size_t cap);

double nve_as_apple_primary_screen_height(void);

void nve_as_apple_top_left_to_cocoa_rect(
    float x,
    float y,
    float width,
    float height,
    double primary_height,
    double* out_x,
    double* out_y,
    double* out_w,
    double* out_h);

void nve_as_apple_notify_screen_parameters_changed_for_test(NveAsAppleCore* core);

/* Extracts `statusItem.button.window` and `statusItem.button` from an `NSStatusItem*`. */
void* nve_as_apple_status_item_button_window(void* ns_status_item);
void* nve_as_apple_status_item_button_view(void* ns_status_item);

/* Borderless non-activating `NSPanel` (`NSVisualEffectView`) or `NSPopover` flyout lifecycle. */
NveAsAppleFlyout* nve_as_apple_flyout_create(
    NveAsAppleCore* core,
    uint32_t surface_id,
    const NveAsAppleFlyoutConfig* cfg,
    void* content_nsview,
    void* ignored_status_window);

void nve_as_apple_flyout_set_ignored_window(
    NveAsAppleFlyout* flyout,
    void* ignored_status_window);

void nve_as_apple_flyout_set_frame(
    NveAsAppleFlyout* flyout,
    float x,
    float y,
    float width,
    float height);

int32_t nve_as_apple_flyout_show(
    NveAsAppleFlyout* flyout,
    void* positioning_nsview,
    float rel_x,
    float rel_y,
    float rel_w,
    float rel_h,
    uint8_t preferred_edge);

void nve_as_apple_flyout_hide(NveAsAppleFlyout* flyout);
void nve_as_apple_flyout_destroy(NveAsAppleFlyout* flyout);

void* nve_as_apple_flyout_nswindow(const NveAsAppleFlyout* flyout);
void* nve_as_apple_flyout_visual_effect_view(const NveAsAppleFlyout* flyout);
void* nve_as_apple_flyout_nspopover(const NveAsAppleFlyout* flyout);
uint8_t nve_as_apple_flyout_is_visible(const NveAsAppleFlyout* flyout);

/* Deterministic test hooks exercising the production click-outside and resign-key dismiss paths. */
uint8_t nve_as_apple_flyout_simulate_outside_click_for_test(
    NveAsAppleFlyout* flyout,
    float top_left_x,
    float top_left_y,
    void* clicked_nswindow);
uint8_t nve_as_apple_flyout_simulate_resign_key_for_test(NveAsAppleFlyout* flyout);

/* Configures an existing `NSWindow*` (e.g. `winit` window in `skia-shell`) for flyout/panel use:
 * level, collectionBehavior (CanJoinAllSpaces | FullScreenAuxiliary | Transient), hidesOnDeactivate,
 * and optional `NSVisualEffectView` vibrancy backdrop. */
void nve_as_apple_configure_nswindow_for_flyout(
    void* ns_window,
    uint8_t material,
    uint8_t follow_active_space,
    uint8_t is_floating_panel);

void nve_as_apple_set_nswindow_position_top_left(
    void* ns_window,
    float x,
    float y,
    float width,
    float height);

/* Resolves the owning `NSWindow*` (borrowed, non-owning) for an `NSView*` (e.g. `AppKitWindowHandle`). */
void* nve_as_apple_nswindow_from_nsview(void* ns_view);

#ifdef __cplusplus
}
#endif

#endif /* NVE_APP_SCENE_APPLE_CORE_H */
