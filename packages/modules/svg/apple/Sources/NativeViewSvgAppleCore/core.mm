#import "nv/svg/apple/core.h"

#include <TargetConditionals.h>
#if !TARGET_OS_WATCH
#import <CoreImage/CoreImage.h>
#endif
#import <Foundation/Foundation.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <vector>

#include <nv/host/platform/apple_cg.h>
#include <nv/svg/filter.hpp>
#include <nv/svg/svg.hpp>

#if !__has_feature(objc_arc)
#error "core.mm requires ARC (-fobjc-arc)"
#endif

namespace {

#if !TARGET_OS_WATCH
CIContext *shared_ci_context() noexcept {
  static CIContext *ctx = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    CGColorSpaceRef srgb = nv_cg_srgb_space();
    NSDictionary *opts = @{
      kCIContextWorkingColorSpace : (__bridge id)srgb,
      kCIContextOutputColorSpace : (__bridge id)srgb,
    };
    ctx = [CIContext contextWithOptions:opts];
  });
  return ctx;
}
#endif

struct ShadingRampInfo {
  nv::svg::GradientPaint grad;
  CGFloat u_start = 0.0;
  CGFloat u_span = 1.0;
};

void eval_gradient_ramp(void *info, const CGFloat *in, CGFloat *out) noexcept {
  const auto *ramp = static_cast<const ShadingRampInfo *>(info);
  const auto &g = ramp->grad;
  const uint8_t n = g.stop_count;
  if (n == 0u) {
    out[0] = out[1] = out[2] = out[3] = 0.0;
    return;
  }
  CGFloat u = ramp->u_start + in[0] * ramp->u_span;
  if (g.spread == nv::svg::SpreadMethod::Repeat) {
    u = u - std::floor(u);
  } else if (g.spread == nv::svg::SpreadMethod::Reflect) {
    CGFloat m = std::fmod(u, 2.0);
    if (m < 0.0) m += 2.0;
    u = (m > 1.0) ? (2.0 - m) : m;
  } else {
    u = std::clamp(u, CGFloat(0.0), CGFloat(1.0));
  }
  const float uf = static_cast<float>(u);
  if (uf <= g.stops[0].offset || n == 1u) {
    const auto c = g.stops[0].color;
    out[0] = c.r / 255.0;
    out[1] = c.g / 255.0;
    out[2] = c.b / 255.0;
    out[3] = c.a / 255.0;
    return;
  }
  if (uf >= g.stops[n - 1u].offset) {
    const auto c = g.stops[n - 1u].color;
    out[0] = c.r / 255.0;
    out[1] = c.g / 255.0;
    out[2] = c.b / 255.0;
    out[3] = c.a / 255.0;
    return;
  }
  uint8_t hi = 1u;
  while (hi < n - 1u && g.stops[hi].offset < uf) ++hi;
  const auto &s0 = g.stops[hi - 1u];
  const auto &s1 = g.stops[hi];
  const float span = s1.offset - s0.offset;
  const CGFloat f = (span > 1e-6f) ? static_cast<CGFloat>((uf - s0.offset) / span) : 1.0;
  out[0] = (s0.color.r + (s1.color.r - s0.color.r) * f) / 255.0;
  out[1] = (s0.color.g + (s1.color.g - s0.color.g) * f) / 255.0;
  out[2] = (s0.color.b + (s1.color.b - s0.color.b) * f) / 255.0;
  out[3] = (s0.color.a + (s1.color.a - s0.color.a) * f) / 255.0;
}

