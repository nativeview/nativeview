// The lowered stage chain of a `nv.res.filter_list` (`Visual::filter` / `Visual::backdrop_filter`)
// as hosts keep it across frames. The payload is read by the generated
// `nv_filter_list.generated.hpp`; `nativeview_tables::filter::FILTER_LIST_RECORD` documents each stage
// kind's parameters. Every matrix is computed in Rust; hosts never re-derive one.
#pragma once

#include <array>
#include <cmath>
#include <cstdint>
#include <span>

#include "../generated/nv_filter_list.generated.hpp"
#include "../generated/nv_runtime_abi.generated.h"

namespace nv::host {

/// The stages of one list, stored inline (no allocation).
struct FilterStages {
  std::array<FilterStage, FilterListView::kMaxStages> items{};
  uint32_t count{0};
  uint32_t material_hint{NV_BLUR_MATERIAL_NONE};

  [[nodiscard]] bool empty() const noexcept { return count == 0; }
  [[nodiscard]] const FilterStage *begin() const noexcept { return items.data(); }
  [[nodiscard]] const FilterStage *end() const noexcept { return items.data() + count; }
  bool operator==(const FilterStages &) const noexcept = default;  // unused items stay zero
};

/// The stages in `bytes`; none when it is empty or malformed.
[[nodiscard]] inline FilterStages read_filter_stages(std::span<const uint8_t> bytes) noexcept {
  FilterStages out;
  if (const auto list = decode_filter_list(bytes)) {
    out.count = list->stage_count;
    out.material_hint = list->material_hint;
    for (uint32_t i = 0u; i < out.count; ++i) out.items[i] = list->stage(i);
  }
  return out;
}

/// How far `stages` can move paint outside the input: 3 sigma per blur, offset + 3 sigma + spread
/// per shadow, the radius of a dilate, summed over the chain.
[[nodiscard]] inline float filter_paint_outset(std::span<const FilterStage> stages) noexcept {
  float acc = 0.0f;
  for (const auto &s : stages) {
    if (s.kind == NV_FILTER_STAGE_BLUR) acc += 3.0f * s.f[0];
    if (s.kind == NV_FILTER_STAGE_DROP_SHADOW) {
      acc += std::fmax(std::fabs(s.f[0]), std::fabs(s.f[1])) + 3.0f * s.f[2] + std::fmax(0.0f, s.f[3]);
    }
    if (s.kind == NV_FILTER_STAGE_MORPHOLOGY && s.f[0] == 0.0f) acc += std::fmax(s.f[1], s.f[2]);
    if (s.kind == NV_FILTER_STAGE_DIRECTIONAL_BLUR) acc += 3.0f * s.f[0];
  }
  return acc;
}

}  // namespace nv::host
