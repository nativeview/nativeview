// Shared C++20 chart specs, palettes, controls, and pixel helpers for Qt 6 and GTK4 `nv.chart` showcases.
#pragma once

#include <nv/charts/model.hpp>
#include <nv/charts/spec_encoder.hpp>
#include <nv/host/testing/showcase_pixels.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <iostream>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::charts::showcase {

inline constexpr float kChartWidth = 718.0f;
inline constexpr float kChartHeight = 280.0f;

inline constexpr std::array<ChartKind, 10u> kAllChartKinds = {
    ChartKind::Line,
    ChartKind::Area,
    ChartKind::Bar,
    ChartKind::StackedBar,
    ChartKind::Sparkline,
    ChartKind::Treemap,
    ChartKind::Heatmap,
    ChartKind::Pie,
    ChartKind::Donut,
    ChartKind::Composed,
};

[[nodiscard]] constexpr bool is_cartesian(ChartKind kind) noexcept {
  switch (kind) {
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Bar:
    case ChartKind::StackedBar:
    case ChartKind::Composed: return true;
    case ChartKind::Sparkline:
    case ChartKind::Treemap:
    case ChartKind::Heatmap:
    case ChartKind::Pie:
    case ChartKind::Donut: return false;
  }
  return false;
}

[[nodiscard]] constexpr const char* kind_label(ChartKind kind) noexcept {
  switch (kind) {
    case ChartKind::Line: return "Line";
    case ChartKind::Area: return "Area";
    case ChartKind::Bar: return "Bar";
    case ChartKind::StackedBar: return "StackedBar";
    case ChartKind::Sparkline: return "Sparkline";
    case ChartKind::Treemap: return "Treemap";
    case ChartKind::Heatmap: return "Heatmap";
    case ChartKind::Pie: return "Pie";
    case ChartKind::Donut: return "Donut";
    case ChartKind::Composed: return "Composed";
  }
  return "Line";
}

[[nodiscard]] constexpr const char* kind_title(ChartKind kind) noexcept {
  switch (kind) {
    case ChartKind::Line: return "Request Throughput (Linear / Log10)";
    case ChartKind::Area: return "Cumulative Traffic Volume";
    case ChartKind::Bar: return "Regional Throughput Comparison";
    case ChartKind::StackedBar: return "Service Latency Breakdown";
    case ChartKind::Sparkline: return "Frame Pacing Trend";
    case ChartKind::Treemap: return "Workspace Module Footprint";
    case ChartKind::Heatmap: return "Host Latency Matrix";
    case ChartKind::Pie: return "Traffic Distribution";
    case ChartKind::Donut: return "Plan Revenue Split";
    case ChartKind::Composed: return "Orders & Conversion Rate";
  }
  return "Request Throughput (Linear / Log10)";
}

enum class PalettePreset : uint8_t {
  Dark = 0u,
  Light = 1u,
  Ocean = 2u,
};

inline constexpr std::array<PalettePreset, 3u> kAllPalettes = {
    PalettePreset::Dark,
    PalettePreset::Light,
    PalettePreset::Ocean,
};

[[nodiscard]] constexpr const char* palette_label(PalettePreset preset) noexcept {
  switch (preset) {
    case PalettePreset::Dark: return "Dark";
    case PalettePreset::Light: return "Light";
    case PalettePreset::Ocean: return "Ocean";
  }
  return "Dark";
}