void draw_cg_gradient(CGContextRef ctx, const nv::svg::GradientPaint &g) noexcept {
  if (!g.valid()) return;
  if (nv::svg::is_singular_affine(g.transform)) return;
  if (!g.transform.is_identity()) {
    CGContextConcatCTM(ctx, CGAffineTransformMake(g.transform.a, g.transform.b, g.transform.c, g.transform.d,
                                                  g.transform.e, g.transform.f));
  }

  CGColorSpaceRef space = nv_cg_srgb_space();
  const auto fill_last_stop = [&]() noexcept {
    const auto c = g.stops[g.stop_count - 1u].color;
    nv_cg_set_rgba(ctx, c.to_u32(), true);
    CGContextFillRect(ctx, CGContextGetClipBoundingBox(ctx));
  };

  if (nv::svg::is_degenerate_gradient(g)) {
    fill_last_stop();
    return;
  }

  if (g.spread == nv::svg::SpreadMethod::Pad) {
    std::array<CGFloat, nv::svg::kMaxGradientStops * 4u> comps{};
    std::array<CGFloat, nv::svg::kMaxGradientStops> locs{};
    for (uint8_t i = 0u; i < g.stop_count; ++i) {
      const auto &s = g.stops[i];
      locs[i] = static_cast<CGFloat>(s.offset);
      comps[size_t{i} * 4u + 0u] = s.color.r / 255.0;
      comps[size_t{i} * 4u + 1u] = s.color.g / 255.0;
      comps[size_t{i} * 4u + 2u] = s.color.b / 255.0;
      comps[size_t{i} * 4u + 3u] = s.color.a / 255.0;
    }
    CGGradientRef grad = CGGradientCreateWithColorComponents(space, comps.data(), locs.data(), g.stop_count);
    if (grad == nullptr) return;
    const CGGradientDrawingOptions opts =
        kCGGradientDrawsBeforeStartLocation | kCGGradientDrawsAfterEndLocation;
    if (g.kind == nv::svg::GradientKind::Linear) {
      CGContextDrawLinearGradient(ctx, grad, CGPointMake(g.x1, g.y1), CGPointMake(g.x2, g.y2), opts);
    } else {
      CGContextDrawRadialGradient(ctx, grad, CGPointMake(g.fx, g.fy), g.fr, CGPointMake(g.cx, g.cy), g.r, opts);
    }
    CGGradientRelease(grad);
    return;
  }

  // SpreadMethod::Reflect / Repeat via CoreGraphics vector CGShading.
  const CGRect clip = CGContextGetClipBoundingBox(ctx);
  if (CGRectIsEmpty(clip) || CGRectIsNull(clip)) return;
  ShadingRampInfo ramp{g, 0.0, 1.0};
  const CGFloat domain[2] = {0.0, 1.0};
  const CGFloat range[8] = {0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0};
  const CGFunctionCallbacks cbs = {0u, &eval_gradient_ramp, nullptr};
  CGShadingRef shading = nullptr;

  if (g.kind == nv::svg::GradientKind::Linear) {
    const CGFloat dx = static_cast<CGFloat>(g.x2 - g.x1);
    const CGFloat dy = static_cast<CGFloat>(g.y2 - g.y1);
    const CGFloat len2 = dx * dx + dy * dy;
    if (len2 <= 1e-12) {
      fill_last_stop();
      return;
    }
    const CGPoint corners[4] = {
        CGPointMake(CGRectGetMinX(clip), CGRectGetMinY(clip)),
        CGPointMake(CGRectGetMaxX(clip), CGRectGetMinY(clip)),
        CGPointMake(CGRectGetMinX(clip), CGRectGetMaxY(clip)),
        CGPointMake(CGRectGetMaxX(clip), CGRectGetMaxY(clip)),
    };
    CGFloat u_min = 0.0, u_max = 1.0;
    for (const CGPoint &pt : corners) {
      const CGFloat u = ((pt.x - g.x1) * dx + (pt.y - g.y1) * dy) / len2;
      u_min = std::min(u_min, u);
      u_max = std::max(u_max, u);
    }
    const CGFloat k_lo = std::clamp(std::floor(u_min), CGFloat(-32.0), CGFloat(0.0));
    const CGFloat k_hi = std::clamp(std::ceil(u_max), CGFloat(1.0), CGFloat(32.0));
    ramp.u_start = k_lo;
    ramp.u_span = std::max(CGFloat(1.0), k_hi - k_lo);
    CGFunctionRef fn = CGFunctionCreate(&ramp, 1u, domain, 4u, range, &cbs);
    if (fn == nullptr) return;
    const CGPoint start = CGPointMake(g.x1 + k_lo * dx, g.y1 + k_lo * dy);
    const CGPoint end = CGPointMake(g.x1 + k_hi * dx, g.y1 + k_hi * dy);
    shading = CGShadingCreateAxial(space, start, end, fn, true, true);
    CGFunctionRelease(fn);
  } else {
    const CGFloat dr = static_cast<CGFloat>(g.r) - static_cast<CGFloat>(g.fr);
    const CGFloat dcx = static_cast<CGFloat>(g.cx) - static_cast<CGFloat>(g.fx);
    const CGFloat dcy = static_cast<CGFloat>(g.cy) - static_cast<CGFloat>(g.fy);
    const CGFloat corners_x[2] = {CGRectGetMinX(clip), CGRectGetMaxX(clip)};
    const CGFloat corners_y[2] = {CGRectGetMinY(clip), CGRectGetMaxY(clip)};
    CGFloat max_dist = 1e-3;
    for (CGFloat x : corners_x) {
      for (CGFloat y : corners_y) {
        max_dist = std::max(max_dist, std::hypot(x - g.cx, y - g.cy));
        max_dist = std::max(max_dist, std::hypot(x - g.fx, y - g.fy));
      }
    }
    CGFloat k_lo = 0.0;
    CGFloat k_hi = 1.0;
    if (dr > 1e-6) {
      const CGFloat denom = std::max(dr, CGFloat(1e-3));
      k_lo = (g.fr > 0.0f) ? std::clamp(-static_cast<CGFloat>(g.fr) / denom, CGFloat(-32.0), CGFloat(0.0)) : 0.0;
      k_hi = std::clamp(std::ceil(max_dist / denom) + CGFloat(1.0), CGFloat(1.0), CGFloat(32.0));
    } else if (dr < -1e-6) {
      const CGFloat denom = std::max(-dr, CGFloat(1e-3));
      k_lo = std::clamp(-(std::ceil(max_dist / denom) + CGFloat(1.0)), CGFloat(-32.0), CGFloat(0.0));
      k_hi = std::clamp(static_cast<CGFloat>(g.fr) / denom, CGFloat(1.0), CGFloat(32.0));
    } else {
      const CGFloat denom = std::max(std::hypot(dcx, dcy), CGFloat(1e-3));
      k_lo = std::clamp(-(std::ceil(max_dist / denom) + CGFloat(1.0)), CGFloat(-32.0), CGFloat(0.0));
      k_hi = std::clamp(std::ceil(max_dist / denom) + CGFloat(1.0), CGFloat(1.0), CGFloat(32.0));
    }
    ramp.u_start = k_lo;
    ramp.u_span = std::max(CGFloat(1e-6), k_hi - k_lo);
    CGFunctionRef fn = CGFunctionCreate(&ramp, 1u, domain, 4u, range, &cbs);
    if (fn == nullptr) return;
    const CGPoint start_c = CGPointMake(g.fx + k_lo * dcx, g.fy + k_lo * dcy);
    const CGFloat start_r = std::max(CGFloat(0.0), static_cast<CGFloat>(g.fr) + k_lo * dr);
    const CGPoint end_c = CGPointMake(g.fx + k_hi * dcx, g.fy + k_hi * dcy);
    const CGFloat end_r = std::max(CGFloat(0.0), static_cast<CGFloat>(g.fr) + k_hi * dr);
    shading = CGShadingCreateRadial(space, start_c, start_r, end_c, end_r, fn, true, true);
    CGFunctionRelease(fn);
  }

  if (shading != nullptr) {
    CGContextDrawShading(ctx, shading);
    CGShadingRelease(shading);
  }
}

