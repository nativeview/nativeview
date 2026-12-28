#import "Renderer.h"

#import <CoreText/CoreText.h>
#include <nv/charts/axis.hpp>
#include <nv/host/platform/apple_cg.h>

#include <algorithm>
#include <cmath>
#include <optional>

namespace nv::charts::apple {

namespace {

inline CTFontRef chart_font(CGFloat size, bool bold) noexcept {
  if (bold) {
    static CTFontRef f10 = CTFontCreateUIFontForLanguage(kCTFontUIFontEmphasizedSystem, 10.0, nullptr);
    if (size == 10.0 && f10 != nullptr) return f10;
  }
  static CTFontRef f9 = CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, 9.0, nullptr);
  return f9;
}

inline void set_chart_rgba(CGContextRef ctx, uint32_t rgba, bool stroke, CGFloat alpha_scale = 1.0) noexcept {
  const CGFloat a = std::clamp((static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0) * alpha_scale, 0.0, 1.0);
  const CGFloat r = static_cast<CGFloat>(rgba & 0xFFu) / 255.0;
  const CGFloat g = static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0;
  if (stroke) CGContextSetRGBStrokeColor(ctx, r, g, b, a);
  else CGContextSetRGBFillColor(ctx, r, g, b, a);
}

enum class LabelAnchor : uint8_t { Leading, Center, Trailing };

CGFloat draw_label(CGContextRef ctx, std::string_view text, CGPoint pt, CGFloat size, bool bold, uint32_t rgba,
                   LabelAnchor anchor, bool vertical_ccw = false) noexcept {
  if (text.empty()) return 0.0;
  CTFontRef font = chart_font(size, bold);
  CGColorSpaceRef cs = nv_cg_srgb_space();
  if (font == nullptr || cs == nullptr) return 0.0;
  CFStringRef str = CFStringCreateWithBytes(
      kCFAllocatorDefault, reinterpret_cast<const UInt8 *>(text.data()),
      static_cast<CFIndex>(text.size()), kCFStringEncodingUTF8, false);
  if (str == nullptr) return 0.0;
  const CGFloat comps[4] = {
      static_cast<CGFloat>(rgba & 0xFFu) / 255.0, static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0, static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0};
  CGColorRef color = CGColorCreate(cs, comps);
  CFDictionaryRef attrs = nullptr;
  if (color != nullptr) {
    const void *keys[2] = {kCTFontAttributeName, kCTForegroundColorAttributeName};
    const void *vals[2] = {font, color};
    attrs = CFDictionaryCreate(kCFAllocatorDefault, keys, vals, 2, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
  }
  CFAttributedStringRef attr_str = attrs != nullptr ? CFAttributedStringCreate(kCFAllocatorDefault, str, attrs) : nullptr;
  CTLineRef line = attr_str != nullptr ? CTLineCreateWithAttributedString(attr_str) : nullptr;
  CGFloat width = 0.0;
  if (line != nullptr) {
    CGFloat ascent = 0.0, descent = 0.0, leading = 0.0;
    width = static_cast<CGFloat>(CTLineGetTypographicBounds(line, &ascent, &descent, &leading));
    CGFloat dx = 0.0;
    if (anchor == LabelAnchor::Center) dx = -width * 0.5;
    else if (anchor == LabelAnchor::Trailing) dx = -width;
    const CGFloat dy = (ascent - descent) * 0.5;
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, pt.x, pt.y);
    if (vertical_ccw) CGContextRotateCTM(ctx, -M_PI * 0.5);
    CGContextTranslateCTM(ctx, dx, dy);
    CGContextScaleCTM(ctx, 1.0, -1.0);
    CGContextSetTextMatrix(ctx, CGAffineTransformIdentity);
    CGContextSetTextPosition(ctx, 0.0, 0.0);
    CTLineDraw(line, ctx);
    CGContextRestoreGState(ctx);
    CFRelease(line);
  }
  if (attr_str != nullptr) CFRelease(attr_str);
  if (attrs != nullptr) CFRelease(attrs);
  if (color != nullptr) CGColorRelease(color);
  CFRelease(str);
  return width;
}

void fill_rounded_rect(CGContextRef ctx, CGRect r, CGFloat radius, uint32_t rgba, CGFloat alpha_scale = 1.0) noexcept {
  if (r.size.width <= 0.0 || r.size.height <= 0.0) return;
  const CGFloat cr = std::fmin(radius, std::fmin(r.size.width * 0.5, r.size.height * 0.5));
  set_chart_rgba(ctx, rgba, false, alpha_scale);
  if (cr > 0.0) { if (CGPathRef p = CGPathCreateWithRoundedRect(r, cr, cr, nullptr)) { CGContextAddPath(ctx, p); CGContextFillPath(ctx); CGPathRelease(p); } }
  else CGContextFillRect(ctx, r);
}

void stroke_rounded_rect(CGContextRef ctx, CGRect r, CGFloat radius, CGFloat line_w, uint32_t rgba, CGFloat alpha_scale = 1.0) noexcept {
  if (r.size.width <= 0.0 || r.size.height <= 0.0) return;
  const CGFloat cr = std::fmin(radius, std::fmin(r.size.width * 0.5, r.size.height * 0.5));
  set_chart_rgba(ctx, rgba, true, alpha_scale);
  CGContextSetLineWidth(ctx, line_w);
  if (cr > 0.0) { if (CGPathRef p = CGPathCreateWithRoundedRect(r, cr, cr, nullptr)) { CGContextAddPath(ctx, p); CGContextStrokePath(ctx); CGPathRelease(p); } }
  else CGContextStrokeRect(ctx, r);
}

struct ChartFrame {
  CGRect plot{};
  std::optional<CGFloat> legend_y;
};

ChartFrame compute_frame(const ChartSpecModelView &spec, CGRect bounds) noexcept {
  const auto f = nv::charts::compute_chart_frame(
      spec, static_cast<float>(bounds.size.width), static_cast<float>(bounds.size.height));
  std::optional<CGFloat> ly = f.legend_y ? std::optional<CGFloat>(bounds.origin.y + *f.legend_y) : std::nullopt;
  return {CGRectMake(bounds.origin.x + f.plot.x, bounds.origin.y + f.plot.y, f.plot.w, f.plot.h), ly};
}

void draw_legend(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                 CGFloat start_x, CGFloat y, CGFloat max_x) noexcept {
  CGFloat cx = start_x;
  auto item = [&](std::string_view name, ColorSlot slot) {
    if (name.empty() || cx + 16.0 > max_x) return;
    fill_rounded_rect(ctx, CGRectMake(cx, y - 4.0, 8.0, 8.0), 2.0, pal.color(slot));
    cx += 12.0;
    cx += draw_label(ctx, name, CGPointMake(cx, y), 10.0, true, pal.text_muted, LabelAnchor::Leading) + 12.0;
  };
  if ((spec.kind == ChartKind::Pie || spec.kind == ChartKind::Donut) && !spec.series.empty()) {
    const auto &pts = spec.series[0].points;
    for (size_t i = 0u; i < pts.size(); ++i) {
      const std::string_view lbl = !pts[i].label.empty() ? pts[i].label : (i < spec.x_labels.size() ? spec.x_labels[i] : std::string_view{});
      item(lbl, pts[i].color_slot.value_or(static_cast<ColorSlot>(i % 6u)));
    }
  } else {
    for (const auto &s : spec.series) item(s.name, s.color_slot);
  }
}

void draw_axis_titles(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                      CGRect bounds, CGRect plot) noexcept {
  if (!spec.x_title.empty()) draw_label(ctx, spec.x_title, CGPointMake(CGRectGetMidX(plot), CGRectGetMaxY(bounds) - 7.0), 9.0, false, pal.text_muted, LabelAnchor::Center);
  if (!spec.y_title.empty()) draw_label(ctx, spec.y_title, CGPointMake(bounds.origin.x + 8.0, CGRectGetMidY(plot)), 9.0, false, pal.text_muted, LabelAnchor::Center, true);
  if (!spec.y2_title.empty() && spec.has_secondary_y_axis()) draw_label(ctx, spec.y2_title, CGPointMake(CGRectGetMaxX(bounds) - 8.0, CGRectGetMidY(plot)), 9.0, false, pal.text_muted, LabelAnchor::Center, true);
}

void draw_crosshair(CGContextRef ctx, CGRect plot, CGFloat pos, bool horizontal, uint32_t rgba) noexcept {
  CGContextSaveGState(ctx);
  set_chart_rgba(ctx, rgba, true);
  CGContextSetLineWidth(ctx, 1.0);
  const CGFloat dashes[2] = {3.0, 3.0};
  CGContextSetLineDash(ctx, 0.0, dashes, 2u);
  if (horizontal) { CGContextMoveToPoint(ctx, plot.origin.x, pos); CGContextAddLineToPoint(ctx, CGRectGetMaxX(plot), pos); }
  else { CGContextMoveToPoint(ctx, pos, plot.origin.y); CGContextAddLineToPoint(ctx, pos, CGRectGetMaxY(plot)); }
  CGContextStrokePath(ctx);
  CGContextRestoreGState(ctx);
}

void draw_grid_and_axes(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                        CGRect bounds, CGRect plot, AxisDomain d, bool is_bar) noexcept {
  const bool horiz = spec.horizontal && is_bar;
  char tick_buf[32];
  for (int i = 0; i <= 4; ++i) {
    const CGFloat t = static_cast<CGFloat>(i) / 4.0;
    const double val = spec.y_scale == AxisScale::Log10
                           ? std::pow(10.0, std::log10(std::max(d.lo, 1e-12)) + static_cast<double>(t) * (std::log10(std::max(d.hi, 1e-11)) - std::log10(std::max(d.lo, 1e-12))))
                           : d.lo + static_cast<double>(t) * (d.hi - d.lo);
    if (horiz) {
      const CGFloat x = plot.origin.x + t * plot.size.width;
      if (spec.show_grid) { set_chart_rgba(ctx, pal.grid, true); CGContextSetLineWidth(ctx, 1.0); CGContextMoveToPoint(ctx, x, plot.origin.y); CGContextAddLineToPoint(ctx, x, CGRectGetMaxY(plot)); CGContextStrokePath(ctx); }
      if (spec.show_axes) draw_label(ctx, format_axis_value(spec.y_format, val, tick_buf, sizeof(tick_buf)), CGPointMake(x, CGRectGetMaxY(plot) + 9.0), 9.0, false, pal.text_muted, LabelAnchor::Center);
    } else {
      const CGFloat y = CGRectGetMaxY(plot) - t * plot.size.height;
      if (spec.show_grid) { set_chart_rgba(ctx, pal.grid, true); CGContextSetLineWidth(ctx, 1.0); CGContextMoveToPoint(ctx, plot.origin.x, y); CGContextAddLineToPoint(ctx, CGRectGetMaxX(plot), y); CGContextStrokePath(ctx); }
      if (spec.show_axes) draw_label(ctx, format_axis_value(spec.y_format, val, tick_buf, sizeof(tick_buf)), CGPointMake(plot.origin.x - 5.0, y), 9.0, false, pal.text_muted, LabelAnchor::Trailing);
    }
  }
  if (spec.show_axes) {
    const size_t cats = category_count(spec);
    if (horiz) {
      if (cats > 0u) {
        const CGFloat slot_h = plot.size.height / static_cast<CGFloat>(cats);
        const size_t step = std::max<size_t>(1u, static_cast<size_t>(std::ceil(static_cast<double>(cats) / std::max(1.0, plot.size.height / 14.0))));
        for (size_t ci = 0u; ci < cats && ci < spec.x_labels.size(); ci += step)
          if (!spec.x_labels[ci].empty()) draw_label(ctx, spec.x_labels[ci], CGPointMake(plot.origin.x - 5.0, plot.origin.y + (static_cast<CGFloat>(ci) + 0.5) * slot_h), 9.0, false, pal.text_muted, LabelAnchor::Trailing);
      }
    } else {
      set_chart_rgba(ctx, pal.axis, true); CGContextSetLineWidth(ctx, 1.0); CGContextMoveToPoint(ctx, plot.origin.x, CGRectGetMaxY(plot)); CGContextAddLineToPoint(ctx, CGRectGetMaxX(plot), CGRectGetMaxY(plot)); CGContextStrokePath(ctx);
      if (cats > 0u) {
        const size_t step = std::max<size_t>(1u, static_cast<size_t>(std::ceil(static_cast<double>(cats) / std::max(1.0, plot.size.width / 56.0))));
        for (size_t ci = 0u; ci < cats && ci < spec.x_labels.size(); ci += step) {
          if (spec.x_labels[ci].empty()) continue;
          const CGFloat cx = is_bar ? plot.origin.x + (static_cast<CGFloat>(ci) + 0.5) * (plot.size.width / static_cast<CGFloat>(cats)) : (cats > 1u ? plot.origin.x + static_cast<CGFloat>(ci) / static_cast<CGFloat>(cats - 1u) * plot.size.width : CGRectGetMidX(plot));
          draw_label(ctx, spec.x_labels[ci], CGPointMake(cx, CGRectGetMaxY(plot) + 9.0), 9.0, false, pal.text_muted, LabelAnchor::Center);
        }
      }
    }
    draw_axis_titles(ctx, spec, pal, bounds, plot);
  }
}

void draw_refs(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
               CGRect plot, AxisDomain d, bool is_bar, const AxisLayout *ax2 = nullptr) noexcept {
  const bool horiz = spec.horizontal && is_bar;
  for (const auto &ref : spec.reference_lines) {
    if ((ref.axis != kAxisY && ref.axis != kAxisY2) || !std::isfinite(ref.value)) continue;
    const bool use_y2 = ref.axis == kAxisY2 && ax2 != nullptr;
    const AxisScale sc = use_y2 ? spec.y2_scale : spec.y_scale;
    const AxisDomain dom = use_y2 ? AxisDomain{ax2->min, ax2->max} : d;
    if (sc == AxisScale::Log10 && ref.value <= 0.0f) continue;
    const CGFloat frac = static_cast<CGFloat>(map_axis_value(ref.value, dom, sc));
    CGContextSaveGState(ctx);
    set_chart_rgba(ctx, pal.color(ref.color_slot), true);
    CGContextSetLineWidth(ctx, 1.5);
    if (ref.dashed) { const CGFloat dashes[2] = {5.0, 4.0}; CGContextSetLineDash(ctx, 0.0, dashes, 2u); }
    if (horiz) {
      const CGFloat x = plot.origin.x + frac * plot.size.width;
      CGContextMoveToPoint(ctx, x, plot.origin.y);
      CGContextAddLineToPoint(ctx, x, CGRectGetMaxY(plot));
    } else {
      const CGFloat y = CGRectGetMaxY(plot) - frac * plot.size.height;
      CGContextMoveToPoint(ctx, plot.origin.x, y);
      CGContextAddLineToPoint(ctx, CGRectGetMaxX(plot), y);
    }
    CGContextStrokePath(ctx);
    CGContextRestoreGState(ctx);
  }
}

void draw_bars(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
               CGRect bounds, CGRect plot, ChartRenderScratch &scratch,
               std::optional<ChartSelection> selected, std::optional<ChartSelection> hovered) noexcept {
  const AxisDomain d = compute_domain(spec);
  const size_t cats = category_count(spec), n_series = spec.series.size();
  const bool composed = spec.kind == ChartKind::Composed;
  size_t bar_count = 0u;
  for (size_t si = 0u; si < n_series; ++si) if (!composed || spec.series[si].is_bar_in_composed()) ++bar_count;
  draw_grid_and_axes(ctx, spec, pal, bounds, plot, d, !composed || bar_count > 0u);
  if (cats == 0u || bar_count == 0u) { if (!composed) draw_refs(ctx, spec, pal, plot, d, true); return; }
  const bool stacked = spec.kind == ChartKind::StackedBar, is_log = spec.y_scale == AxisScale::Log10;
  const CGFloat zero_frac = is_log ? 0.0 : static_cast<CGFloat>(map_axis_value(0.0, d, spec.y_scale));
  const CGFloat plot_max_x = CGRectGetMaxX(plot), plot_max_y = CGRectGetMaxY(plot);
  const bool horiz = spec.horizontal && !composed;
  const auto paint_bar = [&](CGRect r, uint32_t col, size_t si, size_t ci) {
    fill_rounded_rect(ctx, r, 3.0, col);
    const bool is_sel = selected && selected->group_idx == si && selected->item_idx == ci;
    const bool is_hov = hovered && hovered->group_idx == si && hovered->item_idx == ci;
    if (is_sel || is_hov) stroke_rounded_rect(ctx, r, 3.0, is_sel ? 2.25 : 1.5, pal.focus);
    if (is_hov && spec.show_crosshair) draw_crosshair(ctx, plot, horiz ? CGRectGetMidY(r) : CGRectGetMidX(r), horiz, pal.focus);
  };

  if (horiz) {
    const CGFloat slot_h = plot.size.height / static_cast<CGFloat>(cats);
    const CGFloat pad_y = std::clamp(slot_h * 0.16, 2.0, 10.0), avail_h = std::fmax(slot_h - pad_y * 2.0, 2.0);
    const CGFloat zero_x = plot.origin.x + zero_frac * plot.size.width;
    for (size_t ci = 0u; ci < cats; ++ci) {
      const CGFloat base_y = plot.origin.y + static_cast<CGFloat>(ci) * slot_h + pad_y;
      if (stacked) {
        double pos = 0.0, neg = 0.0;
        for (size_t si = 0u; si < n_series; ++si) {
          const auto &s = spec.series[si];
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          if (is_log ? (v <= 0.0) : (v == 0.0)) continue;
          const double v0 = v >= 0.0 ? (is_log && pos == 0.0 ? d.lo : pos) : (neg + v), v1 = v >= 0.0 ? (pos + v) : neg;
          if (v >= 0.0) pos += v; else neg += v;
          const CGFloat x0 = plot.origin.x + static_cast<CGFloat>(map_axis_value(v0, d, spec.y_scale)) * plot.size.width;
          const CGFloat x1 = plot.origin.x + static_cast<CGFloat>(map_axis_value(v1, d, spec.y_scale)) * plot.size.width;
          const CGFloat bx = std::clamp(std::fmin(x0, x1), plot.origin.x, plot_max_x);
          const CGFloat bw = std::fmin(std::fmax(std::fabs(x1 - x0), 1.0), plot_max_x - bx);
          if (bw > 0.0) paint_bar(CGRectMake(bx, base_y, bw, avail_h), pal.color(s.points[ci].color_slot.value_or(s.color_slot)), si, ci);
        }
      } else {
        const CGFloat gap = n_series > 1u ? 2.0 : 0.0;
        const CGFloat bar_h = std::fmax((avail_h - gap * static_cast<CGFloat>(n_series - 1u)) / static_cast<CGFloat>(n_series), 2.0);
        for (size_t si = 0u; si < n_series; ++si) {
          const auto &s = spec.series[si];
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          if (is_log ? (v <= 0.0) : (v == 0.0)) continue;
          const CGFloat vx = plot.origin.x + static_cast<CGFloat>(map_axis_value(v, d, spec.y_scale)) * plot.size.width;
          const CGFloat bw = v >= 0.0 ? std::fmin(std::fmax(vx - zero_x, 2.0), plot_max_x - zero_x)
                                      : std::fmin(std::fmax(zero_x - vx, 2.0), zero_x - plot.origin.x);
          const CGFloat bx = v >= 0.0 ? zero_x : (zero_x - bw);
          if (bw > 0.0) paint_bar(CGRectMake(bx, base_y + static_cast<CGFloat>(si) * (bar_h + gap), bw, bar_h), pal.color(s.points[ci].color_slot.value_or(s.color_slot)), si, ci);
        }
      }
    }
  } else {
    const CGFloat slot_w = plot.size.width / static_cast<CGFloat>(cats);
    const CGFloat pad_x = std::clamp(slot_w * 0.16, 2.0, 12.0), avail_w = std::fmax(slot_w - pad_x * 2.0, 2.0);
    const bool has_y2 = composed && spec.has_secondary_y_axis();
    if (has_y2) compute_value_axis_for_into(spec, true, 5u, scratch.ax2);
    size_t grouped_n = 0u;
    bool has_sl = false, has_sr = false;
    if (composed) {
      for (const auto &s : spec.series) {
        if (!s.is_bar_in_composed()) continue;
        if (s.is_stacked_bar_in_composed()) { if (s.secondary_axis) has_sr = true; else has_sl = true; }
        else ++grouped_n;
      }
    } else grouped_n = bar_count;
    const size_t total_lanes = grouped_n + (has_sl ? 1u : 0u) + (has_sr ? 1u : 0u);
    const CGFloat gap = total_lanes > 1u ? 2.0 : 0.0;
    const CGFloat bar_w = std::fmax((avail_w - gap * static_cast<CGFloat>(total_lanes > 0u ? total_lanes - 1u : 0u)) /
                                    static_cast<CGFloat>(std::max<size_t>(total_lanes, 1u)), 2.0);
    for (size_t ci = 0u; ci < cats; ++ci) {
      const CGFloat base_x = plot.origin.x + static_cast<CGFloat>(ci) * slot_w + pad_x;
      if (stacked) {
        double pos = 0.0, neg = 0.0;
        for (size_t si = 0u; si < n_series; ++si) {
          const auto &s = spec.series[si];
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          if (is_log ? (v <= 0.0) : (v == 0.0)) continue;
          const double v0 = v >= 0.0 ? (is_log && pos == 0.0 ? d.lo : pos) : (neg + v), v1 = v >= 0.0 ? (pos + v) : neg;
          if (v >= 0.0) pos += v; else neg += v;
          const CGFloat y0 = plot_max_y - static_cast<CGFloat>(map_axis_value(v0, d, spec.y_scale)) * plot.size.height;
          const CGFloat y1 = plot_max_y - static_cast<CGFloat>(map_axis_value(v1, d, spec.y_scale)) * plot.size.height;
          const CGFloat y_hi = std::clamp(std::fmax(y0, y1), plot.origin.y, plot_max_y);
          const CGFloat bh = std::fmin(std::fmax(std::fabs(y1 - y0), 1.0), y_hi - plot.origin.y);
          if (bh > 0.0) paint_bar(CGRectMake(base_x, y_hi - bh, avail_w, bh), pal.color(s.points[ci].color_slot.value_or(s.color_slot)), si, ci);
        }
      } else {
        size_t lane = 0u;
        for (int sec = 0; sec < 2; ++sec) {
          const bool is_sec = sec == 1;
          if (!(is_sec ? has_sr : has_sl)) continue;
          const CGFloat lx = base_x + static_cast<CGFloat>(lane++) * (bar_w + gap);
          const AxisScale sc = (is_sec && has_y2) ? spec.y2_scale : spec.y_scale;
          const AxisDomain dom = (is_sec && has_y2) ? AxisDomain{scratch.ax2.min, scratch.ax2.max} : d;
          const bool s_log = sc == AxisScale::Log10;
          double pos = 0.0, neg = 0.0;
          for (size_t si = 0u; si < n_series; ++si) {
            const auto &s = spec.series[si];
            if (!s.is_stacked_bar_in_composed() || s.secondary_axis != is_sec) continue;
            if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
            const double v = s.points[ci].y;
            if (s_log ? (v <= 0.0) : (v == 0.0)) continue;
            const double v0 = v >= 0.0 ? (s_log && pos == 0.0 ? dom.lo : pos) : (neg + v), v1 = v >= 0.0 ? (pos + v) : neg;
            if (v >= 0.0) pos += v; else neg += v;
            const CGFloat y0 = plot_max_y - static_cast<CGFloat>(map_axis_value(v0, dom, sc)) * plot.size.height;
            const CGFloat y1 = plot_max_y - static_cast<CGFloat>(map_axis_value(v1, dom, sc)) * plot.size.height;
            paint_bar(CGRectMake(lx, std::fmin(y0, y1), bar_w, std::fmax(std::fabs(y1 - y0), 1.0)),
                      pal.color(s.points[ci].color_slot.value_or(s.color_slot)), si, ci);
          }
        }
        for (size_t si = 0u; si < n_series; ++si) {
          const auto &s = spec.series[si];
          if (composed && (!s.is_bar_in_composed() || s.is_stacked_bar_in_composed())) continue;
          const size_t my_lane = lane++;
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          const AxisScale sc = (composed && s.secondary_axis && has_y2) ? spec.y2_scale : spec.y_scale;
          const AxisDomain dom = (composed && s.secondary_axis && has_y2) ? AxisDomain{scratch.ax2.min, scratch.ax2.max} : d;
          const bool s_log = sc == AxisScale::Log10;
          if (s_log ? (v <= 0.0) : (v == 0.0)) continue;
          const CGFloat s_zero_y = plot_max_y - (s_log ? 0.0 : static_cast<CGFloat>(map_axis_value(0.0, dom, sc))) * plot.size.height;
          const CGFloat vy = plot_max_y - static_cast<CGFloat>(map_axis_value(v, dom, sc)) * plot.size.height;
          const CGFloat bh = v >= 0.0 ? std::fmin(std::fmax(s_zero_y - vy, 2.0), s_zero_y - plot.origin.y)
                                      : std::fmin(std::fmax(vy - s_zero_y, 2.0), plot_max_y - s_zero_y);
          const CGFloat by = v >= 0.0 ? (s_zero_y - bh) : s_zero_y;
          if (bh > 0.0) paint_bar(CGRectMake(base_x + static_cast<CGFloat>(my_lane) * (bar_w + gap), by, bar_w, bh),
                                  pal.color(s.points[ci].color_slot.value_or(s.color_slot)), si, ci);
        }
      }
    }
  }
  if (!composed) draw_refs(ctx, spec, pal, plot, d, true);
}

void draw_lines(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                CGRect bounds, CGRect plot, ChartRenderScratch &scratch,
                std::optional<ChartSelection> selected, std::optional<ChartSelection> hovered) noexcept {
  const AxisDomain d = compute_domain(spec);
  const bool composed = spec.kind == ChartKind::Composed;
  const bool has_y2 = composed && spec.has_secondary_y_axis();
  if (has_y2) compute_value_axis_for_into(spec, true, 5u, scratch.ax2);
  if (spec.kind != ChartKind::Sparkline && !composed) draw_grid_and_axes(ctx, spec, pal, bounds, plot, d, false);
  if (has_y2 && spec.show_axes) {
    for (const auto &tk : scratch.ax2.ticks) {
      draw_label(ctx, tk.label, CGPointMake(CGRectGetMaxX(plot) + 5.0, CGRectGetMaxY(plot) - tk.position * plot.size.height), 9.0, false, pal.text_muted, LabelAnchor::Leading);
    }
  }
  const size_t cats = category_count(spec);
  const bool has_bars = composed && std::any_of(spec.series.begin(), spec.series.end(),
                                                [](const ChartSeriesView &s) { return s.is_bar_in_composed(); });
  const CGFloat line_w = spec.kind == ChartKind::Sparkline ? 1.75 : 2.0;

  for (size_t si = 0u; si < spec.series.size(); ++si) {
    const auto &s = spec.series[si];
    if (composed && s.is_bar_in_composed()) continue;
    const AxisScale sc = (composed && s.secondary_axis && has_y2) ? spec.y2_scale : spec.y_scale;
    const AxisDomain dom = (composed && s.secondary_axis && has_y2) ? AxisDomain{scratch.ax2.min, scratch.ax2.max} : d;
    scratch.points.clear();
    std::optional<CGPoint> sel_pt, hov_pt;
    for (size_t i = 0u; i < s.points.size(); ++i) {
      const float yv = s.points[i].y;
      if (!std::isfinite(yv) || (sc == AxisScale::Log10 && yv <= 0.0f)) continue;
      const CGFloat x = has_bars
                            ? (plot.origin.x + (static_cast<CGFloat>(i) + 0.5) * (plot.size.width / static_cast<CGFloat>(std::max<size_t>(cats, 1u))))
                            : (cats > 1u ? plot.origin.x + static_cast<CGFloat>(i) / static_cast<CGFloat>(cats - 1u) * plot.size.width
                                         : CGRectGetMidX(plot));
      const CGFloat y = CGRectGetMaxY(plot) - static_cast<CGFloat>(map_axis_value(yv, dom, sc)) * plot.size.height;
      const CGPoint pt = CGPointMake(x, y);
      scratch.points.push_back(pt);
      if (selected && selected->group_idx == si && selected->item_idx == i) sel_pt = pt;
      if (hovered && hovered->group_idx == si && hovered->item_idx == i) hov_pt = pt;
    }
    if (scratch.points.empty()) continue;
    const bool use_smooth = s.smooth && scratch.points.size() >= 3u;
    if (use_smooth) {
      nv::charts::compute_monotone_tangents(
          scratch.points.size(),
          [&](size_t i) { return static_cast<float>(scratch.points[i].x); },
          [&](size_t i) { return static_cast<float>(scratch.points[i].y); },
          scratch.cubic_h, scratch.cubic_d, scratch.cubic_m);
    }
    const auto trace_curve = [&]() {
      if (use_smooth) {
        for (size_t i = 0u; i + 1u < scratch.points.size(); ++i) {
          const CGFloat dx = static_cast<CGFloat>(scratch.cubic_h[i]) / 3.0;
          const CGPoint p0 = scratch.points[i], p1 = scratch.points[i + 1u];
          CGContextAddCurveToPoint(ctx, p0.x + dx, p0.y + static_cast<CGFloat>(scratch.cubic_m[i]) * dx,
                                   p1.x - dx, p1.y - static_cast<CGFloat>(scratch.cubic_m[i + 1u]) * dx, p1.x, p1.y);
        }
      } else {
        for (size_t i = 1u; i < scratch.points.size(); ++i) CGContextAddLineToPoint(ctx, scratch.points[i].x, scratch.points[i].y);
      }
    };
    const uint32_t col = pal.color(s.color_slot);
    if ((spec.kind == ChartKind::Area || s.series_kind == 4u || s.area_fill) && scratch.points.size() >= 2u) {
      set_chart_rgba(ctx, col, false, 0.16);
      CGContextBeginPath(ctx);
      CGContextMoveToPoint(ctx, scratch.points.front().x, CGRectGetMaxY(plot));
      CGContextAddLineToPoint(ctx, scratch.points.front().x, scratch.points.front().y);
      trace_curve();
      CGContextAddLineToPoint(ctx, scratch.points.back().x, CGRectGetMaxY(plot));
      CGContextClosePath(ctx);
      CGContextFillPath(ctx);
    }
    if (scratch.points.size() >= 2u) {
      CGContextSaveGState(ctx);
      set_chart_rgba(ctx, col, true);
      CGContextSetLineWidth(ctx, line_w);
      CGContextSetLineCap(ctx, kCGLineCapRound);
      CGContextSetLineJoin(ctx, kCGLineJoinRound);
      if (s.dashed) { const CGFloat dashes[2] = {5.0, 3.0}; CGContextSetLineDash(ctx, 0.0, dashes, 2u); }
      CGContextBeginPath(ctx);
      CGContextMoveToPoint(ctx, scratch.points[0].x, scratch.points[0].y);
      trace_curve();
      CGContextStrokePath(ctx);
      CGContextRestoreGState(ctx);
    } else {
      set_chart_rgba(ctx, col, false);
      CGContextFillEllipseInRect(ctx, CGRectMake(scratch.points[0].x - 3.0, scratch.points[0].y - 3.0, 6.0, 6.0));
    }
    if (hov_pt && spec.show_crosshair) draw_crosshair(ctx, plot, hov_pt->x, false, pal.focus);
    const auto draw_marker = [&](CGPoint p, CGFloat r_out, CGFloat r_in) {
      set_chart_rgba(ctx, pal.focus, false); CGContextFillEllipseInRect(ctx, CGRectMake(p.x - r_out, p.y - r_out, r_out * 2.0, r_out * 2.0));
      set_chart_rgba(ctx, pal.surface, false); CGContextFillEllipseInRect(ctx, CGRectMake(p.x - r_in, p.y - r_in, r_in * 2.0, r_in * 2.0));
    };
    if (hov_pt && !sel_pt) draw_marker(*hov_pt, 4.0, 2.0);
    if (sel_pt) draw_marker(*sel_pt, 5.0, 2.5);
  }
  if (spec.kind != ChartKind::Sparkline) draw_refs(ctx, spec, pal, plot, d, false, has_y2 ? &scratch.ax2 : nullptr);
}

void draw_treemap(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                  CGRect plot, ChartRenderScratch &scratch,
                  std::optional<ChartSelection> selected, std::optional<ChartSelection> hovered) noexcept {
  try {
    compute_treemap_layout(spec, plot.size.width, plot.size.height, scratch.treemap);
  } catch (...) {
    return;
  }
  for (const auto &g : scratch.treemap.groups) {
    const CGRect gr = CGRectMake(plot.origin.x + g.rect.x * plot.size.width,
                                 plot.origin.y + g.rect.y * plot.size.height,
                                 g.rect.w * plot.size.width, g.rect.h * plot.size.height);
    if (gr.size.width < 1.0 || gr.size.height < 1.0) continue;
    fill_rounded_rect(ctx, gr, 6.0, pal.surface);
    stroke_rounded_rect(ctx, gr, 6.0, 1.0, pal.grid);
    if (g.show_header && !g.label.empty()) {
      const CGFloat hy = plot.origin.y + (g.header_rect.y + g.header_rect.h * 0.5) * plot.size.height;
      draw_label(ctx, g.label, CGPointMake(gr.origin.x + 5.0, hy), 9.0, true, pal.text_muted, LabelAnchor::Leading);
    }
  }
  for (const auto &tile : scratch.treemap.tiles) {
    const CGRect tr = CGRectMake(plot.origin.x + tile.rect.x * plot.size.width,
                                 plot.origin.y + tile.rect.y * plot.size.height,
                                 tile.rect.w * plot.size.width, tile.rect.h * plot.size.height);
    if (tr.size.width < 1.0 || tr.size.height < 1.0) continue;
    const bool is_sel = tile.group_idx <= UINT16_MAX && tile.item_idx <= UINT16_MAX && selected.has_value() &&
                        selected->group_idx == static_cast<uint16_t>(tile.group_idx) && selected->item_idx == static_cast<uint16_t>(tile.item_idx);
    const bool is_hov = tile.group_idx <= UINT16_MAX && tile.item_idx <= UINT16_MAX && hovered.has_value() &&
                        hovered->group_idx == static_cast<uint16_t>(tile.group_idx) && hovered->item_idx == static_cast<uint16_t>(tile.item_idx);
    const uint32_t col = pal.color(tile.color_slot);
    fill_rounded_rect(ctx, tr, 4.0, col, is_sel ? 0.38 : (is_hov ? 0.34 : 0.22));
    if (tile.hatched) {
      const CGFloat cr = std::fmin(4.0, std::fmin(tr.size.width * 0.5, tr.size.height * 0.5));
      CGPathRef clip = cr > 0.0 ? CGPathCreateWithRoundedRect(tr, cr, cr, nullptr) : nullptr;
      CGContextSaveGState(ctx);
      if (clip != nullptr) { CGContextAddPath(ctx, clip); CGContextClip(ctx); CGPathRelease(clip); }
      else CGContextClipToRect(ctx, tr);
      set_chart_rgba(ctx, col, true, 0.38);
      CGContextSetLineWidth(ctx, 1.5);
      for (CGFloat off = -tr.size.height; off < tr.size.width + tr.size.height; off += 10.0) {
        CGContextMoveToPoint(ctx, tr.origin.x + off, CGRectGetMaxY(tr));
        CGContextAddLineToPoint(ctx, tr.origin.x + off + tr.size.height, tr.origin.y);
      }
      CGContextStrokePath(ctx);
      CGContextRestoreGState(ctx);
    }
    if (is_sel || is_hov) stroke_rounded_rect(ctx, tr, 4.0, is_sel ? 2.25 : 1.5, pal.focus, 1.0);
    else stroke_rounded_rect(ctx, tr, 4.0, 1.0, col, 0.75);
  }
}

void draw_heatmap(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                  CGRect bounds, CGRect plot, std::optional<ChartSelection> selected,
                  std::optional<ChartSelection> hovered) noexcept {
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
    const bool is_sel = cell.row <= UINT16_MAX && cell.col <= UINT16_MAX && selected.has_value() &&
                        selected->group_idx == static_cast<uint16_t>(cell.row) && selected->item_idx == static_cast<uint16_t>(cell.col);
    const bool is_hov = cell.row <= UINT16_MAX && cell.col <= UINT16_MAX && hovered.has_value() &&
                        hovered->group_idx == static_cast<uint16_t>(cell.row) && hovered->item_idx == static_cast<uint16_t>(cell.col);
    const uint32_t col = pal.color(cell.color_slot);
    fill_rounded_rect(ctx, cr, 4.0, col, is_sel ? 0.42 : (is_hov ? 0.36 : 0.28));
    stroke_rounded_rect(ctx, cr, 4.0, is_sel ? 2.25 : (is_hov ? 1.5 : 1.0), (is_sel || is_hov) ? pal.focus : col, (is_sel || is_hov) ? 1.0 : 0.8);
  }
  const size_t x_step = std::max<size_t>(1u, static_cast<size_t>(std::ceil(static_cast<double>(cols) / std::max(1.0, plot.size.width / 44.0))));
  for (size_t c = 0u; c < spec.x_labels.size() && c < cols; c += x_step) {
    if (spec.x_labels[c].empty()) continue;
    const CGFloat cx = plot.origin.x + static_cast<CGFloat>(c) * (cw + gap) + cw * 0.5;
    draw_label(ctx, spec.x_labels[c], CGPointMake(cx, CGRectGetMaxY(plot) + 9.0), 9.0, false, pal.text_muted, LabelAnchor::Center);
  }
  const size_t y_step = std::max<size_t>(1u, static_cast<size_t>(std::ceil(static_cast<double>(rows) / std::max(1.0, plot.size.height / 14.0))));
  for (size_t r = 0u; r < spec.y_labels.size() && r < rows; r += y_step) {
    if (spec.y_labels[r].empty()) continue;
    const CGFloat cy = plot.origin.y + static_cast<CGFloat>(r) * (ch + gap) + ch * 0.5;
    draw_label(ctx, spec.y_labels[r], CGPointMake(plot.origin.x - 5.0, cy), 9.0, false, pal.text_muted, LabelAnchor::Trailing);
  }
  draw_axis_titles(ctx, spec, pal, bounds, plot);
}

}  // namespace