inline constexpr ChartPalette kOceanPalette{
    pack_rgba(0x08u, 0x18u, 0x2Au),
    pack_rgba(0x0Fu, 0x29u, 0x42u),
    pack_rgba(0x7Du, 0xD3u, 0xFCu, 0x33u),
    pack_rgba(0x38u, 0xBDu, 0xF8u),
    pack_rgba(0xE0u, 0xF2u, 0xFEu),
    pack_rgba(0x7Du, 0xD3u, 0xFCu),
    pack_rgba(0xFBu, 0xBFu, 0x24u),
    pack_rgba(0xF4u, 0x3Fu, 0x5Eu),
    {
        pack_rgba(0x22u, 0xD3u, 0xEEu),
        pack_rgba(0xFBu, 0x92u, 0x3Cu),
        pack_rgba(0xA3u, 0xE6u, 0x35u),
        pack_rgba(0xE8u, 0x79u, 0xF9u),
        pack_rgba(0xF4u, 0x3Fu, 0x5Eu),
        pack_rgba(0x94u, 0xA3u, 0xB8u),
    },
};

[[nodiscard]] constexpr ChartPalette resolve_palette(PalettePreset preset) noexcept {
  switch (preset) {
    case PalettePreset::Dark: return kDefaultDarkPalette;
    case PalettePreset::Light: return kDefaultLightPalette;
    case PalettePreset::Ocean: return kOceanPalette;
  }
  return kDefaultDarkPalette;
}

struct ChartParams {
  ChartKind kind = ChartKind::Line;
  AxisScale y_scale = AxisScale::Linear;
  PalettePreset palette = PalettePreset::Dark;
  uint32_t revision = 0u;
};

struct EncodedChartSpec {
  std::vector<uint8_t> bytes;
  size_t point_count = 0u;
};

namespace detail {

[[nodiscard]] inline float perturb(float base, uint32_t rev, size_t salt) noexcept {
  if (rev == 0u) return base;
  const size_t phase = (static_cast<size_t>(rev) * 5u + salt * 3u) % 7u;
  constexpr std::array<float, 7u> kFactors = {0.62f, 1.38f, 0.78f, 1.55f, 0.85f, 1.24f, 0.70f};
  return std::round(std::max(4.0f, base * kFactors[phase]));
}

inline void add_series(ChartSpecEncoder& enc, uint32_t idx, ColorSlot slot, std::string_view name,
                       std::span<const float> base_ys, uint32_t rev, size_t salt_offset, uint32_t flags,
                       size_t& point_count) {
  enc.series_meta(idx, slot, name, flags);
  for (size_t i = 0u; i < base_ys.size(); ++i) {
    enc.data_point(idx, static_cast<float>(i), perturb(base_ys[i], rev, salt_offset + i));
    ++point_count;
  }
}

inline void add_x_labels(ChartSpecEncoder& enc, std::span<const std::string_view> labels) {
  for (size_t i = 0u; i < labels.size(); ++i) {
    enc.axis_label(kAxisX, static_cast<uint32_t>(i), labels[i]);
  }
}

inline void add_y_labels(ChartSpecEncoder& enc, std::span<const std::string_view> labels) {
  for (size_t i = 0u; i < labels.size(); ++i) {
    enc.axis_label(kAxisY, static_cast<uint32_t>(i), labels[i]);
  }
}

}  // namespace detail

