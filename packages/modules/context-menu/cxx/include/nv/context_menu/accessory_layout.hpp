// Pure-C++20 accessory geometry solver shared across GTK4, Qt 6, and Windows `nv.context_menu`
// leaves: anchors `MenuAccessory` items to the preview/target or menu rect, mirrors RTL edges and
// horizontal alignments, stacks siblings on the same `(location, edge)`, and clamps to viewport.
#pragma once

#include <nv/context_menu/state.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <span>
#include <vector>

namespace nv::context_menu {

inline constexpr float kAccessoryStackGapPx = 8.0f;
inline constexpr float kAccessoryFallbackWidthPx = 120.0f;
inline constexpr float kAccessoryFallbackHeightPx = 36.0f;

struct AccessoryRect {
  float x = 0.0f;
  float y = 0.0f;
  float width = 0.0f;
  float height = 0.0f;

  [[nodiscard]] constexpr float right() const noexcept { return x + width; }
  [[nodiscard]] constexpr float bottom() const noexcept { return y + height; }
  [[nodiscard]] constexpr bool empty() const noexcept { return !(width > 0.0f && height > 0.0f); }

  friend constexpr bool operator==(const AccessoryRect&, const AccessoryRect&) noexcept = default;
};

struct AccessorySize {
  float width = 0.0f;
  float height = 0.0f;
};

namespace detail {

[[nodiscard]] inline float align_horizontal(float start, float target_w, float item_w, AccessoryAlignment align,
                                            bool rtl) noexcept {
  switch (align) {
    case AccessoryAlignment::Start:
      return rtl ? (start + target_w - item_w) : start;
    case AccessoryAlignment::End:
      return rtl ? start : (start + target_w - item_w);
    case AccessoryAlignment::Center:
    default:
      return start + (target_w - item_w) * 0.5f;
  }
}

[[nodiscard]] inline float align_vertical(float start, float target_h, float item_h,
                                          AccessoryAlignment align) noexcept {
  switch (align) {
    case AccessoryAlignment::Start:
      return start;
    case AccessoryAlignment::End:
      return start + target_h - item_h;
    case AccessoryAlignment::Center:
    default:
      return start + (target_h - item_h) * 0.5f;
  }
}

}  // namespace detail

/// Estimates logical menu height in px from `items` and optional `title` using single-source policy.
[[nodiscard]] inline float estimate_menu_height_px(std::span<const MenuItem> items,
                                                   std::string_view title = {}) noexcept {
  float h = policy_padding_y_px() * 2.0f;
  if (!title.empty()) h += 28.0f;
  for (const auto& it : items) {
    if (it.kind == kElementSeparator) {
      h += policy_separator_height_px();
    } else if (!it.is_hidden()) {
      h += policy_item_height_px();
    }
  }
  return std::max(h, policy_item_height_px());
}

/// Computes positioned and viewport-clamped rects for `accessories`. When `scale != 1.0f`,
/// `preview_rect`, `menu_rect`, `viewport`, and `sizes` are in scaled pixels while logical policy
/// offsets, margin, stack gap, and fallback dimensions are multiplied by `scale`.
[[nodiscard]] inline std::vector<AccessoryRect> compute_accessory_rects(
    std::span<const MenuAccessory> accessories, std::span<const AccessorySize> sizes,
    const AccessoryRect& preview_rect, const AccessoryRect& menu_rect, const AccessoryRect& viewport,
    float viewport_margin_px = policy_viewport_margin_px(), bool rtl = false, float scale = 1.0f,
    float stack_gap_px = kAccessoryStackGapPx) {
  const float s = (std::isfinite(scale) && scale > 0.0f) ? scale : 1.0f;
  const float margin = std::max(0.0f, std::isfinite(viewport_margin_px) ? viewport_margin_px : 0.0f) * s;
  const float gap = std::max(0.0f, std::isfinite(stack_gap_px) ? stack_gap_px : kAccessoryStackGapPx) * s;
  const float fallback_w = kAccessoryFallbackWidthPx * s;
  const float fallback_h = kAccessoryFallbackHeightPx * s;
  const bool has_preview = !preview_rect.empty();
  const bool has_menu = !menu_rect.empty();

  std::array<float, 8> edge_stacks{};
  std::vector<AccessoryRect> out;
  out.reserve(accessories.size());

  for (size_t i = 0u; i < accessories.size(); ++i) {
    const auto& acc = accessories[i];
    const AccessorySize sz = (i < sizes.size()) ? sizes[i] : AccessorySize{};
    const float w = (std::isfinite(sz.width) && sz.width > 0.0f) ? sz.width : fallback_w;
    const float h = (std::isfinite(sz.height) && sz.height > 0.0f) ? sz.height : fallback_h;
    const float ox = std::isfinite(acc.offset_x) ? acc.offset_x * s : 0.0f;
    const float oy = std::isfinite(acc.offset_y) ? acc.offset_y * s : 0.0f;

    size_t loc_idx = 1u;
    const AccessoryRect* target = &menu_rect;
    if (acc.location == AccessoryLocation::Preview && has_preview) {
      loc_idx = 0u;
      target = &preview_rect;
    } else if (has_menu) {
      loc_idx = 1u;
      target = &menu_rect;
    } else if (has_preview) {
      loc_idx = 0u;
      target = &preview_rect;
    }

    const size_t edge_idx = std::min<size_t>(static_cast<size_t>(acc.edge), 3u);
    const size_t slot = loc_idx * 4u + edge_idx;
    const float stack = edge_stacks[slot];
    float x = 0.0f;
    float y = 0.0f;

    switch (acc.edge) {
      case AccessoryEdge::Top:
        x = detail::align_horizontal(target->x, target->width, w, acc.alignment, rtl) + ox;
        y = target->y - h + oy - stack;
        edge_stacks[slot] = stack + h + gap;
        break;
      case AccessoryEdge::Bottom:
        x = detail::align_horizontal(target->x, target->width, w, acc.alignment, rtl) + ox;
        y = target->bottom() + oy + stack;
        edge_stacks[slot] = stack + h + gap;
        break;
      case AccessoryEdge::Leading:
        x = rtl ? (target->right() + ox + stack) : (target->x - w + ox - stack);
        y = detail::align_vertical(target->y, target->height, h, acc.alignment) + oy;
        edge_stacks[slot] = stack + w + gap;
        break;
      case AccessoryEdge::Trailing:
      default:
        x = rtl ? (target->x - w + ox - stack) : (target->right() + ox + stack);
        y = detail::align_vertical(target->y, target->height, h, acc.alignment) + oy;
        edge_stacks[slot] = stack + w + gap;
        break;
    }

    if (!viewport.empty()) {
      const float min_x = viewport.x + margin;
      const float max_x = std::max(min_x, viewport.right() - margin - w);
      const float min_y = viewport.y + margin;
      const float max_y = std::max(min_y, viewport.bottom() - margin - h);
      x = std::clamp(x, min_x, max_x);
      y = std::clamp(y, min_y, max_y);
    }
    out.push_back(AccessoryRect{x, y, w, h});
  }
  return out;
}

}  // namespace nv::context_menu
