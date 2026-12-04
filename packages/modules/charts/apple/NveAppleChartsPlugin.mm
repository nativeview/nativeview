#import "NveAppleChartsPlugin.h"

#import <CoreText/CoreText.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <limits>
#include <unordered_map>
#include <vector>

namespace nve::charts::apple {

namespace {

inline void set_chart_rgba(CGContextRef ctx, uint32_t rgba, bool stroke, CGFloat alpha_scale = 1.0) noexcept {
  const CGFloat a = std::clamp((static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0) * alpha_scale, 0.0, 1.0);
  const CGFloat r = static_cast<CGFloat>(rgba & 0xFFu) / 255.0;
  const CGFloat g = static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0;
  if (stroke) CGContextSetRGBStrokeColor(ctx, r, g, b, a);
  else CGContextSetRGBFillColor(ctx, r, g, b, a);
}

void fill_rounded_rect(CGContextRef ctx, CGRect r, CGFloat radius, uint32_t rgba, CGFloat alpha_scale = 1.0) noexcept {
  if (r.size.width <= 0.0 || r.size.height <= 0.0) return;
  const CGFloat cr = std::fmin(radius, std::fmin(r.size.width * 0.5, r.size.height * 0.5));
  set_chart_rgba(ctx, rgba, false, alpha_scale);
  if (cr > 0.0) {
    CGPathRef p = CGPathCreateWithRoundedRect(r, cr, cr, nullptr);
    if (p != nullptr) {
      CGContextAddPath(ctx, p);
      CGContextFillPath(ctx);
      CGPathRelease(p);
    }
  } else {
    CGContextFillRect(ctx, r);
  }
}

void stroke_rounded_rect(CGContextRef ctx, CGRect r, CGFloat radius, CGFloat line_w, uint32_t rgba,
                         CGFloat alpha_scale = 1.0) noexcept {
  if (r.size.width <= 0.0 || r.size.height <= 0.0) return;
  const CGFloat cr = std::fmin(radius, std::fmin(r.size.width * 0.5, r.size.height * 0.5));
  set_chart_rgba(ctx, rgba, true, alpha_scale);
  CGContextSetLineWidth(ctx, line_w);
  if (cr > 0.0) {
    CGPathRef p = CGPathCreateWithRoundedRect(r, cr, cr, nullptr);
    if (p != nullptr) {
      CGContextAddPath(ctx, p);
      CGContextStrokePath(ctx);
      CGPathRelease(p);
    }
  } else {
    CGContextStrokeRect(ctx, r);
  }
}

size_t category_count(const ChartSpecModelView &spec) noexcept {
  size_t n = spec.x_labels.size();
  for (const auto &s : spec.series) n = std::max(n, s.points.size());
  return n;
}

struct Domain { double lo, hi; };

Domain compute_domain(const ChartSpecModelView &spec) noexcept {
  const bool is_log = spec.y_scale == AxisScale::Log10;
  double lo = std::numeric_limits<double>::infinity();
  double hi = -std::numeric_limits<double>::infinity();
  if (spec.kind == ChartKind::StackedBar) {
    const size_t cats = category_count(spec);
    for (size_t ci = 0u; ci < cats; ++ci) {
      double pos = 0.0, neg = 0.0;
      for (const auto &s : spec.series) {
        if (ci < s.points.size() && std::isfinite(s.points[ci].y)) {
          if (s.points[ci].y >= 0.0f) pos += s.points[ci].y; else neg += s.points[ci].y;
        }
      }
      if (is_log) {
        if (pos > 0.0) { lo = std::min(lo, pos); hi = std::max(hi, pos); }
      } else {
        lo = std::min(lo, neg); hi = std::max(hi, pos);
      }
    }
  } else {
    for (const auto &s : spec.series) {
      for (const auto &pt : s.points) {
        if (std::isfinite(pt.y) && (!is_log || pt.y > 0.0f)) {
          lo = std::min(lo, static_cast<double>(pt.y));
          hi = std::max(hi, static_cast<double>(pt.y));
        }
      }
    }
  }
  for (const auto &ref : spec.reference_lines) {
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

CGFloat map_value(double v, Domain d, AxisScale scale) noexcept {
  if (scale == AxisScale::Log10) {
    const double lo = std::log10(std::max(d.lo, 1e-12));
    const double hi = std::log10(std::max(d.hi, d.lo * 10.0));
    return static_cast<CGFloat>(std::clamp((std::log10(std::max(v, 1e-12)) - lo) / std::max(hi - lo, 1e-9), 0.0, 1.0));
  }
  return static_cast<CGFloat>(std::clamp((v - d.lo) / std::max(d.hi - d.lo, 1e-9), 0.0, 1.0));
}

CGRect compute_plot_rect(const ChartSpecModelView &spec, CGRect bounds) noexcept {
  const CGFloat w = bounds.size.width, h = bounds.size.height;
  if (spec.kind == ChartKind::Sparkline) {
    const CGFloat pad = std::fmin(2.0, std::fmin(w * 0.1, h * 0.1));
    return CGRectMake(bounds.origin.x + pad, bounds.origin.y + pad,
                      std::fmax(1.0, w - pad * 2.0), std::fmax(1.0, h - pad * 2.0));
  }
  const bool cartesian = spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar ||
                         spec.kind == ChartKind::Line || spec.kind == ChartKind::Area;
  const CGFloat top = (spec.show_legend && !spec.series.empty() && cartesian) ? 24.0 : 10.0;
  CGFloat left = 10.0, right = 12.0, bottom = 10.0;
  if (spec.kind == ChartKind::Treemap) {
    left = right = bottom = 4.0;
  } else if (spec.kind == ChartKind::Heatmap) {
    left = spec.y_labels.empty() ? 10.0 : 48.0;
    bottom = spec.x_labels.empty() ? 10.0 : 20.0;
  } else if (spec.show_axes) {
    left = (spec.horizontal && (spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar)) ? 56.0 : 40.0;
    bottom = 20.0;
  }
  return CGRectMake(bounds.origin.x + left, bounds.origin.y + top,
                    std::fmax(1.0, w - left - right), std::fmax(1.0, h - top - bottom));
}

void draw_grid_and_refs(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                        CGRect plot, Domain d, bool is_bar) noexcept {
  const bool horiz = spec.horizontal && is_bar;
  if (spec.show_grid) {
    set_chart_rgba(ctx, pal.grid, true);
    CGContextSetLineWidth(ctx, 1.0);
    for (int i = 0; i <= 4; ++i) {
      const CGFloat t = static_cast<CGFloat>(i) / 4.0;
      if (horiz) {
        const CGFloat x = plot.origin.x + t * plot.size.width;
        CGContextMoveToPoint(ctx, x, plot.origin.y);
        CGContextAddLineToPoint(ctx, x, plot.origin.y + plot.size.height);
      } else {
        const CGFloat y = plot.origin.y + plot.size.height - t * plot.size.height;
        CGContextMoveToPoint(ctx, plot.origin.x, y);
        CGContextAddLineToPoint(ctx, plot.origin.x + plot.size.width, y);
      }
      CGContextStrokePath(ctx);
    }
  }
  if (spec.show_axes && !horiz) {
    set_chart_rgba(ctx, pal.axis, true);
    CGContextSetLineWidth(ctx, 1.0);
    CGContextMoveToPoint(ctx, plot.origin.x, plot.origin.y + plot.size.height);
    CGContextAddLineToPoint(ctx, plot.origin.x + plot.size.width, plot.origin.y + plot.size.height);
    CGContextStrokePath(ctx);
  }
  for (const auto &ref : spec.reference_lines) {
    if (ref.axis != kAxisY || !std::isfinite(ref.value)) continue;
    const CGFloat frac = map_value(ref.value, d, spec.y_scale);
    CGContextSaveGState(ctx);
    set_chart_rgba(ctx, pal.color(ref.color_slot), true);
    CGContextSetLineWidth(ctx, 1.5);
    if (ref.dashed) {
      const CGFloat dashes[2] = {5.0, 4.0};
      CGContextSetLineDash(ctx, 0.0, dashes, 2u);
    }
    if (horiz) {
      const CGFloat x = plot.origin.x + frac * plot.size.width;
      CGContextMoveToPoint(ctx, x, plot.origin.y);
      CGContextAddLineToPoint(ctx, x, plot.origin.y + plot.size.height);
    } else {
      const CGFloat y = plot.origin.y + plot.size.height - frac * plot.size.height;
      CGContextMoveToPoint(ctx, plot.origin.x, y);
      CGContextAddLineToPoint(ctx, plot.origin.x + plot.size.width, y);
    }
    CGContextStrokePath(ctx);
    CGContextRestoreGState(ctx);
  }
}

void draw_bars(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal, CGRect plot) noexcept {
  const Domain d = compute_domain(spec);
  draw_grid_and_refs(ctx, spec, pal, plot, d, true);
  const size_t cats = category_count(spec);
  const size_t n_series = spec.series.size();
  if (cats == 0u || n_series == 0u) return;
  const bool stacked = spec.kind == ChartKind::StackedBar;
  const CGFloat zero_frac = map_value(0.0, d, spec.y_scale);

  if (spec.horizontal) {
    const CGFloat slot_h = plot.size.height / static_cast<CGFloat>(cats);
    const CGFloat pad_y = std::clamp(slot_h * 0.16, 2.0, 10.0);
    const CGFloat avail_h = std::fmax(slot_h - pad_y * 2.0, 2.0);
    const CGFloat zero_x = plot.origin.x + zero_frac * plot.size.width;
    for (size_t ci = 0u; ci < cats; ++ci) {
      const CGFloat base_y = plot.origin.y + static_cast<CGFloat>(ci) * slot_h + pad_y;
      if (stacked) {
        double pos = 0.0, neg = 0.0;
        for (const auto &s : spec.series) {
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y) || s.points[ci].y == 0.0f) continue;
          const double v = s.points[ci].y;
          const double v0 = v >= 0.0 ? pos : (neg + v);
          const double v1 = v >= 0.0 ? (pos + v) : neg;
          if (v >= 0.0) pos += v; else neg += v;
          const CGFloat x0 = plot.origin.x + map_value(v0, d, spec.y_scale) * plot.size.width;
          const CGFloat x1 = plot.origin.x + map_value(v1, d, spec.y_scale) * plot.size.width;
          fill_rounded_rect(ctx, CGRectMake(std::fmin(x0, x1), base_y, std::fmax(std::fabs(x1 - x0), 1.0), avail_h),
                            3.0, pal.color(s.color_slot));
        }
      } else {
        const CGFloat gap = n_series > 1u ? 2.0 : 0.0;
        const CGFloat bar_h = std::fmax((avail_h - gap * static_cast<CGFloat>(n_series - 1u)) / static_cast<CGFloat>(n_series), 2.0);
        for (size_t si = 0u; si < n_series; ++si) {
          const auto &s = spec.series[si];
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          const CGFloat vx = plot.origin.x + map_value(v, d, spec.y_scale) * plot.size.width;
          const CGFloat bw = std::fmax(std::fabs(vx - zero_x), v == 0.0 ? 0.0 : 2.0);
          const CGFloat bx = v >= 0.0 ? zero_x : std::fmax(zero_x - bw, plot.origin.x);
          fill_rounded_rect(ctx, CGRectMake(bx, base_y + static_cast<CGFloat>(si) * (bar_h + gap), bw, bar_h),
                            3.0, pal.color(s.color_slot));
        }
      }
    }
  } else {
    const CGFloat slot_w = plot.size.width / static_cast<CGFloat>(cats);
    const CGFloat pad_x = std::clamp(slot_w * 0.16, 2.0, 12.0);
    const CGFloat avail_w = std::fmax(slot_w - pad_x * 2.0, 2.0);
    const CGFloat zero_y = plot.origin.y + plot.size.height - zero_frac * plot.size.height;
    for (size_t ci = 0u; ci < cats; ++ci) {
      const CGFloat base_x = plot.origin.x + static_cast<CGFloat>(ci) * slot_w + pad_x;
      if (stacked) {
        double pos = 0.0, neg = 0.0;
        for (const auto &s : spec.series) {
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y) || s.points[ci].y == 0.0f) continue;
          const double v = s.points[ci].y;
          const double v0 = v >= 0.0 ? pos : (neg + v);
          const double v1 = v >= 0.0 ? (pos + v) : neg;
          if (v >= 0.0) pos += v; else neg += v;
          const CGFloat y0 = plot.origin.y + plot.size.height - map_value(v0, d, spec.y_scale) * plot.size.height;
          const CGFloat y1 = plot.origin.y + plot.size.height - map_value(v1, d, spec.y_scale) * plot.size.height;
          fill_rounded_rect(ctx, CGRectMake(base_x, std::fmin(y0, y1), avail_w, std::fmax(std::fabs(y1 - y0), 1.0)),
                            3.0, pal.color(s.color_slot));
        }
      } else {
        const CGFloat gap = n_series > 1u ? 2.0 : 0.0;
        const CGFloat bar_w = std::fmax((avail_w - gap * static_cast<CGFloat>(n_series - 1u)) / static_cast<CGFloat>(n_series), 2.0);
        for (size_t si = 0u; si < n_series; ++si) {
          const auto &s = spec.series[si];
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          const CGFloat vy = plot.origin.y + plot.size.height - map_value(v, d, spec.y_scale) * plot.size.height;
          const CGFloat bh = std::fmax(std::fabs(zero_y - vy), v == 0.0 ? 0.0 : 2.0);
          const CGFloat by = v >= 0.0 ? std::fmax(zero_y - bh, plot.origin.y) : zero_y;
          fill_rounded_rect(ctx, CGRectMake(base_x + static_cast<CGFloat>(si) * (bar_w + gap), by, bar_w, bh),
                            3.0, pal.color(s.color_slot));
        }
      }
    }
  }
}

