// Single-sourced C++20 cached chart layout + templated `draw_chart` painter driver shared by
// GTK4 (Cairo), Qt 6 (QPainter), and Windows (Direct2D).
#pragma once

#include "chart_axis.hpp"
#include "chart_treemap.hpp"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <vector>

namespace nve::charts {

/// Per-chart cached geometry and reusable scratch buffers keyed by `(width, height, generation)` so
/// warm-frame repaints perform zero axis/bar/treemap recomputation and zero vector allocations.
struct ChartLayoutCache {
  float width = -1.0f;
  float height = -1.0f;
  uint64_t generation = 0u;
  bool valid = false;
  ChartFrame frame{};
  AxisLayout axis{};
  std::vector<BarRect> bars;
  std::vector<TreemapGroupBox> treemap_groups;
  std::vector<TreemapTileBox> treemap_tiles;
  TreemapScratch treemap_scratch;
  std::vector<Point2f> pts;
  std::vector<Point2f> poly;

  void invalidate() noexcept { valid = false; }

  void ensure(const ChartSpecModelView& spec, float w, float h, uint64_t gen) {
    if (valid && width == w && height == h && generation == gen) return;
    width = w;
    height = h;
    generation = gen;
    frame = compute_chart_frame(spec, w, h);
    bars.clear();
    treemap_groups.clear();
    treemap_tiles.clear();
    switch (spec.kind) {
      case ChartKind::Bar:
      case ChartKind::StackedBar:
        compute_value_axis_into(spec, 5u, axis);
        compute_bar_rects_into(spec, frame.plot, axis, bars);
        break;
      case ChartKind::Line:
      case ChartKind::Area:
      case ChartKind::Sparkline:
        compute_value_axis_into(spec, 5u, axis);
        break;
      case ChartKind::Treemap:
        compute_treemap_boxes(spec, frame.plot, treemap_scratch, treemap_groups, treemap_tiles);
        break;
      case ChartKind::Heatmap: break;
    }
    valid = true;
  }
};

namespace detail {

template <class Backend>
void paint_axis_titles(const ChartSpecModelView& spec, const ChartPalette& pal, const ChartFrame& frame, Backend& b) {
  if (!spec.x_title.empty()) {
    const float approx_w = static_cast<float>(spec.x_title.size()) * 6.0f;
    const float tx = frame.plot.x + std::max(0.0f, (frame.plot.w - approx_w) * 0.5f);
    b.draw_text(spec.x_title, tx, std::max(frame.plot.bottom() + 16.0f, frame.height - 14.0f), 10.0f, pal.text_muted);
  }
  if (!spec.y_title.empty()) {
    b.draw_text(spec.y_title, 4.0f, std::max(2.0f, frame.plot.y - 14.0f), 10.0f, pal.text_muted);
  }
}

template <class Backend>
void paint_cartesian_chrome(const ChartSpecModelView& spec, const ChartPalette& pal, const ChartFrame& frame,
                            const AxisLayout& axis, bool is_bar, Backend& b) {
  const PlotRect& plot = frame.plot;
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
      paint_axis_titles(spec, pal, frame, b);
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
      const float cx =
          is_bar ? (plot.x + (static_cast<float>(ci) + 0.5f) * (plot.w / static_cast<float>(std::max<size_t>(cats, 1u))))
                 : line_x_at(ci, cats, plot);
      b.draw_text(spec.x_labels[ci], std::max(plot.x, cx - 12.0f), plot.bottom() + 4.0f, 10.0f, pal.text_muted);
    }
    paint_axis_titles(spec, pal, frame, b);
  }
}