[[nodiscard]] inline EncodedChartSpec build_showcase_spec(const ChartParams& params) {
  const uint32_t rev = params.revision;
  size_t points = 0u;
  constexpr uint32_t kCartesianFlags = kChartFlagShowGrid | kChartFlagShowAxes | kChartFlagShowLegend;

  switch (params.kind) {
    case ChartKind::Line: {
      ChartSpecEncoder enc(ChartKind::Line, kCartesianFlags);
      enc.y_scale(params.y_scale).y_format(AxisFormat::Number).x_title("Load Tier").y_title("Req/s");
      constexpr std::array<std::string_view, 6u> kX = {"T1", "T2", "T3", "T4", "T5", "T6"};
      constexpr std::array<float, 6u> kPrimary = {12.0f, 48.0f, 155.0f, 460.0f, 1020.0f, 1880.0f};
      constexpr std::array<float, 6u> kSecondary = {8.0f, 26.0f, 88.0f, 240.0f, 620.0f, 1240.0f};
      detail::add_x_labels(enc, kX);
      detail::add_series(enc, 0u, ColorSlot::Series0, "Edge", kPrimary, rev, 0u, 0u, points);
      detail::add_series(enc, 1u, ColorSlot::Series1, "Origin", kSecondary, rev, 11u, kSeriesFlagDashed, points);
      enc.reference_line(kAxisY, 500.0f, ColorSlot::Threshold, kRefLineFlagDashed, "SLA");
      return {enc.finish(), points};
    }
    case ChartKind::Area: {
      ChartSpecEncoder enc(ChartKind::Area, kCartesianFlags);
      enc.y_scale(params.y_scale).y_format(AxisFormat::Auto).x_title("Window").y_title("Ops");
      constexpr std::array<std::string_view, 6u> kX = {"00h", "04h", "08h", "12h", "16h", "20h"};
      constexpr std::array<float, 6u> kInbound = {18.0f, 64.0f, 190.0f, 520.0f, 940.0f, 1480.0f};
      constexpr std::array<float, 6u> kCached = {10.0f, 36.0f, 110.0f, 290.0f, 540.0f, 880.0f};
      detail::add_x_labels(enc, kX);
      detail::add_series(enc, 0u, ColorSlot::Series0, "Total", kInbound, rev, 3u, kSeriesFlagAreaFill, points);
      detail::add_series(enc, 1u, ColorSlot::Series3, "Cached", kCached, rev, 17u, kSeriesFlagAreaFill, points);
      enc.reference_line(kAxisY, 600.0f, ColorSlot::Threshold, kRefLineFlagDashed, "Target");
      return {enc.finish(), points};
    }
    case ChartKind::Bar: {
      ChartSpecEncoder enc(ChartKind::Bar, kCartesianFlags);
      enc.y_scale(params.y_scale).y_format(AxisFormat::Number).x_title("Region").y_title("Sessions");
      constexpr std::array<std::string_view, 5u> kX = {"US-E", "US-W", "EU-C", "AP-N", "SA-E"};
      constexpr std::array<float, 5u> kDesktop = {24.0f, 120.0f, 380.0f, 890.0f, 1340.0f};
      constexpr std::array<float, 5u> kWeb = {16.0f, 84.0f, 260.0f, 640.0f, 1020.0f};
      detail::add_x_labels(enc, kX);
      detail::add_series(enc, 0u, ColorSlot::Series0, "Skia", kDesktop, rev, 5u, 0u, points);
      detail::add_series(enc, 1u, ColorSlot::Series2, "Web", kWeb, rev, 19u, 0u, points);
      enc.reference_line(kAxisY, 700.0f, ColorSlot::Threshold, kRefLineFlagDashed, "Cap");
      return {enc.finish(), points};
    }
    case ChartKind::StackedBar: {
      ChartSpecEncoder enc(ChartKind::StackedBar, kCartesianFlags);
      enc.y_scale(params.y_scale).y_format(AxisFormat::Number).x_title("Batch").y_title("Units");
      constexpr std::array<std::string_view, 5u> kX = {"B1", "B2", "B3", "B4", "B5"};
      constexpr std::array<float, 5u> kLayout = {18.0f, 42.0f, 95.0f, 210.0f, 440.0f};
      constexpr std::array<float, 5u> kPaint = {28.0f, 68.0f, 140.0f, 320.0f, 520.0f};
      constexpr std::array<float, 5u> kSync = {14.0f, 32.0f, 74.0f, 150.0f, 260.0f};
      detail::add_x_labels(enc, kX);
      detail::add_series(enc, 0u, ColorSlot::Series0, "Layout", kLayout, rev, 7u, 0u, points);
      detail::add_series(enc, 1u, ColorSlot::Series1, "Paint", kPaint, rev, 23u, 0u, points);
      detail::add_series(enc, 2u, ColorSlot::Series4, "Commit", kSync, rev, 31u, 0u, points);
      enc.reference_line(kAxisY, 500.0f, ColorSlot::Threshold, kRefLineFlagDashed, "Budget");
      return {enc.finish(), points};
    }
    case ChartKind::Sparkline: {
      ChartSpecEncoder enc(ChartKind::Sparkline, 0u);
      constexpr std::array<float, 16u> kSamples = {
          42.0f, 48.0f, 45.0f, 56.0f, 61.0f, 58.0f, 72.0f,  69.0f,
          84.0f, 79.0f, 92.0f, 88.0f, 96.0f, 91.0f, 108.0f, 114.0f,
      };
      detail::add_series(enc, 0u, ColorSlot::Series1, "FPS", kSamples, rev, 9u, kSeriesFlagAreaFill, points);
      return {enc.finish(), points};
    }
    case ChartKind::Treemap: {
      ChartSpecEncoder enc(ChartKind::Treemap, 0u);
      enc.weighting(TreemapWeighting::Sqrt);
      const auto emit_tile = [&](uint32_t group_idx, std::string_view name, float base, size_t salt, ColorSlot slot,
                                 uint32_t flags = 0u) {
        const float w = detail::perturb(base, rev, salt);
        const std::string detail_str = std::to_string(static_cast<int>(std::lround(w))) + " KB";
        enc.treemap_tile(group_idx, w, slot, name, detail_str, flags);
        ++points;
      };
      enc.treemap_group(0u, ColorSlot::Series0, "Core");
      emit_tile(0u, "store", 120.0f, 1u, ColorSlot::Series0);
      emit_tile(0u, "layout", 92.0f, 2u, ColorSlot::Series1);
      emit_tile(0u, "abi", 58.0f, 3u, ColorSlot::Series5, kTileFlagHatched);
      enc.treemap_group(1u, ColorSlot::Series2, "Backends");
      emit_tile(1u, "skia", 145.0f, 4u, ColorSlot::Series2);
      emit_tile(1u, "web", 84.0f, 5u, ColorSlot::Series3);
      enc.treemap_group(2u, ColorSlot::Series4, "Modules");
      emit_tile(2u, "charts", 76.0f, 6u, ColorSlot::Series4);
      emit_tile(2u, "gauge", 38.0f, 7u, ColorSlot::Series1);
      return {enc.finish(), points};
    }
    case ChartKind::Heatmap: {
      ChartSpecEncoder enc(ChartKind::Heatmap, 0u);
      constexpr std::array<std::string_view, 4u> kRows = {"Line", "Bar", "Tree", "Heat"};
      constexpr std::array<std::string_view, 5u> kCols = {"Skia", "Web", "Apple", "Qt", "GTK"};
      constexpr std::array<std::array<float, 5u>, 4u> kBase = {{
          {12.0f, 18.0f, 14.0f, 22.0f, 26.0f},
          {16.0f, 15.0f, 19.0f, 28.0f, 31.0f},
          {34.0f, 29.0f, 38.0f, 44.0f, 48.0f},
          {21.0f, 24.0f, 27.0f, 36.0f, 41.0f},
      }};
      enc.x_title("Host").y_title("Kind");
      detail::add_x_labels(enc, kCols);
      detail::add_y_labels(enc, kRows);
      for (uint32_t r = 0u; r < 4u; ++r) {
        for (uint32_t c = 0u; c < 5u; ++c) {
          const float val = detail::perturb(kBase[r][c], rev, static_cast<size_t>(r) * 5u + c);
          const ColorSlot slot = val < 20.0f   ? ColorSlot::Series1
                                 : val < 32.0f ? ColorSlot::Series0
                                 : val < 44.0f ? ColorSlot::Series2
                                               : ColorSlot::Series4;
          const std::string label = std::to_string(static_cast<int>(std::lround(val))) + "ms";
          enc.heatmap_cell(r, c, val, slot, label);
          ++points;
        }
      }
      return {enc.finish(), points};
    }
    case ChartKind::Pie:
    case ChartKind::Donut: {
      ChartSpecEncoder enc(params.kind, 0u);
      constexpr std::array<float, 3u> kSlices = {58.0f, 27.0f, 15.0f};
      detail::add_series(enc, 0u, ColorSlot::Series0, "Split", kSlices, rev, 13u, 0u, points);
      return {enc.finish(), points};
    }
    case ChartKind::Composed: {
      ChartSpecEncoder enc(ChartKind::Composed, kCartesianFlags);
      enc.y_scale(params.y_scale).y_format(AxisFormat::Number);
      constexpr std::array<std::string_view, 4u> kX = {"Q1", "Q2", "Q3", "Q4"};
      constexpr std::array<float, 4u> kOrders = {120.0f, 185.0f, 210.0f, 260.0f};
      constexpr std::array<float, 4u> kConv = {14.0f, 22.0f, 27.0f, 35.0f};
      detail::add_x_labels(enc, kX);
      detail::add_series(enc, 0u, ColorSlot::Series0, "Orders", kOrders, rev, 17u, 1u << 4u, points);
      detail::add_series(enc, 1u, ColorSlot::Series1, "Conv", kConv, rev, 21u, (3u << 4u) | kSeriesFlagSecondaryAxis, points);
      return {enc.finish(), points};
    }
  }
  return {};
}

