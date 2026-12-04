// C++20 chart frame, nice-tick linear/log10 axis computation, value formatting, and clamped bar
// layout shared by GTK4 (Cairo), Qt 6 (QPainter), and Windows (Direct2D).
#pragma once

#include "chart_model.hpp"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <optional>
#include <string>
#include <vector>

namespace nve::charts {

struct PlotRect {
  float x = 0.0f, y = 0.0f, w = 0.0f, h = 0.0f;
  [[nodiscard]] constexpr float right() const noexcept { return x + w; }
  [[nodiscard]] constexpr float bottom() const noexcept { return y + h; }
};

struct ChartFrame {
  float width = 0.0f, height = 0.0f;
  PlotRect plot{};
  std::optional<float> legend_y;
};

struct Point2f {
  float x = 0.0f, y = 0.0f;
};

struct AxisTick {
  float value = 0.0f;
  float position = 0.0f;
  std::string label;
};

struct AxisLayout {
  float min = 0.0f, max = 1.0f;
  AxisScale scale = AxisScale::Linear;
  std::vector<AxisTick> ticks;

  [[nodiscard]] float map(float value) const noexcept {
    if (!std::isfinite(value)) return 0.0f;
    if (scale == AxisScale::Log10) {
      const double lo = std::log10(std::max(static_cast<double>(min), 1e-12));
      const double hi = std::log10(std::max(static_cast<double>(max), 1e-12));
      const double span = hi - lo;
      if (!std::isfinite(span) || span <= 0.0) return 0.0f;
      const double lv = std::log10(std::max(static_cast<double>(value), std::max(static_cast<double>(min), 1e-12)));
      return static_cast<float>(std::clamp((lv - lo) / span, 0.0, 1.0));
    }
    const double span = static_cast<double>(max) - static_cast<double>(min);
    if (!std::isfinite(span) || span <= 0.0) return 0.0f;
    return static_cast<float>(std::clamp((static_cast<double>(value) - static_cast<double>(min)) / span, 0.0, 1.0));
  }
};

struct BarRect {
  float x = 0.0f, y = 0.0f, w = 0.0f, h = 0.0f;
  ColorSlot color_slot = ColorSlot::Series0;
};

[[nodiscard]] inline uint32_t with_alpha_scale(uint32_t rgba, float scale) noexcept {
  const uint8_t r = static_cast<uint8_t>(rgba & 0xFFu);
  const uint8_t g = static_cast<uint8_t>((rgba >> 8u) & 0xFFu);
  const uint8_t b = static_cast<uint8_t>((rgba >> 16u) & 0xFFu);
  const uint8_t a = static_cast<uint8_t>((rgba >> 24u) & 0xFFu);
  const float scaled = std::clamp(std::round(static_cast<float>(a) * scale), 0.0f, 255.0f);
  return pack_rgba(r, g, b, static_cast<uint8_t>(scaled));
}

[[nodiscard]] inline size_t category_count(const ChartSpecModelView& spec) noexcept {
  size_t m = spec.x_labels.size();
  for (const ChartSeriesView& s : spec.series) m = std::max(m, s.points.size());
  return m;
}

[[nodiscard]] inline double nice_number(double range, bool round) noexcept {
  if (!std::isfinite(range) || range <= 0.0) return 1.0;
  const double pow10 = std::pow(10.0, std::floor(std::log10(range)));
  const double frac = range / pow10;
  double nice = 10.0;
  if (round) {
    if (frac < 1.5) nice = 1.0;
    else if (frac < 3.0) nice = 2.0;
    else if (frac < 7.0) nice = 5.0;
  } else {
    if (frac <= 1.0) nice = 1.0;
    else if (frac <= 2.0) nice = 2.0;
    else if (frac <= 5.0) nice = 5.0;
  }
  return nice * pow10;
}

[[nodiscard]] inline std::string format_compact(double val, int max_dec) {
  const double v = std::abs(val) < 1e-15 ? 0.0 : val;
  char buf[48]{};
  if (std::abs(v) >= 9.0e18) {
    std::snprintf(buf, sizeof(buf), "%.2e", v);
    return buf;
  }
  if (max_dec <= 0 || std::abs(v - std::round(v)) < 1e-6) {
    std::snprintf(buf, sizeof(buf), "%lld", static_cast<long long>(std::llround(v)));
    return buf;
  }
  std::snprintf(buf, sizeof(buf), "%.*f", max_dec, v);
  std::string out(buf);
  while (!out.empty() && out.back() == '0') out.pop_back();
  if (!out.empty() && out.back() == '.') out.pop_back();
  return out;
}

[[nodiscard]] inline std::string format_axis_value(double value, AxisFormat fmt) {
  if (!std::isfinite(value)) return "0";
  const double v = std::abs(value) < 1e-15 ? 0.0 : value;
  const double av = std::abs(v);
  switch (fmt) {
    case AxisFormat::Percent: return format_compact(v, 1) + "%";
    case AxisFormat::DurationNs:
      if (av > 0.0 && av < 1.0) return format_compact(v, 2) + "ns";
      if (av < 1e3) return format_compact(v, 0) + "ns";
      if (av < 1e6) return format_compact(v / 1e3, 1) + "us";
      if (av < 1e9) return format_compact(v / 1e6, 1) + "ms";
      return format_compact(v / 1e9, 2) + "s";
    case AxisFormat::Bytes:
      if (av < 1024.0) return format_compact(v, 0) + "B";
      if (av < 1048576.0) return format_compact(v / 1024.0, 1) + "KB";
      if (av < 1073741824.0) return format_compact(v / 1048576.0, 1) + "MB";
      return format_compact(v / 1073741824.0, 2) + "GB";
    case AxisFormat::Number:
    case AxisFormat::Auto:
      if (av >= 1e6) return format_compact(v / 1e6, 1) + "M";
      if (av >= 1e4) return format_compact(v / 1e3, 1) + "k";
      return format_compact(v, 2);
  }
  return format_compact(v, 2);
}

[[nodiscard]] inline ChartFrame compute_chart_frame(const ChartSpecModelView& spec, float width, float height) noexcept {
  const float w = (std::isfinite(width) && width > 1.0f) ? width : 640.0f;
  const float h = (std::isfinite(height) && height > 1.0f) ? height : 320.0f;
  if (spec.kind == ChartKind::Sparkline) {
    const float pad = std::min({2.0f, w * 0.1f, h * 0.1f});
    return ChartFrame{w, h, PlotRect{pad, pad, std::max(1.0f, w - pad * 2.0f), std::max(1.0f, h - pad * 2.0f)},
                      std::nullopt};
  }
  const bool is_cart = spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar ||
                       spec.kind == ChartKind::Line || spec.kind == ChartKind::Area;
  const bool has_legend = spec.show_legend && !spec.series.empty() && is_cart;
  const bool has_y_title_top = !spec.y_title.empty() &&
                               ((spec.kind == ChartKind::Heatmap) || (is_cart && spec.show_axes));
  const float top = has_legend ? 28.0f : (has_y_title_top ? 22.0f : 12.0f);
  const std::optional<float> legend_y = has_legend ? std::optional<float>(14.0f) : std::nullopt;
  float left = 10.0f, right = 16.0f, bottom = 10.0f;
  if (spec.kind == ChartKind::Treemap) {
    left = right = bottom = 4.0f;
  } else if (spec.kind == ChartKind::Heatmap) {
    left = spec.y_labels.empty() ? 12.0f : 72.0f;
    right = 12.0f;
    bottom = (spec.x_labels.empty() ? 12.0f : 26.0f) + (!spec.x_title.empty() ? 14.0f : 0.0f);
  } else if ((spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar) && spec.horizontal) {
    left = spec.show_axes ? (!spec.x_labels.empty() ? 84.0f : 44.0f) : 12.0f;
    right = 20.0f;
    bottom = spec.show_axes ? (!spec.x_title.empty() ? 40.0f : 26.0f) : 10.0f;
  } else {
    left = spec.show_axes ? 54.0f : 10.0f;
    right = 16.0f;
    bottom = spec.show_axes ? (!spec.x_title.empty() ? 40.0f : 28.0f) : 10.0f;
  }
  return ChartFrame{w, h, PlotRect{left, top, std::max(1.0f, w - left - right), std::max(1.0f, h - top - bottom)},
                    legend_y};
}

inline void compute_value_axis_into(const ChartSpecModelView& spec, size_t max_ticks, AxisLayout& out) {
  out.ticks.clear();
  const bool is_log = spec.y_scale == AxisScale::Log10;
  float dlo = std::numeric_limits<float>::infinity();
  float dhi = -std::numeric_limits<float>::infinity();
  if (spec.kind == ChartKind::StackedBar) {
    const size_t cats = category_count(spec);
    for (size_t ci = 0u; ci < cats; ++ci) {
      float pos = 0.0f, neg = 0.0f;
      for (const ChartSeriesView& s : spec.series) {
        if (ci < s.points.size() && std::isfinite(s.points[ci].y)) {
          if (s.points[ci].y >= 0.0f) pos += s.points[ci].y;
          else if (!is_log) neg += s.points[ci].y;
        }
      }
      if (is_log) {
        if (pos > 0.0f) { dlo = std::min(dlo, pos); dhi = std::max(dhi, pos); }
      } else {
        dlo = std::min(dlo, neg);
        dhi = std::max(dhi, pos);
      }
    }
  } else {
    for (const ChartSeriesView& s : spec.series) {
      for (const ChartPointView& pt : s.points) {
        if (std::isfinite(pt.y) && (!is_log || pt.y > 0.0f)) {
          dlo = std::min(dlo, pt.y);
          dhi = std::max(dhi, pt.y);
        }
      }
    }
  }
  for (const ChartReferenceLineView& r : spec.reference_lines) {
    if (r.axis == kAxisY && std::isfinite(r.value) && (!is_log || r.value > 0.0f)) {
      dlo = std::min(dlo, r.value);
      dhi = std::max(dhi, r.value);
    }
  }
  if (!std::isfinite(dlo) || !std::isfinite(dhi)) {
    dlo = is_log ? 1.0f : 0.0f;
    dhi = is_log ? 10.0f : 1.0f;
  }

  const size_t target = std::clamp(max_ticks, size_t{2u}, size_t{12u});
  const bool has_y_min = spec.y_min && std::isfinite(*spec.y_min);
  const bool has_y_max = spec.y_max && std::isfinite(*spec.y_max);
  double lo = has_y_min ? static_cast<double>(*spec.y_min) : static_cast<double>(dlo);
  double hi = has_y_max ? static_cast<double>(*spec.y_max) : static_cast<double>(dhi);
  if (hi < lo) std::swap(lo, hi);

  if (is_log) {
    const double min_pos = lo > 0.0 ? std::max(lo, 1e-12) : (hi > 0.0 ? std::max(hi / 10.0, 1e-12) : 1.0);
    const double max_pos = std::max(hi, min_pos * 10.0);
    const int exp_lo = std::clamp(static_cast<int>(std::floor(std::log10(min_pos) + 1e-6)), -12, 37);
    const int exp_hi = std::clamp(static_cast<int>(std::ceil(std::log10(max_pos) - 1e-6)), exp_lo + 1, 38);
    out.min = static_cast<float>(std::pow(10.0, exp_lo));
    out.max = static_cast<float>(std::pow(10.0, exp_hi));
    out.scale = AxisScale::Log10;
    const int decades = exp_hi - exp_lo + 1;
    const int stride = std::max(1, (decades + static_cast<int>(target) - 1) / static_cast<int>(target));
    const double span = std::max(1.0, static_cast<double>(exp_hi - exp_lo));
    for (int e = exp_lo; e <= exp_hi; e += stride) {
      const double val = std::pow(10.0, e);
      out.ticks.push_back(AxisTick{static_cast<float>(val),
                                   static_cast<float>(std::clamp(static_cast<double>(e - exp_lo) / span, 0.0, 1.0)),
                                   format_axis_value(val, spec.y_format)});
    }
    return;
  }

  if (!has_y_min && lo > 0.0) lo = 0.0;
  if (std::abs(hi - lo) < 1e-9) {
    if (hi == 0.0) hi = spec.y_format == AxisFormat::Percent ? 100.0 : 1.0;
    else { const double pad = std::abs(hi) * 0.2; lo -= pad; hi += pad; }
  }
  const double nice_range = nice_number(hi - lo, false);
  const double step = std::max(nice_number(nice_range / static_cast<double>(target - 1u), true), 1e-9);
  const double nice_min = has_y_min ? lo : std::floor(lo / step) * step;
  const double nice_max = has_y_max ? hi : std::ceil(hi / step) * step;
  const double span = std::max(nice_max - nice_min, 1e-9);
  out.min = static_cast<float>(nice_min);
  out.max = static_cast<float>(nice_max);
  out.scale = AxisScale::Linear;
  const int64_t s_idx = static_cast<int64_t>(std::ceil(nice_min / step));
  const int64_t e_idx = static_cast<int64_t>(std::floor(nice_max / step));
  const int64_t count = e_idx - s_idx + 1;
  if (count <= 1 || count > 48) {
    out.ticks.push_back({out.min, 0.0f, format_axis_value(nice_min, spec.y_format)});
    out.ticks.push_back({out.max, 1.0f, format_axis_value(nice_max, spec.y_format)});
  } else {
    const int64_t stride = count > 12 ? std::max<int64_t>(1, (count - 1) / 11) : 1;
    for (int64_t i = s_idx; i <= e_idx; i += stride) {
      double val = static_cast<double>(i) * step;
      if (std::abs(val) < step * 1e-6) val = 0.0;
      const float pos = static_cast<float>(std::clamp((val - nice_min) / span, 0.0, 1.0));
      out.ticks.push_back({static_cast<float>(val), pos, format_axis_value(val, spec.y_format)});
    }
  }
}

[[nodiscard]] inline AxisLayout compute_value_axis(const ChartSpecModelView& spec, size_t max_ticks = 5u) {
  AxisLayout out{};
  compute_value_axis_into(spec, max_ticks, out);
  return out;
}

namespace detail {

/// Clamps a bar span `[p0, p1]` strictly inside `[plot_lo, plot_lo + plot_len]` with visible minimum
/// thickness `min_thick`. Returns `false` if the clamped extent is degenerate.
[[nodiscard]] inline bool clamp_bar_span(float p0, float p1, float plot_lo, float plot_len, float min_thick,
                                         float& out_start, float& out_len) noexcept {
  if (!(plot_len > 0.0f)) return false;
  const float plot_hi = plot_lo + plot_len;
  const float lo = std::clamp(std::min(p0, p1), plot_lo, plot_hi);
  const float hi = std::clamp(std::max(p0, p1), plot_lo, plot_hi);
  float len = hi - lo;
  float start = lo;
  if (len < min_thick) {
    len = std::min(min_thick, plot_len);
    start = (p1 >= p0) ? std::min(lo, plot_hi - len) : std::max(plot_lo, hi - len);
  }
  start = std::clamp(start, plot_lo, plot_hi - len);
  if (!(len > 0.0f)) return false;
  out_start = start;
  out_len = len;
  return true;
}

}  // namespace detail

inline void compute_bar_rects_into(const ChartSpecModelView& spec, const PlotRect& plot, const AxisLayout& axis,
                                   std::vector<BarRect>& out) {
  out.clear();
  const size_t cats = category_count(spec);
  const size_t ns = spec.series.size();
  if (cats == 0u || ns == 0u || plot.w <= 0.0f || plot.h <= 0.0f) return;
  if (out.capacity() < cats * ns) out.reserve(cats * ns);
  const bool stacked = spec.kind == ChartKind::StackedBar;
  const bool is_log = axis.scale == AxisScale::Log10;

  const auto emit_interval = [&](float v_base, float v_tip, float cross_pos, float cross_len, float min_thick,
                                 ColorSlot slot) {
    const float lo_v = std::min(v_base, v_tip);
    const float hi_v = std::max(v_base, v_tip);
    if (is_log) {
      if (v_tip <= 0.0f || v_tip < axis.min || v_base >= axis.max) return;
    } else if (hi_v <= axis.min || lo_v >= axis.max) {
      return;
    }
    const float f0 = axis.map(v_base);
    const float f1 = axis.map(v_tip);
    float s = 0.0f, l = 0.0f;
    if (spec.horizontal) {
      if (detail::clamp_bar_span(plot.x + f0 * plot.w, plot.x + f1 * plot.w, plot.x, plot.w, min_thick, s, l)) {
        out.push_back({s, cross_pos, l, cross_len, slot});
      }
    } else {
      if (detail::clamp_bar_span(plot.bottom() - f0 * plot.h, plot.bottom() - f1 * plot.h, plot.y, plot.h, min_thick,
                                 s, l)) {
        out.push_back({cross_pos, s, cross_len, l, slot});
      }
    }
  };

  const float slot_len = (spec.horizontal ? plot.h : plot.w) / static_cast<float>(cats);
  const float pad = std::clamp(slot_len * 0.16f, 2.0f, spec.horizontal ? 10.0f : 12.0f);
  const float avail = std::max(2.0f, slot_len - pad * 2.0f);
  const float cross_origin = spec.horizontal ? plot.y : plot.x;
  for (size_t ci = 0u; ci < cats; ++ci) {
    const float base_cross = cross_origin + static_cast<float>(ci) * slot_len + pad;
    if (stacked) {
      float pos = 0.0f, neg = 0.0f;
      for (const ChartSeriesView& s : spec.series) {
        if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
        const float yv = s.points[ci].y;
        if (yv == 0.0f || (is_log && yv <= 0.0f)) continue;
        const float v0 = is_log ? (pos > 0.0f ? pos : axis.min) : (yv > 0.0f ? pos : (neg + yv));
        const float v1 = is_log ? (pos + yv) : (yv > 0.0f ? (pos + yv) : neg);
        if (yv > 0.0f) pos += yv;
        else neg += yv;
        emit_interval(v0, v1, base_cross, avail, 1.0f, s.color_slot);
      }
    } else {
      const float gap = ns > 1u ? 2.0f : 0.0f;
      const float b_cross = std::max(2.0f, (avail - gap * static_cast<float>(ns - 1u)) / static_cast<float>(ns));
      for (size_t si = 0u; si < ns; ++si) {
        const ChartSeriesView& s = spec.series[si];
        if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
        const float yv = s.points[ci].y;
        if (yv == 0.0f || (is_log && yv <= 0.0f)) continue;
        const float v_base = is_log ? axis.min : 0.0f;
        emit_interval(v_base, yv, base_cross + static_cast<float>(si) * (b_cross + gap), b_cross, 3.0f, s.color_slot);
      }
    }
  }
}

[[nodiscard]] inline std::vector<BarRect> compute_bar_rects(const ChartSpecModelView& spec, const PlotRect& plot,
                                                            const AxisLayout& axis) {
  std::vector<BarRect> out;
  compute_bar_rects_into(spec, plot, axis, out);
  return out;
}

[[nodiscard]] inline float line_x_at(size_t idx, size_t count, const PlotRect& plot) noexcept {
  return count <= 1u ? (plot.x + plot.w * 0.5f)
                     : (plot.x + (static_cast<float>(idx) / static_cast<float>(count - 1u)) * plot.w);
}

}  // namespace nve::charts