void apply_stroke_state(CGContextRef ctx, const nv::svg::ShapePaint &p) noexcept {
  CGContextSetLineWidth(ctx, p.stroke_width);
  const CGLineCap cap = p.stroke_cap == nv::svg::StrokeCap::Butt
                            ? kCGLineCapButt
                            : (p.stroke_cap == nv::svg::StrokeCap::Square ? kCGLineCapSquare : kCGLineCapRound);
  const CGLineJoin join = p.stroke_join == nv::svg::StrokeJoin::Miter
                              ? kCGLineJoinMiter
                              : (p.stroke_join == nv::svg::StrokeJoin::Bevel ? kCGLineJoinBevel : kCGLineJoinRound);
  CGContextSetLineCap(ctx, cap);
  CGContextSetLineJoin(ctx, join);
  if (p.dash.active()) {
    std::array<CGFloat, nv::svg::kMaxDashIntervals> lengths{};
    for (uint8_t i = 0u; i < p.dash.count; ++i) {
      lengths[i] = static_cast<CGFloat>(p.dash.intervals[i]);
    }
    CGContextSetLineDash(ctx, static_cast<CGFloat>(p.dash.offset), lengths.data(), p.dash.count);
  } else {
    CGContextSetLineDash(ctx, 0.0, nullptr, 0u);
  }
}

