// Single-sourced C++20 chart geometry, nice-tick axes, squarified treemap, heatmap, and templated
// `draw_chart` painter driver shared by GTK4 (Cairo), Qt 6 (QPainter), and Windows (Direct2D).
#pragma once

#include "chart_model.hpp"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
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
  const float top = has_legend ? 28.0f : 12.0f;
  const std::optional<float> legend_y = has_legend ? std::optional<float>(14.0f) : std::nullopt;
  float left = 10.0f, right = 16.0f, bottom = 10.0f;
  if (spec.kind == ChartKind::Treemap) {
    left = right = bottom = 4.0f;
  } else if (spec.kind == ChartKind::Heatmap) {
    left = (spec.y_labels.empty() ? 12.0f : 72.0f) + (!spec.y_title.empty() ? 14.0f : 0.0f);
    right = 12.0f;
    bottom = (spec.x_labels.empty() ? 12.0f : 26.0f) + (!spec.x_title.empty() ? 14.0f : 0.0f);
  } else if ((spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar) && spec.horizontal) {
    left = (spec.show_axes ? (!spec.x_labels.empty() ? 84.0f : 44.0f) : 12.0f) +
           (spec.show_axes && !spec.y_title.empty() ? 14.0f : 0.0f);
    right = 20.0f;
    bottom = spec.show_axes ? (!spec.x_title.empty() ? 40.0f : 26.0f) : 10.0f;
  } else {
    left = spec.show_axes ? (!spec.y_title.empty() ? 68.0f : 54.0f) : 10.0f;
    right = 16.0f;
    bottom = spec.show_axes ? (!spec.x_title.empty() ? 40.0f : 28.0f) : 10.0f;
  }
  return ChartFrame{w, h, PlotRect{left, top, std::max(1.0f, w - left - right), std::max(1.0f, h - top - bottom)},
                    legend_y};
}

[[nodiscard]] inline AxisLayout compute_value_axis(const ChartSpecModelView& spec, size_t max_ticks = 5u) {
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
          else neg += s.points[ci].y;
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
  double lo = (spec.y_min && std::isfinite(*spec.y_min)) ? static_cast<double>(*spec.y_min) : static_cast<double>(dlo);
  double hi = (spec.y_max && std::isfinite(*spec.y_max)) ? static_cast<double>(*spec.y_max) : static_cast<double>(dhi);
  if (hi < lo) std::swap(lo, hi);

  if (is_log) {
    const double min_pos = lo > 0.0 ? std::max(lo, 1e-12) : (hi > 0.0 ? std::max(hi / 10.0, 1e-12) : 1.0);
    const double max_pos = std::max(hi, min_pos * 10.0);
    const int exp_lo = std::clamp(static_cast<int>(std::floor(std::log10(min_pos) + 1e-6)), -12, 37);
    const int exp_hi = std::clamp(static_cast<int>(std::ceil(std::log10(max_pos) - 1e-6)), exp_lo + 1, 38);
    AxisLayout out{static_cast<float>(std::pow(10.0, exp_lo)), static_cast<float>(std::pow(10.0, exp_hi)),
                   AxisScale::Log10, {}};
    const int decades = exp_hi - exp_lo + 1;
    const int stride = std::max(1, (decades + static_cast<int>(target) - 1) / static_cast<int>(target));
    const double span = std::max(1.0, static_cast<double>(exp_hi - exp_lo));
    for (int e = exp_lo; e <= exp_hi; e += stride) {
      const double val = std::pow(10.0, e);
      out.ticks.push_back(AxisTick{static_cast<float>(val),
                                   static_cast<float>(std::clamp(static_cast<double>(e - exp_lo) / span, 0.0, 1.0)),
                                   format_axis_value(val, spec.y_format)});
    }
    return out;
  }

  if (!spec.y_min && lo > 0.0) lo = 0.0;
  if (std::abs(hi - lo) < 1e-9) {
    if (hi == 0.0) hi = spec.y_format == AxisFormat::Percent ? 100.0 : 1.0;
    else { const double pad = std::abs(hi) * 0.2; lo -= pad; hi += pad; }
  }
  const double nice_range = nice_number(hi - lo, false);
  const double step = std::max(nice_number(nice_range / static_cast<double>(target - 1u), true), 1e-9);
  const double nice_min = spec.y_min ? lo : std::floor(lo / step) * step;
  const double nice_max = spec.y_max ? hi : std::ceil(hi / step) * step;
  const double span = std::max(nice_max - nice_min, 1e-9);
  AxisLayout out{static_cast<float>(nice_min), static_cast<float>(nice_max), AxisScale::Linear, {}};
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
  return out;
}