void draw_lines(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal, CGRect plot) noexcept {
  const Domain d = compute_domain(spec);
  if (spec.kind != ChartKind::Sparkline) draw_grid_and_refs(ctx, spec, pal, plot, d, false);
  const size_t cats = category_count(spec);
  const CGFloat line_w = spec.kind == ChartKind::Sparkline ? 1.75 : 2.0;

  for (const auto &s : spec.series) {
    std::vector<CGPoint> pts;
    pts.reserve(s.points.size());
    for (size_t i = 0u; i < s.points.size(); ++i) {
      const float yv = s.points[i].y;
      if (!std::isfinite(yv) || (spec.y_scale == AxisScale::Log10 && yv <= 0.0f)) continue;
      const CGFloat x = cats > 1u
                            ? plot.origin.x + static_cast<CGFloat>(i) / static_cast<CGFloat>(cats - 1u) * plot.size.width
                            : plot.origin.x + plot.size.width * 0.5;
      const CGFloat y = plot.origin.y + plot.size.height - map_value(yv, d, spec.y_scale) * plot.size.height;
      pts.push_back(CGPointMake(x, y));
    }
    if (pts.empty()) continue;
    const uint32_t col = pal.color(s.color_slot);
    if ((spec.kind == ChartKind::Area || s.area_fill) && pts.size() >= 2u) {
      set_chart_rgba(ctx, col, false, 0.18);
      CGContextBeginPath(ctx);
      CGContextMoveToPoint(ctx, pts.front().x, plot.origin.y + plot.size.height);
      for (const CGPoint &p : pts) CGContextAddLineToPoint(ctx, p.x, p.y);
      CGContextAddLineToPoint(ctx, pts.back().x, plot.origin.y + plot.size.height);
      CGContextClosePath(ctx);
      CGContextFillPath(ctx);
    }
    if (pts.size() >= 2u) {
      CGContextSaveGState(ctx);
      set_chart_rgba(ctx, col, true);
      CGContextSetLineWidth(ctx, line_w);
      CGContextSetLineCap(ctx, kCGLineCapRound);
      CGContextSetLineJoin(ctx, kCGLineJoinRound);
      if (s.dashed) {
        const CGFloat dashes[2] = {5.0, 3.0};
        CGContextSetLineDash(ctx, 0.0, dashes, 2u);
      }
      CGContextBeginPath(ctx);
      CGContextMoveToPoint(ctx, pts[0].x, pts[0].y);
      for (size_t i = 1u; i < pts.size(); ++i) CGContextAddLineToPoint(ctx, pts[i].x, pts[i].y);
      CGContextStrokePath(ctx);
      CGContextRestoreGState(ctx);
    } else {
      set_chart_rgba(ctx, col, false);
      CGContextFillEllipseInRect(ctx, CGRectMake(pts[0].x - 3.0, pts[0].y - 3.0, 6.0, 6.0));
    }
  }
}