bool render_chart_model(CGContextRef ctx, CGRect bounds, const ChartSpecModelView &spec,
                        const ChartPalette &palette, ChartRenderScratch &scratch, CGFloat corner_radius,
                        std::optional<ChartSelection> selected, std::optional<ChartSelection> hovered) noexcept {
  if (ctx == nullptr) return false;
  const CGFloat w = bounds.size.width, h = bounds.size.height;
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 1.0 || h <= 1.0) return false;

  CGContextSaveGState(ctx);
  if (std::isfinite(corner_radius) && corner_radius > 0.0) {
    const CGFloat cr = std::fmin(corner_radius, std::fmin(w * 0.5, h * 0.5));
    if (cr > 0.0) {
      CGPathRef clip = CGPathCreateWithRoundedRect(bounds, cr, cr, nullptr);
      if (clip != nullptr) { CGContextAddPath(ctx, clip); CGContextClip(ctx); CGPathRelease(clip); }
    }
  }
  fill_rounded_rect(ctx, bounds, std::fmin(6.0, std::fmin(w, h) * 0.5), palette.bg);
  const ChartFrame frame = compute_frame(spec, bounds);
  if (frame.legend_y) draw_legend(ctx, spec, palette, frame.plot.origin.x, *frame.legend_y, CGRectGetMaxX(bounds) - 8.0);
  switch (spec.kind) {
    case ChartKind::Bar:
    case ChartKind::StackedBar:
    case ChartKind::Composed:
      draw_bars(ctx, spec, palette, bounds, frame.plot, scratch, selected, hovered);
      if (spec.kind == ChartKind::Composed) draw_lines(ctx, spec, palette, bounds, frame.plot, scratch, selected, hovered);
      break;
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Sparkline:
      draw_lines(ctx, spec, palette, bounds, frame.plot, scratch, selected, hovered);
      break;
    case ChartKind::Pie:
    case ChartKind::Donut: {
      if (!spec.series.empty()) {
        const CGFloat cx = CGRectGetMidX(frame.plot), cy = CGRectGetMidY(frame.plot);
        const CGFloat r_out = std::max<CGFloat>(1.0, std::min(frame.plot.size.width, frame.plot.size.height) * 0.5 - 4.0);
        const double ratio = spec.has_pie_config ? spec.inner_radius_ratio : (spec.kind == ChartKind::Donut ? 0.58 : 0.0);
        const CGFloat r_in = r_out * std::clamp(ratio, 0.0, 0.95);
        double total = 0.0;
        size_t active = 0u;
        for (const auto &p : spec.series[0].points) if (std::isfinite(p.y) && p.y > 0.0f) { total += p.y; ++active; }
        const double pad_rad = active > 1u ? std::min(std::clamp<double>(spec.padding_angle, 0.0, 45.0) * (M_PI / 180.0), (M_PI * 2.0 / static_cast<double>(active)) * 0.45) : 0.0;
        double cur = -M_PI_2;
        for (size_t i = 0u; total > 0.0 && i < spec.series[0].points.size(); ++i) {
          const float v = spec.series[0].points[i].y;
          if (!std::isfinite(v) || v <= 0.0f) continue;
          const double sweep = (static_cast<double>(v) / total) * (M_PI * 2.0), hp = std::min(pad_rad * 0.5, sweep * 0.35);
          const double a0 = cur + hp, a1 = cur + sweep - hp;
          const bool is_sel = selected && selected->group_idx == 0u && selected->item_idx == i;
          const bool is_hov = hovered && hovered->group_idx == 0u && hovered->item_idx == i;
          const uint32_t col = palette.color(spec.series[0].points[i].color_slot.value_or(static_cast<ColorSlot>(i % 6u)));
          if (active == 1u && r_in > 0.5 && (a1 - a0) >= (M_PI * 2.0 - 1e-3)) {
            const CGRect ro = CGRectMake(cx - r_out, cy - r_out, r_out * 2.0, r_out * 2.0);
            const CGRect ri = CGRectMake(cx - r_in, cy - r_in, r_in * 2.0, r_in * 2.0);
            CGContextBeginPath(ctx); CGContextAddEllipseInRect(ctx, ro); CGContextAddEllipseInRect(ctx, ri);
            set_chart_rgba(ctx, col, false); CGContextEOFillPath(ctx);
            if (is_sel || is_hov) {
              set_chart_rgba(ctx, palette.focus, true); CGContextSetLineWidth(ctx, is_sel ? 2.25 : 1.5);
              CGContextStrokeEllipseInRect(ctx, ro); CGContextStrokeEllipseInRect(ctx, ri);
            }
          } else {
            const auto add_wedge = [&]() {
              CGContextBeginPath(ctx);
              if (r_in > 0.5) { CGContextAddArc(ctx, cx, cy, r_out, a0, a1, 0); CGContextAddArc(ctx, cx, cy, r_in, a1, a0, 1); }
              else { CGContextMoveToPoint(ctx, cx, cy); CGContextAddArc(ctx, cx, cy, r_out, a0, a1, 0); }
              CGContextClosePath(ctx);
            };
            add_wedge(); set_chart_rgba(ctx, col, false); CGContextFillPath(ctx);
            if (is_sel || is_hov) {
              add_wedge(); set_chart_rgba(ctx, palette.focus, true); CGContextSetLineWidth(ctx, is_sel ? 2.25 : 1.5); CGContextStrokePath(ctx);
            }
          }
          cur += sweep;
        }
        if (!spec.center_metric.empty()) draw_label(ctx, spec.center_metric, CGPointMake(cx, cy - (spec.center_label.empty() ? 0.0 : 6.0)), 10.0, true, palette.text, LabelAnchor::Center);
        if (!spec.center_label.empty()) draw_label(ctx, spec.center_label, CGPointMake(cx, cy + (spec.center_metric.empty() ? 0.0 : 8.0)), 9.0, false, palette.text_muted, LabelAnchor::Center);
      }
      break;
    }
    case ChartKind::Treemap: draw_treemap(ctx, spec, palette, frame.plot, scratch, selected, hovered); break;
    case ChartKind::Heatmap: draw_heatmap(ctx, spec, palette, bounds, frame.plot, selected, hovered); break;
  }
  CGContextRestoreGState(ctx);
  return true;
}

}  // namespace nv::charts::apple
