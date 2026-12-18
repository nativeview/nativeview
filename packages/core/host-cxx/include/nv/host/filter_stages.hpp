// Reader of the lowered stage chain in `nv.res.filter_list` resources (`Visual::filter` /
// `Visual::backdrop_filter`). The typed CSS functions in front of the stages are for the Web;
// native hosts render only the primitive stages below, whose layout comes from the generated
// `NV_FILTER_*` constants:
//
//   [function count, stage count, stage word offset] ... functions ...
//   stage: [kind, f0..f19, rgba]   (NV_FILTER_STAGE_WORDS words)
//     NV_FILTER_STAGE_BLUR         f0 = Gaussian standard deviation (logical px)
//     NV_FILTER_STAGE_MATRIX       f0..f19 = row-major 4x5 color matrix on unpremultiplied sRGB,
//                                  bias column in 0..1; output clamped to 0..1
//     NV_FILTER_STAGE_DROP_SHADOW  f0 = dx, f1 = dy, f2 = standard deviation, f3 = spread
//                                  (silhouette dilate > 0 / erode < 0), rgba = straight color
//     NV_FILTER_STAGE_MORPHOLOGY   f0 = 0 dilate / 1 erode, f1 = x radius, f2 = y radius
//     NV_FILTER_STAGE_DIRECTIONAL_BLUR  f0 = standard deviation, f1 = angle in degrees
//
// Every matrix is computed in Rust (`nativeview_tables::filter`); hosts never re-derive one.
#pragma once

#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>

#include "../generated/nv_runtime_abi.generated.h"
#include "api.h"
#include "xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kFilterListKind = Key64::of("nv.res.filter_list");

/// One lowered filter stage.
struct FilterStage {
  uint32_t kind{0};             // NV_FILTER_STAGE_*
  std::array<float, 20> f{};    // parameters (see the header comment)
  uint32_t rgba{0};             // drop-shadow color, r | g << 8 | b << 16 | a << 24

  [[nodiscard]] float sigma() const noexcept { return kind == NV_FILTER_STAGE_DROP_SHADOW ? f[2] : f[0]; }
  [[nodiscard]] float r() const noexcept { return float(rgba & 0xFFu) / 255.0f; }
  [[nodiscard]] float g() const noexcept { return float((rgba >> 8) & 0xFFu) / 255.0f; }
  [[nodiscard]] float b() const noexcept { return float((rgba >> 16) & 0xFFu) / 255.0f; }
  [[nodiscard]] float a() const noexcept { return float(rgba >> 24) / 255.0f; }
  bool operator==(const FilterStage &) const = default;
};

/// The stages of one list, stored inline (no allocation).
struct FilterStages {
  std::array<FilterStage, NV_FILTER_MAX_STAGES> items{};
  uint32_t count{0};
  uint32_t material_hint{NV_BLUR_MATERIAL_NONE};

  [[nodiscard]] bool empty() const noexcept { return count == 0; }
  [[nodiscard]] const FilterStage *begin() const noexcept { return items.data(); }
  [[nodiscard]] const FilterStage *end() const noexcept { return items.data() + count; }
  /// How far the chain can move paint outside its input (`filter_paint_outset`).
  [[nodiscard]] float paint_outset() const noexcept;
  bool operator==(const FilterStages &other) const noexcept {
    if (count != other.count || material_hint != other.material_hint) return false;
    for (uint32_t i = 0; i < count; ++i) {
      if (!(items[i] == other.items[i])) return false;
    }
    return true;
  }
};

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

inline float FilterStages::paint_outset() const noexcept { return filter_paint_outset({begin(), end()}); }

/// Decodes the stage chain of an `nv.res.filter_list` payload. `std::nullopt` for a malformed
/// payload (bad alignment, counts, offsets, kinds or non-finite parameters); an empty chain for a
/// list that lowers to nothing.
[[nodiscard]] inline std::optional<FilterStages> decode_filter_stages(std::span<const uint8_t> bytes) noexcept {
  if ((bytes.size() & 3u) != 0u || bytes.size() < NV_FILTER_HEADER_WORDS * 4u) return std::nullopt;
  const auto word = [&](size_t i) { return nv_load_u32_le(bytes.data() + i * 4u); };
  const size_t words = bytes.size() / 4u;
  const uint32_t count = word(1);
  const size_t offset = word(2);
  const uint32_t material_hint = word(3);
  if (count > NV_FILTER_MAX_STAGES || offset < NV_FILTER_HEADER_WORDS ||
      material_hint > NV_BLUR_MATERIAL_MAX ||
      offset + size_t(count) * NV_FILTER_STAGE_WORDS != words) {
    return std::nullopt;
  }
  FilterStages out;
  out.material_hint = material_hint;
  for (uint32_t i = 0; i < count; ++i) {
    const size_t at = offset + size_t(i) * NV_FILTER_STAGE_WORDS;
    FilterStage s;
    s.kind = word(at);
    if (s.kind < NV_FILTER_STAGE_BLUR || s.kind > NV_FILTER_STAGE_DIRECTIONAL_BLUR) {
      return std::nullopt;
    }
    for (size_t k = 0; k < 20; ++k) {
      s.f[k] = std::bit_cast<float>(word(at + 1 + k));
      if (!std::isfinite(s.f[k])) return std::nullopt;
    }
    s.rgba = word(at + 21);
    out.items[i] = s;
  }
  out.count = count;
  return out;
}

}  // namespace nv::host