void draw_treemap(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal, CGRect plot) noexcept {
  auto eff_weight = [&](float raw) -> double {
    if (!std::isfinite(raw) || raw <= 0.0f) return 0.0;
    if (spec.weighting == TreemapWeighting::Raw) return static_cast<double>(raw);
    if (spec.weighting == TreemapWeighting::Equal) return 1.0;
    return std::sqrt(static_cast<double>(raw));
  };
  double total_all = 0.0;
  std::vector<std::pair<size_t, double>> groups;
  for (size_t gi = 0u; gi < spec.treemap_groups.size(); ++gi) {
    double sum = 0.0;
    for (const auto &item : spec.treemap_groups[gi].items) sum += eff_weight(item.weight);
    if (sum > 0.0) { groups.push_back({gi, sum}); total_all += sum; }
  }
  if (total_all <= 0.0) return;

  CGFloat gx = plot.origin.x;
  for (const auto &[gi, gsum] : groups) {
    const CGFloat gw = plot.size.width * static_cast<CGFloat>(gsum / total_all);
    const CGRect gr = CGRectInset(CGRectMake(gx, plot.origin.y, gw, plot.size.height), 1.5, 1.5);
    gx += gw;
    if (gr.size.width < 1.0 || gr.size.height < 1.0) continue;
    fill_rounded_rect(ctx, gr, 5.0, pal.surface);
    stroke_rounded_rect(ctx, gr, 5.0, 1.0, pal.grid);

    const auto &grp = spec.treemap_groups[gi];
    CGFloat ty = gr.origin.y + 2.0;
    const CGFloat inner_h = std::fmax(0.0, gr.size.height - 4.0);
    for (const auto &item : grp.items) {
      const double w = eff_weight(item.weight);
      if (w <= 0.0) continue;
      const CGFloat th = inner_h * static_cast<CGFloat>(w / gsum);
      const CGRect tr = CGRectInset(CGRectMake(gr.origin.x + 2.0, ty, std::fmax(0.0, gr.size.width - 4.0), th), 1.0, 1.0);
      ty += th;
      if (tr.size.width < 1.0 || tr.size.height < 1.0) continue;
      const uint32_t col = pal.color(item.color_slot);
      fill_rounded_rect(ctx, tr, 4.0, col, item.hatched ? 0.35 : 0.72);
      stroke_rounded_rect(ctx, tr, 4.0, 1.0, col, 0.9);
    }
  }
}

