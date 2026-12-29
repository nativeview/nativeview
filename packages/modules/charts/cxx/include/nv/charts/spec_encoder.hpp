// Minimal C++20 flat `nv.res.chart_spec` and `nv.res.chart_palette` encoder matching
// `nativeview_charts::flat::ChartSpec` / `ChartPalette` wire layout (used by cross-host C++ tests).
#pragma once

#include "model.hpp"

#include <bit>
#include <cstdint>
#include <string_view>
#include <vector>

namespace nv::charts {

[[nodiscard]] inline std::vector<uint8_t> encode_palette(const ChartPalette& p) {
  const uint32_t words[ChartPalette::kWordCount] = {
      p.bg,      p.surface, p.grid,      p.axis,      p.text,      p.text_muted, p.focus,
      p.threshold, p.series[0], p.series[1], p.series[2], p.series[3], p.series[4],  p.series[5],
  };
  std::vector<uint8_t> out;
  out.reserve(ChartPalette::kByteCount);
  for (const uint32_t w : words) {
    for (unsigned i = 0u; i < 4u; ++i) out.push_back(static_cast<uint8_t>(w >> (8u * i)));
  }
  return out;
}

class ChartSpecEncoder {
 public:
  explicit ChartSpecEncoder(ChartKind kind, uint32_t flags = kChartFlagShowGrid | kChartFlagShowAxes)
      : kind_(static_cast<uint32_t>(kind)), flags_(flags) {}

  ChartSpecEncoder& y_scale(AxisScale scale) {
    y_scale_ = static_cast<uint32_t>(scale);
    return *this;
  }

  ChartSpecEncoder& y_format(AxisFormat fmt) {
    y_format_ = static_cast<uint32_t>(fmt);
    return *this;
  }

  ChartSpecEncoder& weighting(TreemapWeighting w) {
    weighting_ = static_cast<uint32_t>(w);
    return *this;
  }

  ChartSpecEncoder& y_bounds(float min_v, float max_v) {
    y_min_ = min_v;
    y_max_ = max_v;
    flags_ |= kChartFlagHasYMin | kChartFlagHasYMax;
    return *this;
  }

  ChartSpecEncoder& y_min(float min_v) {
    y_min_ = min_v;
    flags_ |= kChartFlagHasYMin;
    return *this;
  }

  ChartSpecEncoder& y_max(float max_v) {
    y_max_ = max_v;
    flags_ |= kChartFlagHasYMax;
    return *this;
  }

  ChartSpecEncoder& axis_label(uint32_t axis, uint32_t idx, std::string_view label) {
    ops_.push_back(static_cast<uint32_t>(spec_codec::Opcode::AxisLabel));
    ops_.push_back(axis);
    ops_.push_back(idx);
    push_str(label);
    ++op_count_;
    return *this;
  }

  ChartSpecEncoder& x_title(std::string_view title) { return axis_label(kAxisXTitle, 0u, title); }
  ChartSpecEncoder& y_title(std::string_view title) { return axis_label(kAxisYTitle, 0u, title); }

  ChartSpecEncoder& series_meta(uint32_t series_idx, ColorSlot slot, std::string_view name, uint32_t flags = 0u) {
    ops_.push_back(static_cast<uint32_t>(spec_codec::Opcode::SeriesMeta));
    ops_.push_back(series_idx);
    ops_.push_back(static_cast<uint32_t>(slot));
    ops_.push_back(flags);
    push_str(name);
    ++op_count_;
    return *this;
  }

  ChartSpecEncoder& data_point(uint32_t series_idx, float x, float y, std::string_view label = {}) {
    ops_.push_back(static_cast<uint32_t>(spec_codec::Opcode::DataPoint));
    ops_.push_back(series_idx);
    ops_.push_back(std::bit_cast<uint32_t>(x));
    ops_.push_back(std::bit_cast<uint32_t>(y));
    push_str(label);
    ++op_count_;
    return *this;
  }

  ChartSpecEncoder& reference_line(uint32_t axis, float value, ColorSlot slot = ColorSlot::Threshold,
                                   uint32_t flags = 0u, std::string_view label = {}) {
    return push_keyed_float_op(spec_codec::Opcode::ReferenceLine, axis, value, slot, flags, label, nullptr);
  }

