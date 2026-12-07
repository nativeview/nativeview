// Single-sourced C++20 canonical 160x96 cross-host chart parity fixtures & pixel verifiers
// matching `packages/modules/charts/src/parity.rs` and `packages/modules/charts/skia/tests/goldens/`.
// Shared by Apple CoreGraphics, GTK4 Cairo, Qt 6 QPainter, and Windows Direct2D tests.
#pragma once

#include <nv/charts/spec_encoder.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <string>
#include <vector>

namespace nv::charts::testing {

inline constexpr int kParityWidth = 160;
inline constexpr int kParityHeight = 96;

struct Rgba8 {
  uint8_t r = 0u, g = 0u, b = 0u, a = 0u;
};

[[nodiscard]] inline ChartPalette canonical_parity_palette() noexcept {
  return ChartPalette{};
}

[[nodiscard]] inline std::vector<uint8_t> canonical_parity_palette_bytes() {
  return encode_palette(canonical_parity_palette());
}

[[nodiscard]] inline std::vector<uint8_t> canonical_stacked_bar_spec_bytes() {
  return ChartSpecEncoder(ChartKind::StackedBar, kChartFlagShowGrid)
      .y_bounds(0.0f, 100.0f)
      .series_meta(0u, ColorSlot::Series0, "")
      .series_meta(1u, ColorSlot::Series1, "")
      .data_point(0u, 0.0f, 40.0f)
      .data_point(0u, 1.0f, 20.0f)
      .data_point(1u, 0.0f, 40.0f)
      .data_point(1u, 1.0f, 60.0f)
      .reference_line(kAxisY, 90.0f, ColorSlot::Threshold, 0u, "")
      .finish();
}

[[nodiscard]] inline std::vector<uint8_t> canonical_area_spec_bytes() {
  return ChartSpecEncoder(ChartKind::Area, 0u)
      .y_bounds(0.0f, 100.0f)
      .series_meta(0u, ColorSlot::Series0, "", kSeriesFlagAreaFill)
      .data_point(0u, 0.0f, 20.0f)
      .data_point(0u, 1.0f, 80.0f)
      .data_point(0u, 2.0f, 80.0f)
      .finish();
}

[[nodiscard]] inline std::vector<uint8_t> canonical_heatmap_spec_bytes() {
  return ChartSpecEncoder(ChartKind::Heatmap, 0u)
      .heatmap_cell(0u, 0u, 1.0f, ColorSlot::Series0)
      .heatmap_cell(0u, 1u, 2.0f, ColorSlot::Series1)
      .heatmap_cell(1u, 0u, 3.0f, ColorSlot::Series2)
      .heatmap_cell(1u, 1u, 4.0f, ColorSlot::Series4)
      .finish();
}

[[nodiscard]] inline Rgba8 unpack_rgba(uint32_t packed) noexcept {
  return {
      static_cast<uint8_t>(packed & 0xFFu),
      static_cast<uint8_t>((packed >> 8u) & 0xFFu),
      static_cast<uint8_t>((packed >> 16u) & 0xFFu),
      static_cast<uint8_t>((packed >> 24u) & 0xFFu),
  };
}

[[nodiscard]] inline Rgba8 blend_over(uint32_t dst_packed, uint32_t src_packed, float alpha) noexcept {
  const Rgba8 d = unpack_rgba(dst_packed);
  const Rgba8 s = unpack_rgba(src_packed);
  const uint32_t a = static_cast<uint32_t>(std::clamp(std::lround(255.0f * alpha), 0L, 255L));
  const uint32_t inv = 255u - a;
  const auto mix = [a, inv](uint8_t sc, uint8_t dc) {
    return static_cast<uint8_t>((static_cast<uint32_t>(sc) * a + static_cast<uint32_t>(dc) * inv + 127u) / 255u);
  };
  return {mix(s.r, d.r), mix(s.g, d.g), mix(s.b, d.b), 255u};
}

struct Probe {
  const char* name;
  int x;
  int y;
  Rgba8 expected;
};

template <class PixelAt>
[[nodiscard]] inline bool verify_probes(const char* chart_name, PixelAt&& pixel_at, const Probe* probes, size_t count,
                                        int tol, std::string* err = nullptr) {
  const auto diff = [](uint8_t a, uint8_t b) { return a > b ? int(a - b) : int(b - a); };
  for (size_t i = 0u; i < count; ++i) {
    const Probe& p = probes[i];
    const Rgba8 g = pixel_at(p.x, p.y);
    if (diff(g.r, p.expected.r) > tol || diff(g.g, p.expected.g) > tol || diff(g.b, p.expected.b) > tol ||
        diff(g.a, p.expected.a) > tol) {
      if (err != nullptr) {
        char buf[256];
        std::snprintf(buf, sizeof(buf),
                      "%s probe '%s' at (%d,%d): got rgba(%u,%u,%u,%u) expected rgba(%u,%u,%u,%u) +/-%d", chart_name,
                      p.name, p.x, p.y, g.r, g.g, g.b, g.a, p.expected.r, p.expected.g, p.expected.b, p.expected.a,
                      tol);
        *err = buf;
      }
      return false;
    }
  }
  return true;
}

template <class PixelAt>
[[nodiscard]] inline bool verify_canonical_stacked_bar(PixelAt&& pixel_at, int tol = 4, std::string* err = nullptr) {
  const ChartPalette pal = canonical_parity_palette();
  const Rgba8 bg = unpack_rgba(pal.bg);
  const Rgba8 s0 = unpack_rgba(pal.series[0]);
  const Rgba8 s1 = unpack_rgba(pal.series[1]);
  const Rgba8 th = unpack_rgba(pal.threshold);
  const std::array<Probe, 9> probes = {{
      {"corner_transparent", 0, 0, {0u, 0u, 0u, 0u}},
      {"top_bg_strip", 80, 4, bg},
      {"sky_above_bars", 43, 15, bg},
      {"cat0_series0", 43, 71, s0},
      {"cat0_series1", 43, 41, s1},
      {"cat1_series0", 110, 79, s0},
      {"cat1_series1", 110, 49, s1},
      {"inter_bar_bg", 77, 60, bg},
      {"threshold_line", 110, 19, th},
  }};
  return verify_probes("stacked_bar_160x96", pixel_at, probes.data(), probes.size(), tol, err);
}

template <class PixelAt>
[[nodiscard]] inline bool verify_canonical_area(PixelAt&& pixel_at, int tol = 4, std::string* err = nullptr) {
  const ChartPalette pal = canonical_parity_palette();
  const Rgba8 bg = unpack_rgba(pal.bg);
  const Rgba8 s0 = unpack_rgba(pal.series[0]);
  const Rgba8 fill = blend_over(pal.bg, pal.series[0], 0.16f);
  const std::array<Probe, 6> probes = {{
      {"corner_transparent", 0, 0, {0u, 0u, 0u, 0u}},
      {"top_bg_strip", 80, 4, bg},
      {"above_ramp_bg", 24, 20, bg},
      {"flat_top_stroke", 110, 26, s0},
      {"area_fill_interior", 110, 56, fill},
      {"below_plot_bg", 110, 91, bg},
  }};
  return verify_probes("area_160x96", pixel_at, probes.data(), probes.size(), tol, err);
}

template <class PixelAt>
[[nodiscard]] inline bool verify_canonical_heatmap(PixelAt&& pixel_at, int tol = 4, std::string* err = nullptr) {
  const ChartPalette pal = canonical_parity_palette();
  const Rgba8 bg = unpack_rgba(pal.bg);
  const std::array<Probe, 7> probes = {{
      {"corner_transparent", 0, 0, {0u, 0u, 0u, 0u}},
      {"top_bg_strip", 80, 4, bg},
      {"cell_0_0_series0", 45, 29, blend_over(pal.bg, pal.series[0], 0.28f)},
      {"cell_0_1_series1", 114, 29, blend_over(pal.bg, pal.series[1], 0.28f)},
      {"cell_1_0_series2", 45, 66, blend_over(pal.bg, pal.series[2], 0.28f)},
      {"cell_1_1_series4", 114, 66, blend_over(pal.bg, pal.series[4], 0.28f)},
      {"center_gap_bg", 79, 47, bg},
  }};
  return verify_probes("heatmap_160x96", pixel_at, probes.data(), probes.size(), tol, err);
}

}  // namespace nv::charts::testing