void draw_heatmap(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal, CGRect plot) noexcept {
  size_t rows = spec.y_labels.size(), cols = spec.x_labels.size();
  for (const auto &c : spec.heatmap_cells) {
    rows = std::max(rows, static_cast<size_t>(c.row) + 1u);
    cols = std::max(cols, static_cast<size_t>(c.col) + 1u);
  }
  if (rows == 0u || cols == 0u) return;
  const CGFloat gap = 2.0;
  const CGFloat cw = std::fmax(1.0, (plot.size.width - gap * static_cast<CGFloat>(cols - 1u)) / static_cast<CGFloat>(cols));
  const CGFloat ch = std::fmax(1.0, (plot.size.height - gap * static_cast<CGFloat>(rows - 1u)) / static_cast<CGFloat>(rows));
  for (const auto &cell : spec.heatmap_cells) {
    const CGRect cr = CGRectMake(plot.origin.x + static_cast<CGFloat>(cell.col) * (cw + gap),
                                 plot.origin.y + static_cast<CGFloat>(cell.row) * (ch + gap), cw, ch);
    const uint32_t col = pal.color(cell.color_slot);
    fill_rounded_rect(ctx, cr, 3.0, col, 0.75);
    stroke_rounded_rect(ctx, cr, 3.0, 1.0, col, 1.0);
  }
}

