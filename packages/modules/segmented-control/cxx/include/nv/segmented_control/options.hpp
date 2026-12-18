// Zero-copy `nv.res.segmented_options` flat-word validator, encoder, decoder, and RTL-aware
// radiogroup navigation & hit-testing helpers for `nv.segmented_control`.
#pragma once

#include <nv/segmented_control/nv_segmented_control_tables.generated.h>

#include <nv/host/scene_reader.hpp>
#include <nv/host/utf8.h>
#include <nv/option_list.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::segmented_control {

/// Canonical `FlatResource::KIND` for `SegmentedOptions` (`nv.res.segmented_options`).
inline constexpr host::Key64 kSegmentedOptionsKind{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND};
static_assert(kSegmentedOptionsKind.value == host::Key64::of("nv.res.segmented_options").value);

/// Maximum number of segments permitted in one `nv.res.segmented_options` resource.
inline constexpr size_t kMaxSegments = 32u;
/// Maximum UTF-8 byte length permitted for any segment `value` or `label`.
inline constexpr size_t kMaxSegmentStrBytes = 1024u;
/// Sentinel `u32` payload indicating no segment is selected (`None`).
inline constexpr uint32_t kSegmentNone = UINT32_MAX;

/// Encodes an optional zero-based segment index into `payload[0]` (`kSegmentNone` for `nullopt`).
[[nodiscard]] constexpr uint32_t encode_segment_index(std::optional<size_t> index) noexcept {
  if (!index.has_value() || *index >= static_cast<size_t>(kSegmentNone)) return kSegmentNone;
  return static_cast<uint32_t>(*index);
}

/// Decodes `payload[0]` back into an optional zero-based segment index (`nullopt` for `kSegmentNone`).
[[nodiscard]] constexpr std::optional<size_t> decode_segment_index(uint32_t word) noexcept {
  if (word == kSegmentNone) return std::nullopt;
  return static_cast<size_t>(word);
}

/// Zero-copy borrowed view of one segment inside a validated `nv.res.segmented_options` buffer.
using SegmentOptionView = host::OptionView;
/// Owned copy of one decoded segment for retained native widgets and paint snapshots.
using SegmentOption = host::Option;
/// Zero-copy, zero-allocation validated reader over `nv.res.segmented_options` (at most
/// `kMaxSegments` segments).
using SegmentedOptions = host::OptionList<kMaxSegments, kMaxSegmentStrBytes>;

/// Encodes `options` into canonical `nv.res.segmented_options` little-endian wire bytes (empty on error).
[[nodiscard]] inline std::vector<uint8_t> encode_segmented_options_bytes(std::span<const SegmentOptionView> options) {
  return host::encode_option_list<SegmentedOptions>(options);
}

/// Decodes a `nv.res.segmented_options` byte buffer into owned `SegmentOption` entries.
[[nodiscard]] inline bool decode_segmented_options(std::span<const uint8_t> bytes, std::vector<SegmentOption>& out) {
  return host::decode_option_list<SegmentedOptions>(bytes, out);
}

/// Keyboard navigation intent for `resolve_segment_nav`.
enum class SegmentNavKey : uint8_t {
  ArrowLeft = 0,
  ArrowRight = 1,
  Home = 2,
  End = 3,
};

[[nodiscard]] constexpr std::optional<size_t> first_enabled_segment(uint32_t disabled_mask, size_t count) noexcept {
  const size_t n = std::min(count, kMaxSegments);
  for (size_t i = 0u; i < n; ++i) {
    if ((disabled_mask & (1u << i)) == 0u) return i;
  }
  return std::nullopt;
}

[[nodiscard]] constexpr std::optional<size_t> last_enabled_segment(uint32_t disabled_mask, size_t count) noexcept {
  const size_t n = std::min(count, kMaxSegments);
  for (size_t i = n; i > 0u; --i) {
    const size_t idx = i - 1u;
    if ((disabled_mask & (1u << idx)) == 0u) return idx;
  }
  return std::nullopt;
}

[[nodiscard]] constexpr std::optional<size_t> step_enabled_segment(std::optional<size_t> current,
                                                                   uint32_t disabled_mask, size_t count,
                                                                   bool forward) noexcept {
  const size_t n = std::min(count, kMaxSegments);
  if (n == 0u) return std::nullopt;
  if (!current.has_value() || *current >= n) {
    return forward ? first_enabled_segment(disabled_mask, n) : last_enabled_segment(disabled_mask, n);
  }
  const size_t start = *current;
  for (size_t step = 1u; step <= n; ++step) {
    const size_t cand = forward ? ((start + step) % n) : ((start + n - (step % n)) % n);
    if ((disabled_mask & (1u << cand)) == 0u) return cand;
  }
  return std::nullopt;
}

/// RTL-aware WAI-ARIA APG radiogroup navigation skipping disabled segments (matches Rust `resolve_segment_nav_key`).
[[nodiscard]] constexpr std::optional<size_t> resolve_segment_nav(SegmentNavKey key, std::optional<size_t> current,
                                                                  uint32_t disabled_mask, size_t count,
                                                                  bool rtl) noexcept {
  switch (key) {
    case SegmentNavKey::Home: return first_enabled_segment(disabled_mask, count);
    case SegmentNavKey::End: return last_enabled_segment(disabled_mask, count);
    case SegmentNavKey::ArrowRight: return step_enabled_segment(current, disabled_mask, count, !rtl);
    case SegmentNavKey::ArrowLeft: return step_enabled_segment(current, disabled_mask, count, rtl);
  }
  return std::nullopt;
}

/// Maps normalized `norm_x` in `[0, 1]` to a zero-based segment index (mirrored when `rtl` is true).
[[nodiscard]] inline std::optional<size_t> segment_index_from_norm(float norm_x, size_t count, bool rtl) noexcept {
  if (count == 0u || !std::isfinite(norm_x)) return std::nullopt;
  const float clamped = std::clamp(norm_x, 0.0f, 1.0f);
  const float logical = rtl ? (1.0f - clamped) : clamped;
  const auto idx = static_cast<size_t>(std::floor(logical * static_cast<float>(count)));
  return std::min(idx, count - 1u);
}

/// Hit-tests `local_x` in `[0, width]` against `count` equal-width segments, returning the enabled segment index.
[[nodiscard]] inline std::optional<size_t> hit_test_segment(float local_x, float width, size_t count,
                                                            uint32_t disabled_mask, bool rtl,
                                                            bool control_disabled = false) noexcept {
  if (control_disabled || count == 0u || !std::isfinite(local_x) || !std::isfinite(width) || width <= 0.0f ||
      local_x < 0.0f || local_x > width) {
    return std::nullopt;
  }
  const size_t n = std::min(count, kMaxSegments);
  const auto idx = segment_index_from_norm(local_x / width, n, rtl);
  if (!idx.has_value() || (disabled_mask & (1u << *idx)) != 0u) return std::nullopt;
  return idx;
}

}  // namespace nv::segmented_control
