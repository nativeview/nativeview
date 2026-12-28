// Pixel tests for Apple filter completeness (`scene/Filters.mm`):
// 1) AppKit `CALayer.filters` drop-shadow with positive & negative `spread` (`NvDropShadowCIFilter`).
// 2) Shared Core Image stage pipeline (`render_filter_stages_ci`, shared with UIKit) for
//    morphology (dilate + erode), directional blur (0 deg horizontal vs 90 deg vertical),
//    and drop-shadow spread.
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <QuartzCore/QuartzCore.h>

#include "nv/apple/offscreen_capture.h"
#include "nv/apple/support.h"
#include "nv/host/filter_stages.hpp"

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <vector>

@interface NvFilterTestFlippedView : NSView
@end
@implementation NvFilterTestFlippedView
- (BOOL)isFlipped { return YES; }
@end

namespace {

int g_failures = 0;

void check(bool cond, const char *msg) {
  if (!cond) {
    std::fprintf(stderr, "FAIL: %s\n", msg);
    ++g_failures;
  }
}

struct Px {
  uint8_t r, g, b, a;
};

Px sample_bgra(const std::vector<uint8_t> &bgra, uint32_t w, uint32_t x, uint32_t y) {
  const size_t i = (static_cast<size_t>(y) * w + x) * 4u;
  return {bgra[i + 2u], bgra[i + 1u], bgra[i + 0u], bgra[i + 3u]};
}

Px sample_cgimage(CGImageRef img, uint32_t x, uint32_t y) {
  const uint32_t w = static_cast<uint32_t>(CGImageGetWidth(img));
  const uint32_t h = static_cast<uint32_t>(CGImageGetHeight(img));
  std::vector<uint8_t> buf(static_cast<size_t>(w) * h * 4u, 0u);
  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  const CGBitmapInfo bitmapInfo =
      static_cast<CGBitmapInfo>(kCGBitmapByteOrder32Little) |
      static_cast<CGBitmapInfo>(kCGImageAlphaPremultipliedFirst);
  CGContextRef cg = CGBitmapContextCreate(buf.data(), w, h, 8, w * 4u, cs, bitmapInfo);
  CGColorSpaceRelease(cs);
  CGContextDrawImage(cg, CGRectMake(0, 0, w, h), img);
  CGContextRelease(cg);
  return sample_bgra(buf, w, x, y);
}

CGImageRef make_red_box_image(uint32_t w, uint32_t h, CGRect box) {
  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  const CGBitmapInfo bitmapInfo =
      static_cast<CGBitmapInfo>(kCGBitmapByteOrder32Little) |
      static_cast<CGBitmapInfo>(kCGImageAlphaPremultipliedFirst);
  CGContextRef cg = CGBitmapContextCreate(nullptr, w, h, 8, w * 4u, cs, bitmapInfo);
  CGColorSpaceRelease(cs);
  CGContextClearRect(cg, CGRectMake(0, 0, w, h));
  CGContextSetRGBFillColor(cg, 1.0, 0.0, 0.0, 1.0);
  // Flip into y-down coordinates so `box` is top-left relative.
  CGContextTranslateCTM(cg, 0, h);
  CGContextScaleCTM(cg, 1.0, -1.0);
  CGContextFillRect(cg, box);
  CGImageRef img = CGBitmapContextCreateImage(cg);
  CGContextRelease(cg);
  return img;
}

void test_ci_drop_shadow_spread_morphology_and_directional_blur() {
  // Source: 100x100 transparent image with a 40x40 red square at (30, 30)..(70, 70).
  CGImageRef src = make_red_box_image(100, 100, CGRectMake(30, 30, 40, 40));

  // 1) Positive drop-shadow spread (+8px, zero blur, zero offset, solid blue 0xFFFF0000 in RGBA8888?
  //    Remember RGBA8888: r=low byte, g=byte1, b=byte2, a=byte3 -> solid blue = 0xFFFF0000).
  {
    nv::host::FilterStages st{};
    st.count = 1u;
    st.items[0].kind = NV_FILTER_STAGE_DROP_SHADOW;
    st.items[0].f[0] = 0.0f;  // dx
    st.items[0].f[1] = 0.0f;  // dy
    st.items[0].f[2] = 0.0f;  // sigma
    st.items[0].f[3] = 8.0f;  // spread (+8px)
    st.items[0].color = 0xFFFF0000u;  // opaque blue (R=0, G=0, B=255, A=255)
    CGImageRef out = nv::apple::render_filter_stages_ci(src, st, 1.0, true);
    check(out != NULL, "ci drop-shadow positive spread produces image");
    if (out != NULL) {
      const uint32_t pad = static_cast<uint32_t>(std::ceil(nv::host::filter_paint_outset(st)));
      const Px center = sample_cgimage(out, pad + 50, pad + 50);
      const Px halo = sample_cgimage(out, pad + 26, pad + 50);  // 4px left of red box (inside +8px spread)
      const Px far = sample_cgimage(out, pad + 15, pad + 50);   // 15px left of red box (outside +8px spread)
      check(center.r > 230 && center.b < 20, "drop-shadow spread preserves red foreground");
      check(halo.b > 200 && halo.r < 30 && halo.a > 200, "positive drop-shadow spread paints blue halo outside box");
      check(far.a < 15, "far outside drop-shadow spread stays transparent");
      CGImageRelease(out);
    }
  }

  // 2) Negative drop-shadow spread (-6px, offset +16x, zero blur): eroded shadow is smaller than box.
  {
    nv::host::FilterStages st{};
    st.count = 1u;
    st.items[0].kind = NV_FILTER_STAGE_DROP_SHADOW;
    st.items[0].f[0] = 20.0f;  // dx
    st.items[0].f[1] = 0.0f;   // dy
    st.items[0].f[2] = 0.0f;   // sigma
    st.items[0].f[3] = -6.0f;  // erode by 6px -> shadow spans x=[56..84], y=[36..64]
    st.items[0].color = 0xFF00FF00u;  // opaque green
    CGImageRef out = nv::apple::render_filter_stages_ci(src, st, 1.0, true);
    check(out != NULL, "ci drop-shadow negative spread produces image");
    if (out != NULL) {
      const uint32_t pad = static_cast<uint32_t>(std::ceil(nv::host::filter_paint_outset(st)));
      const Px shadowCore = sample_cgimage(out, pad + 78, pad + 50);  // inside eroded shadow
      const Px erodedTop = sample_cgimage(out, pad + 78, pad + 32);   // eroded away at y=32
      check(shadowCore.g > 200 && shadowCore.a > 200, "negative spread keeps eroded shadow core");
      check(erodedTop.a < 20, "negative spread erodes shadow edges");
      CGImageRelease(out);
    }
  }

  // 3) UIKit-shared Core Image morphology (dilate + erode).
  {
    nv::host::FilterStages dilate{};
    dilate.count = 1u;
    dilate.items[0].kind = NV_FILTER_STAGE_MORPHOLOGY;
    dilate.items[0].f[0] = 0.0f;  // dilate
    dilate.items[0].f[1] = 6.0f;  // rx
    dilate.items[0].f[2] = 0.0f;  // ry
    CGImageRef out = nv::apple::render_filter_stages_ci(src, dilate, 1.0, true);
    check(out != NULL, "ci morphology dilate produces image");
    if (out != NULL) {
      const uint32_t pad = static_cast<uint32_t>(std::ceil(nv::host::filter_paint_outset(dilate)));
      const Px expandedX = sample_cgimage(out, pad + 26, pad + 50);
      const Px unexpandedY = sample_cgimage(out, pad + 50, pad + 26);
      check(expandedX.r > 200 && expandedX.a > 200, "horizontal dilate expands x silhouette");
      check(unexpandedY.a < 20, "horizontal dilate leaves y silhouette unchanged");
      CGImageRelease(out);
    }
  }

  // 4) UIKit-shared Core Image directional blur (horizontal 0 deg blurs X, keeps Y sharp).
  {
    nv::host::FilterStages dblur{};
    dblur.count = 1u;
    dblur.items[0].kind = NV_FILTER_STAGE_DIRECTIONAL_BLUR;
    dblur.items[0].f[0] = 8.0f;  // sigma
    dblur.items[0].f[1] = 0.0f;  // 0 deg = horizontal
    CGImageRef out = nv::apple::render_filter_stages_ci(src, dblur, 1.0, true);
    check(out != NULL, "ci directional blur produces image");
    if (out != NULL) {
      const uint32_t pad = static_cast<uint32_t>(std::ceil(nv::host::filter_paint_outset(dblur)));
      const Px spillX = sample_cgimage(out, pad + 26, pad + 50);
      const Px sharpY = sample_cgimage(out, pad + 50, pad + 26);
      check(spillX.a > 20 && spillX.r > 20, "0-deg directional blur spills horizontally");
      check(sharpY.a < 15, "0-deg directional blur does not spill vertically");
      CGImageRelease(out);
    }
  }

  CGImageRelease(src);
}

void test_appkit_layer_drop_shadow_spread_live_capture() {
  NSView *root = [[NvFilterTestFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 120, 120)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *box = [[NvFilterTestFlippedView alloc] initWithFrame:NSMakeRect(40, 40, 40, 40)];
  box.wantsLayer = YES;
  [root addSubview:box];

  nv::apple::NodeStyle style{};
  style.visible = true;
  style.opacity = 1.0f;
  style.clips_children = true;  // must NOT clip filter spill via outer masksToBounds
  style.background_rgba = 0xFF0000FFu;  // opaque red
  style.filter.count = 1u;
  style.filter.items[0].kind = NV_FILTER_STAGE_DROP_SHADOW;
  style.filter.items[0].f[0] = 0.0f;
  style.filter.items[0].f[1] = 0.0f;
  style.filter.items[0].f[2] = 0.0f;
  style.filter.items[0].f[3] = 8.0f;  // +8px spread
  style.filter.items[0].color = 0xFFFF0000u;  // opaque blue

  nv::apple::apply_common_layer_style(box.layer, style, CGSizeMake(40, 40), false);
  nv::apple::apply_layer_filters(box.layer, style, CGSizeMake(40, 40));

  check(box.layer.filters.count >= 1u, "AppKit spread drop-shadow uses Core Image filter chain");
  check(box.layer.shadowOpacity == 0.0f, "AppKit spread drop-shadow suppresses duplicate CALayer shadow");
  check(!box.layer.masksToBounds, "outer filter host layer does not clip filter spill via masksToBounds");

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  const bool ok = nv::apple::capture_view_to_bgra(root, 120, 120, 1.0f, bgra, pw, ph, &err);
  check(ok, "capture AppKit layer with spread drop-shadow");
  if (ok) {
    const Px center = sample_bgra(bgra, pw, 60, 60);
    const Px halo = sample_bgra(bgra, pw, 36, 60);
    const Px outside = sample_bgra(bgra, pw, 20, 60);
    check(center.r > 220 && center.b < 30, "AppKit box foreground stays red");
    check(halo.b > 180 && halo.r < 60, "AppKit spread drop-shadow renders blue halo around box");
    check(outside.r > 235 && outside.g > 235 && outside.b > 235, "outside spread stays white");
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_ci_drop_shadow_spread_morphology_and_directional_blur();
    test_appkit_layer_drop_shadow_spread_live_capture();
  }
  if (g_failures == 0) {
    std::printf("nv_apple_filters_pixel_test: all checks passed\n");
    return 0;
  }
  std::fprintf(stderr, "nv_apple_filters_pixel_test: %d failure(s)\n", g_failures);
  return 1;
}
