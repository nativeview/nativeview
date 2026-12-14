// Overlay scrollbar thumbs for self-drawing C++ backends (Windows D2D): declarations of the
// single-source `nv_scrollbar_*` C ABI (`packages/core/runtime/src/scrollbar_c_api.rs`, exported by
// `libnv_runtime`) over `nativeview_layout`'s thumb geometry, plus thin C++ wrappers. The Skia
// backend paints the same geometry, so thumb size, placement, drag mapping, and colour never
// diverge per host.
#pragma once

#include <cstdint>
#ifdef __cplusplus
#include <algorithm>
#include <cmath>
#include <utility>
#include <vector>
#include "../generated/nv_tables.generated.h"
#endif

#include "../generated/nv_runtime_abi.generated.h"

#ifdef __cplusplus
extern "C" {
#endif

NV_RUNTIME_API uint8_t nv_scrollbar_thumbs(NvLayoutRect rect, float scroll_x, float scroll_y, float content_width,
                                           float content_height, NvLayoutRect* out_vertical,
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

/// Thumbs of a container painted at `rect`, scrolled to `(scroll_x, scroll_y)`, whose content
/// spans `content_width` x `content_height`.
[[nodiscard]] inline ScrollbarThumbs scrollbar_thumbs(NvLayoutRect rect, float scroll_x, float scroll_y,
                                                      float content_width, float content_height) noexcept {
  ScrollbarThumbs t;
  (void)nv_scrollbar_thumbs(rect, scroll_x, scroll_y, content_width, content_height, &t.vertical, &t.horizontal);
  return t;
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