struct LayerFrame {
  nv::svg::LayerSpec spec{};
  CGContextRef parent_ctx = nullptr;
  CGContextRef offscreen_ctx = nullptr;
  CGFloat pad_x = 0.0;
  CGFloat pad_y = 0.0;
  int width_px = 0;
  int height_px = 0;
  bool transparency_layer = false;
};

struct CoreGraphicsPathBackend {
  CGContextRef ctx;
  CGRect bounds;
  nv::svg::Transform xform{};
  CGFloat base_sx = 1.0;
  CGFloat base_sy = 1.0;
  std::vector<LayerFrame> layers;

  ~CoreGraphicsPathBackend() noexcept {
    while (!layers.empty()) {
      LayerFrame frame = layers.back();
      layers.pop_back();
      if (frame.offscreen_ctx != nullptr) {
        CGContextRelease(frame.offscreen_ctx);
        ctx = frame.parent_ctx;
      } else if (frame.transparency_layer) {
        CGContextEndTransparencyLayer(ctx);
        CGContextRestoreGState(ctx);
      }
    }
  }

  void transform(const nv::svg::Transform &t) noexcept {
    xform = t;
    CGContextSaveGState(ctx);
    const CGAffineTransform base = CGContextGetCTM(ctx);
    const CGFloat sx = std::hypot(base.a, base.b);
    const CGFloat sy = std::hypot(base.c, base.d);
    base_sx = (std::isfinite(sx) && sx > 0.01) ? std::clamp(sx, CGFloat(0.25), CGFloat(8.0)) : 1.0;
    base_sy = (std::isfinite(sy) && sy > 0.01) ? std::clamp(sy, CGFloat(0.25), CGFloat(8.0)) : 1.0;

    CGContextSetAllowsAntialiasing(ctx, true);
    CGContextSetShouldAntialias(ctx, true);
    CGContextClipToRect(ctx, bounds);
    CGColorSpaceRef space = nv_cg_srgb_space();
    CGContextSetFillColorSpace(ctx, space);
    CGContextSetStrokeColorSpace(ctx, space);
    CGContextSetLineCap(ctx, kCGLineCapRound);
    CGContextSetLineJoin(ctx, kCGLineJoinRound);
    CGContextTranslateCTM(ctx, bounds.origin.x + t.tx, bounds.origin.y + t.ty);
    CGContextScaleCTM(ctx, t.mirror ? -t.scale : t.scale, t.scale);
    CGContextBeginPath(ctx);
  }