[[nodiscard]] inline std::string format_scale_label(const ChartParams& params) {
  if (!is_cartesian(params.kind)) return "Y-Axis: N/A";
  return params.y_scale == AxisScale::Log10 ? "Y-Axis: Log10" : "Y-Axis: Linear";
}

[[nodiscard]] inline std::string format_status(const ChartParams& params, const EncodedChartSpec& spec) {
  const char* scale_str = !is_cartesian(params.kind)         ? "N/A"
                          : params.y_scale == AxisScale::Log10 ? "Log10"
                                                               : "Linear";
  return std::string("Kind: ") + kind_label(params.kind) +
         " | Scale: " + scale_str +
         " | Palette: " + palette_label(params.palette) +
         " | Rev #" + std::to_string(params.revision) +
         " | " + std::to_string(spec.point_count) + " points, " +
         std::to_string(spec.bytes.size()) + " bytes";
}

using host::testing::count_differing_pixels;
using host::testing::has_non_uniform_pixels;
using host::testing::sample_rgb;

[[nodiscard]] inline bool verify_distinct(const char* label, const std::vector<uint8_t>& a,
                                          const std::vector<uint8_t>& b, size_t min_diff_pixels = 200u) {
  return host::testing::verify_distinct(label, a, b, min_diff_pixels);
}

