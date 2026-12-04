#import "NveAppleChartsRenderer.h"

#import <CoreText/CoreText.h>

#include <algorithm>
#include <cmath>
#include <optional>

namespace nve::charts::apple {

namespace {

inline CGColorSpaceRef srgb_space() noexcept {
  static CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  return cs;
}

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
  CGColorSpaceRef cs = srgb_space();
  if (font == nullptr || cs == nullptr) return 0.0;
  CFStringRef str = CFStringCreateWithBytes(
      kCFAllocatorDefault, reinterpret_cast<const UInt8 *>(text.data()),
      static_cast<CFIndex>(text.size()), kCFStringEncodingUTF8, false);
  if (str == nullptr) return 0.0;
  const CGFloat comps[4] = {
      static_cast<CGFloat>(rgba & 0xFFu) / 255.0,
      static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0,
  };
  CGColorRef color = CGColorCreate(cs, comps);
  CFDictionaryRef attrs = nullptr;
  if (color != nullptr) {
    const void *keys[2] = {kCTFontAttributeName, kCTForegroundColorAttributeName};
    const void *vals[2] = {font, color};
    attrs = CFDictionaryCreate(
        kCFAllocatorDefault, keys, vals, 2, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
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
  if (cr > 0.0) {
    CGPathRef p = CGPathCreateWithRoundedRect(r, cr, cr, nullptr);
    if (p != nullptr) { CGContextAddPath(ctx, p); CGContextFillPath(ctx); CGPathRelease(p); }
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
    if (p != nullptr) { CGContextAddPath(ctx, p); CGContextStrokePath(ctx); CGPathRelease(p); }
  } else {
    CGContextStrokeRect(ctx, r);
  }
}

struct ChartFrame {
  CGRect plot{};
  std::optional<CGFloat> legend_y;
};

ChartFrame compute_frame(const ChartSpecModelView &spec, CGRect bounds) noexcept {
  const CGFloat w = bounds.size.width, h = bounds.size.height;
  if (spec.kind == ChartKind::Sparkline) {
    const CGFloat pad = std::fmin(2.0, std::fmin(w * 0.1, h * 0.1));
    return {CGRectMake(bounds.origin.x + pad, bounds.origin.y + pad,
                       std::fmax(1.0, w - pad * 2.0), std::fmax(1.0, h - pad * 2.0)),
            std::nullopt};
  }
  const bool cartesian = spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar ||
                         spec.kind == ChartKind::Line || spec.kind == ChartKind::Area;
  const bool has_legend = spec.show_legend && !spec.series.empty() && cartesian;
  const CGFloat top = has_legend ? 26.0 : 12.0;
  std::optional<CGFloat> legend_y = has_legend ? std::optional<CGFloat>(bounds.origin.y + 13.0) : std::nullopt;
  CGFloat left = 10.0, right = 12.0, bottom = 10.0;
  if (spec.kind == ChartKind::Treemap) {
    left = right = bottom = 4.0;
  } else if (spec.kind == ChartKind::Heatmap) {
    left = (spec.y_labels.empty() ? 12.0 : 56.0) + (spec.y_title.empty() ? 0.0 : 14.0);
    bottom = (spec.x_labels.empty() ? 12.0 : 22.0) + (spec.x_title.empty() ? 0.0 : 14.0);
  } else if (spec.horizontal && (spec.kind == ChartKind::Bar || spec.kind == ChartKind::StackedBar)) {
    left = (spec.show_axes ? (spec.x_labels.empty() ? 40.0 : 64.0) : 12.0) +
           (spec.show_axes && !spec.y_title.empty() ? 14.0 : 0.0);
    right = 16.0;
    bottom = spec.show_axes ? (spec.x_title.empty() ? 22.0 : 34.0) : 10.0;
  } else if (spec.show_axes) {
    left = spec.y_title.empty() ? 44.0 : 58.0;
    bottom = spec.x_title.empty() ? 22.0 : 34.0;
  }
  return {CGRectMake(bounds.origin.x + left, bounds.origin.y + top,
                     std::fmax(1.0, w - left - right), std::fmax(1.0, h - top - bottom)),
          legend_y};
}

void draw_legend(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                 CGFloat start_x, CGFloat y, CGFloat max_x) noexcept {
  CGFloat cx = start_x;
  for (const auto &s : spec.series) {
    if (s.name.empty() || cx + 16.0 > max_x) continue;
    fill_rounded_rect(ctx, CGRectMake(cx, y - 4.0, 8.0, 8.0), 2.0, pal.color(s.color_slot));
    cx += 12.0;
    const CGFloat tw = draw_label(ctx, s.name, CGPointMake(cx, y), 10.0, true, pal.text_muted, LabelAnchor::Leading);
    cx += tw + 12.0;
  }
}

void draw_axis_titles(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                      CGRect bounds, CGRect plot) noexcept {
  if (!spec.x_title.empty()) {
    draw_label(ctx, spec.x_title, CGPointMake(CGRectGetMidX(plot), CGRectGetMaxY(bounds) - 7.0),
               9.0, false, pal.text_muted, LabelAnchor::Center);
  }
  if (!spec.y_title.empty()) {
    draw_label(ctx, spec.y_title, CGPointMake(bounds.origin.x + 8.0, CGRectGetMidY(plot)),
               9.0, false, pal.text_muted, LabelAnchor::Center, true);
  }
}

void draw_grid_and_axes(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                        CGRect bounds, CGRect plot, AxisDomain d, bool is_bar) noexcept {
  const bool horiz = spec.horizontal && is_bar;
  char tick_buf[32];
  for (int i = 0; i <= 4; ++i) {
    const CGFloat t = static_cast<CGFloat>(i) / 4.0;
    const double val = spec.y_scale == AxisScale::Log10
                           ? std::pow(10.0, std::log10(std::max(d.lo, 1e-12)) +
                                                static_cast<double>(t) *
                                                    (std::log10(std::max(d.hi, 1e-11)) - std::log10(std::max(d.lo, 1e-12))))
                           : d.lo + static_cast<double>(t) * (d.hi - d.lo);
    if (horiz) {
      const CGFloat x = plot.origin.x + t * plot.size.width;
      if (spec.show_grid) {
        set_chart_rgba(ctx, pal.grid, true);
        CGContextSetLineWidth(ctx, 1.0);
        CGContextMoveToPoint(ctx, x, plot.origin.y);
        CGContextAddLineToPoint(ctx, x, CGRectGetMaxY(plot));
        CGContextStrokePath(ctx);
      }
      if (spec.show_axes) {
        const std::string_view lbl = format_axis_value(spec.y_format, val, tick_buf, sizeof(tick_buf));
        draw_label(ctx, lbl, CGPointMake(x, CGRectGetMaxY(plot) + 9.0), 9.0, false, pal.text_muted, LabelAnchor::Center);
      }
    } else {
      const CGFloat y = CGRectGetMaxY(plot) - t * plot.size.height;
      if (spec.show_grid) {
        set_chart_rgba(ctx, pal.grid, true);
        CGContextSetLineWidth(ctx, 1.0);
        CGContextMoveToPoint(ctx, plot.origin.x, y);
        CGContextAddLineToPoint(ctx, CGRectGetMaxX(plot), y);
        CGContextStrokePath(ctx);
      }
      if (spec.show_axes) {
        const std::string_view lbl = format_axis_value(spec.y_format, val, tick_buf, sizeof(tick_buf));
        draw_label(ctx, lbl, CGPointMake(plot.origin.x - 5.0, y), 9.0, false, pal.text_muted, LabelAnchor::Trailing);
      }
    }
  }
  if (spec.show_axes) {
    const size_t cats = category_count(spec);
    if (horiz) {
      if (cats > 0u) {
        const CGFloat slot_h = plot.size.height / static_cast<CGFloat>(cats);
        const size_t step = std::max<size_t>(1u, static_cast<size_t>(std::ceil(static_cast<double>(cats) / std::max(1.0, plot.size.height / 14.0))));
        for (size_t ci = 0u; ci < cats && ci < spec.x_labels.size(); ci += step) {
          if (spec.x_labels[ci].empty()) continue;
          const CGFloat cy = plot.origin.y + (static_cast<CGFloat>(ci) + 0.5) * slot_h;
          draw_label(ctx, spec.x_labels[ci], CGPointMake(plot.origin.x - 5.0, cy), 9.0, false, pal.text_muted, LabelAnchor::Trailing);
        }
      }
    } else {
      set_chart_rgba(ctx, pal.axis, true);
      CGContextSetLineWidth(ctx, 1.0);
      CGContextMoveToPoint(ctx, plot.origin.x, CGRectGetMaxY(plot));
      CGContextAddLineToPoint(ctx, CGRectGetMaxX(plot), CGRectGetMaxY(plot));
      CGContextStrokePath(ctx);
      if (cats > 0u) {
        const size_t step = std::max<size_t>(1u, static_cast<size_t>(std::ceil(static_cast<double>(cats) / std::max(1.0, plot.size.width / 56.0))));
        for (size_t ci = 0u; ci < cats && ci < spec.x_labels.size(); ci += step) {
          if (spec.x_labels[ci].empty()) continue;
          const CGFloat cx = is_bar
                                 ? plot.origin.x + (static_cast<CGFloat>(ci) + 0.5) * (plot.size.width / static_cast<CGFloat>(cats))
                                 : (cats > 1u ? plot.origin.x + static_cast<CGFloat>(ci) / static_cast<CGFloat>(cats - 1u) * plot.size.width
                                              : CGRectGetMidX(plot));
          draw_label(ctx, spec.x_labels[ci], CGPointMake(cx, CGRectGetMaxY(plot) + 9.0), 9.0, false, pal.text_muted, LabelAnchor::Center);
        }
      }
    }
    draw_axis_titles(ctx, spec, pal, bounds, plot);
  }
}

void draw_refs(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
               CGRect plot, AxisDomain d, bool is_bar) noexcept {
  const bool horiz = spec.horizontal && is_bar;
  for (const auto &ref : spec.reference_lines) {
    if (ref.axis != kAxisY || !std::isfinite(ref.value)) continue;
    if (spec.y_scale == AxisScale::Log10 && ref.value <= 0.0f) continue;
    const CGFloat frac = static_cast<CGFloat>(map_axis_value(ref.value, d, spec.y_scale));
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
               CGRect bounds, CGRect plot) noexcept {
  const AxisDomain d = compute_domain(spec);
  draw_grid_and_axes(ctx, spec, pal, bounds, plot, d, true);
  const size_t cats = category_count(spec);
  const size_t n_series = spec.series.size();
  if (cats == 0u || n_series == 0u) { draw_refs(ctx, spec, pal, plot, d, true); return; }
  const bool stacked = spec.kind == ChartKind::StackedBar;
  const bool is_log = spec.y_scale == AxisScale::Log10;
  const CGFloat zero_frac = is_log ? 0.0 : static_cast<CGFloat>(map_axis_value(0.0, d, spec.y_scale));
  const CGFloat plot_max_x = CGRectGetMaxX(plot), plot_max_y = CGRectGetMaxY(plot);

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
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          if (is_log ? (v <= 0.0) : (v == 0.0)) continue;
          const double v0 = v >= 0.0 ? (is_log && pos == 0.0 ? d.lo : pos) : (neg + v);
          const double v1 = v >= 0.0 ? (pos + v) : neg;
          if (v >= 0.0) pos += v; else neg += v;
          const CGFloat x0 = plot.origin.x + static_cast<CGFloat>(map_axis_value(v0, d, spec.y_scale)) * plot.size.width;
          const CGFloat x1 = plot.origin.x + static_cast<CGFloat>(map_axis_value(v1, d, spec.y_scale)) * plot.size.width;
          const CGFloat bx = std::clamp(std::fmin(x0, x1), plot.origin.x, plot_max_x);
          const CGFloat bw = std::fmin(std::fmax(std::fabs(x1 - x0), 1.0), plot_max_x - bx);
          if (bw > 0.0) fill_rounded_rect(ctx, CGRectMake(bx, base_y, bw, avail_h), 3.0, pal.color(s.color_slot));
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
          CGFloat bx = zero_x, bw = 0.0;
          if (v >= 0.0) {
            bw = std::fmin(std::fmax(vx - zero_x, 2.0), plot_max_x - zero_x);
          } else {
            bw = std::fmin(std::fmax(zero_x - vx, 2.0), zero_x - plot.origin.x);
            bx = zero_x - bw;
          }
          if (bw > 0.0) {
            fill_rounded_rect(ctx, CGRectMake(bx, base_y + static_cast<CGFloat>(si) * (bar_h + gap), bw, bar_h),
                              3.0, pal.color(s.color_slot));
          }
        }
      }
    }
  } else {
    const CGFloat slot_w = plot.size.width / static_cast<CGFloat>(cats);
    const CGFloat pad_x = std::clamp(slot_w * 0.16, 2.0, 12.0);
    const CGFloat avail_w = std::fmax(slot_w - pad_x * 2.0, 2.0);
    const CGFloat zero_y = plot_max_y - zero_frac * plot.size.height;
    for (size_t ci = 0u; ci < cats; ++ci) {
      const CGFloat base_x = plot.origin.x + static_cast<CGFloat>(ci) * slot_w + pad_x;
      if (stacked) {
        double pos = 0.0, neg = 0.0;
        for (const auto &s : spec.series) {
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          if (is_log ? (v <= 0.0) : (v == 0.0)) continue;
          const double v0 = v >= 0.0 ? (is_log && pos == 0.0 ? d.lo : pos) : (neg + v);
          const double v1 = v >= 0.0 ? (pos + v) : neg;
          if (v >= 0.0) pos += v; else neg += v;
          const CGFloat y0 = plot_max_y - static_cast<CGFloat>(map_axis_value(v0, d, spec.y_scale)) * plot.size.height;
          const CGFloat y1 = plot_max_y - static_cast<CGFloat>(map_axis_value(v1, d, spec.y_scale)) * plot.size.height;
          const CGFloat y_hi = std::clamp(std::fmax(y0, y1), plot.origin.y, plot_max_y);
          const CGFloat bh = std::fmin(std::fmax(std::fabs(y1 - y0), 1.0), y_hi - plot.origin.y);
          if (bh > 0.0) fill_rounded_rect(ctx, CGRectMake(base_x, y_hi - bh, avail_w, bh), 3.0, pal.color(s.color_slot));
        }
      } else {
        const CGFloat gap = n_series > 1u ? 2.0 : 0.0;
        const CGFloat bar_w = std::fmax((avail_w - gap * static_cast<CGFloat>(n_series - 1u)) / static_cast<CGFloat>(n_series), 2.0);
        for (size_t si = 0u; si < n_series; ++si) {
          const auto &s = spec.series[si];
          if (ci >= s.points.size() || !std::isfinite(s.points[ci].y)) continue;
          const double v = s.points[ci].y;
          if (is_log ? (v <= 0.0) : (v == 0.0)) continue;
          const CGFloat vy = plot_max_y - static_cast<CGFloat>(map_axis_value(v, d, spec.y_scale)) * plot.size.height;
          CGFloat by = zero_y, bh = 0.0;
          if (v >= 0.0) {
            bh = std::fmin(std::fmax(zero_y - vy, 2.0), zero_y - plot.origin.y);
            by = zero_y - bh;
          } else {
            bh = std::fmin(std::fmax(vy - zero_y, 2.0), plot_max_y - zero_y);
          }
          if (bh > 0.0) {
            fill_rounded_rect(ctx, CGRectMake(base_x + static_cast<CGFloat>(si) * (bar_w + gap), by, bar_w, bh),
                              3.0, pal.color(s.color_slot));
          }
        }
      }
    }
  }
  draw_refs(ctx, spec, pal, plot, d, true);
}