  void move_to(float x, float y) noexcept { CGContextMoveToPoint(ctx, x, y); }
  void line_to(float x, float y) noexcept { CGContextAddLineToPoint(ctx, x, y); }
  void quad_to(float cx, float cy, float x, float y) noexcept {
    CGContextAddQuadCurveToPoint(ctx, cx, cy, x, y);
  }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) noexcept {
    CGContextAddCurveToPoint(ctx, c1x, c1y, c2x, c2y, x, y);
  }
  void close() noexcept { CGContextClosePath(ctx); }

  void paint(const nv::svg::ShapePaint &p) noexcept {
    if (!p.fill_gradient && !p.stroke_gradient) {
      if (p.fill) nv_cg_set_rgba(ctx, p.fill->to_u32(), true);
      if (p.stroke) {
        nv_cg_set_rgba(ctx, p.stroke->to_u32(), false);
        apply_stroke_state(ctx, p);
      }
      const bool has_fill = p.fill.has_value();
      const bool has_stroke = p.stroke.has_value();
      CGContextDrawPath(
          ctx, !has_fill
                   ? kCGPathStroke
                   : (has_stroke ? (p.even_odd ? kCGPathEOFillStroke : kCGPathFillStroke)
                                 : (p.even_odd ? kCGPathEOFill : kCGPathFill)));
      return;
    }

    CGPathRef saved = CGContextCopyPath(ctx);
    CGContextBeginPath(ctx);
    if (saved == nullptr) return;

    if (p.fill) {
      CGContextAddPath(ctx, saved);
      nv_cg_set_rgba(ctx, p.fill->to_u32(), true);
      CGContextDrawPath(ctx, p.even_odd ? kCGPathEOFill : kCGPathFill);
    } else if (p.fill_gradient) {
      CGContextSaveGState(ctx);
      CGContextAddPath(ctx, saved);
      if (p.even_odd) {
        CGContextEOClip(ctx);
      } else {
        CGContextClip(ctx);
      }
      draw_cg_gradient(ctx, *p.fill_gradient);
      CGContextRestoreGState(ctx);
    }

    if (p.stroke) {
      CGContextAddPath(ctx, saved);
      apply_stroke_state(ctx, p);
      nv_cg_set_rgba(ctx, p.stroke->to_u32(), false);
      CGContextDrawPath(ctx, kCGPathStroke);
    } else if (p.stroke_gradient) {
      CGContextSaveGState(ctx);
      CGContextAddPath(ctx, saved);
      apply_stroke_state(ctx, p);
      CGContextReplacePathWithStrokedPath(ctx);
      CGContextClip(ctx);
      draw_cg_gradient(ctx, *p.stroke_gradient);
      CGContextRestoreGState(ctx);
    }

    CGPathRelease(saved);
    CGContextBeginPath(ctx);
  }

  void reset() noexcept { CGContextBeginPath(ctx); }

  void push_clip(bool even_odd) noexcept {
    CGContextSaveGState(ctx);
    if (even_odd) {
      CGContextEOClip(ctx);
    } else {
      CGContextClip(ctx);
    }
    CGContextBeginPath(ctx);
  }

  void pop_clip() noexcept {
    CGContextRestoreGState(ctx);
    CGContextBeginPath(ctx);
  }

  void push_layer(const nv::svg::LayerSpec &spec) noexcept {
    if (!spec.has_blur() && !spec.has_shadow() && !spec.has_morphology()) {
      CGContextSaveGState(ctx);
      CGContextSetAlpha(ctx, std::clamp(static_cast<CGFloat>(spec.opacity), CGFloat(0.0), CGFloat(1.0)));
      CGContextBeginTransparencyLayer(ctx, nullptr);
      layers.push_back(LayerFrame{spec, ctx, nullptr, 0.0, 0.0, 0, 0, true});
      return;
    }

    const nv::svg::filter::LayerBounds lb = nv::svg::filter::compute_layer_bounds(
        spec, static_cast<double>(bounds.size.width), static_cast<double>(bounds.size.height),
        static_cast<double>(base_sx), static_cast<double>(base_sy), xform.scale);
    const CGFloat pad_x = static_cast<CGFloat>(lb.pad_px_x) / base_sx;
    const CGFloat pad_y = static_cast<CGFloat>(lb.pad_px_y) / base_sy;
    const int w_px = lb.width_px;
    const int h_px = lb.height_px;
    CGColorSpaceRef space = nv_cg_srgb_space();
    CGContextRef off = CGBitmapContextCreate(
        nullptr, static_cast<size_t>(w_px), static_cast<size_t>(h_px), 8u, static_cast<size_t>(w_px) * 4u, space,
        static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrder32Big));
    if (off == nullptr) {
      CGContextSaveGState(ctx);
      CGContextSetAlpha(ctx, std::clamp(static_cast<CGFloat>(spec.opacity), CGFloat(0.0), CGFloat(1.0)));
      CGContextBeginTransparencyLayer(ctx, nullptr);
      layers.push_back(LayerFrame{spec, ctx, nullptr, 0.0, 0.0, 0, 0, true});
      return;
    }

    CGContextSetAllowsAntialiasing(off, true);
    CGContextSetShouldAntialias(off, true);
    CGContextSetFillColorSpace(off, space);
    CGContextSetStrokeColorSpace(off, space);
    CGContextSetLineCap(off, kCGLineCapRound);
    CGContextSetLineJoin(off, kCGLineJoinRound);
    // Flip offscreen bitmap to top-down row order so SVG +y matches visual downward across all hosts.
    CGContextTranslateCTM(off, 0.0, static_cast<CGFloat>(h_px));
    CGContextScaleCTM(off, base_sx, -base_sy);
    CGContextTranslateCTM(off, pad_x + xform.tx, pad_y + xform.ty);
    CGContextScaleCTM(off, xform.mirror ? -xform.scale : xform.scale, xform.scale);
    CGContextBeginPath(off);

    layers.push_back(LayerFrame{spec, ctx, off, pad_x, pad_y, w_px, h_px, false});
    ctx = off;
  }

  void pop_layer() noexcept {
    if (layers.empty()) return;
    LayerFrame frame = layers.back();
    layers.pop_back();
    if (frame.transparency_layer || frame.offscreen_ctx == nullptr) {
      CGContextEndTransparencyLayer(ctx);
      CGContextRestoreGState(ctx);
      return;
    }

    auto *raw_bytes = static_cast<uint8_t *>(CGBitmapContextGetData(frame.offscreen_ctx));
    const int stride = static_cast<int>(CGBitmapContextGetBytesPerRow(frame.offscreen_ctx));
    const double dev_scale = static_cast<double>(xform.scale) * static_cast<double>(std::max(base_sx, base_sy));
    if (frame.spec.has_morphology()) {
      const float rx_px = nv::svg::filter::clamp_morph_px(frame.spec.morph_rx, static_cast<double>(xform.scale) * static_cast<double>(base_sx));
      const float ry_px = nv::svg::filter::clamp_morph_px(frame.spec.morph_ry, static_cast<double>(xform.scale) * static_cast<double>(base_sy));
      nv::svg::filter::morph_rgba8_premul(raw_bytes, frame.width_px, frame.height_px, stride, frame.spec.morph_op, rx_px, ry_px);
    }

#if TARGET_OS_WATCH
    if (frame.spec.has_blur()) {
      nv::svg::filter::blur_rgba8_premul(raw_bytes, frame.width_px, frame.height_px, stride,
                                         nv::svg::filter::clamp_sigma_px(frame.spec.blur_sigma, dev_scale));
    }
    if (frame.spec.has_shadow() && raw_bytes != nullptr && stride >= frame.width_px * 4) {
      std::vector<uint8_t> shadow_buf(static_cast<size_t>(frame.height_px) * static_cast<size_t>(stride), 0u);
      const double max_shift = static_cast<double>(nv::svg::filter::kMaxLayerDim) * 2.0;
      const double raw_dx = static_cast<double>(frame.spec.shadow_dx) *
                            static_cast<double>(xform.mirror ? -xform.scale : xform.scale) * static_cast<double>(base_sx);
      // CGBitmapContext rows are flipped to top-down, so SVG downward +dy shifts downward in row index.
      const double raw_dy = static_cast<double>(frame.spec.shadow_dy) * static_cast<double>(xform.scale) * static_cast<double>(base_sy);
      const float dx_px = std::isfinite(raw_dx) ? static_cast<float>(std::clamp(raw_dx, -max_shift, max_shift)) : 0.0f;
      const float dy_px = std::isfinite(raw_dy) ? static_cast<float>(std::clamp(raw_dy, -max_shift, max_shift)) : 0.0f;
      const float spread_px =
          std::copysign(nv::svg::filter::clamp_morph_px(std::fabs(frame.spec.shadow_spread), dev_scale), frame.spec.shadow_spread);
      nv::svg::filter::drop_shadow_rgba8_premul(
          raw_bytes, stride, shadow_buf.data(), stride, frame.width_px, frame.height_px, dx_px, dy_px,
          nv::svg::filter::clamp_sigma_px(frame.spec.shadow_sigma, dev_scale), frame.spec.shadow_color, spread_px);
      nv::svg::filter::source_over_rgba8_premul(raw_bytes, stride, shadow_buf.data(), stride, frame.width_px, frame.height_px);
      std::copy(shadow_buf.begin(), shadow_buf.end(), raw_bytes);
    }
    CGImageRef final_img = CGBitmapContextCreateImage(frame.offscreen_ctx);
    CGContextRelease(frame.offscreen_ctx);
    ctx = frame.parent_ctx;
    if (final_img == nullptr) return;
#else
    CGImageRef raw_img = CGBitmapContextCreateImage(frame.offscreen_ctx);
    CGContextRelease(frame.offscreen_ctx);
    ctx = frame.parent_ctx;
    if (raw_img == nullptr) return;

    CGImageRef final_img = nullptr;
    @autoreleasepool {
      CGColorSpaceRef srgb = nv_cg_srgb_space();
      CIImage *ci = [CIImage imageWithCGImage:raw_img];

      if (frame.spec.has_blur()) {
        const CGFloat radius = static_cast<CGFloat>(nv::svg::filter::clamp_sigma_px(frame.spec.blur_sigma, dev_scale));
        if (radius > 0.05) {
          ci = [ci imageByApplyingFilter:@"CIGaussianBlur" withInputParameters:@{kCIInputRadiusKey : @(radius)}];
        }
      }

      if (frame.spec.has_shadow()) {
        const auto sc = frame.spec.shadow_color;
        CIColor *ci_color = [CIColor colorWithRed:sc.r / 255.0
                                            green:sc.g / 255.0
                                             blue:sc.b / 255.0
                                            alpha:sc.a / 255.0
                                       colorSpace:srgb];
        CIImage *flood = [CIImage imageWithColor:ci_color];
        CIImage *shadow =
            [flood imageByApplyingFilter:@"CISourceInCompositing" withInputParameters:@{kCIInputBackgroundImageKey : ci}];
        if (std::isfinite(frame.spec.shadow_spread) && frame.spec.shadow_spread != 0.0f) {
          const CGFloat sp_radius = static_cast<CGFloat>(
              nv::svg::filter::clamp_morph_px(std::fabs(frame.spec.shadow_spread), dev_scale));
          const NSInteger rect_dim = 2 * static_cast<NSInteger>(std::lround(sp_radius)) + 1;
          if (rect_dim >= 3) {
            NSString *morph_name =
                frame.spec.shadow_spread > 0.0f ? @"CIMorphologyRectangleMaximum" : @"CIMorphologyRectangleMinimum";
            shadow = [shadow imageByApplyingFilter:morph_name
                               withInputParameters:@{@"inputWidth" : @(rect_dim), @"inputHeight" : @(rect_dim)}];
          }
        }
        const CGFloat sh_radius =
            static_cast<CGFloat>(nv::svg::filter::clamp_sigma_px(frame.spec.shadow_sigma, dev_scale));
        if (sh_radius > 0.05) {
          shadow =
              [shadow imageByApplyingFilter:@"CIGaussianBlur" withInputParameters:@{kCIInputRadiusKey : @(sh_radius)}];
        }
        const double max_shift = static_cast<double>(nv::svg::filter::kMaxLayerDim) * 2.0;
        const double raw_dx = static_cast<double>(frame.spec.shadow_dx) *
                              static_cast<double>(xform.mirror ? -xform.scale : xform.scale) *
                              static_cast<double>(base_sx);
        // CIImage Y points upward, so SVG downward +dy translates by -dy in CIImage space.
        const double raw_dy = -static_cast<double>(frame.spec.shadow_dy) * static_cast<double>(xform.scale) *
                              static_cast<double>(base_sy);
        const CGFloat dx_px = std::isfinite(raw_dx) ? static_cast<CGFloat>(std::clamp(raw_dx, -max_shift, max_shift)) : 0.0;
        const CGFloat dy_px = std::isfinite(raw_dy) ? static_cast<CGFloat>(std::clamp(raw_dy, -max_shift, max_shift)) : 0.0;
        shadow = [shadow imageByApplyingTransform:CGAffineTransformMakeTranslation(dx_px, dy_px)];
        ci = [ci imageByApplyingFilter:@"CISourceOverCompositing"
                   withInputParameters:@{kCIInputBackgroundImageKey : shadow}];
      }

      const CGRect img_rect = CGRectMake(0.0, 0.0, static_cast<CGFloat>(frame.width_px),
                                         static_cast<CGFloat>(frame.height_px));
      final_img = [shared_ci_context() createCGImage:ci fromRect:img_rect format:kCIFormatRGBA8 colorSpace:srgb];
    }
    CGImageRelease(raw_img);
    if (final_img == nullptr) return;
#endif

    CGContextSaveGState(ctx);
    // Undo viewBox transform to return to bounds-relative space (origin at bounds.origin).
    CGContextScaleCTM(ctx, xform.mirror ? (-1.0 / xform.scale) : (1.0 / xform.scale), 1.0 / xform.scale);
    CGContextTranslateCTM(ctx, -xform.tx, -xform.ty);
    CGContextSetAlpha(ctx, std::clamp(static_cast<CGFloat>(frame.spec.opacity), CGFloat(0.0), CGFloat(1.0)));
    const CGFloat dest_w = static_cast<CGFloat>(frame.width_px) / base_sx;
    const CGFloat dest_h = static_cast<CGFloat>(frame.height_px) / base_sy;
    CGContextTranslateCTM(ctx, -frame.pad_x, -frame.pad_y + dest_h);
    CGContextScaleCTM(ctx, 1.0, -1.0);
    CGContextDrawImage(ctx, CGRectMake(0.0, 0.0, dest_w, dest_h), final_img);
    CGContextRestoreGState(ctx);
    CGImageRelease(final_img);
  }
};

}  // namespace

