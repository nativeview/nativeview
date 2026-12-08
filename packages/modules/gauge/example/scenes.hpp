// Shared C++20 gauge presets, entry builders, and pixel helpers for Qt 6 and GTK4 `nv.gauge` showcases.
#pragma once

#include <nv/gauge/paint_state.hpp>

#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>

namespace nv::gauge::showcase {

inline constexpr float kCircularSize = 140.0f;
inline constexpr float kLinearWidth = 280.0f;
inline constexpr float kLinearHeight = 24.0f;
inline constexpr float kStageWidth = 580.0f;
inline constexpr float kStageHeight = 220.0f;

/// Distinct warm gold foreground color simulating inherited `Typography::color` when `tint == std::nullopt`.
inline constexpr host::Rgba kInheritedTextColor = host::rgba_color(250u, 204u, 21u, 255u);
/// Dark panel backdrop matching the Skia / Web gauge showcase.
inline constexpr std::array<uint8_t, 3u> kPanelBgRgb = {15u, 23u, 42u};

enum class GaugeStep : uint8_t {
  P0 = 0u,
  P25 = 1u,
  P50 = 2u,
  P75 = 3u,
  P100 = 4u,
};

inline constexpr std::array<GaugeStep, 5u> kAllSteps = {
    GaugeStep::P0,
    GaugeStep::P25,
    GaugeStep::P50,
    GaugeStep::P75,
    GaugeStep::P100,
};

[[nodiscard]] constexpr float step_fraction(GaugeStep step) noexcept {
  switch (step) {
    case GaugeStep::P0: return 0.0f;
    case GaugeStep::P25: return 0.25f;
    case GaugeStep::P50: return 0.50f;
    case GaugeStep::P75: return 0.75f;
    case GaugeStep::P100: return 1.0f;
  }
  return 0.50f;
}

[[nodiscard]] constexpr const char* step_label(GaugeStep step) noexcept {
  switch (step) {
    case GaugeStep::P0: return "0%";
    case GaugeStep::P25: return "25%";
    case GaugeStep::P50: return "50%";
    case GaugeStep::P75: return "75%";
    case GaugeStep::P100: return "100%";
  }
  return "50%";
}

enum class GaugeRange : uint8_t {
  Percent = 0u,
  Thermal = 1u,
};

[[nodiscard]] constexpr std::array<float, 2u> range_bounds(GaugeRange range) noexcept {
  switch (range) {
    case GaugeRange::Percent: return {0.0f, 100.0f};
    case GaugeRange::Thermal: return {-20.0f, 120.0f};
  }
  return {0.0f, 100.0f};
}

[[nodiscard]] constexpr const char* range_label(GaugeRange range) noexcept {
  switch (range) {
    case GaugeRange::Percent: return "0..100 (%)";
    case GaugeRange::Thermal: return "-20..120 (\xC2\xB0" "C)";
  }
  return "0..100 (%)";
}

[[nodiscard]] constexpr const char* range_metric_label(GaugeRange range) noexcept {
  switch (range) {
    case GaugeRange::Percent: return "System Load";
    case GaugeRange::Thermal: return "Core Temperature";
  }
  return "System Load";
}

[[nodiscard]] constexpr GaugeRange toggle_range(GaugeRange range) noexcept {
  return range == GaugeRange::Percent ? GaugeRange::Thermal : GaugeRange::Percent;
}

[[nodiscard]] inline float value_for(GaugeRange range, GaugeStep step) noexcept {
  const auto [lo, hi] = range_bounds(range);
  return lo + (hi - lo) * step_fraction(step);
}

[[nodiscard]] inline std::string format_value(GaugeRange range, GaugeStep step) {
  const int rounded = static_cast<int>(std::lround(value_for(range, step)));
  return range == GaugeRange::Percent ? (std::to_string(rounded) + "%")
                                      : (std::to_string(rounded) + "\xC2\xB0" "C");
}

enum class GaugeTint : uint8_t {
  Ocean = 0u,
  Emerald = 1u,
  Amber = 2u,
  Inherited = 3u,
};

inline constexpr std::array<GaugeTint, 4u> kAllTints = {
    GaugeTint::Ocean,
    GaugeTint::Emerald,
    GaugeTint::Amber,
    GaugeTint::Inherited,
};

[[nodiscard]] constexpr const char* tint_label(GaugeTint tint) noexcept {
  switch (tint) {
    case GaugeTint::Ocean: return "Ocean";
    case GaugeTint::Emerald: return "Emerald";
    case GaugeTint::Amber: return "Amber";
    case GaugeTint::Inherited: return "Inherited";
  }
  return "Ocean";
}

[[nodiscard]] constexpr std::optional<host::Rgba> resolve_tint(GaugeTint tint) noexcept {
  switch (tint) {
    case GaugeTint::Ocean: return host::rgba_color(56u, 189u, 248u, 255u);
    case GaugeTint::Emerald: return host::rgba_color(16u, 185u, 129u, 255u);
    case GaugeTint::Amber: return host::rgba_color(249u, 115u, 22u, 255u);
    case GaugeTint::Inherited: return std::nullopt;
  }
  return std::nullopt;
}

struct GaugeParams {
  GaugeStep step = GaugeStep::P50;
  GaugeRange range = GaugeRange::Percent;
  GaugeTint tint = GaugeTint::Ocean;
  bool capacity_style = false;