struct ChartNodeState {
  uint32_t spec_id = 0u;
  uint32_t palette_id = 0u;
  std::vector<uint8_t> spec_bytes;
  std::vector<uint8_t> palette_bytes;
  ChartPalette palette = kDefaultDarkPalette;
  bool spec_valid = false;
};

class ChartsPaintComponent final : public nve::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_CHART_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    chart_.bind(scene);
    raw_table_.bind(scene, NVE_TABLE_CHART_DESC);
  }

  void prune_inactive(const nve::host::SceneReader &scene) noexcept override {
    nve::host::prune_inactive_primary_nodes(scene, raw_table_, nodes_);
  }

  void prepare_batch(const nve::host::SceneReader &scene,
                     const nve::host::SceneTables &tables,
                     const nve::host::TableReader &table,
                     std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners,
                     nve::host::ResourceBinder &binder,
                     NveAppleResourceProvider _Nullable resources,
                     NveAppleInvalidateNode _Nullable invalidate_node,
                     bool full) override {
    (void)tables;
    const uint8_t my_slot = static_cast<uint8_t>(table.slot());
    if (full) prune_inactive(scene);
    for (const uint32_t nid : detached_owners) nodes_.erase(nid);

    auto sync_node = [&](uint32_t nid, bool force_fetch) {
      const uint32_t idx = nve::host::node_index(nid);
      const NveNodeRow *node_row = scene.row(idx);
      if (node_row == nullptr || node_row->primary_slot != my_slot || !chart_.has(idx)) {
        binder.clear(nid);
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const ChartRowData data = chart_.at(idx);
      std::array<uint32_t, 2u> bound_ids{};
      size_t bound_count = 0u;
      if (data.spec != 0u) bound_ids[bound_count++] = data.spec;
      if (data.palette != 0u && data.palette != data.spec) bound_ids[bound_count++] = data.palette;
      if (bound_count == 0u) binder.clear(nid);
      else binder.set(nid, std::span<const uint32_t>(bound_ids.data(), bound_count));

      ChartNodeState &st = nodes_[nid];
      bool changed = false;

      if (data.spec == 0u) {
        if (!st.spec_bytes.empty()) { st.spec_bytes.clear(); changed = true; }
        st.spec_id = 0u;
        st.spec_valid = false;
      } else if (force_fetch || st.spec_id != data.spec || st.spec_bytes.empty() || scene.resource_dirty(data.spec)) {
        NSData *raw = resources ? resources(data.spec, kChartSpecKind.value) : nil;
        if (nve::apple::assign_nsdata_bytes(st.spec_bytes, raw)) changed = true;
        st.spec_id = data.spec;
        st.spec_valid = validate_spec(st.spec_bytes).has_value();
      }

      if (data.palette == 0u) {
        if (!st.palette_bytes.empty() || !(st.palette == kDefaultDarkPalette)) {
          st.palette_bytes.clear();
          st.palette = kDefaultDarkPalette;
          changed = true;
        }
        st.palette_id = 0u;
      } else if (force_fetch || st.palette_id != data.palette || st.palette_bytes.empty() ||
                 scene.resource_dirty(data.palette)) {
        NSData *raw = resources ? resources(data.palette, kChartPaletteKind.value) : nil;
        if (nve::apple::assign_nsdata_bytes(st.palette_bytes, raw)) {
          st.palette = decode_palette(st.palette_bytes).value_or(kDefaultDarkPalette);
          changed = true;
        }
        st.palette_id = data.palette;
      }

      if (changed && invalidate_node) invalidate_node(nid);
    };

    nve::apple::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_node);
  }

  void paint(const nve::apple::PaintContext &paint) const noexcept override {
    if (paint.phase != nve::apple::PaintPhase::BeforeBorders) return;
    const auto it = nodes_.find(paint.node_id);
    if (it == nodes_.end() || !it->second.spec_valid) return;
    (void)render_chart_to_cgcontext(
        paint.ctx, paint.bounds, it->second.spec_bytes, it->second.palette, paint.corner_radius);
  }

  void clear() noexcept override { nodes_.clear(); }

  bool has_payload(uint32_t node_id) const noexcept override {
    const auto it = nodes_.find(node_id);
    return it != nodes_.end() && it->second.spec_valid;
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    const auto it = nodes_.find(node_id);
    return (it != nodes_.end() && it->second.spec_valid) ? it->second.spec_bytes.size() : 0u;
  }

 private:
  ChartTable chart_;
  nve::host::BoundTable raw_table_;
  std::unordered_map<uint32_t, ChartNodeState> nodes_;
};

}  // namespace

