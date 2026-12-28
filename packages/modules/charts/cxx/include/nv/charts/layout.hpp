// Single-sourced C++20 cached chart layout + templated `draw_chart` painter driver shared by
// GTK4 (Cairo), Qt 6 (QPainter), and Windows (Direct2D).
#pragma once

#include "axis.hpp"
#include "treemap.hpp"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <vector>

namespace nv::charts {

/// Per-chart cached geometry and reusable scratch buffers keyed by `(width, height, generation)` so
/// warm-frame repaints perform zero axis/bar/treemap recomputation and zero vector allocations.
struct ChartLayoutCache {
  float width = -1.0f;
  float height = -1.0f;
  uint64_t generation = 0u;
  bool valid = false;
  ChartFrame frame{};
  AxisLayout axis{};
  AxisLayout axis2{};
  bool has_secondary = false;
  std::vector<BarRect> bars;
  std::vector<TreemapGroupBox> treemap_groups;
  std::vector<TreemapTileBox> treemap_tiles;
  TreemapScratch treemap_scratch;
  std::vector<Point2f> pts;
  std::vector<Point2f> poly;
  std::vector<float> cubic_h;
  std::vector<float> cubic_d;
  std::vector<float> cubic_m;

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
        has_secondary = spec.has_secondary_y_axis();
        compute_value_axis_into(spec, 5u, axis);
        if (has_secondary) compute_value_axis_for_into(spec, true, 5u, axis2);
        compute_bar_rects_into(spec, frame.plot, axis, bars);
        break;
      case ChartKind::Line:
      case ChartKind::Area:
      case ChartKind::Sparkline:
        has_secondary = spec.has_secondary_y_axis();
        compute_value_axis_into(spec, 5u, axis);
        if (has_secondary) compute_value_axis_for_into(spec, true, 5u, axis2);
        break;
      case ChartKind::Treemap:
        compute_treemap_boxes(spec, frame.plot, treemap_scratch, treemap_groups, treemap_tiles);
        break;
      case ChartKind::Heatmap:
      case ChartKind::Pie:
      case ChartKind::Donut: break;
      case ChartKind::Composed:
        has_secondary = spec.has_secondary_y_axis();
        compute_value_axis_for_into(spec, false, 5u, axis);
        if (has_secondary) compute_value_axis_for_into(spec, true, 5u, axis2);
        compute_bar_rects_into(spec, frame.plot, axis, bars, has_secondary ? &axis2 : nullptr);
        break;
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
                     const AxisLayout& axis, Backend& b, const AxisLayout* axis2 = nullptr) {
  for (const ChartReferenceLineView& r : spec.reference_lines) {
    if ((r.axis != kAxisY && r.axis != kAxisY2) || !std::isfinite(r.value)) continue;
    const AxisLayout& ax = (r.axis == kAxisY2 && axis2 != nullptr) ? *axis2 : axis;
    if (ax.scale == AxisScale::Log10 && r.value <= 0.0f) continue;
    const uint32_t col = pal.color(r.color_slot);
    if (spec.horizontal && (spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar)) {
      const float x = plot.x + ax.map(r.value) * plot.w;
      b.draw_line(x, plot.y, x, plot.bottom(), col, 1.5f, r.dashed);
    } else {
      const float y = plot.bottom() - ax.map(r.value) * plot.h;
      b.draw_line(plot.x, y, plot.right(), y, col, 1.5f, r.dashed);
    }
  }
}

template <class Backend>
void paint_y2_ticks(const ChartSpecModelView& spec, const ChartPalette& pal, const PlotRect& plot,
                    const AxisLayout& axis2, Backend& b) {
  if (!spec.show_axes) return;
  for (const AxisTick& t : axis2.ticks) {
    const float y = plot.bottom() - t.position * plot.h;
    b.draw_text(t.label, plot.right() + 6.0f, y - 6.0f, 10.0f, pal.text_muted);
  }
  if (!spec.y2_title.empty()) b.draw_text(spec.y2_title, plot.right() + 6.0f, std::max(2.0f, plot.y - 14.0f), 10.0f, pal.text_muted);
}

inline void smooth_polyline_into(std::span<const Point2f> in, std::vector<Point2f>& out,
                                 std::vector<float>& h, std::vector<float>& d, std::vector<float>& m) {
  out.clear();
  const size_t n = in.size();
  if (n < 3u) { out.assign(in.begin(), in.end()); return; }
  const size_t segs = n - 1u;
  compute_monotone_tangents(
      n, [&](size_t i) { return in[i].x; }, [&](size_t i) { return in[i].y; }, h, d, m);
  out.reserve(segs * 4u + 1u);
  for (size_t i = 0u; i < segs; ++i) {
    const Point2f p1 = in[i], p2 = in[i + 1u];
    const float dx = h[i];
    const Point2f c1{p1.x + dx / 3.0f, p1.y + m[i] * dx / 3.0f};
    const Point2f c2{p2.x - dx / 3.0f, p2.y - m[i + 1u] * dx / 3.0f};
    for (int s = 0; s < 4; ++s) {
      const float t = static_cast<float>(s) * 0.25f, u = 1.0f - t;
      out.push_back({u*u*u*p1.x + 3*u*u*t*c1.x + 3*u*t*t*c2.x + t*t*t*p2.x,
                     u*u*u*p1.y + 3*u*u*t*c1.y + 3*u*t*t*c2.y + t*t*t*p2.y});
    }
  }
  out.push_back(in.back());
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
      width <= 1.0f || height <= 1.0f) {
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
    case ChartKind::Pie:
    case ChartKind::Donut: {
      const PlotRect plot = compute_chart_frame(spec, width, height).plot;
      if (spec.series.empty()) return std::nullopt;
      const float cx = plot.x + plot.w * 0.5f, cy = plot.y + plot.h * 0.5f;
      const float r_out = std::max(1.0f, std::min(plot.w, plot.h) * 0.5f - 4.0f);
      const float ratio = spec.has_pie_config ? spec.inner_radius_ratio : (spec.kind == ChartKind::Donut ? 0.58f : 0.0f);
      const float r_in = r_out * std::clamp(ratio, 0.0f, 0.95f);
      const float dist = std::hypot(x - cx, y - cy);
      if (dist < r_in || dist > r_out) return std::nullopt;
      double total = 0.0;
      size_t active = 0u;
      for (const auto& p : spec.series[0].points) if (std::isfinite(p.y) && p.y > 0.0f) { total += p.y; ++active; }
      if (total <= 0.0) return std::nullopt;
      const double pad_rad = active > 1u
                                 ? std::min(static_cast<double>(std::clamp(spec.padding_angle, 0.0f, 45.0f)) * 0.01745329252,
                                            (6.28318530718 / static_cast<double>(active)) * 0.45)
                                 : 0.0;
      double ang = std::fmod(std::atan2(static_cast<double>(y - cy), static_cast<double>(x - cx)) + 1.57079632679 + 6.28318530718, 6.28318530718);
      double acc = 0.0;
      for (size_t i = 0u; i < spec.series[0].points.size(); ++i) {
        const float v = spec.series[0].points[i].y;
        if (!std::isfinite(v) || v <= 0.0f) continue;
        const double sweep = (static_cast<double>(v) / total) * 6.28318530718;
        const double half_pad = std::min(pad_rad * 0.5, sweep * 0.35);
        if (ang >= acc + half_pad && ang <= acc + sweep - half_pad && i <= UINT16_MAX) {
          return ChartSelection{0u, static_cast<uint16_t>(i)};
        }
        acc += sweep;
      }
      return std::nullopt;
    }
    case ChartKind::Bar:
    case ChartKind::StackedBar:
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Sparkline:
    case ChartKind::Composed: {
      ChartLayoutCache local_cache;
      ChartLayoutCache& layout = cache != nullptr ? *cache : local_cache;
      layout.ensure(spec, width, height, spec_generation);
      const PlotRect& plot = layout.frame.plot;
      const size_t cats = category_count(spec);
      if (cats == 0u || spec.series.empty()) return std::nullopt;
      const bool composed = spec.kind == ChartKind::Composed;
      const bool has_bars = composed && std::any_of(spec.series.begin(), spec.series.end(),
                                                    [](const ChartSeriesView& s) { return s.is_bar_in_composed(); });
      const auto find_line = [&](std::optional<float> max_dist) -> std::optional<ChartSelection> {
        constexpr float kMargin = 6.0f;
        if (x < plot.x - kMargin || x > plot.right() + kMargin || y < plot.y - kMargin || y > plot.bottom() + kMargin) return std::nullopt;
        float best_dx = std::numeric_limits<float>::infinity(), best_d2 = std::numeric_limits<float>::infinity();
        std::optional<ChartSelection> best;
        for (size_t si = 0u; si < spec.series.size(); ++si) {
          const ChartSeriesView& s = spec.series[si];
          if (composed && s.is_bar_in_composed()) continue;
          const AxisLayout& ax = (composed && s.secondary_axis && layout.has_secondary) ? layout.axis2 : layout.axis;
          const bool is_log = ax.scale == AxisScale::Log10;
          const size_t cnt = std::max(cats, s.points.size());
          for (size_t pi = 0u; pi < s.points.size(); ++pi) {
            const float yv = s.points[pi].y;
            if (!std::isfinite(yv) || (is_log && yv <= 0.0f)) continue;
            const float px = has_bars ? (plot.x + (static_cast<float>(pi) + 0.5f) * (plot.w / static_cast<float>(cats))) : line_x_at(pi, cnt, plot);
            const float py = plot.bottom() - ax.map(yv) * plot.h;
            const float dx = std::abs(x - px), dy = std::abs(y - py), d2 = dx * dx + dy * dy;
            if (max_dist && d2 > (*max_dist) * (*max_dist)) continue;
            const bool better = max_dist ? (d2 < best_d2) : (dx + 1e-3f < best_dx || (std::abs(dx - best_dx) <= 1e-3f && d2 < best_d2));
            if (better && si <= UINT16_MAX && pi <= UINT16_MAX) {
              best_dx = dx; best_d2 = d2; best = ChartSelection{static_cast<uint16_t>(si), static_cast<uint16_t>(pi)};
            }
          }
        }
        return best;
      };
      const auto find_bar = [&]() -> std::optional<ChartSelection> {
        for (size_t bi = layout.bars.size(); bi > 0u; --bi) {
          const BarRect& bar = layout.bars[bi - 1u];
          if (bar.w > 0.0f && bar.h > 0.0f && x >= bar.x && x <= bar.x + bar.w && y >= bar.y && y <= bar.y + bar.h) {
            return ChartSelection{bar.series_idx, bar.point_idx};
          }
        }
        if (layout.bars.empty() || x < plot.x || x > plot.right() || y < plot.y || y > plot.bottom()) return std::nullopt;
        const bool horiz = spec.horizontal && (spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar);
        const size_t cat = std::min(cats - 1u, static_cast<size_t>(std::max(0.0f, std::floor((horiz ? (y - plot.y) / plot.h : (x - plot.x) / plot.w) * static_cast<float>(cats)))));
        float best_d2 = std::numeric_limits<float>::infinity();
        std::optional<ChartSelection> best;
        for (const BarRect& b : layout.bars) {
          if (b.point_idx != cat || b.w <= 0.0f || b.h <= 0.0f) continue;
          const float cx = b.x + b.w * 0.5f, cy = b.y + b.h * 0.5f, d2 = (x - cx) * (x - cx) + (y - cy) * (y - cy);
          if (d2 < best_d2) { best_d2 = d2; best = ChartSelection{b.series_idx, b.point_idx}; }
        }
        return best;
      };
      if (composed) {
        if (auto h = find_line(14.0f)) return h;
        if (auto h = find_bar()) return h;
        return find_line(std::nullopt);
      }
      if (spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar) return find_bar();
      return find_line(std::nullopt);
    }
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
    if ((spec.kind == ChartKind::Pie || spec.kind == ChartKind::Donut) && !spec.series.empty()) {
      const auto& pts = spec.series[0].points;
      for (size_t i = 0u; i < pts.size(); ++i) {
        const std::string_view lbl = !pts[i].label.empty()
                                         ? pts[i].label
                                         : (i < spec.x_labels.size() ? spec.x_labels[i] : std::string_view{});
        if (lbl.empty()) continue;
        const ColorSlot slot = pts[i].color_slot.value_or(static_cast<ColorSlot>(i % 6u));
        b.fill_rrect(cx, *frame.legend_y - 4.0f, 8.0f, 8.0f, 2.0f, pal.color(slot));
        cx += 12.0f;
        b.draw_text(lbl, cx, *frame.legend_y - 6.0f, 11.0f, pal.text_muted);
        cx += static_cast<float>(lbl.size()) * 6.5f + 14.0f;
      }
    } else {
      for (const ChartSeriesView& s : spec.series) {
        if (s.name.empty()) continue;
        b.fill_rrect(cx, *frame.legend_y - 4.0f, 8.0f, 8.0f, 2.0f, pal.color(s.color_slot));
        cx += 12.0f;
        b.draw_text(s.name, cx, *frame.legend_y - 6.0f, 11.0f, pal.text_muted);
        cx += static_cast<float>(s.name.size()) * 6.5f + 14.0f;
      }
    }
  }

