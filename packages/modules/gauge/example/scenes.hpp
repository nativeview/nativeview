// Shared C++20 gauge presets, entry builders, and pixel helpers for Qt 6 and GTK4 `nv.gauge` showcases.
#pragma once

#include <nv/gauge/paint_state.hpp>

#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <iostream>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <utility>
#include <vector>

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

template <class RasterizeFn>
[[nodiscard]] inline bool check_fill_track_ocean(const char* prefix, const GaugeParams& base, bool capacity_style,
                                                 RasterizeFn&& rasterize) {
  constexpr int kLinW = static_cast<int>(kLinearWidth);
  constexpr int kLinH = static_cast<int>(kLinearHeight);
  constexpr int kCircS = static_cast<int>(kCircularSize);
  constexpr int kLinY = kLinH / 2;
  constexpr int kCircMid = kCircS / 2;
  constexpr int kCircRightX = kCircS - 6;
  constexpr int kCircLeftX = 6;

  auto render_step = [&](GaugeStep step) {
    GaugeParams p = base;
    p.step = step;
    p.capacity_style = capacity_style;
    return std::pair{
        rasterize(build_entry(p, false), kLinW, kLinH),
        rasterize(build_entry(p, true), kCircS, kCircS),
    };
  };

  const auto [lin0, circ0] = render_step(GaugeStep::P0);
  const auto [lin50, circ50] = render_step(GaugeStep::P50);
  const auto [lin100, circ100] = render_step(GaugeStep::P100);

  if (lin0.empty() || !has_non_uniform_pixels(lin0) || circ0.empty() || !has_non_uniform_pixels(circ0) ||
      count_differing_pixels(lin0, lin50) == 0u || count_differing_pixels(lin50, lin100) == 0u ||
      count_differing_pixels(circ0, circ50) == 0u || count_differing_pixels(circ50, circ100) == 0u) {
    std::cerr << "FAIL: " << prefix << " 0%/50%/100% frames were blank or did not differ\n";
    return false;
  }

  const auto l0_l = sample_rgb(lin0, kLinW, kLinH, 40, kLinY);
  const auto l0_r = sample_rgb(lin0, kLinW, kLinH, 240, kLinY);
  const auto c0_r = sample_rgb(circ0, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c0_l = sample_rgb(circ0, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l0_l[2] < 120u && l0_r[2] < 120u && c0_r[2] < 120u && c0_l[2] < 120u)) {
    std::cerr << "FAIL: " << prefix << " 0% should show dim track on both halves\n";
    return false;
  }

  const auto l50_l = sample_rgb(lin50, kLinW, kLinH, 40, kLinY);
  const auto l50_r = sample_rgb(lin50, kLinW, kLinH, 240, kLinY);
  const auto c50_r = sample_rgb(circ50, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c50_l = sample_rgb(circ50, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l50_l[2] > 200u && l50_l[1] > 160u && l50_r[2] < 120u && c50_r[2] > 200u && c50_r[1] > 160u &&
        c50_l[2] < 120u)) {
    std::cerr << "FAIL: " << prefix << " 50% fill/track split mismatch\n";
    return false;
  }

  const auto l100_l = sample_rgb(lin100, kLinW, kLinH, 40, kLinY);
  const auto l100_r = sample_rgb(lin100, kLinW, kLinH, 240, kLinY);
  const auto c100_r = sample_rgb(circ100, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c100_l = sample_rgb(circ100, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l100_l[2] > 200u && l100_r[2] > 200u && c100_r[2] > 200u && c100_l[2] > 200u)) {
    std::cerr << "FAIL: " << prefix << " 100% should fill both halves\n";
    return false;
  }
  return true;
}

