// Single-source `CONTEXT_MENU_POLICY` geometry, timing, and RGBA palette accessors for C++20.
#pragma once

#include <nv/context_menu/nv_context_menu_panel_policy.generated.h>
#include <nv/context_menu/nv_context_menu_policy.generated.h>
#include <nv/paint_helpers.hpp>

#include <cstdint>

namespace nv::context_menu {

[[nodiscard]] inline constexpr float policy_min_width_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_MIN_WIDTH_PX);
}
[[nodiscard]] inline constexpr float policy_max_width_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_MAX_WIDTH_PX);
}
[[nodiscard]] inline constexpr float policy_item_height_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_ITEM_HEIGHT_PX);
}
[[nodiscard]] inline constexpr float policy_touch_item_height_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_TOUCH_ITEM_HEIGHT_PX);
}
[[nodiscard]] inline constexpr float policy_separator_height_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_SEPARATOR_HEIGHT_PX);
}
[[nodiscard]] inline constexpr float policy_corner_radius_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_CORNER_RADIUS_PX);
}
[[nodiscard]] inline constexpr float policy_padding_y_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_PADDING_Y_PX);
}
[[nodiscard]] inline constexpr float policy_padding_x_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_PADDING_X_PX);
}
[[nodiscard]] inline constexpr float policy_viewport_margin_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_VIEWPORT_MARGIN_PX);
}
[[nodiscard]] inline constexpr uint32_t policy_long_press_ms() noexcept {
  return static_cast<uint32_t>(NV_CONTEXT_MENU_LONG_PRESS_MS);
}
[[nodiscard]] inline constexpr float policy_preview_default_radius_px() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX);
}
[[nodiscard]] inline constexpr host::Rgba policy_bg_rgba(bool is_dark = false) noexcept {
  return host::Rgba{static_cast<uint32_t>(is_dark ? NV_CONTEXT_MENU_DARK_BG_RGBA : NV_CONTEXT_MENU_BG_RGBA)};
}
[[nodiscard]] inline constexpr host::Rgba policy_border_rgba(bool is_dark = false) noexcept {
  return host::Rgba{static_cast<uint32_t>(is_dark ? NV_CONTEXT_MENU_DARK_BORDER_RGBA : NV_CONTEXT_MENU_BORDER_RGBA)};
}
[[nodiscard]] inline constexpr host::Rgba policy_text_rgba(bool is_dark = false) noexcept {
  return host::Rgba{static_cast<uint32_t>(is_dark ? NV_CONTEXT_MENU_DARK_TEXT_RGBA : NV_CONTEXT_MENU_TEXT_RGBA)};
}
[[nodiscard]] inline constexpr host::Rgba policy_subtitle_rgba(bool is_dark = false) noexcept {
  return host::Rgba{static_cast<uint32_t>(is_dark ? NV_CONTEXT_MENU_DARK_SUBTITLE_RGBA : NV_CONTEXT_MENU_SUBTITLE_RGBA)};
}
[[nodiscard]] inline constexpr host::Rgba policy_hover_bg_rgba(bool is_dark = false) noexcept {
  return host::Rgba{static_cast<uint32_t>(is_dark ? NV_CONTEXT_MENU_DARK_HOVER_BG_RGBA : NV_CONTEXT_MENU_HOVER_BG_RGBA)};
}
[[nodiscard]] inline constexpr host::Rgba policy_destructive_rgba(bool is_dark = false) noexcept {
  return host::Rgba{static_cast<uint32_t>(is_dark ? NV_CONTEXT_MENU_DARK_DESTRUCTIVE_RGBA : NV_CONTEXT_MENU_DESTRUCTIVE_RGBA)};
}
[[nodiscard]] inline constexpr host::Rgba policy_separator_rgba(bool is_dark = false) noexcept {
  return host::Rgba{static_cast<uint32_t>(is_dark ? NV_CONTEXT_MENU_DARK_SEPARATOR_RGBA : NV_CONTEXT_MENU_SEPARATOR_RGBA)};
}
[[nodiscard]] inline constexpr host::Rgba policy_backdrop_rgba(bool is_dark = false) noexcept {
  return host::Rgba{static_cast<uint32_t>(is_dark ? NV_CONTEXT_MENU_DARK_BACKDROP_RGBA : NV_CONTEXT_MENU_BACKDROP_RGBA)};
}
[[nodiscard]] inline constexpr float policy_disabled_alpha() noexcept {
  return static_cast<float>(NV_CONTEXT_MENU_DISABLED_ALPHA_PCT) / 100.0f;
}

}  // namespace nv::context_menu
