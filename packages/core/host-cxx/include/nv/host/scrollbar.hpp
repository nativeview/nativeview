// Overlay scrollbar thumbs for self-drawing C++ backends (Windows D2D): declarations of the
// single-source `nv_scrollbar_*` C ABI (`packages/core/runtime/src/scrollbar_c_api.rs`, exported by
// `libnv_runtime`) over `nativeview_layout`'s thumb geometry, plus thin C++ wrappers. The Skia
// backend paints the same geometry, so thumb size, placement, drag mapping, and colour never
// diverge per host.
#pragma once

#include <cstdint>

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

}  // namespace nv::host
#endif
