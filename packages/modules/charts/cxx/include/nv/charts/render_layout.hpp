// Shared C++20 chart layout math (`nv.chart`): Y-axis domain computation, locale-independent
// axis value formatting, and 2-level nested Bruls-Huizing-van Wijk squarified treemap layout
// matching `packages/modules/charts/apple/Sources/NativeViewChartsApple/Layout.swift`.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <string_view>
#include <vector>

#include "model.hpp"

namespace nv::charts {

struct AxisDomain {
  double lo = 0.0;
  double hi = 1.0;
};

[[nodiscard]] inline AxisDomain compute_domain(const ChartSpecModelView& spec) noexcept {
  const bool is_log = spec.y_scale == AxisScale::Log10;
  const bool is_composed = spec.kind == ChartKind::Composed;
  double lo = std::numeric_limits<double>::infinity();
  double hi = -std::numeric_limits<double>::infinity();
  const bool has_stacked =
      spec.kind == ChartKind::StackedBar ||
      (is_composed &&
       std::any_of(spec.series.begin(), spec.series.end(), [](const ChartSeriesView& s) {
         return !s.secondary_axis && s.is_stacked_bar_in_composed();
       }));
  if (has_stacked) {
    const size_t cats = category_count(spec);
    for (size_t ci = 0u; ci < cats; ++ci) {
      double pos = 0.0, neg = 0.0, min_pos = std::numeric_limits<double>::infinity();
      bool any_s = false;
      for (const auto& s : spec.series) {
        if (is_composed && s.secondary_axis) continue;
        if (is_composed && !s.is_stacked_bar_in_composed()) continue;
        if (ci < s.points.size() && std::isfinite(s.points[ci].y)) {
          any_s = true;
          if (s.points[ci].y > 0.0f) { min_pos = std::min(min_pos, static_cast<double>(s.points[ci].y)); pos += s.points[ci].y; }
          else if (s.points[ci].y < 0.0f && !is_log) neg += s.points[ci].y;
        }
      }
      if (any_s) {
        if (is_log) {
          if (pos > 0.0) {
            lo = std::min(lo, std::isfinite(min_pos) ? (min_pos * 0.5) : (pos * 0.5));
            hi = std::max(hi, pos);
          }
        } else {
          lo = std::min(lo, neg);
          hi = std::max(hi, pos);
        }
      }
    }
  }
  for (const auto& s : spec.series) {
    if (is_composed && s.secondary_axis) continue;
    if (spec.kind == ChartKind::StackedBar || (is_composed && s.is_stacked_bar_in_composed())) {
      continue;
    }
    for (const auto& pt : s.points) {
      if (std::isfinite(pt.y) && (!is_log || pt.y > 0.0f)) {
        lo = std::min(lo, static_cast<double>(pt.y));
        hi = std::max(hi, static_cast<double>(pt.y));
      }
    }
  }
  for (const auto& ref : spec.reference_lines) {
    if (ref.axis == kAxisY && std::isfinite(ref.value) && (!is_log || ref.value > 0.0f)) {
      lo = std::min(lo, static_cast<double>(ref.value));
      hi = std::max(hi, static_cast<double>(ref.value));
    }
  }
  if (!std::isfinite(lo) || !std::isfinite(hi)) {
    lo = is_log ? 1.0 : 0.0;
    hi = is_log ? 10.0 : (spec.y_format == AxisFormat::Percent ? 100.0 : 1.0);
  }
  if (spec.y_min && std::isfinite(*spec.y_min)) lo = *spec.y_min;
  else if (!is_log && lo > 0.0) lo = 0.0;
  if (spec.y_max && std::isfinite(*spec.y_max)) hi = *spec.y_max;
  if (hi < lo) std::swap(lo, hi);
  if (is_log) {
    const double min_pos = lo > 0.0 ? std::max(lo, 1e-12) : (hi > 0.0 ? std::max(hi / 10.0, 1e-12) : 1.0);
    return {min_pos, std::max(hi, min_pos * 10.0)};
  }
  if (std::abs(hi - lo) < 1e-9) {
    if (hi == 0.0) hi = spec.y_format == AxisFormat::Percent ? 100.0 : 1.0;
    else { const double pad = std::max(std::abs(hi) * 0.2, 1e-6); lo -= pad; hi += pad; }
  }
  return {lo, hi <= lo ? lo + 1.0 : hi};
}

[[nodiscard]] inline double map_axis_value(double v, AxisDomain d, AxisScale scale) noexcept {
  if (scale == AxisScale::Log10) {
    const double lo = std::log10(std::max(d.lo, 1e-12));
    const double hi = std::log10(std::max(d.hi, d.lo * 10.0));
    return std::clamp((std::log10(std::max(v, 1e-12)) - lo) / std::max(hi - lo, 1e-9), 0.0, 1.0);
  }
  return std::clamp((v - d.lo) / std::max(d.hi - d.lo, 1e-9), 0.0, 1.0);
}

namespace detail {
inline size_t write_compact_decimal(double value, int max_decimals, char* buf, size_t cap) noexcept {
  if (cap == 0u) return 0u;
  const double v = std::abs(value) < 1e-15 ? 0.0 : value;
  if (std::abs(v) >= 9.0e18) {
    const int n = std::snprintf(buf, cap, "%.2e", v);
    return n > 0 ? std::min(static_cast<size_t>(n), cap - 1u) : 0u;
  }
  if (max_decimals == 0 || std::abs(v - std::round(v)) < 1e-6) {
    const int n = std::snprintf(buf, cap, "%lld", static_cast<long long>(std::llround(v)));
    return n > 0 ? std::min(static_cast<size_t>(n), cap - 1u) : 0u;
  }
  const int n = std::snprintf(buf, cap, "%.*f", max_decimals, v);
  if (n <= 0) return 0u;
  size_t len = std::min(static_cast<size_t>(n), cap - 1u);
  while (len > 0u && buf[len - 1u] == '0') --len;
  if (len > 0u && buf[len - 1u] == '.') --len;
  buf[len] = '\0';
  return len;
}

inline std::string_view append_suffix(char* buf, size_t len, size_t cap, std::string_view suffix) noexcept {
  const size_t avail = cap > len + 1u ? (cap - 1u - len) : 0u;
  const size_t copy_n = std::min(avail, suffix.size());
  for (size_t i = 0u; i < copy_n; ++i) buf[len + i] = suffix[i];
  buf[len + copy_n] = '\0';
  return std::string_view(buf, len + copy_n);
}
}  // namespace detail

/// Zero-allocation axis tick formatter matching `NvAxisFormat.format` / `nativeview_charts::format_axis_value`.
[[nodiscard]] inline std::string_view format_axis_value(AxisFormat fmt, double value, char* buf, size_t cap) noexcept {
  if (cap < 2u) return {};
  if (!std::isfinite(value)) { buf[0] = '0'; buf[1] = '\0'; return std::string_view(buf, 1u); }
  const double v = std::abs(value) < 1e-15 ? 0.0 : value;
  const double av = std::abs(v);
  switch (fmt) {
    case AxisFormat::Percent:
      return detail::append_suffix(buf, detail::write_compact_decimal(v, 1, buf, cap), cap, "%");
    case AxisFormat::DurationNs:
      if (av < 1e3) return detail::append_suffix(buf, detail::write_compact_decimal(v, 0, buf, cap), cap, "ns");
      if (av < 1e6) return detail::append_suffix(buf, detail::write_compact_decimal(v / 1e3, 1, buf, cap), cap, "\xC2\xB5s");
      if (av < 1e9) return detail::append_suffix(buf, detail::write_compact_decimal(v / 1e6, 1, buf, cap), cap, "ms");
      return detail::append_suffix(buf, detail::write_compact_decimal(v / 1e9, 2, buf, cap), cap, "s");
    case AxisFormat::Bytes:
      if (av < 1024.0) return detail::append_suffix(buf, detail::write_compact_decimal(v, 0, buf, cap), cap, "B");
      if (av < 1048576.0) return detail::append_suffix(buf, detail::write_compact_decimal(v / 1024.0, 1, buf, cap), cap, "KB");
      if (av < 1073741824.0) return detail::append_suffix(buf, detail::write_compact_decimal(v / 1048576.0, 1, buf, cap), cap, "MB");
      return detail::append_suffix(buf, detail::write_compact_decimal(v / 1073741824.0, 2, buf, cap), cap, "GB");
    case AxisFormat::Auto:
    case AxisFormat::Number: {
      if (av >= 1.0e15) {
        const int n = std::snprintf(buf, cap, "%.2e", v);
        return n > 0 ? std::string_view(buf, std::min(static_cast<size_t>(n), cap - 1u)) : std::string_view("0");
      }
      if (av >= 1e6) return detail::append_suffix(buf, detail::write_compact_decimal(v / 1e6, 1, buf, cap), cap, "M");
      if (av >= 1e4) return detail::append_suffix(buf, detail::write_compact_decimal(v / 1e3, 1, buf, cap), cap, "k");
      if (av > 0.0 && av < 1.0e-3) {
        const int n = std::snprintf(buf, cap, "%.0e", v);
        return n > 0 ? std::string_view(buf, std::min(static_cast<size_t>(n), cap - 1u)) : std::string_view("0");
      }
      if (av > 0.0 && av < 1.0e-2) return std::string_view(buf, detail::write_compact_decimal(v, 3, buf, cap));
      return std::string_view(buf, detail::write_compact_decimal(v, 2, buf, cap));
    }
  }
  return std::string_view(buf, detail::write_compact_decimal(v, 2, buf, cap));
}

struct NormRect {
  double x = 0.0, y = 0.0, w = 0.0, h = 0.0;
  [[nodiscard]] constexpr NormRect inset(double dx, double dy) const noexcept {
    return NormRect{x + dx, y + dy, std::max(0.0, w - dx * 2.0), std::max(0.0, h - dy * 2.0)};
  }
};

struct TreemapGroupLayout {
  size_t group_idx = 0u;
  ColorSlot color_slot = ColorSlot::Series0;
  std::string_view label{};
  NormRect rect{};
  NormRect header_rect{};
  NormRect content_rect{};
  bool show_header = false;
};

struct TreemapTileLayout {
  size_t group_idx = 0u;
  size_t item_idx = 0u;
  ColorSlot color_slot = ColorSlot::Series0;
  std::string_view label{};
  std::string_view detail{};
  bool hatched = false;
  NormRect rect{};
  bool show_label = false;
  bool show_detail = false;
};

/// Reusable scratch storage so `compute_treemap_layout` allocates zero heap memory during `paint()`.
struct TreemapLayoutScratch {
  struct GroupEntry { size_t group_idx = 0u; double total = 0.0; };
  struct ItemEntry { size_t item_idx = 0u; double eff = 0.0; };