  [[nodiscard]] constexpr GaugeStyle circular_style() const noexcept {
    return capacity_style ? GaugeStyle::CircularCapacity : GaugeStyle::Circular;
  }

  [[nodiscard]] constexpr GaugeStyle linear_style() const noexcept {
    return capacity_style ? GaugeStyle::LinearCapacity : GaugeStyle::Linear;
  }
};

[[nodiscard]] inline GaugeEntry build_entry(const GaugeParams& params, bool circular) {
  const auto [lo, hi] = range_bounds(params.range);
  GaugeEntry entry{};
  entry.value = value_for(params.range, params.step);
  entry.min_value = lo;
  entry.max_value = hi;
  entry.style = circular ? params.circular_style() : params.linear_style();
  entry.value_text = format_value(params.range, params.step);
  entry.tint = resolve_tint(params.tint);
  entry.text_color = kInheritedTextColor;
  return entry;
}

[[nodiscard]] inline std::string format_status(const GaugeParams& params) {
  return std::string("Value: ") + format_value(params.range, params.step) +
         " | Range: " + range_label(params.range) +
         " | Tint: " + tint_label(params.tint) +
         " | Style: " + (params.capacity_style ? "Capacity" : "Standard");
}

[[nodiscard]] inline bool has_non_uniform_pixels(std::span<const uint8_t> rgba) noexcept {
  if (rgba.size() < 8u || (rgba.size() % 4u) != 0u) return false;
  const uint8_t r0 = rgba[0], g0 = rgba[1], b0 = rgba[2], a0 = rgba[3];
  for (size_t i = 4u; i < rgba.size(); i += 4u) {
    if (rgba[i] != r0 || rgba[i + 1u] != g0 || rgba[i + 2u] != b0 || rgba[i + 3u] != a0) {
      return true;
    }
  }
  return false;
}

[[nodiscard]] inline size_t count_differing_pixels(std::span<const uint8_t> a, std::span<const uint8_t> b) noexcept {
  if (a.size() != b.size() || (a.size() % 4u) != 0u) return 0u;
  size_t diff = 0u;
  for (size_t i = 0u; i < a.size(); i += 4u) {
    if (a[i] != b[i] || a[i + 1u] != b[i + 1u] || a[i + 2u] != b[i + 2u] || a[i + 3u] != b[i + 3u]) {
      ++diff;
    }
  }
  return diff;
}

[[nodiscard]] inline std::array<uint8_t, 3u> sample_rgb(std::span<const uint8_t> rgba, int width, int height, int x,
                                                        int y) noexcept {
  if (width <= 0 || height <= 0 || x < 0 || y < 0 || x >= width || y >= height) return {0u, 0u, 0u};
  const size_t idx = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
  if (idx + 3u >= rgba.size()) return {0u, 0u, 0u};
  return {rgba[idx], rgba[idx + 1u], rgba[idx + 2u]};
}

}  // namespace nv::gauge::showcase
