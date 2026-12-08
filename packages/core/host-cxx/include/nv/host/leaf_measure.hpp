// NV host runtime: zero-allocation C++20 helpers for `NvRuntimeMeasureLeafFn` / `NvLeafMeasureInput`.
//
// Shared across native-control host plugins (Apple, GTK, Qt, Windows, Android) so every leaf
// measurer honors `NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN`, `known_width`/`known_height`,
// `avail_width`/`avail_height`, explicit padding/border subtraction, and zero-copy `NvFieldSpec`
// row word / `Str` decoding consistently without duplicating sizing math.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <limits>
#include <string_view>

#include "../generated/nv_runtime_abi.generated.h"
#include "table_word.h"

namespace nv::host {

[[nodiscard]] inline float leaf_clamp_non_neg(float v) noexcept {
  return (std::isfinite(v) && v >= 0.0f) ? v : 0.0f;
}

[[nodiscard]] inline bool leaf_has_known(float v) noexcept {
  return std::isfinite(v);
}

[[nodiscard]] inline bool leaf_has_visual_children(const NvLeafMeasureInput& input) noexcept {
  return (input.flags & NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN) != 0u;
}

/// Reads an unsigned packed field (`bool`, `enum`, `u32`) from `input.row_words`, or `fallback`
/// when the word lies out of bounds.
[[nodiscard]] inline uint32_t leaf_row_bits(const NvLeafMeasureInput& input,
                                            NvFieldSpec spec,
                                            uint32_t fallback = 0u) noexcept {
  if (input.row_words == nullptr || spec.word >= input.row_word_count) return fallback;
  return nv_field_bits(input.row_words[spec.word], spec);
}

/// Reads a `Str` two-word `{offset, len}` field from `input.row_words` into `input.text_slab`
/// with zero allocations (empty view if unset or out of bounds).
[[nodiscard]] inline std::string_view leaf_row_str(const NvLeafMeasureInput& input,
                                                   NvFieldSpec spec) noexcept {
  if (input.row_words == nullptr || input.text_slab.ptr == nullptr) return {};
  if (static_cast<uint32_t>(spec.word) + 1u >= input.row_word_count) return {};
  const uint32_t off = input.row_words[spec.word];
  const uint32_t len = input.row_words[spec.word + 1u];
  if (len == 0u || off > input.text_slab.len || len > input.text_slab.len - off) return {};
  return std::string_view(reinterpret_cast<const char*>(input.text_slab.ptr + off), len);
}

/// Measures UTF-8 `text` via `input.measure_text` (no-op returning `{0, 0}` if unavailable).
inline void leaf_measure_text(const NvLeafMeasureInput& input,
                              std::string_view text,
                              float font_size,
                              uint16_t font_weight,
                              float max_width,
                              float& out_w,
                              float& out_h) noexcept {
  out_w = 0.0f;
  out_h = 0.0f;
  if (input.measure_text == nullptr || text.empty()) return;
  const NvStrSlice slice{reinterpret_cast<const uint8_t*>(text.data()), text.size()};
  input.measure_text(input.measure_text_ctx, slice, font_size, font_weight, max_width, &out_w, &out_h);
  out_w = leaf_clamp_non_neg(out_w);
  out_h = leaf_clamp_non_neg(out_h);
}

/// Resolves content-box dimensions for a fixed-size box control (e.g. switch capsule or checkbox)
/// subtracting explicit `Layout` padding and `Visual` border and honoring `known_width`/`known_height`.
[[nodiscard]] inline bool leaf_measure_fixed_box(const NvLeafMeasureInput& input,
                                                 float box_w,
                                                 float box_h,
                                                 float& out_w,
                                                 float& out_h) noexcept {
  if (leaf_has_visual_children(input)) return false;
  const float inset_x = leaf_clamp_non_neg(input.padding_x) + leaf_clamp_non_neg(input.border_width) * 2.0f;
  const float inset_y = leaf_clamp_non_neg(input.padding_y) + leaf_clamp_non_neg(input.border_width) * 2.0f;
  const float content_w = std::max(0.0f, box_w - inset_x);
  const float content_h = std::max(0.0f, box_h - inset_y);
  out_w = leaf_has_known(input.known_width) ? leaf_clamp_non_neg(input.known_width) : content_w;
  out_h = leaf_has_known(input.known_height) ? leaf_clamp_non_neg(input.known_height) : content_h;
  return true;
}

/// Resolves content-box dimensions for a horizontally clampable control (e.g. progress, select,
/// date picker) whose width clamps to definite `avail_width` and uses `min_w` under `MinContent`.
[[nodiscard]] inline bool leaf_measure_clamped_box(const NvLeafMeasureInput& input,
                                                   float default_w,
                                                   float default_h,
                                                   float min_w,
                                                   float& out_w,
                                                   float& out_h) noexcept {
  if (leaf_has_visual_children(input)) return false;
  const float inset_x = leaf_clamp_non_neg(input.padding_x) + leaf_clamp_non_neg(input.border_width) * 2.0f;
  const float inset_y = leaf_clamp_non_neg(input.padding_y) + leaf_clamp_non_neg(input.border_width) * 2.0f;
  const float content_w = std::max(0.0f, default_w - inset_x);
  const float content_h = std::max(0.0f, default_h - inset_y);
  const float min_floor_w = std::max(0.0f, min_w - inset_x);
  float intrinsic_w = content_w;
  if (input.avail_width_kind == NV_AVAIL_SPACE_DEFINITE) {
    intrinsic_w = std::min(content_w, leaf_clamp_non_neg(input.avail_width));
  } else if (input.avail_width_kind == NV_AVAIL_SPACE_MIN_CONTENT) {
    intrinsic_w = min_floor_w;
  }
  out_w = leaf_has_known(input.known_width) ? leaf_clamp_non_neg(input.known_width) : intrinsic_w;
  out_h = leaf_has_known(input.known_height) ? leaf_clamp_non_neg(input.known_height) : content_h;
  return true;
}

}  // namespace nv::host
