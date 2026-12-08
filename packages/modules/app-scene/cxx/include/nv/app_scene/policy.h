/* Single-source C11 helpers reading every generated `APP_SCENE_POLICY` & `APP_SCENE_SURFACE_POLICY` symbol. */
#ifndef NV_APP_SCENE_POLICY_H
#define NV_APP_SCENE_POLICY_H

#include <stddef.h>
#include <stdint.h>

#include "nv_app_scene_policy.generated.h"
#include "nv_app_scene_surface_policy.generated.h"

static inline uint32_t nv_app_scene_flyout_screen_margin_px(void) {
  return (uint32_t)NV_FLYOUT_SCREEN_MARGIN_PX;
}

static inline uint32_t nv_app_scene_flyout_anchor_gap_px(void) {
  return (uint32_t)NV_FLYOUT_ANCHOR_GAP_PX;
}

static inline uint64_t nv_app_scene_tray_toggle_debounce_ms(void) {
  return (uint64_t)NV_TRAY_TOGGLE_DEBOUNCE_MS;
}

static inline size_t nv_app_scene_max_tray_icon_frames(void) {
  return (size_t)NV_MAX_TRAY_ICON_FRAMES;
}

static inline uint32_t nv_app_scene_max_tray_icon_dim_px(void) {
  return (uint32_t)NV_MAX_TRAY_ICON_DIM_PX;
}

static inline size_t nv_app_scene_max_surface_key_bytes(void) {
  return (size_t)NV_MAX_SURFACE_KEY_BYTES;
}

static inline size_t nv_app_scene_max_window_title_bytes(void) {
  return (size_t)NV_MAX_WINDOW_TITLE_BYTES;
}

static inline size_t nv_app_scene_max_app_badge_bytes(void) {
  return (size_t)NV_MAX_APP_BADGE_BYTES;
}

static inline size_t nv_app_scene_max_initial_props_bytes(void) {
  return (size_t)NV_MAX_INITIAL_PROPS_BYTES;
}

static inline uint32_t nv_app_scene_valid_window_flags_mask(void) {
  return (uint32_t)NV_VALID_WINDOW_FLAGS_MASK;
}

#endif /* NV_APP_SCENE_POLICY_H */
