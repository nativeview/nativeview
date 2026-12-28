// Overlay scrollbar thumbs for self-drawing C++ backends (Windows D2D): declarations of the
// single-source `nv_scrollbar_*` C ABI (`packages/core/runtime/src/c_api/scrollbar.rs`, exported by
// `libnv_runtime`) over `nativeview_layout`'s thumb geometry, plus thin C++ wrappers. The Skia
// backend paints the same geometry, so thumb size, placement, drag mapping, and colour never
// diverge per host.
#pragma once

#include <cstdint>
#ifdef __cplusplus
#include <algorithm>
#include <cmath>
#include <optional>
#include <utility>
#include <vector>
#include "../generated/nv_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#endif

#include "../generated/nv_runtime_abi.generated.h"

#ifdef __cplusplus
extern "C" {
#endif

NV_RUNTIME_API uint8_t nv_scrollbar_thumbs(NvLayoutRect rect, float scroll_x, float scroll_y, float content_width,
                                           float content_height, NvLayoutRect* out_vertical,
                                           NvLayoutRect* out_horizontal);
NV_RUNTIME_API uint8_t nv_scrollbar_thumbs_rtl(NvLayoutRect rect, float scroll_x, float scroll_y, float content_width,
                                               float content_height, uint8_t is_rtl, NvLayoutRect* out_vertical,
                                               NvLayoutRect* out_horizontal);
NV_RUNTIME_API float nv_scrollbar_drag_offset(NvLayoutRect rect, float content_width, float content_height,
                                              uint8_t vertical, float start, float delta);
NV_RUNTIME_API uint32_t nv_scrollbar_thumb_rgba(void);

#ifdef __cplusplus
}  // extern "C"

namespace nv::host {

/// Overlay thumbs of one scroll container; an axis without a thumb has an all-zero rect.
struct ScrollbarThumbs {
  NvLayoutRect vertical{};
  NvLayoutRect horizontal{};

  [[nodiscard]] static constexpr bool present(const NvLayoutRect& r) noexcept {
    return r.width > 0.0f && r.height > 0.0f;
  }
  [[nodiscard]] constexpr bool has_vertical() const noexcept { return present(vertical); }
  [[nodiscard]] constexpr bool has_horizontal() const noexcept { return present(horizontal); }
  [[nodiscard]] constexpr bool any() const noexcept { return has_vertical() || has_horizontal(); }
};

/// Direction-aware overlay thumbs of a container painted at `rect`, scrolled to `(scroll_x, scroll_y)`,
/// whose content spans `content_width` x `content_height`. Under `is_rtl == true`, the vertical
/// thumb sits on the left edge and `scroll_x ∈ [-max_x, 0.0]` maps right-start to left-end.
[[nodiscard]] inline ScrollbarThumbs scrollbar_thumbs_rtl(NvLayoutRect rect, float scroll_x, float scroll_y,
                                                          float content_width, float content_height,
                                                          bool is_rtl) noexcept {
  ScrollbarThumbs t;
  (void)nv_scrollbar_thumbs_rtl(rect, scroll_x, scroll_y, content_width, content_height,
                                static_cast<uint8_t>(is_rtl ? 1u : 0u), &t.vertical, &t.horizontal);
  return t;
}

/// Thumbs of a container painted at `rect`, scrolled to `(scroll_x, scroll_y)`, whose content
/// spans `content_width` x `content_height`.
[[nodiscard]] inline ScrollbarThumbs scrollbar_thumbs(NvLayoutRect rect, float scroll_x, float scroll_y,
                                                      float content_width, float content_height) noexcept {
  return scrollbar_thumbs_rtl(rect, scroll_x, scroll_y, content_width, content_height, false);
}

/// Offset along one axis after its thumb was dragged `delta` px from a press at offset `start`.
[[nodiscard]] inline float scrollbar_drag_offset(NvLayoutRect rect, float content_width, float content_height,
                                                 bool vertical, float start, float delta) noexcept {
  return nv_scrollbar_drag_offset(rect, content_width, content_height, static_cast<uint8_t>(vertical ? 1 : 0), start,
                                  delta);
}

/// Thumb colour, packed `r | g << 8 | b << 16 | a << 24`.
[[nodiscard]] inline uint32_t scrollbar_thumb_rgba() noexcept { return nv_scrollbar_thumb_rgba(); }

/// Nearest viewport-multiple paging snap offset along one axis, clamped to `[0, max(0, content - viewport)]`.
[[nodiscard]] inline float paging_snap_axis(float offset, float viewport, float content) noexcept {
  if (!std::isfinite(offset) || !std::isfinite(viewport) || !std::isfinite(content) || !(viewport > 0.0f)) {
    return std::isfinite(offset) && offset > 0.0f ? offset : 0.0f;
  }
  const float max_scroll = std::max(0.0f, content - viewport);
  if (max_scroll <= 0.5f) return 0.0f;
  const float clamped = std::clamp(offset, 0.0f, max_scroll);
  return std::clamp(std::round(clamped / viewport) * viewport, 0.0f, max_scroll);
}

struct PagingSnapTarget {
  float x = 0.0f;
  float y = 0.0f;
};

/// Paging snap target `(x, y)` respecting `axes` (`NV_SCROLL_AXES_*`).
[[nodiscard]] inline PagingSnapTarget paging_snap_target(uint8_t axes, float x, float y, float viewport_w,
                                                         float viewport_h, float content_w,
                                                         float content_h) noexcept {
  const bool allow_x = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
  const bool allow_y = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;
  return PagingSnapTarget{
      allow_x ? paging_snap_axis(x, viewport_w, content_w) : (std::isfinite(x) && x > 0.0f ? x : 0.0f),
      allow_y ? paging_snap_axis(y, viewport_h, content_h) : (std::isfinite(y) && y > 0.0f ? y : 0.0f),
  };
}

/// One snap-eligible child span along a single axis (container-relative logical px).
struct ItemSnapSpan {
  float start = 0.0f;
  float extent = 0.0f;
  uint8_t align = NV_SCROLL_SNAP_ALIGN_NONE;
  uint8_t stop = NV_SCROLL_SNAP_STOP_NORMAL;
  uint32_t index = 0u;
};

/// Single-axis item-level scroll-snap parameters matching Rust `AxisSnapParams`.
struct ItemSnapAxisParams {
  float current_offset = 0.0f;
  float projected_offset = 0.0f;
  float velocity = 0.0f;
  float viewport = 0.0f;
  float min_offset = 0.0f;
  float max_offset = 0.0f;
  float pad_start = 0.0f;
  float pad_end = 0.0f;
  uint8_t strictness = NV_SCROLL_SNAP_STRICTNESS_PROXIMITY;
  bool is_rtl = false;
};

/// Resolved single-axis snap offset and 0-based snapped item index.
struct ItemSnapAxisResult {
  float offset = 0.0f;
  uint32_t item_index = 0u;
};

/// Resolved 2D scroll-snap landing target `(x, y)` and optional 0-based snapped item index (`0` = none).
struct SceneScrollSnapResult {
  float x = 0.0f;
  float y = 0.0f;
  bool snapped_x = false;
  bool snapped_y = false;
  uint32_t item_index_plus_one = 0u;