[[nodiscard]] inline std::vector<BarRect> compute_bar_rects(const ChartSpecModelView& spec, const PlotRect& plot,
                                                            const AxisLayout& axis) {
  const size_t cats = category_count(spec);
  const size_t ns = spec.series.size();
  std::vector<BarRect> out;
  if (cats == 0u || ns == 0u) return out;
  out.reserve(cats * ns);
  const bool stacked = spec.kind == ChartKind::StackedBar;
  const float zf = axis.map(0.0f);

  if (spec.horizontal) {
    const float slot_h = plot.h / static_cast<float>(cats);
    const float pad_y = std::clamp(slot_h * 0.16f, 2.0f, 10.0f);
    const float avail_h = std::max(2.0f, slot_h - pad_y * 2.0f);
    const float zero_x = plot.x + zf * plot.w;
    for (size_t ci = 0u; ci < cats; ++ci) {
      const float base_y = plot.y + static_cast<float>(ci) * slot_h + pad_y;
      if (stacked) {
        float pos = 0.0f, neg = 0.0f;
        for (const ChartSeriesView& s : spec.series) {
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y) || s.points[ci].y == 0.0f) continue;
          const float yv = s.points[ci].y;
          const float v0 = yv >= 0.0f ? pos : (neg + yv);
          const float v1 = yv >= 0.0f ? (pos + yv) : neg;
          if (yv >= 0.0f) pos += yv; else neg += yv;
          const float x0 = plot.x + axis.map(v0) * plot.w;
          const float x1 = plot.x + axis.map(v1) * plot.w;
          out.push_back({std::min(x0, x1), base_y, std::max(1.0f, std::abs(x1 - x0)), avail_h, s.color_slot});
        }
      } else {
        const float gap = ns > 1u ? 2.0f : 0.0f;
        const float bh = std::max(2.0f, (avail_h - gap * static_cast<float>(ns - 1u)) / static_cast<float>(ns));
        for (size_t si = 0u; si < ns; ++si) {
          const ChartSeriesView& s = spec.series[si];
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const float yv = s.points[ci].y;
          const float vx = plot.x + axis.map(yv) * plot.w;
          const float bw = std::max(std::abs(vx - zero_x), yv == 0.0f ? 0.0f : 3.0f);
          const float bx = yv >= 0.0f ? zero_x : std::max(plot.x, zero_x - bw);
          out.push_back({bx, base_y + static_cast<float>(si) * (bh + gap), bw, bh, s.color_slot});
        }
      }
    }
  } else {
    const float slot_w = plot.w / static_cast<float>(cats);
    const float pad_x = std::clamp(slot_w * 0.16f, 2.0f, 12.0f);
    const float avail_w = std::max(2.0f, slot_w - pad_x * 2.0f);
    const float zero_y = plot.bottom() - zf * plot.h;
    for (size_t ci = 0u; ci < cats; ++ci) {
      const float base_x = plot.x + static_cast<float>(ci) * slot_w + pad_x;
      if (stacked) {
        float pos = 0.0f, neg = 0.0f;
        for (const ChartSeriesView& s : spec.series) {
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y) || s.points[ci].y == 0.0f) continue;
          const float yv = s.points[ci].y;
          const float v0 = yv >= 0.0f ? pos : (neg + yv);
          const float v1 = yv >= 0.0f ? (pos + yv) : neg;
          if (yv >= 0.0f) pos += yv; else neg += yv;
          const float y0 = plot.bottom() - axis.map(v0) * plot.h;
          const float y1 = plot.bottom() - axis.map(v1) * plot.h;
          out.push_back({base_x, std::min(y0, y1), avail_w, std::max(1.0f, std::abs(y1 - y0)), s.color_slot});
        }
      } else {
        const float gap = ns > 1u ? 2.0f : 0.0f;
        const float bw = std::max(2.0f, (avail_w - gap * static_cast<float>(ns - 1u)) / static_cast<float>(ns));
        for (size_t si = 0u; si < ns; ++si) {
          const ChartSeriesView& s = spec.series[si];
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const float yv = s.points[ci].y;
          const float vy = plot.bottom() - axis.map(yv) * plot.h;
          const float bh = std::max(std::abs(vy - zero_y), yv == 0.0f ? 0.0f : 3.0f);
          const float by = yv >= 0.0f ? std::max(plot.y, zero_y - bh) : zero_y;
          out.push_back({base_x + static_cast<float>(si) * (bw + gap), by, bw, bh, s.color_slot});
        }
      }
    }
  }
  return out;
}