  ChartSpecEncoder& treemap_group(uint32_t group_idx, ColorSlot slot, std::string_view label) {
    ops_.push_back(static_cast<uint32_t>(spec_codec::Opcode::TreemapGroup));
    ops_.push_back(group_idx);
    ops_.push_back(static_cast<uint32_t>(slot));
    ops_.push_back(0u);
    push_str(label);
    ++op_count_;
    return *this;
  }

  ChartSpecEncoder& treemap_tile(uint32_t group_idx, float weight, ColorSlot slot, std::string_view label,
                                 std::string_view detail = {}, uint32_t flags = 0u) {
    return push_keyed_float_op(spec_codec::Opcode::TreemapTile, group_idx, weight, slot, flags, label, &detail);
  }

  ChartSpecEncoder& heatmap_cell(uint32_t row, uint32_t col, float value, ColorSlot slot, std::string_view label = {}) {
    ops_.push_back(static_cast<uint32_t>(spec_codec::Opcode::HeatmapCell));
    ops_.push_back(row);
    ops_.push_back(col);
    ops_.push_back(std::bit_cast<uint32_t>(value));
    ops_.push_back(static_cast<uint32_t>(slot));
    ops_.push_back(0u);
    push_str(label);
    ++op_count_;
    return *this;
  }

  [[nodiscard]] std::vector<uint8_t> finish() const {
    std::vector<uint32_t> body;
    body.reserve(7u + ops_.size());
    body.push_back(kind_);
    body.push_back(flags_);
    body.push_back(y_scale_);
    body.push_back(y_format_);
    body.push_back(weighting_);
    body.push_back(std::bit_cast<uint32_t>(y_min_));
    body.push_back(std::bit_cast<uint32_t>(y_max_));
    body.insert(body.end(), ops_.begin(), ops_.end());

    host::Xxh64Hasher hasher(0u);
    for (const uint32_t w : body) hasher.update_u32(w);
    const uint64_t digest = hasher.digest();

    std::vector<uint8_t> bytes;
    bytes.reserve((3u + body.size()) * 4u);
    const auto emit_u32 = [&](uint32_t w) {
      for (unsigned i = 0u; i < 4u; ++i) bytes.push_back(static_cast<uint8_t>(w >> (8u * i)));
    };
    emit_u32(op_count_);
    emit_u32(static_cast<uint32_t>(digest));
    emit_u32(static_cast<uint32_t>(digest >> 32u));
    for (const uint32_t w : body) emit_u32(w);
    return bytes;
  }

 private:
  ChartSpecEncoder& push_keyed_float_op(spec_codec::Opcode op, uint32_t key, float value, ColorSlot slot,
                                        uint32_t flags, std::string_view label, const std::string_view* detail) {
    ops_.push_back(static_cast<uint32_t>(op));
    ops_.push_back(key);
    ops_.push_back(std::bit_cast<uint32_t>(value));
    ops_.push_back(static_cast<uint32_t>(slot));
    ops_.push_back(flags);
    push_str(label);
    if (detail != nullptr) push_str(*detail);
    ++op_count_;
    return *this;
  }

  void push_str(std::string_view s) {
    ops_.push_back(static_cast<uint32_t>(s.size()));
    const size_t padded = (s.size() + 3u) & ~size_t{3u};
    for (size_t i = 0u; i < padded; i += 4u) {
      uint32_t w = 0u;
      for (size_t b = 0u; b < 4u; ++b) {
        if (i + b < s.size()) w |= static_cast<uint32_t>(static_cast<uint8_t>(s[i + b])) << (8u * b);
      }
      ops_.push_back(w);
    }
  }

  uint32_t kind_ = 0u;
  uint32_t flags_ = 0u;
  uint32_t y_scale_ = static_cast<uint32_t>(AxisScale::Linear);
  uint32_t y_format_ = static_cast<uint32_t>(AxisFormat::Auto);
  uint32_t weighting_ = static_cast<uint32_t>(TreemapWeighting::Sqrt);
  float y_min_ = 0.0f;
  float y_max_ = 0.0f;
  uint32_t op_count_ = 0u;
  std::vector<uint32_t> ops_;
};

}  // namespace nv::charts
