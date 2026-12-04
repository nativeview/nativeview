/* Canonical Apple (macOS AppKit NSMenu / NSStatusItem; honest all-false on iOS/tvOS/watchOS/visionOS)
 * C-ABI desktop-menu core.
 * Compiled identically by SwiftPM (`NativeViewDesktopMenuAppleCore`), CMake (`nv_desktop_menu_apple`),
 * `scripts/check-suites.sh`, and Cargo (`nativeview-desktop-menu` `build.rs`). */
#ifndef NV_DESKTOP_MENU_APPLE_CORE_H
#define NV_DESKTOP_MENU_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_DM_APPLE_OK_NONE 1
#define NV_DM_APPLE_OK 0
#define NV_DM_APPLE_UNSUPPORTED -2
#define NV_DM_APPLE_INVALID_ARG -4
#define NV_DM_APPLE_NOT_FOUND -5
#define NV_DM_APPLE_CANCELLED -6
#define NV_DM_APPLE_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_DESKTOP_MENU_APPLE_RUST_BUILD
#define nv_dm_apple_capabilities nv_dm_apple_rs_capabilities
#define nv_dm_apple_host_create nv_dm_apple_rs_host_create
#define nv_dm_apple_host_set_callbacks nv_dm_apple_rs_host_set_callbacks
#define nv_dm_apple_host_shutdown nv_dm_apple_rs_host_shutdown
#define nv_dm_apple_host_destroy nv_dm_apple_rs_host_destroy
#define nv_dm_apple_bind_window nv_dm_apple_rs_bind_window
#define nv_dm_apple_unbind_window nv_dm_apple_rs_unbind_window
#define nv_dm_apple_set_app_menu nv_dm_apple_rs_set_app_menu
#define nv_dm_apple_set_window_menu nv_dm_apple_rs_set_window_menu
#define nv_dm_apple_update_item nv_dm_apple_rs_update_item
#define nv_dm_apple_show_context_menu nv_dm_apple_rs_show_context_menu
#define nv_dm_apple_set_tray_icon nv_dm_apple_rs_set_tray_icon
#define nv_dm_apple_update_tray_icon nv_dm_apple_rs_update_tray_icon
#define nv_dm_apple_remove_tray_icon nv_dm_apple_rs_remove_tray_icon
#define nv_dm_apple_get_tray_anchor_rect nv_dm_apple_rs_get_tray_anchor_rect
#define nv_dm_apple_app_menu_handle nv_dm_apple_rs_app_menu_handle
#define nv_dm_apple_item_handle nv_dm_apple_rs_item_handle
#define nv_dm_apple_tray_item_handle nv_dm_apple_rs_tray_item_handle
#define nv_dm_apple_inspect_item nv_dm_apple_rs_inspect_item
#define nv_dm_apple_inspect_tray nv_dm_apple_rs_inspect_tray
#define nv_dm_apple_inspect_tray_image_size nv_dm_apple_rs_inspect_tray_image_size
#define nv_dm_apple_has_tray_icon nv_dm_apple_rs_has_tray_icon
#define nv_dm_apple_perform_item_action nv_dm_apple_rs_perform_item_action
#define nv_dm_apple_perform_tray_click nv_dm_apple_rs_perform_tray_click
#define nv_dm_apple_flip_screen_rect nv_dm_apple_rs_flip_screen_rect
#define nv_dm_apple_dispatch_tray_event_for_test nv_dm_apple_rs_dispatch_tray_event_for_test
#endif

typedef struct NvDmAppleCapabilities {
  uint8_t has_app_menu_bar;
  uint8_t has_window_menu_bar;
  uint8_t has_native_context_menu;
  uint8_t has_system_tray;
  uint8_t has_tray_title;
  uint8_t has_tray_anchor_rect;
  uint8_t has_tray_split_clicks;
  uint8_t reserved;
} NvDmAppleCapabilities;

typedef struct NvDmAppleTrayAnchorRect {
  float x;
  float y;
  float width;
  float height;
  float scale_factor;
  uint32_t display_id;
  uint8_t bar_edge;
  uint8_t is_exact;
  uint8_t reserved0;
  uint8_t reserved1;
} NvDmAppleTrayAnchorRect;

typedef struct NvDmAppleItem {
  uint32_t id;
  uint32_t parent_id;
  uint8_t kind;        /* MenuItemKind: 1..=6 */
  uint8_t role;        /* PredefinedMenuRole: 0..=15 */
  uint8_t enabled;
  uint8_t checked;
  uint16_t radio_group;
  const uint8_t* label;
  size_t label_len;
  const uint8_t* accelerator;
  size_t accelerator_len;
} NvDmAppleItem;

typedef struct NvDmApplePatch {
  uint32_t item_id;
  uint8_t has_label;
  uint8_t has_enabled;
  uint8_t has_checked;
  uint8_t enabled;
  uint8_t checked;
  const uint8_t* label;
  size_t label_len;
} NvDmApplePatch;

typedef struct NvDmAppleContextMenuReq {
  uint64_t request_id;
  uint32_t target_surface_id;
  uint32_t surface_id;
  uint32_t reload_gen;
  float x;
  float y;
  const NvDmAppleItem* items;
  size_t item_count;
} NvDmAppleContextMenuReq;

typedef struct NvDmAppleTrayFrame {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  const uint8_t* rgba;
  size_t rgba_len;
} NvDmAppleTrayFrame;

typedef struct NvDmAppleTraySpec {
  uint32_t tray_id;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
  const uint8_t* accessible_label;
  size_t accessible_label_len;
  const NvDmAppleTrayFrame* frames;
  size_t frame_count;
  uint8_t is_template;
  uint8_t visible;
  uint8_t menu_on_left_click;
  const NvDmAppleItem* menu_items;
  size_t menu_item_count;
} NvDmAppleTraySpec;