void draw_lines(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                CGRect bounds, CGRect plot, ChartRenderScratch &scratch) noexcept {
  const AxisDomain d = compute_domain(spec);
  if (spec.kind != ChartKind::Sparkline) draw_grid_and_axes(ctx, spec, pal, bounds, plot, d, false);
  const size_t cats = category_count(spec);
  const CGFloat line_w = spec.kind == ChartKind::Sparkline ? 1.75 : 2.0;

  for (const auto &s : spec.series) {
    scratch.points.clear();
    for (size_t i = 0u; i < s.points.size(); ++i) {
      const float yv = s.points[i].y;
      if (!std::isfinite(yv) || (spec.y_scale == AxisScale::Log10 && yv <= 0.0f)) continue;
      const CGFloat x = cats > 1u
                            ? plot.origin.x + static_cast<CGFloat>(i) / static_cast<CGFloat>(cats - 1u) * plot.size.width
                            : CGRectGetMidX(plot);
      const CGFloat y = CGRectGetMaxY(plot) - static_cast<CGFloat>(map_axis_value(yv, d, spec.y_scale)) * plot.size.height;
      scratch.points.push_back(CGPointMake(x, y));
    }
    if (scratch.points.empty()) continue;
    const uint32_t col = pal.color(s.color_slot);
    if ((spec.kind == ChartKind::Area || s.area_fill) && scratch.points.size() >= 2u) {
      set_chart_rgba(ctx, col, false, 0.18);
      CGContextBeginPath(ctx);
      CGContextMoveToPoint(ctx, scratch.points.front().x, CGRectGetMaxY(plot));
      for (const CGPoint &p : scratch.points) CGContextAddLineToPoint(ctx, p.x, p.y);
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
      if (s.dashed) {
        const CGFloat dashes[2] = {5.0, 3.0};
        CGContextSetLineDash(ctx, 0.0, dashes, 2u);
      }
      CGContextBeginPath(ctx);
      CGContextMoveToPoint(ctx, scratch.points[0].x, scratch.points[0].y);
      for (size_t i = 1u; i < scratch.points.size(); ++i) CGContextAddLineToPoint(ctx, scratch.points[i].x, scratch.points[i].y);
      CGContextStrokePath(ctx);
      CGContextRestoreGState(ctx);
    } else {
      set_chart_rgba(ctx, col, false);
      CGContextFillEllipseInRect(ctx, CGRectMake(scratch.points[0].x - 3.0, scratch.points[0].y - 3.0, 6.0, 6.0));
    }
  }
  if (spec.kind != ChartKind::Sparkline) draw_refs(ctx, spec, pal, plot, d, false);
}