uint32_t nv_apple_cg_svg_resolve_paint(uint32_t untinted, bool current_color, bool has_tint, uint32_t tint) {
  return nv::svg::resolve_paint(nv::svg::SvgColor::from_u32(untinted), current_color,
                                has_tint ? std::optional<uint32_t>(tint) : std::nullopt)
      .to_u32();
}

bool nv_apple_cg_svg_view_box_transform(float vb_x, float vb_y, float vb_w, float vb_h, float dst_w, float dst_h,
                                        float * _Nullable out_scale, float * _Nullable out_tx,
                                        float * _Nullable out_ty) {
  if (!std::isfinite(vb_x) || !std::isfinite(vb_y) || !std::isfinite(vb_w) || !std::isfinite(vb_h)) {
    return false;
  }
  nv::svg::picture::Header h{};
  h.view_box_x = vb_x;
  h.view_box_y = vb_y;
  h.view_box_width = vb_w;
  h.view_box_height = vb_h;
  const std::optional<nv::svg::Transform> t = nv::svg::view_box_transform(h, dst_w, dst_h);
  if (!t) return false;
  if (out_scale != nullptr) *out_scale = t->scale;
  if (out_tx != nullptr) *out_tx = t->tx;
  if (out_ty != nullptr) *out_ty = t->ty;
  return true;
}