  std::vector<GroupEntry> group_entries;
  std::vector<ItemEntry> item_entries;
  std::vector<double> weights;
  std::vector<double> areas;
  std::vector<NormRect> group_rects;
  std::vector<NormRect> tile_rects;
  std::vector<TreemapGroupLayout> groups;
  std::vector<TreemapTileLayout> tiles;

  void reserve_for(const ChartSpecModelView& spec) {
    const size_t ng = spec.treemap_groups.size();
    size_t max_items = 0u, total_items = 0u;
    for (const auto& g : spec.treemap_groups) {
      max_items = std::max(max_items, g.items.size());
      total_items += g.items.size();
    }
    const size_t max_n = std::max(ng, max_items);
    group_entries.reserve(ng);
    item_entries.reserve(max_items);
    weights.reserve(max_n);
    areas.reserve(max_n);
    group_rects.reserve(ng);
    tile_rects.reserve(max_items);
    groups.reserve(ng);
    tiles.reserve(total_items);
  }
};

namespace detail {
inline double effective_treemap_weight(TreemapWeighting weighting, float raw) noexcept {
  if (!std::isfinite(raw) || raw <= 0.0f) return 0.0;
  if (weighting == TreemapWeighting::Raw) return static_cast<double>(raw);
  if (weighting == TreemapWeighting::Equal) return 1.0;
  return std::sqrt(static_cast<double>(raw));
}

inline double worst_aspect(const std::vector<double>& areas, size_t lo, size_t hi, double sum, double short_side) noexcept {
  if (lo >= hi || sum <= 0.0 || short_side <= 0.0) return std::numeric_limits<double>::infinity();
  const double s2 = sum * sum;
  const double w2 = short_side * short_side;
  double min_a = std::numeric_limits<double>::infinity();
  double max_a = 0.0;
  for (size_t i = lo; i < hi; ++i) {
    if (areas[i] > 0.0) { min_a = std::min(min_a, areas[i]); max_a = std::max(max_a, areas[i]); }
  }
  if (!std::isfinite(min_a) || min_a <= 0.0) return std::numeric_limits<double>::infinity();
  return std::max((w2 * max_a) / s2, s2 / (w2 * min_a));
}

inline void squarify_into(const std::vector<double>& weights, NormRect bounds, double w_px, double h_px,
                          std::vector<double>& areas, std::vector<NormRect>& out) {
  const size_t n = weights.size();
  out.assign(n, NormRect{});
  if (n == 0u || bounds.w <= 0.0 || bounds.h <= 0.0) return;
  double total_weight = 0.0;
  for (const double w : weights) total_weight += std::max(0.0, w);
  if (total_weight <= 0.0) return;

  double rx = bounds.x * w_px, ry = bounds.y * h_px;
  double rw = bounds.w * w_px, rh = bounds.h * h_px;
  const double total_area = rw * rh;
  areas.resize(n);
  for (size_t k = 0u; k < n; ++k) areas[k] = (std::max(0.0, weights[k]) / total_weight) * total_area;

  size_t i = 0u;
  while (i < n && rw > 1e-6 && rh > 1e-6) {
    const double short_side = std::min(rw, rh);
    size_t row_end = i + 1u;
    double row_sum = areas[i];
    double best_worst = worst_aspect(areas, i, row_end, row_sum, short_side);
    while (row_end < n) {
      const double cand_sum = row_sum + areas[row_end];
      const double cand_worst = worst_aspect(areas, i, row_end + 1u, cand_sum, short_side);
      if (cand_worst <= best_worst) { row_sum = cand_sum; best_worst = cand_worst; ++row_end; }
      else break;
    }
    if (rw >= rh) {
      const double col_w = std::min(row_sum / rh, rw);
      double cy = ry;
      for (size_t k = i; k < row_end; ++k) {
        const double ch = col_w > 1e-9 ? std::min(areas[k] / col_w, ry + rh - cy) : 0.0;
        out[k] = NormRect{rx / w_px, cy / h_px, col_w / w_px, ch / h_px};
        cy += ch;
      }
      rx += col_w;
      rw = std::max(0.0, rw - col_w);
    } else {
      const double row_h = std::min(row_sum / rw, rh);
      double cx = rx;
      for (size_t k = i; k < row_end; ++k) {
        const double cw = row_h > 1e-9 ? std::min(areas[k] / row_h, rx + rw - cx) : 0.0;
        out[k] = NormRect{cx / w_px, ry / h_px, cw / w_px, row_h / h_px};
        cx += cw;
      }
      ry += row_h;
      rh = std::max(0.0, rh - row_h);
    }
    i = row_end;
  }
}
}  // namespace detail

/// Computes 2-level nested squarified treemap rects into `scratch.groups` and `scratch.tiles`.
/// Zero heap allocations when `scratch.reserve_for(spec)` was called ahead of time.
inline void compute_treemap_layout(const ChartSpecModelView& spec, double ref_width, double ref_height,
                                   TreemapLayoutScratch& scratch) {
  scratch.groups.clear();
  scratch.tiles.clear();
  scratch.group_entries.clear();
  const double w_px = (std::isfinite(ref_width) && ref_width > 1.0) ? ref_width : 640.0;
  const double h_px = (std::isfinite(ref_height) && ref_height > 1.0) ? ref_height : 360.0;

  for (size_t gi = 0u; gi < spec.treemap_groups.size(); ++gi) {
    double total = 0.0;
    for (const auto& item : spec.treemap_groups[gi].items) {
      total += detail::effective_treemap_weight(spec.weighting, item.weight);
    }
    if (total > 0.0) scratch.group_entries.push_back({gi, total});
  }
  if (scratch.group_entries.empty()) return;

  std::sort(scratch.group_entries.begin(), scratch.group_entries.end(), [](const auto& a, const auto& b) {
    return a.total != b.total ? a.total > b.total : a.group_idx < b.group_idx;
  });

  scratch.weights.clear();
  for (const auto& ge : scratch.group_entries) scratch.weights.push_back(ge.total);
  detail::squarify_into(scratch.weights, NormRect{0.0, 0.0, 1.0, 1.0}, w_px, h_px, scratch.areas, scratch.group_rects);

  const double group_gap_x = std::min(3.0 / w_px, 0.02);
  const double group_gap_y = std::min(3.0 / h_px, 0.02);
  const double tile_gap_x = std::min(1.5 / w_px, 0.01);
  const double tile_gap_y = std::min(1.5 / h_px, 0.01);
  const double header_h_norm = std::min(22.0 / h_px, 0.18);

  for (size_t idx = 0u; idx < scratch.group_entries.size(); ++idx) {
    const size_t gi = scratch.group_entries[idx].group_idx;
    const auto& group = spec.treemap_groups[gi];
    const NormRect raw = scratch.group_rects[idx];
    const NormRect rect = scratch.group_entries.size() > 1u ? raw.inset(group_gap_x, group_gap_y) : raw;
    const bool show_header = !group.label.empty() && (rect.w * w_px) >= 54.0 && (rect.h * h_px) >= 44.0;
    NormRect header_rect{}, content_rect{};
    if (show_header) {
      const double hh = std::min(header_h_norm, rect.h * 0.35);
      header_rect = NormRect{rect.x, rect.y, rect.w, hh};
      content_rect = NormRect{rect.x, rect.y + hh, rect.w, std::max(0.0, rect.h - hh)}.inset(tile_gap_x, tile_gap_y);
    } else {
      content_rect = rect.inset(tile_gap_x, tile_gap_y);
    }

    scratch.item_entries.clear();
    for (size_t ii = 0u; ii < group.items.size(); ++ii) {
      const double eff = detail::effective_treemap_weight(spec.weighting, group.items[ii].weight);
      if (eff > 0.0) scratch.item_entries.push_back({ii, eff});
    }
    std::sort(scratch.item_entries.begin(), scratch.item_entries.end(), [](const auto& a, const auto& b) {
      return a.eff != b.eff ? a.eff > b.eff : a.item_idx < b.item_idx;
    });
    scratch.weights.clear();
    for (const auto& ie : scratch.item_entries) scratch.weights.push_back(ie.eff);
    detail::squarify_into(scratch.weights, content_rect, w_px, h_px, scratch.areas, scratch.tile_rects);

    for (size_t ti = 0u; ti < scratch.item_entries.size(); ++ti) {
      const size_t ii = scratch.item_entries[ti].item_idx;
      const auto& item = group.items[ii];
      const NormRect inset = scratch.tile_rects[ti].inset(tile_gap_x, tile_gap_y);
      const double px_w = inset.w * w_px, px_h = inset.h * h_px;
      const bool show_label = px_w >= 46.0 && px_h >= 22.0;
      const bool show_detail = show_label && !item.detail.empty() && px_w >= 68.0 && px_h >= 40.0;
      scratch.tiles.push_back(TreemapTileLayout{
          gi, ii, item.color_slot, item.label, item.detail, item.hatched, inset, show_label, show_detail});
    }
    scratch.groups.push_back(
        TreemapGroupLayout{gi, group.color_slot, group.label, rect, header_rect, content_rect, show_header});
  }
}

}  // namespace nv::charts
