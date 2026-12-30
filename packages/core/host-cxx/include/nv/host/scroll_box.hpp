// Which boxes are CSS scroll containers: what `position: sticky` sticks in, and what keeps the
// scroll-snap items in it to itself. The counterpart of `StyleCascade::is_scroll_box`.
#pragma once

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/scene_reader.hpp>

#include <cstddef>
#include <cstdint>
#include <span>

namespace nv::host::detail {

[[nodiscard]] inline bool has_published_scroll_offset(const SceneReader& scene, uint32_t nid) noexcept {
  const std::span<const NvScrollOffset> offs = scene.scroll_offsets();
  size_t lo = 0u, hi = offs.size();
  while (lo < hi) {
    const size_t mid = lo + ((hi - lo) >> 1u);
    const uint32_t at = offs[mid].node_id;
    if (at == nid) return true;
    if (at < nid) lo = mid + 1u;
    else hi = mid;
  }
  return false;
}

/// True when `index` establishes a CSS scroll container (`Scroll` row, `overflow: scroll|auto|hidden`,
/// or a published entry in `scroll_offsets`). `overflow: clip` and `overflow: visible` return false.
[[nodiscard]] inline bool is_scroll_box(const SceneReader& scene, const BoundTable& visual, const BoundTable& scroll,
                                        uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr || !scene.is_live(index)) return false;
  if (const RowRef sr = scroll.at(index, *row);
      sr.present() && sr.bits(NV_TABLE_SCROLL_AXES) != NV_SCROLL_AXES_NONE) {
    return true;
  }
  if (const RowRef vr = visual.at(index, *row); vr.present()) {
    const auto traps = [](uint32_t o) noexcept {
      return o == NV_OVERFLOW_SCROLL || o == NV_OVERFLOW_AUTO || o == NV_OVERFLOW_HIDDEN;
    };
    if (traps(vr.bits(NV_TABLE_VISUAL_OVERFLOW_X)) || traps(vr.bits(NV_TABLE_VISUAL_OVERFLOW_Y))) return true;
  }
  return has_published_scroll_offset(scene, scene.node_id(index));
}

}  // namespace nv::host::detail