bool nv_apple_cg_svg_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, const uint8_t * _Nullable bytes,
                                  size_t byte_len, bool has_tint, uint32_t tint_rgba, bool mirror_horizontal) {
  if (ctx == nullptr || bytes == nullptr || !std::isfinite(bounds.origin.x) || !std::isfinite(bounds.origin.y) ||
      !std::isfinite(bounds.size.width) || !std::isfinite(bounds.size.height)) {
    return false;
  }
  CoreGraphicsPathBackend backend{ctx, bounds, {}, 1.0, 1.0, {}};
  const std::optional<uint32_t> tint = has_tint ? std::optional<uint32_t>(tint_rgba) : std::nullopt;
  if (!nv::svg::draw_picture(std::span<const uint8_t>(bytes, byte_len), static_cast<float>(bounds.size.width),
                             static_cast<float>(bounds.size.height), tint, backend, mirror_horizontal)) {
    return false;
  }
  CGContextBeginPath(ctx);
  CGContextRestoreGState(ctx);
  return true;
}

bool nv_apple_cg_svg_render_words(CGContextRef _Nullable ctx, CGRect bounds, const uint32_t * _Nullable words,
                                  size_t word_count, bool has_tint, uint32_t tint_rgba, bool mirror_horizontal) {
  return word_count <= SIZE_MAX / 4u &&
         nv_apple_cg_svg_render_bytes(ctx, bounds, reinterpret_cast<const uint8_t *>(words), word_count * 4u,
                                      has_tint, tint_rgba, mirror_horizontal);
}
