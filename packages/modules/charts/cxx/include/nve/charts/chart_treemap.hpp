// Reusable zero-steady-state-allocation squarified treemap layout for `nve.chart` C++ painters.
#pragma once

#include "chart_axis.hpp"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <span>
#include <string_view>
#include <utility>
#include <vector>

namespace nve::charts {

struct TreemapGroupBox {
  PlotRect rect{};
  std::string_view label{};
  bool show_header = false;
};

struct TreemapTileBox {
  PlotRect rect{};
  std::string_view label{};
  ColorSlot color_slot = ColorSlot::Series0;
  bool show_label = false;
  uint16_t group_idx = 0u;
  uint16_t item_idx = 0u;
  bool id_valid = true;
};

struct TreemapScratch {
  std::vector<std::pair<size_t, float>> groups;
  std::vector<std::pair<size_t, float>> tiles;
  std::vector<float> weights;
  std::vector<double> areas;
  std::vector<PlotRect> group_rects;
  std::vector<PlotRect> tile_rects;

  void clear() noexcept {
    groups.clear();
    tiles.clear();
    weights.clear();
    areas.clear();
    group_rects.clear();
    tile_rects.clear();
  }
};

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

inline void squarify_into(std::span<const float> weights, PlotRect bounds, std::vector<double>& areas,
                          std::vector<PlotRect>& out) {
  const size_t n = weights.size();
  out.assign(n, PlotRect{});
  if (n == 0u || bounds.w <= 0.0f || bounds.h <= 0.0f) return;
  double total_w = 0.0;
  for (const float w : weights) total_w += static_cast<double>(std::max(0.0f, w));
  if (total_w <= 0.0) return;
  double rx = bounds.x, ry = bounds.y, rw = bounds.w, rh = bounds.h;
  const double total_area = rw * rh;
  areas.resize(n);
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
}

}  // namespace detail

inline void compute_treemap_boxes(const ChartSpecModelView& spec, const PlotRect& plot, TreemapScratch& scratch,
                                  std::vector<TreemapGroupBox>& out_groups, std::vector<TreemapTileBox>& out_tiles) {
  out_groups.clear();
  out_tiles.clear();
  scratch.groups.clear();
  for (size_t gi = 0u; gi < spec.treemap_groups.size(); ++gi) {
    float sum = 0.0f;
    for (const ChartTreemapTileView& it : spec.treemap_groups[gi].items) {
      sum += detail::effective_weight(spec.weighting, it.weight);
    }
    if (sum > 0.0f) scratch.groups.push_back({gi, sum});
  }
  if (scratch.groups.empty()) return;
  std::stable_sort(scratch.groups.begin(), scratch.groups.end(),
                   [](const auto& a, const auto& c) { return a.second > c.second; });
  scratch.weights.clear();
  for (const auto& g : scratch.groups) scratch.weights.push_back(g.second);
  detail::squarify_into(scratch.weights, plot, scratch.areas, scratch.group_rects);

  for (size_t idx = 0u; idx < scratch.groups.size(); ++idx) {
    const size_t gi = scratch.groups[idx].first;
    const ChartTreemapGroupView& gm = spec.treemap_groups[gi];
    PlotRect gr = scratch.group_rects[idx];
    if (scratch.groups.size() > 1u) {
      const float dx = std::min(3.0f, gr.w * 0.25f), dy = std::min(3.0f, gr.h * 0.25f);
      gr = {gr.x + dx, gr.y + dy, std::max(0.0f, gr.w - 2.0f * dx), std::max(0.0f, gr.h - 2.0f * dy)};
    }
    if (gr.w < 1.0f || gr.h < 1.0f) continue;
    const bool show_header = !gm.label.empty() && gr.w >= 54.0f && gr.h >= 44.0f;
    out_groups.push_back(TreemapGroupBox{gr, gm.label, show_header});
    PlotRect body = gr;
    if (show_header) {
      const float hh = std::min(22.0f, gr.h * 0.35f);
      body = {gr.x, gr.y + hh, gr.w, std::max(0.0f, gr.h - hh)};
    }
    scratch.tiles.clear();
    for (size_t ii = 0u; ii < gm.items.size(); ++ii) {
      const float ew = detail::effective_weight(spec.weighting, gm.items[ii].weight);
      if (ew > 0.0f) scratch.tiles.push_back({ii, ew});
    }
    std::stable_sort(scratch.tiles.begin(), scratch.tiles.end(),
                     [](const auto& a, const auto& c) { return a.second > c.second; });
    scratch.weights.clear();
    for (const auto& t : scratch.tiles) scratch.weights.push_back(t.second);
    detail::squarify_into(scratch.weights, body, scratch.areas, scratch.tile_rects);
    for (size_t ti = 0u; ti < scratch.tiles.size(); ++ti) {
      const size_t ii = scratch.tiles[ti].first;
      const ChartTreemapTileView& item = gm.items[ii];
      PlotRect tr = scratch.tile_rects[ti];
      const float dx = std::min(1.5f, tr.w * 0.25f), dy = std::min(1.5f, tr.h * 0.25f);
      tr = {tr.x + dx, tr.y + dy, std::max(0.0f, tr.w - 2.0f * dx), std::max(0.0f, tr.h - 2.0f * dy)};
      if (tr.w < 1.0f || tr.h < 1.0f) continue;
      const bool show_label = !item.label.empty() && tr.w >= 34.0f && tr.h >= 20.0f;
      const bool id_valid = gi <= UINT16_MAX && ii <= UINT16_MAX;
      out_tiles.push_back(TreemapTileBox{
          tr,
          item.label,
          item.color_slot,
          show_label,
          id_valid ? static_cast<uint16_t>(gi) : uint16_t{0u},
          id_valid ? static_cast<uint16_t>(ii) : uint16_t{0u},
          id_valid,
      });
    }
  }
}

}  // namespace nve::charts