template <class RasterizeFn>
[[nodiscard]] inline bool run_shared_pixel_self_test(RasterizeFn&& rasterize) {
  constexpr int kW = static_cast<int>(kChartWidth);
  constexpr int kH = static_cast<int>(kChartHeight);

  // 1. Validate and rasterize all ChartKinds and assert pairwise distinct non-blank pixels.
  std::array<std::vector<uint8_t>, kAllChartKinds.size()> kind_buffers{};
  for (size_t i = 0u; i < kAllChartKinds.size(); ++i) {
    ChartParams p{};
    p.kind = kAllChartKinds[i];
    const EncodedChartSpec spec = build_showcase_spec(p);
    if (!validate_spec(spec.bytes).has_value() || !decode_spec_view(spec.bytes).has_value()) {
      std::cerr << "FAIL: invalid ChartSpec for kind " << kind_label(p.kind) << "\n";
      return false;
    }
    kind_buffers[i] = rasterize(p, kW, kH);
    if (!has_non_uniform_pixels(kind_buffers[i])) {
      std::cerr << "FAIL: uniform/blank output for kind " << kind_label(p.kind) << "\n";
      return false;
    }
  }
  for (size_t i = 0u; i < kind_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < kind_buffers.size(); ++j) {
      const std::string label =
          std::string(kind_label(kAllChartKinds[i])) + " vs " + kind_label(kAllChartKinds[j]);
      if (!verify_distinct(label.c_str(), kind_buffers[i], kind_buffers[j])) return false;
    }
  }

  // 2. Verify Linear vs Log10 visibly transforms all 4 Cartesian kinds and round-trips cleanly.
  constexpr std::array<ChartKind, 4u> kCartesianKinds = {
      ChartKind::Line,
      ChartKind::Area,
      ChartKind::Bar,
      ChartKind::StackedBar,
  };
  for (const ChartKind kind : kCartesianKinds) {
    ChartParams lin{};
    lin.kind = kind;
    lin.y_scale = AxisScale::Linear;
    ChartParams log = lin;
    log.y_scale = AxisScale::Log10;
    const auto px_lin = rasterize(lin, kW, kH);
    const auto px_log = rasterize(log, kW, kH);
    const std::string label = std::string(kind_label(kind)) + " Linear vs Log10";
    if (!verify_distinct(label.c_str(), px_lin, px_log)) return false;
    const auto px_restored = rasterize(lin, kW, kH);
    if (px_restored != px_lin) {
      std::cerr << "FAIL: Linear round-trip mismatch for " << kind_label(kind) << "\n";
      return false;
    }
  }

  // 3. Verify Dark, Light, and Ocean palettes produce distinct outputs and expected background RGB channels.
  ChartParams p_dark{};
  ChartParams p_light{};
  p_light.palette = PalettePreset::Light;
  ChartParams p_ocean{};
  p_ocean.palette = PalettePreset::Ocean;
  const auto px_dark = rasterize(p_dark, kW, kH);
  const auto px_light = rasterize(p_light, kW, kH);
  const auto px_ocean = rasterize(p_ocean, kW, kH);
  if (!verify_distinct("Dark vs Light", px_dark, px_light) ||
      !verify_distinct("Dark vs Ocean", px_dark, px_ocean) ||
      !verify_distinct("Light vs Ocean", px_light, px_ocean)) {
    return false;
  }
  const auto dark_bg = sample_rgb(px_dark, kW, kH, kW - 8, 8);
  const auto light_bg = sample_rgb(px_light, kW, kH, kW - 8, 8);
  const auto ocean_bg = sample_rgb(px_ocean, kW, kH, kW - 8, 8);
  if (!(dark_bg[0] < 30u && dark_bg[1] < 30u && dark_bg[2] < 35u)) {
    std::cerr << "FAIL: Dark palette background out of range\n";
    return false;
  }
  if (!(light_bg[0] > 235u && light_bg[1] > 235u && light_bg[2] > 235u)) {
    std::cerr << "FAIL: Light palette background out of range\n";
    return false;
  }
  if (!(ocean_bg[2] > ocean_bg[0] + 15u)) {
    std::cerr << "FAIL: Ocean palette background not blue-tinted\n";
    return false;
  }

  // 4. Verify deterministic live data update (rev 0 -> 1) visibly changes Line, Treemap, and Heatmap.
  constexpr std::array<ChartKind, 3u> kUpdateKinds = {
      ChartKind::Line,
      ChartKind::Treemap,
      ChartKind::Heatmap,
  };
  for (const ChartKind kind : kUpdateKinds) {
    ChartParams rev0{};
    rev0.kind = kind;
    ChartParams rev1 = rev0;
    rev1.revision = 1u;
    const std::string label = std::string(kind_label(kind)) + " rev0 vs rev1";
    if (!verify_distinct(label.c_str(), rasterize(rev0, kW, kH), rasterize(rev1, kW, kH))) {
      return false;
    }
  }

  return true;
}

}  // namespace nv::charts::showcase