template <class Backend>
void paint_ref_lines(const ChartSpecModelView& spec, const ChartPalette& pal, const PlotRect& plot,
                     const AxisLayout& axis, Backend& b) {
  const bool is_log = axis.scale == AxisScale::Log10;
  for (const ChartReferenceLineView& r : spec.reference_lines) {
    if (r.axis != kAxisY || !std::isfinite(r.value) || (is_log && r.value <= 0.0f)) continue;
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

struct HeatmapGrid {
  static constexpr float kGap = 2.0f;
  size_t rows = 0u;
  size_t cols = 0u;
  float cell_w = 0.0f;
  float cell_h = 0.0f;
};

[[nodiscard]] inline HeatmapGrid compute_heatmap_grid(const ChartSpecModelView& spec, const PlotRect& plot) noexcept {
  size_t rows = spec.y_labels.size(), cols = spec.x_labels.size();
  for (const ChartHeatmapCellView& c : spec.heatmap_cells) {
    rows = std::max(rows, static_cast<size_t>(c.row) + 1u);
    cols = std::max(cols, static_cast<size_t>(c.col) + 1u);
  }
  if (rows == 0u || cols == 0u) return {};
  const float cw =
      std::max(2.0f, (plot.w - HeatmapGrid::kGap * static_cast<float>(cols - 1u)) / static_cast<float>(cols));
  const float ch =
      std::max(2.0f, (plot.h - HeatmapGrid::kGap * static_cast<float>(rows - 1u)) / static_cast<float>(rows));
  return {rows, cols, cw, ch};
}

}  // namespace detail

/// Hit-tests a treemap or heatmap chart at chart-local coordinates `(x, y)` inside `(width, height)`,
/// matching `packages/modules/charts/src/geometry.rs::hit_test_chart`.
[[nodiscard]] inline std::optional<ChartSelection> hit_test_chart(
    const ChartSpecModelView& spec, float width, float height, float x, float y,
    ChartLayoutCache* cache = nullptr, uint64_t spec_generation = 0u) {
  if (!std::isfinite(x) || !std::isfinite(y) || !std::isfinite(width) || !std::isfinite(height) ||
      width <= 0.0f || height <= 0.0f) {
    return std::nullopt;
  }
  switch (spec.kind) {
    case ChartKind::Treemap: {
      ChartLayoutCache local_cache;
      ChartLayoutCache& layout = cache != nullptr ? *cache : local_cache;
      layout.ensure(spec, width, height, spec_generation);
      for (const TreemapTileBox& t : layout.treemap_tiles) {
        if (t.id_valid && t.rect.w >= 1.0f && t.rect.h >= 1.0f &&
            x >= t.rect.x && x <= t.rect.right() && y >= t.rect.y && y <= t.rect.bottom()) {
          return ChartSelection{t.group_idx, t.item_idx};
        }
      }
      return std::nullopt;
    }
    case ChartKind::Heatmap: {
      PlotRect plot{};
      if (cache != nullptr) {
        cache->ensure(spec, width, height, spec_generation);
        plot = cache->frame.plot;
      } else {
        plot = compute_chart_frame(spec, width, height).plot;
      }
      const detail::HeatmapGrid grid = detail::compute_heatmap_grid(spec, plot);
      if (grid.rows == 0u || grid.cols == 0u) return std::nullopt;
      for (const ChartHeatmapCellView& cell : spec.heatmap_cells) {
        const float cx = plot.x + static_cast<float>(cell.col) * (grid.cell_w + detail::HeatmapGrid::kGap);
        const float cy = plot.y + static_cast<float>(cell.row) * (grid.cell_h + detail::HeatmapGrid::kGap);
        if (x >= cx && x <= cx + grid.cell_w && y >= cy && y <= cy + grid.cell_h &&
            cell.row <= UINT16_MAX && cell.col <= UINT16_MAX) {
          return ChartSelection{static_cast<uint16_t>(cell.row), static_cast<uint16_t>(cell.col)};
        }
      }
      return std::nullopt;
    }
    case ChartKind::Bar:
    case ChartKind::StackedBar:
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Sparkline:
      return std::nullopt;
  }
  return std::nullopt;
}

/// Paints any validated `ChartSpecModelView` onto `backend`, reusing `cache` when provided.
template <class Backend>
inline bool draw_chart(const ChartSpecModelView& spec, const ChartPalette& pal, float width, float height, Backend& b,
                       ChartLayoutCache* cache = nullptr, uint64_t spec_generation = 0u,
                       std::optional<ChartSelection> selected = std::nullopt) {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return false;
  ChartLayoutCache local_cache;
  ChartLayoutCache& layout = cache != nullptr ? *cache : local_cache;
  layout.ensure(spec, width, height, spec_generation);
  const ChartFrame& frame = layout.frame;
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
      detail::paint_cartesian_chrome(spec, pal, frame, layout.axis, true, b);
      for (const BarRect& bar : layout.bars) {
        if (bar.w <= 0.0f || bar.h <= 0.0f) continue;
        const float rx = std::min({bar.w, bar.h, 3.0f});
        b.fill_rrect(bar.x, bar.y, bar.w, bar.h, rx, pal.color(bar.color_slot));
      }
      detail::paint_ref_lines(spec, pal, plot, layout.axis, b);
      return true;
    }
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Sparkline: {
      if (spec.kind != ChartKind::Sparkline) detail::paint_cartesian_chrome(spec, pal, frame, layout.axis, false, b);
      const size_t cats = category_count(spec);
      const float lw = spec.kind == ChartKind::Sparkline ? 1.75f : 2.0f;
      const bool is_log = layout.axis.scale == AxisScale::Log10;
      for (const ChartSeriesView& s : spec.series) {
        layout.pts.clear();
        const size_t count = std::max(cats, s.points.size());
        for (size_t i = 0u; i < s.points.size(); ++i) {
          const float yv = s.points[i].y;
          if (!std::isfinite(yv) || (is_log && yv <= 0.0f)) continue;
          layout.pts.push_back({line_x_at(i, count, plot), plot.bottom() - layout.axis.map(yv) * plot.h});
        }
        if (layout.pts.empty()) continue;
        const uint32_t col = pal.color(s.color_slot);
        if ((spec.kind == ChartKind::Area || s.area_fill) && layout.pts.size() >= 2u) {
          layout.poly.clear();
          layout.poly.reserve(layout.pts.size() + 2u);
          layout.poly.push_back({layout.pts.front().x, plot.bottom()});
          layout.poly.insert(layout.poly.end(), layout.pts.begin(), layout.pts.end());
          layout.poly.push_back({layout.pts.back().x, plot.bottom()});
          b.fill_polygon(layout.poly, with_alpha_scale(col, 0.16f));
        }
        if (layout.pts.size() >= 2u) b.draw_polyline(layout.pts, col, lw, s.dashed);
        else b.fill_circle(layout.pts.front().x, layout.pts.front().y, 3.0f, col);
      }
      if (spec.kind != ChartKind::Sparkline) detail::paint_ref_lines(spec, pal, plot, layout.axis, b);
      return true;
    }
    case ChartKind::Treemap: {
      for (const TreemapGroupBox& g : layout.treemap_groups) {
        b.fill_rrect(g.rect.x, g.rect.y, g.rect.w, g.rect.h, 6.0f, pal.surface);
        b.stroke_rrect(g.rect.x, g.rect.y, g.rect.w, g.rect.h, 6.0f, pal.grid, 1.0f);
        if (g.show_header) b.draw_text(g.label, g.rect.x + 8.0f, g.rect.y + 4.0f, 10.0f, pal.text);
      }
      for (const TreemapTileBox& t : layout.treemap_tiles) {
        const bool is_selected = t.id_valid && selected.has_value() &&
                                 selected->group_idx == t.group_idx && selected->item_idx == t.item_idx;
        const uint32_t col = pal.color(t.color_slot);
        b.fill_rrect(t.rect.x, t.rect.y, t.rect.w, t.rect.h, 4.0f,
                     with_alpha_scale(col, is_selected ? 0.38f : 0.22f));
        b.stroke_rrect(t.rect.x, t.rect.y, t.rect.w, t.rect.h, 4.0f,
                       is_selected ? pal.focus : with_alpha_scale(col, 0.75f),
                       is_selected ? 2.25f : 1.0f);
        if (t.show_label) b.draw_text(t.label, t.rect.x + 6.0f, t.rect.y + 4.0f, 11.0f, pal.text);
      }
      return true;
    }
    case ChartKind::Heatmap: {
      const detail::HeatmapGrid grid = detail::compute_heatmap_grid(spec, plot);
      if (grid.rows == 0u || grid.cols == 0u) return true;
      constexpr float kGap = detail::HeatmapGrid::kGap;
      const float cw = grid.cell_w;
      const float ch = grid.cell_h;
      for (size_t ri = 0u; ri < spec.y_labels.size(); ++ri) {
        if (!spec.y_labels[ri].empty()) {
          b.draw_text(spec.y_labels[ri], 4.0f, plot.y + static_cast<float>(ri) * (ch + kGap) + (ch - 10.0f) * 0.5f,
                      10.0f, pal.text_muted);
        }
      }
      for (size_t ci = 0u; ci < spec.x_labels.size(); ++ci) {
        if (!spec.x_labels[ci].empty()) {
          b.draw_text(spec.x_labels[ci], plot.x + static_cast<float>(ci) * (cw + kGap) + 2.0f, plot.bottom() + 4.0f,
                      10.0f, pal.text_muted);
        }
      }
      detail::paint_axis_titles(spec, pal, frame, b);
      for (const ChartHeatmapCellView& cell : spec.heatmap_cells) {
        const float cx = plot.x + static_cast<float>(cell.col) * (cw + kGap);
        const float cy = plot.y + static_cast<float>(cell.row) * (ch + kGap);
        const bool is_selected = cell.row <= UINT16_MAX && cell.col <= UINT16_MAX && selected.has_value() &&
                                 selected->group_idx == static_cast<uint16_t>(cell.row) &&
                                 selected->item_idx == static_cast<uint16_t>(cell.col);
        const uint32_t col = pal.color(cell.color_slot);
        b.fill_rrect(cx, cy, cw, ch, 4.0f, with_alpha_scale(col, is_selected ? 0.42f : 0.28f));
        b.stroke_rrect(cx, cy, cw, ch, 4.0f, is_selected ? pal.focus : with_alpha_scale(col, 0.80f),
                       is_selected ? 2.25f : 1.0f);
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