bool render_chart_to_cgcontext(CGContextRef ctx, CGRect bounds, std::span<const uint8_t> spec_bytes,
                               const ChartPalette &palette, CGFloat corner_radius) noexcept {
  if (ctx == nullptr) return false;
  const CGFloat w = bounds.size.width, h = bounds.size.height;
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 1.0 || h <= 1.0) return false;
  const auto decoded = decode_spec_view(spec_bytes);
  if (!decoded.has_value()) return false;
  const ChartSpecModelView &spec = *decoded;

  CGContextSaveGState(ctx);
  if (std::isfinite(corner_radius) && corner_radius > 0.0) {
    const CGFloat cr = std::fmin(corner_radius, std::fmin(w * 0.5, h * 0.5));
    if (cr > 0.0) {
      CGPathRef clip = CGPathCreateWithRoundedRect(bounds, cr, cr, nullptr);
      if (clip != nullptr) {
        CGContextAddPath(ctx, clip);
        CGContextClip(ctx);
        CGPathRelease(clip);
      }
    }
  }

  fill_rounded_rect(ctx, bounds, std::fmin(6.0, std::fmin(w, h) * 0.5), palette.bg);
  const CGRect plot = compute_plot_rect(spec, bounds);

  switch (spec.kind) {
    case ChartKind::Bar:
    case ChartKind::StackedBar:
      draw_bars(ctx, spec, palette, plot);
      break;
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Sparkline:
      draw_lines(ctx, spec, palette, plot);
      break;
    case ChartKind::Treemap:
      draw_treemap(ctx, spec, palette, plot);
      break;
    case ChartKind::Heatmap:
      draw_heatmap(ctx, spec, palette, plot);
      break;
  }

  CGContextRestoreGState(ctx);
  return true;
}

std::shared_ptr<nve::apple::PaintComponent> make_charts_paint_component() {
  return std::make_shared<ChartsPaintComponent>();
}

}  // namespace nve::charts::apple