  [[nodiscard]] constexpr bool snapped() const noexcept { return snapped_x || snapped_y; }
};

/// Single-source proximity threshold derived from `NV_SCROLL_SNAP_PROXIMITY_*` ABI constants.
[[nodiscard]] inline float scroll_snap_proximity_threshold(float snapport_size) noexcept {
  if (!std::isfinite(snapport_size) || !(snapport_size > 0.0f)) return 0.0f;
  const float ratio = static_cast<float>(NV_SCROLL_SNAP_PROXIMITY_RATIO_NUM) /
                      static_cast<float>(NV_SCROLL_SNAP_PROXIMITY_RATIO_DEN);
  return std::min(snapport_size * ratio, static_cast<float>(NV_SCROLL_SNAP_PROXIMITY_MAX_PX));
}

/// Clamped target scroll offset for a single child span along one axis (matches Rust `item_snap_offset`).
[[nodiscard]] inline std::optional<float> item_snap_offset(float item_start, float item_extent, uint8_t align,
                                                           float viewport, float min_offset, float max_offset,
                                                           float pad_start, float pad_end, bool is_rtl) noexcept {
  if (align == NV_SCROLL_SNAP_ALIGN_NONE || !std::isfinite(item_start) || !std::isfinite(item_extent) ||
      !std::isfinite(viewport) || !(viewport > 0.0f) || !std::isfinite(min_offset) || !std::isfinite(max_offset)) {
    return std::nullopt;
  }
  const float ps = std::isfinite(pad_start) ? std::clamp(pad_start, 0.0f, viewport) : 0.0f;
  const float pe = std::isfinite(pad_end) ? std::clamp(pad_end, 0.0f, viewport - ps) : 0.0f;
  const float snapport_start = ps;
  const float snapport_end = std::max(snapport_start, viewport - pe);
  const float snapport_size = snapport_end - snapport_start;
  uint8_t eff = align;
  if (is_rtl) {
    if (eff == NV_SCROLL_SNAP_ALIGN_START) eff = NV_SCROLL_SNAP_ALIGN_END;
    else if (eff == NV_SCROLL_SNAP_ALIGN_END) eff = NV_SCROLL_SNAP_ALIGN_START;
  }
  float raw = 0.0f;
  switch (eff) {
    case NV_SCROLL_SNAP_ALIGN_START:
      raw = item_start - snapport_start;
      break;
    case NV_SCROLL_SNAP_ALIGN_CENTER:
      raw = (item_start + 0.5f * item_extent) - (snapport_start + 0.5f * snapport_size);
      break;
    case NV_SCROLL_SNAP_ALIGN_END:
      raw = (item_start + item_extent) - snapport_end;
      break;
    default:
      return std::nullopt;
  }
  if (!std::isfinite(raw)) return std::nullopt;
  const float lo = std::min(min_offset, max_offset);
  const float hi = std::max(min_offset, max_offset);
  return std::clamp(raw, lo, hi);
}

/// Single-pass zero-allocation item-level snap target solver matching Rust `resolve_axis_snap_iter`.
template <class EmitItemsFn>
[[nodiscard]] inline std::optional<ItemSnapAxisResult> resolve_item_snap_axis(const ItemSnapAxisParams& p,
                                                                              EmitItemsFn&& for_each_item) noexcept {
  constexpr float kSnapEps = 0.5f;
  constexpr float kTieEps = 1e-4f;
  if (!std::isfinite(p.viewport) || !(p.viewport > 0.0f) || !std::isfinite(p.min_offset) ||
      !std::isfinite(p.max_offset)) {
    return std::nullopt;
  }
  const float lo = std::min(p.min_offset, p.max_offset);
  const float hi = std::max(p.min_offset, p.max_offset);
  const float origin = std::isfinite(p.current_offset) ? std::clamp(p.current_offset, lo, hi) : lo;
  const float projected = std::isfinite(p.projected_offset) ? std::clamp(p.projected_offset, lo, hi) : origin;
  const float ps = std::isfinite(p.pad_start) ? std::clamp(p.pad_start, 0.0f, p.viewport) : 0.0f;
  const float pe = std::isfinite(p.pad_end) ? std::clamp(p.pad_end, 0.0f, p.viewport - ps) : 0.0f;
  const float snapport_size = std::max(0.0f, p.viewport - ps - pe);
  const bool moving_forward = projected > origin + kSnapEps;
  const bool moving_backward = projected < origin - kSnapEps;

  bool has_best = false;
  float best_dist = 0.0f;
  ItemSnapAxisResult best{};
  bool has_barrier = false;
  ItemSnapAxisResult barrier{};

  for_each_item([&](const ItemSnapSpan& item) noexcept {
    const auto target_opt =
        item_snap_offset(item.start, item.extent, item.align, p.viewport, lo, hi, ps, pe, p.is_rtl);
    if (!target_opt) return;
    const float target = *target_opt;
    const float dist = std::abs(target - projected);
    if (!has_best || dist + kTieEps < best_dist ||
        (std::abs(dist - best_dist) <= kTieEps && item.index < best.item_index)) {
      has_best = true;
      best_dist = dist;
      best = ItemSnapAxisResult{target, item.index};
    }
    if (item.stop == NV_SCROLL_SNAP_STOP_ALWAYS) {
      if (moving_forward && target > origin + kSnapEps && target < projected - kSnapEps) {
        if (!has_barrier || target + kTieEps < barrier.offset ||
            (std::abs(target - barrier.offset) <= kTieEps && item.index < barrier.item_index)) {
          has_barrier = true;
          barrier = ItemSnapAxisResult{target, item.index};
        }
      } else if (moving_backward && target < origin - kSnapEps && target > projected + kSnapEps) {
        if (!has_barrier || target > barrier.offset + kTieEps ||
            (std::abs(target - barrier.offset) <= kTieEps && item.index < barrier.item_index)) {
          has_barrier = true;
          barrier = ItemSnapAxisResult{target, item.index};
        }
      }
    }
  });

  if (has_barrier) return barrier;
  if (!has_best) return std::nullopt;
  if (p.strictness == NV_SCROLL_SNAP_STRICTNESS_PROXIMITY &&
      best_dist > scroll_snap_proximity_threshold(snapport_size)) {
    return std::nullopt;
  }
  return best;
}

/// RAII save-restore guard for a boolean flag (e.g. `scrolling_programmatically`).
struct ScopedBoolFlag {
  bool& flag;
  bool prev;
  explicit ScopedBoolFlag(bool& f, bool next = true) noexcept : flag(f), prev(std::exchange(f, next)) {}
  ~ScopedBoolFlag() noexcept { flag = prev; }
  ScopedBoolFlag(const ScopedBoolFlag&) = delete;
  ScopedBoolFlag& operator=(const ScopedBoolFlag&) = delete;
};

/// Speculative lookahead rectangle emitted via `NV_SCROLL_EVENT_PREPARE`.
struct ScrollPrepareRect {
  float x = 0.0f;
  float y = 0.0f;
  float width = 0.0f;
  float height = 0.0f;
};

/// Computes a bounded speculative lookahead rect `[x, y, width, height]` ahead of a wheel/scroll
/// delta `(delta_x, delta_y)` (positive advances toward larger scroll offset) along allowed
/// `axes` (`NV_SCROLL_AXES_*`), extending 1-2 viewport extents per active axis and clamped to
/// `[0, content]`. Returns `false` for non-finite/degenerate viewports or when the projected rect
/// does not extend beyond the current viewport.
[[nodiscard]] inline bool scroll_prepare_rect(uint8_t axes, float offset_x, float offset_y, float viewport_w,
                                              float viewport_h, float content_w, float content_h, float delta_x,
                                              float delta_y, ScrollPrepareRect& out) noexcept {
  if (!std::isfinite(viewport_w) || !std::isfinite(viewport_h) || !(viewport_w > 0.0f) || !(viewport_h > 0.0f)) {
    return false;
  }
  const bool allow_x = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
  const bool allow_y = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;
  const float cw = std::isfinite(content_w) ? std::max(viewport_w, content_w) : viewport_w;
  const float ch = std::isfinite(content_h) ? std::max(viewport_h, content_h) : viewport_h;
  const float max_x = std::max(0.0f, cw - viewport_w);
  const float max_y = std::max(0.0f, ch - viewport_h);
  const float ox = std::isfinite(offset_x) ? std::clamp(offset_x, 0.0f, max_x) : 0.0f;
  const float oy = std::isfinite(offset_y) ? std::clamp(offset_y, 0.0f, max_y) : 0.0f;
  const float dx = allow_x && std::isfinite(delta_x) ? delta_x : 0.0f;
  const float dy = allow_y && std::isfinite(delta_y) ? delta_y : 0.0f;
  const float lx = dx != 0.0f ? std::clamp(std::abs(dx) * 3.0f, viewport_w, 2.0f * viewport_w) : 0.0f;
  const float ly = dy != 0.0f ? std::clamp(std::abs(dy) * 3.0f, viewport_h, 2.0f * viewport_h) : 0.0f;
  const float rx0 = dx < 0.0f ? std::max(0.0f, ox - lx) : ox;
  const float rx1 = dx > 0.0f ? std::min(cw, ox + viewport_w + lx) : std::min(cw, ox + viewport_w);
  const float ry0 = dy < 0.0f ? std::max(0.0f, oy - ly) : oy;
  const float ry1 = dy > 0.0f ? std::min(ch, oy + viewport_h + ly) : std::min(ch, oy + viewport_h);
  const float rw = rx1 - rx0;
  const float rh = ry1 - ry0;
  if (!(rw > 0.0f) || !(rh > 0.0f)) return false;
  const bool extends =
      (ox - rx0) > 0.5f || (rx1 - (ox + viewport_w)) > 0.5f || (oy - ry0) > 0.5f || (ry1 - (oy + viewport_h)) > 0.5f;
  if (!extends) return false;
  out = ScrollPrepareRect{rx0, ry0, rw, rh};
  return true;
}

/// Coalesced user scroll captured while a host is mid-`sync_views()` / `sync()`.
struct PendingScroll {
  uint32_t node_id = 0u;
  float x = 0.0f;
  float y = 0.0f;
  float content_width = 0.0f;
  float content_height = 0.0f;
};

/// Bounded coalescing queue for non-programmatic user scrolls arriving while a host is syncing
/// views. Coalesces multiple updates per `node_id` to the latest coordinates so user scrolls are
/// drained synchronously after sync instead of being silently dropped.
class PendingScrollQueue {
 public:
  static constexpr int kMaxDrains = 2;

  void push(PendingScroll scroll) {
    if (scroll.node_id == 0u) return;
    for (PendingScroll& existing : entries_) {
      if (existing.node_id == scroll.node_id) {
        existing = scroll;
        return;
      }
    }
    entries_.push_back(scroll);
  }

  void erase(uint32_t node_id) {
    std::erase_if(entries_, [node_id](const PendingScroll& s) { return s.node_id == node_id; });
  }

  [[nodiscard]] bool contains(uint32_t node_id) const noexcept {
    for (const PendingScroll& s : entries_) {
      if (s.node_id == node_id) return true;
    }
    return false;
  }

  void clear() noexcept { entries_.clear(); }
  [[nodiscard]] bool empty() const noexcept { return entries_.empty(); }
  void take_into(std::vector<PendingScroll>& out) noexcept {
    out.clear();
    out.swap(entries_);
  }
  [[nodiscard]] std::vector<PendingScroll> take() noexcept { return std::exchange(entries_, {}); }

 private:
  std::vector<PendingScroll> entries_;
};

}  // namespace nv::host
#endif
