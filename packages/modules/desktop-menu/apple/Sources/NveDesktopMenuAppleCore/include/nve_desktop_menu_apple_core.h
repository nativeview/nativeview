/* Canonical Apple (macOS AppKit NSMenu / NSStatusItem; honest all-false on iOS/tvOS/watchOS/visionOS)
 * C-ABI desktop-menu core.
 * Compiled identically by SwiftPM (`NveDesktopMenuAppleCore`), CMake (`nve_desktop_menu_apple`),
 * `scripts/check-suites.sh`, and Cargo (`nve-desktop-menu` `build.rs`). */
#ifndef NVE_DESKTOP_MENU_APPLE_CORE_H
#define NVE_DESKTOP_MENU_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_DM_APPLE_OK 0
#define NVE_DM_APPLE_UNSUPPORTED -2
#define NVE_DM_APPLE_INVALID_ARG -4
#define NVE_DM_APPLE_NOT_FOUND -5
#define NVE_DM_APPLE_CANCELLED -6
#define NVE_DM_APPLE_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NVE_DESKTOP_MENU_APPLE_RUST_BUILD
#define nve_dm_apple_capabilities nve_dm_apple_rs_capabilities
#define nve_dm_apple_host_create nve_dm_apple_rs_host_create
#define nve_dm_apple_host_set_callbacks nve_dm_apple_rs_host_set_callbacks
#define nve_dm_apple_host_shutdown nve_dm_apple_rs_host_shutdown
#define nve_dm_apple_host_destroy nve_dm_apple_rs_host_destroy
#define nve_dm_apple_set_app_menu nve_dm_apple_rs_set_app_menu
#define nve_dm_apple_set_window_menu nve_dm_apple_rs_set_window_menu
#define nve_dm_apple_update_item nve_dm_apple_rs_update_item
#define nve_dm_apple_show_context_menu nve_dm_apple_rs_show_context_menu
#define nve_dm_apple_set_tray_icon nve_dm_apple_rs_set_tray_icon
#define nve_dm_apple_remove_tray_icon nve_dm_apple_rs_remove_tray_icon
#define nve_dm_apple_app_menu_handle nve_dm_apple_rs_app_menu_handle
#define nve_dm_apple_item_handle nve_dm_apple_rs_item_handle
#define nve_dm_apple_tray_item_handle nve_dm_apple_rs_tray_item_handle
#define nve_dm_apple_inspect_item nve_dm_apple_rs_inspect_item
#define nve_dm_apple_inspect_tray_image_size nve_dm_apple_rs_inspect_tray_image_size
#define nve_dm_apple_has_tray_icon nve_dm_apple_rs_has_tray_icon
#define nve_dm_apple_perform_item_action nve_dm_apple_rs_perform_item_action
#define nve_dm_apple_perform_tray_click nve_dm_apple_rs_perform_tray_click
#endif

typedef struct NveDmAppleItem {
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
} NveDmAppleItem;

typedef struct NveDmApplePatch {
  uint32_t item_id;
  uint8_t has_label;
  uint8_t has_enabled;
  uint8_t has_checked;
  uint8_t enabled;
  uint8_t checked;
  const uint8_t* label;
  size_t label_len;
} NveDmApplePatch;

typedef struct NveDmAppleContextMenuReq {
  uint64_t request_id;
  uint64_t window_id;
  uint32_t surface_id;
  uint32_t reload_gen;
  float x;
  float y;
  const NveDmAppleItem* items;
  size_t item_count;
} NveDmAppleContextMenuReq;

typedef struct NveDmAppleTraySpec {
  uint32_t tray_id;
  const uint8_t* tooltip;
  size_t tooltip_len;
  uint32_t icon_width;
  uint32_t icon_height;
  const uint8_t* icon_rgba;
  size_t icon_rgba_len;
  uint8_t is_template;
  const NveDmAppleItem* menu_items;
  size_t menu_item_count;
} NveDmAppleTraySpec;