[[nodiscard]] inline float line_x_at(size_t idx, size_t count, const PlotRect& plot) noexcept {
  return count <= 1u ? (plot.x + plot.w * 0.5f)
                     : (plot.x + (static_cast<float>(idx) / static_cast<float>(count - 1u)) * plot.w);
}

namespace detail {

[[nodiscard]] inline float effective_weight(TreemapWeighting w, float raw) noexcept {
  if (!std::isfinite(raw) || raw <= 0.0f) return 0.0f;
  switch (w) {
    case TreemapWeighting::Raw: return raw;
    case TreemapWeighting::Sqrt: return std::sqrt(raw);
    case TreemapWeighting::Equal: return 1.0f;
  }
  return raw;
}

[[nodiscard]] inline double worst_aspect(std::span<const double> row, double sum, double short_side) noexcept {
  if (row.empty() || sum <= 0.0 || short_side <= 0.0) return std::numeric_limits<double>::infinity();
  double min_a = std::numeric_limits<double>::infinity(), max_a = 0.0;
  for (const double a : row) {
    if (a > 0.0) { min_a = std::min(min_a, a); max_a = std::max(max_a, a); }
  }
  if (!std::isfinite(min_a) || min_a <= 0.0) return std::numeric_limits<double>::infinity();
  const double s2 = sum * sum;
  const double w2 = short_side * short_side;
  return std::max((w2 * max_a) / s2, s2 / (w2 * min_a));
}

[[nodiscard]] inline std::vector<PlotRect> squarify(std::span<const float> weights, PlotRect bounds) {
  const size_t n = weights.size();
  std::vector<PlotRect> out(n);
  if (n == 0u || bounds.w <= 0.0f || bounds.h <= 0.0f) return out;
  double total_w = 0.0;
  for (const float w : weights) total_w += static_cast<double>(std::max(0.0f, w));
  if (total_w <= 0.0) return out;
  double rx = bounds.x, ry = bounds.y, rw = bounds.w, rh = bounds.h;
  const double total_area = rw * rh;
  std::vector<double> areas(n);
  for (size_t i = 0u; i < n; ++i) areas[i] = (static_cast<double>(std::max(0.0f, weights[i])) / total_w) * total_area;

  size_t i = 0u;
  while (i < n && rw > 1e-6 && rh > 1e-6) {
    const double ss = std::min(rw, rh);
    size_t end = i + 1u;
    double rsum = areas[i];
    double best = worst_aspect(std::span<const double>(areas.data() + i, 1u), rsum, ss);
    while (end < n) {
      const double csum = rsum + areas[end];
      const double cw = worst_aspect(std::span<const double>(areas.data() + i, end - i + 1u), csum, ss);
      if (cw <= best) { rsum = csum; best = cw; ++end; } else break;
    }
    if (rw >= rh) {
      const double col_w = std::min(rsum / rh, rw);
      double cy = ry;
      for (size_t k = i; k < end; ++k) {
        const double ch = col_w > 1e-9 ? std::min(areas[k] / col_w, ry + rh - cy) : 0.0;
        out[k] = {static_cast<float>(rx), static_cast<float>(cy), static_cast<float>(col_w), static_cast<float>(ch)};
        cy += ch;
      }
      rx += col_w;
      rw = std::max(0.0, rw - col_w);
    } else {
      const double row_h = std::min(rsum / rw, rh);
      double cx = rx;
      for (size_t k = i; k < end; ++k) {
        const double cw = row_h > 1e-9 ? std::min(areas[k] / row_h, rx + rw - cx) : 0.0;
        out[k] = {static_cast<float>(cx), static_cast<float>(ry), static_cast<float>(cw), static_cast<float>(row_h)};
        cx += cw;
      }
      ry += row_h;
      rh = std::max(0.0, rh - row_h);
    }
    i = end;
  }
  return out;
}

template <class Backend>
void paint_cartesian_chrome(const ChartSpecModelView& spec, const ChartPalette& pal, const PlotRect& plot,
                            const AxisLayout& axis, bool is_bar, Backend& b) {
  if (spec.horizontal && is_bar) {
    for (const AxisTick& t : axis.ticks) {
      const float x = plot.x + t.position * plot.w;
      if (spec.show_grid) b.draw_line(x, plot.y, x, plot.bottom(), pal.grid, 1.0f, false);
      if (spec.show_axes) b.draw_text(t.label, x - 14.0f, plot.bottom() + 4.0f, 10.0f, pal.text_muted);
    }
    if (spec.show_axes) {
      const size_t cats = category_count(spec);
      const float sh = cats > 0u ? (plot.h / static_cast<float>(cats)) : plot.h;
      for (size_t ci = 0u; ci < spec.x_labels.size(); ++ci) {
        if (!spec.x_labels[ci].empty()) {
          b.draw_text(spec.x_labels[ci], 4.0f, plot.y + (static_cast<float>(ci) + 0.5f) * sh - 6.0f, 11.0f,
                      pal.text_muted);
        }
      }
    }
    return;
  }
  for (const AxisTick& t : axis.ticks) {
    const float y = plot.bottom() - t.position * plot.h;
    if (spec.show_grid) b.draw_line(plot.x, y, plot.right(), y, pal.grid, 1.0f, false);
    if (spec.show_axes) b.draw_text(t.label, 4.0f, y - 6.0f, 10.0f, pal.text_muted);
  }
  if (spec.show_axes) {
    b.draw_line(plot.x, plot.bottom(), plot.right(), plot.bottom(), pal.axis, 1.0f, false);
    const size_t cats = category_count(spec);
    const size_t step = cats > 6u ? std::max<size_t>(1u, cats / 6u) : 1u;
    for (size_t ci = 0u; ci < spec.x_labels.size(); ci += step) {
      if (spec.x_labels[ci].empty()) continue;
      const float cx = is_bar ? (plot.x + (static_cast<float>(ci) + 0.5f) * (plot.w / static_cast<float>(std::max<size_t>(cats, 1u))))
                              : line_x_at(ci, cats, plot);
      b.draw_text(spec.x_labels[ci], std::max(plot.x, cx - 12.0f), plot.bottom() + 4.0f, 10.0f, pal.text_muted);
    }
  }
}

template <class Backend>
void paint_ref_lines(const ChartSpecModelView& spec, const ChartPalette& pal, const PlotRect& plot,
                     const AxisLayout& axis, Backend& b) {
  for (const ChartReferenceLineView& r : spec.reference_lines) {
    if (r.axis != kAxisY || !std::isfinite(r.value)) continue;
    const uint32_t col = pal.color(r.color_slot);
    if (spec.horizontal && (spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar)) {
      const float x = plot.x + axis.map(r.value) * plot.w;
      b.draw_line(x, plot.y, x, plot.bottom(), col, 1.5f, r.dashed);
    } else {
      const float y = plot.bottom() - axis.map(r.value) * plot.h;
      b.draw_line(plot.x, y, plot.right(), y, col, 1.5f, r.dashed);
    }
  }
}

}  // namespace detail