template <class RasterizeFn>
[[nodiscard]] inline bool run_shared_pixel_self_test(RasterizeFn&& rasterize) {
  constexpr int kLinW = static_cast<int>(kLinearWidth);
  constexpr int kLinH = static_cast<int>(kLinearHeight);
  constexpr int kCircS = static_cast<int>(kCircularSize);
  constexpr int kLinY = kLinH / 2;
  constexpr int kCircMid = kCircS / 2;
  constexpr int kCircRightX = kCircS - 6;
  constexpr int kCircLeftX = 6;

  // 1. Verify normalization across all 5 steps for 0..100 and -20..120 ranges + NaN/Inf/inverted-bounds guards.
  for (const GaugeStep step : kAllSteps) {
    for (const GaugeRange range : {GaugeRange::Percent, GaugeRange::Thermal}) {
      const auto [lo, hi] = range_bounds(range);
      const float got = normalize_fraction(value_for(range, step), lo, hi);
      if (std::fabs(got - step_fraction(step)) > 1e-5f) {
        std::cerr << "FAIL: normalize_fraction mismatch for " << range_label(range) << " " << step_label(step) << "\n";
        return false;
      }
    }
  }
  const float nan_f = std::numeric_limits<float>::quiet_NaN();
  const float inf_f = std::numeric_limits<float>::infinity();
  if (normalize_fraction(nan_f, 0.0f, 100.0f) != 0.0f || normalize_fraction(inf_f, 0.0f, 100.0f) != 0.0f ||
      normalize_fraction(50.0f, 100.0f, 0.0f) != 0.0f || normalize_fraction(50.0f, 50.0f, 50.0f) != 0.0f) {
    std::cerr << "FAIL: normalize_fraction failed finite/order guard\n";
    return false;
  }

  // 2. Verify 0%/50%/100% fill/track pixel differences for Standard AND Capacity styles.
  GaugeParams ocean_base{};
  ocean_base.tint = GaugeTint::Ocean;
  if (!check_fill_track_ocean("Standard", ocean_base, false, rasterize)) return false;
  if (!check_fill_track_ocean("Capacity", ocean_base, true, rasterize)) return false;

  // 3. Verify explicit tints (Emerald, Amber) vs Inherited (tint = nullopt -> warm gold text_color).
  {
    GaugeParams p_em{};
    p_em.step = GaugeStep::P100;
    p_em.tint = GaugeTint::Emerald;
    const auto lin_em = rasterize(build_entry(p_em, false), kLinW, kLinH);
    const auto circ_em = rasterize(build_entry(p_em, true), kCircS, kCircS);
    const auto em_l = sample_rgb(lin_em, kLinW, kLinH, 40, kLinY);
    const auto em_c = sample_rgb(circ_em, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(em_l[1] > 160u && em_l[0] < 50u && em_l[1] > em_l[2] + 30u && em_c[1] > 160u && em_c[0] < 50u)) {
      std::cerr << "FAIL: Emerald tint did not render green-dominant fill\n";
      return false;
    }

    GaugeParams p_am = p_em;
    p_am.tint = GaugeTint::Amber;
    const auto lin_am = rasterize(build_entry(p_am, false), kLinW, kLinH);
    const auto circ_am = rasterize(build_entry(p_am, true), kCircS, kCircS);
    const auto am_l = sample_rgb(lin_am, kLinW, kLinH, 40, kLinY);
    const auto am_c = sample_rgb(circ_am, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(am_l[0] > 210u && am_l[1] > 90u && am_l[1] < 150u && am_l[2] < 50u && am_c[0] > 210u && am_c[2] < 50u)) {
      std::cerr << "FAIL: Amber tint did not render orange-dominant fill\n";
      return false;
    }

    GaugeParams p_inh = p_em;
    p_inh.tint = GaugeTint::Inherited;
    const GaugeEntry lin_inh_entry = build_entry(p_inh, false);
    const GaugeEntry circ_inh_entry = build_entry(p_inh, true);
    if (lin_inh_entry.tint.has_value() || circ_inh_entry.tint.has_value()) {
      std::cerr << "FAIL: Inherited mode must leave GaugeEntry::tint unset\n";
      return false;
    }
    const auto lin_inh = rasterize(lin_inh_entry, kLinW, kLinH);
    const auto circ_inh = rasterize(circ_inh_entry, kCircS, kCircS);
    const auto inh_l = sample_rgb(lin_inh, kLinW, kLinH, 40, kLinY);
    const auto inh_c = sample_rgb(circ_inh, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(inh_l[0] > 220u && inh_l[1] > 180u && inh_l[2] < 60u && inh_c[0] > 220u && inh_c[1] > 180u &&
          inh_c[2] < 60u)) {
      std::cerr << "FAIL: Inherited mode did not render inherited warm gold color\n";
      return false;
    }
  }

  // 4. Verify custom thermal -20..120 bounds across P0 (-20°C), P50 (50°C vs 50% text delta), and P100 (120°C).
  {
    GaugeParams p_pct50{};
    p_pct50.step = GaugeStep::P50;
    p_pct50.range = GaugeRange::Percent;
    p_pct50.tint = GaugeTint::Inherited;
    GaugeParams p_th50 = p_pct50;
    p_th50.range = GaugeRange::Thermal;

    const auto circ_pct50 = rasterize(build_entry(p_pct50, true), kCircS, kCircS);
    const auto circ_th50 = rasterize(build_entry(p_th50, true), kCircS, kCircS);
    if (count_differing_pixels(circ_pct50, circ_th50) == 0u) {
      std::cerr << "FAIL: switching 50% -> 50C at identical tint did not update centered circular value_text\n";
      return false;
    }

    GaugeParams p_th0 = p_th50;
    p_th0.step = GaugeStep::P0;
    const auto lin_th0 = rasterize(build_entry(p_th0, false), kLinW, kLinH);
    const auto circ_th0 = rasterize(build_entry(p_th0, true), kCircS, kCircS);
    if (lin_th0.empty() || !has_non_uniform_pixels(lin_th0) || circ_th0.empty() || !has_non_uniform_pixels(circ_th0)) {
      std::cerr << "FAIL: thermal -20C (0%) produced empty or uniform output\n";
      return false;
    }
    if (!(sample_rgb(lin_th0, kLinW, kLinH, 40, kLinY)[0] < 120u &&
          sample_rgb(circ_th0, kCircS, kCircS, kCircRightX, kCircMid)[0] < 120u)) {
      std::cerr << "FAIL: thermal -20C (0%) must remain dim track\n";
      return false;
    }

    GaugeParams p_th100 = p_th50;
    p_th100.step = GaugeStep::P100;
    const auto lin_th100 = rasterize(build_entry(p_th100, false), kLinW, kLinH);
    const auto circ_th100 = rasterize(build_entry(p_th100, true), kCircS, kCircS);
    const auto th100_l = sample_rgb(lin_th100, kLinW, kLinH, 240, kLinY);
    const auto th100_c = sample_rgb(circ_th100, kCircS, kCircS, kCircLeftX, kCircMid);
    if (!(th100_l[0] > 220u && th100_l[1] > 180u && th100_l[2] < 60u && th100_c[0] > 220u && th100_c[1] > 180u &&
          th100_c[2] < 60u)) {
      std::cerr << "FAIL: thermal 120C (100%) must fill both gauges with inherited gold\n";
      return false;
    }
  }

  // 5. Verify NaN value and inverted min_value > max_value entries safely paint a 0% track (no crash/UB).
  {
    GaugeParams p0{};
    p0.step = GaugeStep::P0;
    p0.tint = GaugeTint::Ocean;
    const GaugeEntry lin_ref_entry = build_entry(p0, false);
    const GaugeEntry circ_ref_entry = build_entry(p0, true);
    const auto lin_ref = rasterize(lin_ref_entry, kLinW, kLinH);
    const auto circ_ref = rasterize(circ_ref_entry, kCircS, kCircS);
    if (lin_ref.empty() || !has_non_uniform_pixels(lin_ref) || circ_ref.empty() ||
        !has_non_uniform_pixels(circ_ref)) {
      std::cerr << "FAIL: 0% reference track produced empty or uniform output\n";
      return false;
    }

    auto check_zero_track = [&](const char* label, GaugeEntry lin_e, GaugeEntry circ_e) -> bool {
      const auto lin_px = rasterize(lin_e, kLinW, kLinH);
      const auto circ_px = rasterize(circ_e, kCircS, kCircS);
      if (lin_px.empty() || !has_non_uniform_pixels(lin_px) || circ_px.empty() || !has_non_uniform_pixels(circ_px)) {
        std::cerr << "FAIL: " << label << " produced empty or uniform output\n";
        return false;
      }
      if (lin_px != lin_ref || circ_px != circ_ref) {
        std::cerr << "FAIL: " << label << " did not render identical 0% track\n";
        return false;
      }
      return true;
    };

    GaugeEntry lin_nan = lin_ref_entry;
    GaugeEntry circ_nan = circ_ref_entry;
    lin_nan.value = nan_f;
    circ_nan.value = nan_f;
    if (!check_zero_track("NaN value", lin_nan, circ_nan)) return false;

    GaugeEntry lin_inv = lin_ref_entry;
    GaugeEntry circ_inv = circ_ref_entry;
    lin_inv.value = 50.0f;
    lin_inv.min_value = 100.0f;
    lin_inv.max_value = 0.0f;
    circ_inv.value = 50.0f;
    circ_inv.min_value = 100.0f;
    circ_inv.max_value = 0.0f;
    if (!check_zero_track("inverted bounds", lin_inv, circ_inv)) return false;
  }

  return true;
}

}  // namespace nv::gauge::showcase