typedef void (*nve_dm_apple_menu_action_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint8_t source,
    uint64_t window_id,
    uint32_t item_id);

typedef void (*nve_dm_apple_ctx_closed_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint64_t request_id);

typedef void (*nve_dm_apple_tray_activated_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t tray_id,
    uint8_t trigger,
    float x,
    float y);

typedef void (*nve_dm_apple_str_cb)(void* ctx, const uint8_t* ptr, size_t len);

typedef struct NveDmAppleCallbacks {
  void* ctx;
  nve_dm_apple_menu_action_cb on_menu_action;
  nve_dm_apple_ctx_closed_cb on_context_menu_closed;
  nve_dm_apple_tray_activated_cb on_tray_activated;
} NveDmAppleCallbacks;

typedef struct NveDmAppleHost NveDmAppleHost;

/* Returns capability flags (macOS: app menu + context menu + tray; other Apple OSes: all 0). */
void nve_dm_apple_capabilities(
    uint8_t* has_app_menu_bar,
    uint8_t* has_window_menu_bar,
    uint8_t* has_native_context_menu,
    uint8_t* has_system_tray);

NveDmAppleHost* nve_dm_apple_host_create(uint8_t apply_to_nsapp, NveDmAppleCallbacks callbacks);
void nve_dm_apple_host_set_callbacks(NveDmAppleHost* host, NveDmAppleCallbacks callbacks);
void nve_dm_apple_host_shutdown(NveDmAppleHost* host);
void nve_dm_apple_host_destroy(NveDmAppleHost* host);

int32_t nve_dm_apple_set_app_menu(
    NveDmAppleHost* host,
    const NveDmAppleItem* items,
    size_t item_count);

int32_t nve_dm_apple_set_window_menu(
    NveDmAppleHost* host,
    uint64_t window_id,
    const NveDmAppleItem* items,
    size_t item_count);

int32_t nve_dm_apple_update_item(NveDmAppleHost* host, const NveDmApplePatch* patch);

int32_t nve_dm_apple_show_context_menu(
    NveDmAppleHost* host,
    const NveDmAppleContextMenuReq* req);

int32_t nve_dm_apple_set_tray_icon(NveDmAppleHost* host, const NveDmAppleTraySpec* spec);

int32_t nve_dm_apple_remove_tray_icon(NveDmAppleHost* host, uint32_t tray_id);

/* Inspection & native test helpers (macOS AppKit; no-op / 0 / NULL on iOS). */
void* nve_dm_apple_app_menu_handle(const NveDmAppleHost* host);
void* nve_dm_apple_item_handle(const NveDmAppleHost* host, uint32_t item_id);
void* nve_dm_apple_tray_item_handle(const NveDmAppleHost* host, uint32_t tray_id);

uint8_t nve_dm_apple_inspect_item(
    const NveDmAppleHost* host,
    uint32_t item_id,
    uint8_t* out_enabled,
    uint8_t* out_checked,
    uint64_t* out_mod_mask,
    nve_dm_apple_str_cb on_title,
    void* title_ctx,
    nve_dm_apple_str_cb on_key_eq,
    void* key_ctx);

uint8_t nve_dm_apple_inspect_tray_image_size(
    const NveDmAppleHost* host,
    uint32_t tray_id,
    double* out_width,
    double* out_height);

uint8_t nve_dm_apple_has_tray_icon(const NveDmAppleHost* host, uint32_t tray_id);

uint8_t nve_dm_apple_perform_item_action(NveDmAppleHost* host, uint32_t item_id);

uint8_t nve_dm_apple_perform_tray_click(
    NveDmAppleHost* host,
    uint32_t tray_id,
    uint8_t trigger,
    float x,
    float y);

#ifdef __cplusplus
}
#endif

#endif /* NVE_DESKTOP_MENU_APPLE_CORE_H */