void draw_treemap(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                  CGRect plot, ChartRenderScratch &scratch,
                  std::optional<ChartSelection> selected) noexcept {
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
    fill_rounded_rect(ctx, gr, 5.0, pal.surface);
    stroke_rounded_rect(ctx, gr, 5.0, 1.0, pal.grid);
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
    const bool is_selected = tile.group_idx <= UINT16_MAX && tile.item_idx <= UINT16_MAX && selected.has_value() &&
                             selected->group_idx == static_cast<uint16_t>(tile.group_idx) &&
                             selected->item_idx == static_cast<uint16_t>(tile.item_idx);
    const uint32_t col = pal.color(tile.color_slot);
    fill_rounded_rect(ctx, tr, 4.0, col, is_selected ? 0.38 : 0.22);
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
    if (is_selected) {
      stroke_rounded_rect(ctx, tr, 4.0, 2.25, pal.focus, 1.0);
    } else {
      stroke_rounded_rect(ctx, tr, 4.0, 1.0, col, 0.75);
    }
  }
}

void draw_heatmap(CGContextRef ctx, const ChartSpecModelView &spec, const ChartPalette &pal,
                  CGRect bounds, CGRect plot, std::optional<ChartSelection> selected) noexcept {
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
    const bool is_selected = cell.row <= UINT16_MAX && cell.col <= UINT16_MAX && selected.has_value() &&
                             selected->group_idx == static_cast<uint16_t>(cell.row) &&
                             selected->item_idx == static_cast<uint16_t>(cell.col);
    const uint32_t col = pal.color(cell.color_slot);
    fill_rounded_rect(ctx, cr, 3.0, col, is_selected ? 0.42 : 0.28);
    if (is_selected) {
      stroke_rounded_rect(ctx, cr, 3.0, 2.25, pal.focus, 1.0);
    } else {
      stroke_rounded_rect(ctx, cr, 3.0, 1.0, col, 0.8);
    }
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
                        std::optional<ChartSelection> selected) noexcept {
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
  if (frame.legend_y) {
    draw_legend(ctx, spec, palette, frame.plot.origin.x, *frame.legend_y, CGRectGetMaxX(bounds) - 8.0);
  }
  switch (spec.kind) {
    case ChartKind::Bar:
    case ChartKind::StackedBar:
      draw_bars(ctx, spec, palette, bounds, frame.plot);
      break;
    case ChartKind::Line:
    case ChartKind::Area:
    case ChartKind::Sparkline:
      draw_lines(ctx, spec, palette, bounds, frame.plot, scratch);
      break;
    case ChartKind::Treemap:
      draw_treemap(ctx, spec, palette, frame.plot, scratch, selected);
      break;
    case ChartKind::Heatmap:
      draw_heatmap(ctx, spec, palette, bounds, frame.plot, selected);
      break;
  }
  CGContextRestoreGState(ctx);
  return true;
}

}  // namespace nve::charts::apple