  switch (spec.kind) {
    case ChartKind::Bar:
    case ChartKind::StackedBar:
    case ChartKind::Composed: {
      const bool has_bars =
          spec.kind != ChartKind::Composed ||
          std::any_of(spec.series.begin(), spec.series.end(),
                      [](const ChartSeriesView& s) { return s.is_bar_in_composed(); });
      detail::paint_cartesian_chrome(spec, pal, frame, layout.axis, has_bars, b);
      for (const BarRect& bar : layout.bars) {
        if (bar.w <= 0.0f || bar.h <= 0.0f) continue;
        const float rx = std::min({bar.w, bar.h, 3.0f});
        b.fill_rrect(bar.x, bar.y, bar.w, bar.h, rx, pal.color(bar.color_slot));
        if (selected && selected->group_idx == bar.series_idx && selected->item_idx == bar.point_idx) {
          b.stroke_rrect(bar.x, bar.y, bar.w, bar.h, rx, pal.focus, 2.25f);
        }
      }
      if (spec.kind == ChartKind::Composed) {
        if (layout.has_secondary) detail::paint_y2_ticks(spec, pal, plot, layout.axis2, b);
        const size_t cats = category_count(spec);
        for (size_t si = 0u; si < spec.series.size(); ++si) {
          const ChartSeriesView& s = spec.series[si];
          if (s.is_bar_in_composed()) continue;
          const AxisLayout& ax = (s.secondary_axis && layout.has_secondary) ? layout.axis2 : layout.axis;
          const bool is_log = ax.scale == AxisScale::Log10;
          const size_t cnt = std::max(cats, s.points.size());
          layout.pts.clear();
          std::optional<Point2f> sel_pt;
          for (size_t i = 0u; i < s.points.size(); ++i) {
            const float yv = s.points[i].y;
            if (!std::isfinite(yv) || (is_log && yv <= 0.0f)) continue;
            const float px = has_bars
                                 ? (plot.x + (static_cast<float>(i) + 0.5f) * (plot.w / static_cast<float>(std::max<size_t>(cats, 1u))))
                                 : line_x_at(i, cnt, plot);
            const Point2f pt{px, plot.bottom() - ax.map(yv) * plot.h};
            layout.pts.push_back(pt);
            if (selected && selected->group_idx == si && selected->item_idx == i) sel_pt = pt;
          }
          if (layout.pts.empty()) continue;
          if (s.smooth && layout.pts.size() >= 3u) {
            detail::smooth_polyline_into(layout.pts, layout.poly, layout.cubic_h, layout.cubic_d, layout.cubic_m);
            layout.pts.swap(layout.poly);
          }
          const uint32_t col = pal.color(s.color_slot);
          if ((s.series_kind == 4u || s.area_fill) && layout.pts.size() >= 2u) {
            layout.poly.clear();
            layout.poly.push_back({layout.pts.front().x, plot.bottom()});
            layout.poly.insert(layout.poly.end(), layout.pts.begin(), layout.pts.end());
            layout.poly.push_back({layout.pts.back().x, plot.bottom()});
            b.fill_polygon(layout.poly, with_alpha_scale(col, 0.16f));
          }
          if (layout.pts.size() >= 2u) b.draw_polyline(layout.pts, col, 2.0f, s.dashed);
          else b.fill_circle(layout.pts.front().x, layout.pts.front().y, 3.0f, col);
          if (sel_pt) {
            b.fill_circle(sel_pt->x, sel_pt->y, 5.0f, pal.focus);
            b.fill_circle(sel_pt->x, sel_pt->y, 2.5f, pal.surface);
          }
        }
      }
      detail::paint_ref_lines(spec, pal, plot, layout.axis, b, layout.has_secondary ? &layout.axis2 : nullptr);
      return true;
    }
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Sparkline: {
      if (spec.kind != ChartKind::Sparkline) detail::paint_cartesian_chrome(spec, pal, frame, layout.axis, false, b);
      const size_t cats = category_count(spec);
      const float lw = spec.kind == ChartKind::Sparkline ? 1.75f : 2.0f;
      const bool is_log = layout.axis.scale == AxisScale::Log10;
      for (size_t si = 0u; si < spec.series.size(); ++si) {
        const ChartSeriesView& s = spec.series[si];
        layout.pts.clear();
        std::optional<Point2f> sel_pt;
        const size_t count = std::max(cats, s.points.size());
        for (size_t i = 0u; i < s.points.size(); ++i) {
          const float yv = s.points[i].y;
          if (!std::isfinite(yv) || (is_log && yv <= 0.0f)) continue;
          const Point2f pt{line_x_at(i, count, plot), plot.bottom() - layout.axis.map(yv) * plot.h};
          layout.pts.push_back(pt);
          if (selected && selected->group_idx == si && selected->item_idx == i) sel_pt = pt;
        }
        if (layout.pts.empty()) continue;
        if (s.smooth && layout.pts.size() >= 3u) {
          detail::smooth_polyline_into(layout.pts, layout.poly, layout.cubic_h, layout.cubic_d, layout.cubic_m);
          layout.pts.swap(layout.poly);
        }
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
        if (sel_pt) {
          b.fill_circle(sel_pt->x, sel_pt->y, 5.0f, pal.focus);
          b.fill_circle(sel_pt->x, sel_pt->y, 2.5f, pal.surface);
        }
      }
      if (spec.kind != ChartKind::Sparkline) {
        detail::paint_ref_lines(spec, pal, plot, layout.axis, b, layout.has_secondary ? &layout.axis2 : nullptr);
      }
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
    case ChartKind::Pie:
    case ChartKind::Donut: {
      if (spec.series.empty()) return true;
      const float cx = plot.x + plot.w * 0.5f, cy = plot.y + plot.h * 0.5f;
      const float r_out = std::max(1.0f, std::min(plot.w, plot.h) * 0.5f - 4.0f);
      const float ratio = spec.has_pie_config ? spec.inner_radius_ratio : (spec.kind == ChartKind::Donut ? 0.58f : 0.0f);
      const float r_in = r_out * std::clamp(ratio, 0.0f, 0.95f);
      double total = 0.0;
      size_t active = 0u;
      for (const auto& p : spec.series[0].points) if (std::isfinite(p.y) && p.y > 0.0f) { total += p.y; ++active; }
      if (total <= 0.0) return true;
      const double pad_rad = active > 1u
                                 ? std::min(static_cast<double>(std::clamp(spec.padding_angle, 0.0f, 45.0f)) * 0.01745329252,
                                            (6.28318530718 / static_cast<double>(active)) * 0.45)
                                 : 0.0;
      double cur = -1.57079632679;
      for (size_t i = 0u; i < spec.series[0].points.size(); ++i) {
        const float v = spec.series[0].points[i].y;
        if (!std::isfinite(v) || v <= 0.0f) continue;
        const double sweep = (static_cast<double>(v) / total) * 6.28318530718;
        const double half_pad = std::min(pad_rad * 0.5, sweep * 0.35);
        const double a0 = cur + half_pad, a1 = cur + sweep - half_pad;
        const bool is_sel = selected && selected->group_idx == 0u && selected->item_idx == i;
        const ColorSlot slot = spec.series[0].points[i].color_slot.value_or(static_cast<ColorSlot>(i % 6u));
        const bool full_ring = active == 1u && r_in > 0.5f && (a1 - a0) >= 6.28;
        const auto fill_arc_wedge = [&](double s0, double s1) {
          const int steps = std::max(6, static_cast<int>((s1 - s0) * 14.0));
          layout.poly.clear();
          for (int k = 0; k <= steps; ++k) {
            const double a = s0 + (s1 - s0) * (static_cast<double>(k) / steps);
            layout.poly.push_back({cx + r_out * static_cast<float>(std::cos(a)), cy + r_out * static_cast<float>(std::sin(a))});
          }
          if (r_in > 0.5f) {
            for (int k = steps; k >= 0; --k) {
              const double a = s0 + (s1 - s0) * (static_cast<double>(k) / steps);
              layout.poly.push_back({cx + r_in * static_cast<float>(std::cos(a)), cy + r_in * static_cast<float>(std::sin(a))});
            }
          } else {
            layout.poly.push_back({cx, cy});
          }
          b.fill_polygon(layout.poly, pal.color(slot));
        };
        if (full_ring) {
          const double mid = 0.5 * (a0 + a1);
          fill_arc_wedge(a0, mid);
          fill_arc_wedge(mid, a1);
          if (is_sel) {
            for (float rad : {r_out, r_in}) {
              layout.poly.clear();
              for (int k = 0; k <= 48; ++k) {
                const double a = (6.28318530718 * static_cast<double>(k)) / 48.0;
                layout.poly.push_back({cx + rad * static_cast<float>(std::cos(a)), cy + rad * static_cast<float>(std::sin(a))});
              }
              b.draw_polyline(layout.poly, pal.focus, 2.25f, false);
            }
          }
        } else {
          fill_arc_wedge(a0, a1);
          if (is_sel) {
            layout.poly.push_back(layout.poly.front());
            b.draw_polyline(layout.poly, pal.focus, 2.25f, false);
          }
        }
        cur += sweep;
      }
      if (!spec.center_metric.empty()) b.draw_text(spec.center_metric, cx - 18.0f, cy - 10.0f, 12.0f, pal.text);
      if (!spec.center_label.empty()) b.draw_text(spec.center_label, cx - 18.0f, cy + 5.0f, 10.0f, pal.text_muted);
      return true;
    }
  }
  return false;
}

}  // namespace nv::charts
