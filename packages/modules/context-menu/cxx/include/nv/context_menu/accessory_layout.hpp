// Pure-C++20 accessory geometry solver shared across GTK4, Qt 6, and Windows `nv.context_menu`
// leaves: anchors `MenuAccessory` items to the preview/target or menu rect, resolves `Auto` edges
// and `StretchTarget`/`StretchScreen` alignments, mirrors RTL, stacks siblings, and clamps to viewport.
#pragma once

#include <nv/context_menu/state.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <span>
#include <utility>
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

[[nodiscard]] inline AccessoryEdge resolve_auto_edge(AccessoryEdge edge, const AccessoryRect& target,
                                                     const AccessoryRect& viewport, float margin) noexcept {
  if (edge != AccessoryEdge::Auto) return edge;
  if (!viewport.empty()) {
    const float space_above = target.y - (viewport.y + margin);
    const float space_below = (viewport.bottom() - margin) - target.bottom();
    return (space_below > space_above) ? AccessoryEdge::Bottom : AccessoryEdge::Top;
  }
  return AccessoryEdge::Top;
}

[[nodiscard]] inline std::pair<float, float> align_cross_axis(float target_start, float target_len, float item_len,
                                                              float offset, AccessoryAlignment align, bool flip,
                                                              bool has_viewport, float vp_start, float vp_len,
                                                              float margin) noexcept {
  if (align == AccessoryAlignment::StretchTarget) {
    const float len = (target_len > 0.0f) ? target_len : item_len;
    return {target_start + offset, len};
  }
  if (align == AccessoryAlignment::StretchScreen) {
    if (has_viewport) {
      const float avail = std::max(0.0f, vp_len - 2.0f * margin);
      const float len = (avail > 0.0f) ? avail : item_len;
      return {vp_start + margin + offset, len};
    }
    const float len = (target_len > 0.0f) ? target_len : item_len;
    return {target_start + offset, len};
  }
  AccessoryAlignment eff = align;
  if (flip) {
    if (align == AccessoryAlignment::Start) eff = AccessoryAlignment::End;
    else if (align == AccessoryAlignment::End) eff = AccessoryAlignment::Start;
  }
  switch (eff) {
    case AccessoryAlignment::Start:
      return {target_start + offset, item_len};
    case AccessoryAlignment::End:
      return {target_start + target_len - item_len + offset, item_len};
    case AccessoryAlignment::Center:
    default:
      return {target_start + (target_len - item_len) * 0.5f + offset, item_len};
  }
}

}  // namespace detail

/// Resolves `AccessoryEdge::Auto` into `Top` or `Bottom` based on available viewport space.
[[nodiscard]] inline AccessoryEdge resolve_accessory_edge(
    AccessoryEdge edge, const AccessoryRect& target, const AccessoryRect& viewport,
    float viewport_margin_px = policy_viewport_margin_px(), float scale = 1.0f) noexcept {
  const float s = (std::isfinite(scale) && scale > 0.0f) ? scale : 1.0f;
  const float margin = std::max(0.0f, std::isfinite(viewport_margin_px) ? viewport_margin_px : 0.0f) * s;
  return detail::resolve_auto_edge(edge, target, viewport, margin);
}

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
  const bool has_vp = !viewport.empty();

  std::array<float, 8> edge_stacks{};
  std::vector<AccessoryRect> out;
  out.reserve(accessories.size());

  for (size_t i = 0u; i < accessories.size(); ++i) {
    const auto& acc = accessories[i];
    const AccessorySize sz = (i < sizes.size()) ? sizes[i] : AccessorySize{};
    const float base_w = (std::isfinite(sz.width) && sz.width > 0.0f) ? sz.width : fallback_w;
    const float base_h = (std::isfinite(sz.height) && sz.height > 0.0f) ? sz.height : fallback_h;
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

    const AccessoryEdge edge = detail::resolve_auto_edge(acc.edge, *target, viewport, margin);
    const size_t edge_idx = std::min<size_t>(static_cast<size_t>(edge), 3u);
    const size_t slot = loc_idx * 4u + edge_idx;
    const float stack = edge_stacks[slot];
    float x = 0.0f;
    float y = 0.0f;
    float w = base_w;
    float h = base_h;

    switch (edge) {
      case AccessoryEdge::Top:
      case AccessoryEdge::Auto: {
        auto [cx, cw] = detail::align_cross_axis(target->x, target->width, base_w, ox, acc.alignment, rtl, has_vp,
                                                 viewport.x, viewport.width, margin);
        x = cx;
        w = cw;
        y = target->y - h + oy - stack;
        edge_stacks[slot] = stack + h + gap;
        break;
      }
      case AccessoryEdge::Bottom: {
        auto [cx, cw] = detail::align_cross_axis(target->x, target->width, base_w, ox, acc.alignment, rtl, has_vp,
                                                 viewport.x, viewport.width, margin);
        x = cx;
        w = cw;
        y = target->bottom() + oy + stack;
        edge_stacks[slot] = stack + h + gap;
        break;
      }
      case AccessoryEdge::Leading: {
        auto [cy, ch] = detail::align_cross_axis(target->y, target->height, base_h, oy, acc.alignment, false, has_vp,
                                                 viewport.y, viewport.height, margin);
        x = rtl ? (target->right() - ox + stack) : (target->x - w + ox - stack);
        y = cy;
        h = ch;
        edge_stacks[slot] = stack + w + gap;
        break;
      }
      case AccessoryEdge::Trailing:
      default: {
        auto [cy, ch] = detail::align_cross_axis(target->y, target->height, base_h, oy, acc.alignment, false, has_vp,
                                                 viewport.y, viewport.height, margin);
        x = rtl ? (target->x - w - ox - stack) : (target->right() + ox + stack);
        y = cy;
        h = ch;
        edge_stacks[slot] = stack + w + gap;
        break;
      }
    }

    if (has_vp) {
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