typedef struct NvDmAppleTrayPatch {
  uint32_t tray_id;
  uint8_t has_title;
  uint8_t has_tooltip;
  uint8_t has_visible;
  uint8_t visible;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
} NvDmAppleTrayPatch;

typedef void (*nv_dm_apple_menu_action_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint8_t source,
    uint32_t target_surface_id,
    uint32_t item_id);

typedef void (*nv_dm_apple_ctx_closed_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint64_t request_id);

typedef void (*nv_dm_apple_tray_activated_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t tray_id,
    uint8_t trigger,
    const NvDmAppleTrayAnchorRect* anchor);

typedef void (*nv_dm_apple_tray_availability_cb)(void* ctx, uint8_t available);

typedef void (*nv_dm_apple_str_cb)(void* ctx, const uint8_t* ptr, size_t len);

typedef struct NvDmAppleCallbacks {
  void* ctx;
  nv_dm_apple_menu_action_cb on_menu_action;
  nv_dm_apple_ctx_closed_cb on_context_menu_closed;
  nv_dm_apple_tray_activated_cb on_tray_activated;
  nv_dm_apple_tray_availability_cb on_tray_availability_changed;
} NvDmAppleCallbacks;

typedef struct NvDmAppleHost NvDmAppleHost;

/* Returns capability flags (macOS: app menu + context menu + full tray; other Apple OSes: all 0). */
void nv_dm_apple_capabilities(NvDmAppleCapabilities* out);

NvDmAppleHost* nv_dm_apple_host_create(uint8_t apply_to_nsapp, NvDmAppleCallbacks callbacks);
void nv_dm_apple_host_set_callbacks(NvDmAppleHost* host, NvDmAppleCallbacks callbacks);
void nv_dm_apple_host_shutdown(NvDmAppleHost* host);
void nv_dm_apple_host_destroy(NvDmAppleHost* host);

/* Optional surface_id -> NSWindow* binding for accurate context menu anchoring. */
void nv_dm_apple_bind_window(NvDmAppleHost* host, uint32_t surface_id, void* ns_window);
void nv_dm_apple_unbind_window(NvDmAppleHost* host, uint32_t surface_id);

int32_t nv_dm_apple_set_app_menu(
    NvDmAppleHost* host,
    const NvDmAppleItem* items,
    size_t item_count);

int32_t nv_dm_apple_set_window_menu(
    NvDmAppleHost* host,
    uint32_t surface_id,
    const NvDmAppleItem* items,
    size_t item_count);

int32_t nv_dm_apple_update_item(NvDmAppleHost* host, const NvDmApplePatch* patch);

int32_t nv_dm_apple_show_context_menu(
    NvDmAppleHost* host,
    const NvDmAppleContextMenuReq* req);

int32_t nv_dm_apple_set_tray_icon(NvDmAppleHost* host, const NvDmAppleTraySpec* spec);

int32_t nv_dm_apple_update_tray_icon(NvDmAppleHost* host, const NvDmAppleTrayPatch* patch);

int32_t nv_dm_apple_remove_tray_icon(NvDmAppleHost* host, uint32_t tray_id);

int32_t nv_dm_apple_get_tray_anchor_rect(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    NvDmAppleTrayAnchorRect* out_rect);

/* Inspection & native test helpers (macOS AppKit; no-op / 0 / NULL on iOS). */
void* nv_dm_apple_app_menu_handle(const NvDmAppleHost* host);
void* nv_dm_apple_item_handle(const NvDmAppleHost* host, uint32_t item_id);
void* nv_dm_apple_tray_item_handle(const NvDmAppleHost* host, uint32_t tray_id);

uint8_t nv_dm_apple_inspect_item(
    const NvDmAppleHost* host,
    uint32_t item_id,
    uint8_t* out_enabled,
    uint8_t* out_checked,
    uint64_t* out_mod_mask,
    nv_dm_apple_str_cb on_title,
    void* title_ctx,
    nv_dm_apple_str_cb on_key_eq,
    void* key_ctx);

uint8_t nv_dm_apple_inspect_tray(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    uint8_t* out_has_status_item_menu,
    size_t* out_rep_count,
    nv_dm_apple_str_cb on_title,
    void* title_ctx,
    nv_dm_apple_str_cb on_tooltip,
    void* tooltip_ctx);

uint8_t nv_dm_apple_inspect_tray_image_size(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    double* out_width,
    double* out_height);

uint8_t nv_dm_apple_has_tray_icon(const NvDmAppleHost* host, uint32_t tray_id);

uint8_t nv_dm_apple_perform_item_action(NvDmAppleHost* host, uint32_t item_id);

uint8_t nv_dm_apple_perform_tray_click(
    NvDmAppleHost* host,
    uint32_t tray_id,
    uint8_t trigger);

/* Pure Cocoa bottom-left -> NV top-left logical screen coordinate flip. */
void nv_dm_apple_flip_screen_rect(
    double origin_x,
    double origin_y,
    double width,
    double height,
    double primary_height,
    float* out_x,
    float* out_y,
    float* out_w,
    float* out_h);

/* Invokes the production `onTrayButton:` dispatch path with a synthetic `NSEvent*` without
 * entering AppKit's modal menu-tracking runloop; sets `*out_would_pop_menu` when a popup menu
 * would have been opened instead of emitting `tray_activated`. */
uint8_t nv_dm_apple_dispatch_tray_event_for_test(
    NvDmAppleHost* host,
    uint32_t tray_id,
    void* ns_event,
    uint8_t* out_would_pop_menu);

#ifdef __cplusplus
}
#endif

#endif /* NV_DESKTOP_MENU_APPLE_CORE_H */