/// Paints any validated `ChartSpecModelView` onto `backend`, which implements:
/// `fill_rrect(x, y, w, h, r, rgba)`, `stroke_rrect(x, y, w, h, r, rgba, lw)`,
/// `draw_line(x0, y0, x1, y1, rgba, lw, dashed)`, `fill_circle(cx, cy, r, rgba)`,
/// `draw_polyline(std::span<const Point2f>, rgba, lw, dashed)`,
/// `fill_polygon(std::span<const Point2f>, rgba)`, and
/// `draw_text(std::string_view, x, y, font_size, rgba)`.
template <class Backend>
inline bool draw_chart(const ChartSpecModelView& spec, const ChartPalette& pal, float width, float height,
                       Backend& b) {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return false;
  const ChartFrame frame = compute_chart_frame(spec, width, height);
  const PlotRect& plot = frame.plot;

  b.fill_rrect(0.0f, 0.0f, width, height, 6.0f, pal.bg);

  if (frame.legend_y) {
    float cx = plot.x;
    for (const ChartSeriesView& s : spec.series) {
      if (s.name.empty()) continue;
      b.fill_rrect(cx, *frame.legend_y - 4.0f, 8.0f, 8.0f, 2.0f, pal.color(s.color_slot));
      cx += 12.0f;
      b.draw_text(s.name, cx, *frame.legend_y - 6.0f, 11.0f, pal.text_muted);
      cx += static_cast<float>(s.name.size()) * 6.5f + 14.0f;
    }
  }

  switch (spec.kind) {
    case ChartKind::Bar:
    case ChartKind::StackedBar: {
      const AxisLayout axis = compute_value_axis(spec, 5u);
      detail::paint_cartesian_chrome(spec, pal, plot, axis, true, b);
      for (const BarRect& bar : compute_bar_rects(spec, plot, axis)) {
        if (bar.w <= 0.0f || bar.h <= 0.0f) continue;
        const float rx = std::min({bar.w, bar.h, 3.0f});
        b.fill_rrect(bar.x, bar.y, bar.w, bar.h, rx, pal.color(bar.color_slot));
      }
      detail::paint_ref_lines(spec, pal, plot, axis, b);
      return true;
    }
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Sparkline: {
      const AxisLayout axis = compute_value_axis(spec, 5u);
      if (spec.kind != ChartKind::Sparkline) detail::paint_cartesian_chrome(spec, pal, plot, axis, false, b);
      const size_t cats = category_count(spec);
      const float lw = spec.kind == ChartKind::Sparkline ? 1.75f : 2.0f;
      std::vector<Point2f> pts;
      std::vector<Point2f> poly;
      for (const ChartSeriesView& s : spec.series) {
        pts.clear();
        const size_t count = std::max(cats, s.points.size());
        for (size_t i = 0u; i < s.points.size(); ++i) {
          if (!std::isfinite(s.points[i].y)) continue;
          pts.push_back({line_x_at(i, count, plot), plot.bottom() - axis.map(s.points[i].y) * plot.h});
        }
        if (pts.empty()) continue;
        const uint32_t col = pal.color(s.color_slot);
        if ((spec.kind == ChartKind::Area || s.area_fill) && pts.size() >= 2u) {
          poly.clear();
          poly.reserve(pts.size() + 2u);
          poly.push_back({pts.front().x, plot.bottom()});
          poly.insert(poly.end(), pts.begin(), pts.end());
          poly.push_back({pts.back().x, plot.bottom()});
          b.fill_polygon(poly, with_alpha_scale(col, 0.16f));
        }
        if (pts.size() >= 2u) b.draw_polyline(pts, col, lw, s.dashed);
        else b.fill_circle(pts.front().x, pts.front().y, 3.0f, col);
      }
      if (spec.kind != ChartKind::Sparkline) detail::paint_ref_lines(spec, pal, plot, axis, b);
      return true;
    }
    case ChartKind::Treemap: {
      std::vector<std::pair<size_t, float>> groups;
      for (size_t gi = 0u; gi < spec.treemap_groups.size(); ++gi) {
        float sum = 0.0f;
        for (const ChartTreemapTileView& it : spec.treemap_groups[gi].items) {
          sum += detail::effective_weight(spec.weighting, it.weight);
        }
        if (sum > 0.0f) groups.push_back({gi, sum});
      }
      std::stable_sort(groups.begin(), groups.end(), [](const auto& a, const auto& c) { return a.second > c.second; });
      std::vector<float> gw;
      gw.reserve(groups.size());
      for (const auto& g : groups) gw.push_back(g.second);
      const std::vector<PlotRect> grects = detail::squarify(gw, plot);
      for (size_t idx = 0u; idx < groups.size(); ++idx) {
        const ChartTreemapGroupView& gm = spec.treemap_groups[groups[idx].first];
        PlotRect gr = grects[idx];
        if (groups.size() > 1u) {
          const float dx = std::min(3.0f, gr.w * 0.25f), dy = std::min(3.0f, gr.h * 0.25f);
          gr = {gr.x + dx, gr.y + dy, std::max(0.0f, gr.w - 2.0f * dx), std::max(0.0f, gr.h - 2.0f * dy)};
        }
        if (gr.w < 1.0f || gr.h < 1.0f) continue;
        b.fill_rrect(gr.x, gr.y, gr.w, gr.h, 6.0f, pal.surface);
        b.stroke_rrect(gr.x, gr.y, gr.w, gr.h, 6.0f, pal.grid, 1.0f);
        PlotRect body = gr;
        if (!gm.label.empty() && gr.w >= 54.0f && gr.h >= 44.0f) {
          const float hh = std::min(22.0f, gr.h * 0.35f);
          b.draw_text(gm.label, gr.x + 8.0f, gr.y + 4.0f, 10.0f, pal.text);
          body = {gr.x, gr.y + hh, gr.w, std::max(0.0f, gr.h - hh)};
        }
        std::vector<std::pair<size_t, float>> tiles;
        for (size_t ii = 0u; ii < gm.items.size(); ++ii) {
          const float ew = detail::effective_weight(spec.weighting, gm.items[ii].weight);
          if (ew > 0.0f) tiles.push_back({ii, ew});
        }
        std::stable_sort(tiles.begin(), tiles.end(), [](const auto& a, const auto& c) { return a.second > c.second; });
        std::vector<float> tw;
        tw.reserve(tiles.size());
        for (const auto& t : tiles) tw.push_back(t.second);
        const std::vector<PlotRect> trects = detail::squarify(tw, body);
        for (size_t ti = 0u; ti < tiles.size(); ++ti) {
          const ChartTreemapTileView& item = gm.items[tiles[ti].first];
          PlotRect tr = trects[ti];
          const float dx = std::min(1.5f, tr.w * 0.25f), dy = std::min(1.5f, tr.h * 0.25f);
          tr = {tr.x + dx, tr.y + dy, std::max(0.0f, tr.w - 2.0f * dx), std::max(0.0f, tr.h - 2.0f * dy)};
          if (tr.w < 1.0f || tr.h < 1.0f) continue;
          const uint32_t col = pal.color(item.color_slot);
          b.fill_rrect(tr.x, tr.y, tr.w, tr.h, 4.0f, with_alpha_scale(col, 0.22f));
          b.stroke_rrect(tr.x, tr.y, tr.w, tr.h, 4.0f, with_alpha_scale(col, 0.75f), 1.0f);
          if (!item.label.empty() && tr.w >= 34.0f && tr.h >= 20.0f) {
            b.draw_text(item.label, tr.x + 6.0f, tr.y + 4.0f, 11.0f, pal.text);
          }
        }
      }
      return true;
    }
    case ChartKind::Heatmap: {
      size_t rows = spec.y_labels.size(), cols = spec.x_labels.size();
      for (const ChartHeatmapCellView& c : spec.heatmap_cells) {
        rows = std::max(rows, static_cast<size_t>(c.row) + 1u);
        cols = std::max(cols, static_cast<size_t>(c.col) + 1u);
      }
      if (rows == 0u || cols == 0u) return true;
      constexpr float kGap = 2.0f;
      const float cw = std::max(2.0f, (plot.w - kGap * static_cast<float>(cols - 1u)) / static_cast<float>(cols));
      const float ch = std::max(2.0f, (plot.h - kGap * static_cast<float>(rows - 1u)) / static_cast<float>(rows));
      for (const ChartHeatmapCellView& cell : spec.heatmap_cells) {
        const float cx = plot.x + static_cast<float>(cell.col) * (cw + kGap);
        const float cy = plot.y + static_cast<float>(cell.row) * (ch + kGap);
        const uint32_t col = pal.color(cell.color_slot);
        b.fill_rrect(cx, cy, cw, ch, 4.0f, with_alpha_scale(col, 0.28f));
        b.stroke_rrect(cx, cy, cw, ch, 4.0f, with_alpha_scale(col, 0.80f), 1.0f);
        if (!cell.label.empty() && cw >= 26.0f && ch >= 18.0f) {
          b.draw_text(cell.label, cx + 4.0f, cy + (ch - 10.0f) * 0.5f, 10.0f, pal.text);
        }
      }
      return true;
    }
  }
  return false;
}

}  // namespace nve::charts
