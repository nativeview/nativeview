// macOS AppKit pixel regression test verifying:
// 1. Per-side borders (`border-t-6` red, `border-b-6` blue) paint at TOP and BOTTOM respectively
//    on BOTH flipped (`isFlipped == YES`) and unflipped (`isFlipped == NO`) AppKit views (Blocker #2).
// 2. Dotted borders render visible alternating dots and background gaps (Blocker #1).
// 3. `border_shape` (rounded top corners) + per-side borders clips cleanly to the shape (Important #7).
#import <Cocoa/Cocoa.h>
#import <QuartzCore/QuartzCore.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/offscreen_capture.h>
#import <nv/apple/support.h>

#include <bit>
#include <cstdio>
#include <cstdlib>
#include <vector>

@interface NvFlippedTestView : NSView
@end
@implementation NvFlippedTestView
- (BOOL)isFlipped { return YES; }
@end

@interface NvUnflippedTestView : NSView
@end
@implementation NvUnflippedTestView
- (BOOL)isFlipped { return NO; }
@end

namespace {

int g_failures = 0;

struct Px { uint8_t r, g, b, a; };

Px sample(const std::vector<uint8_t> &bgra, uint32_t w, uint32_t x, uint32_t y) {
  const size_t off = (static_cast<size_t>(y) * w + x) * 4u;
  return Px{bgra[off + 2], bgra[off + 1], bgra[off + 0], bgra[off + 3]};
}

void check(bool cond, const char *msg) {
  if (!cond) {
    std::fprintf(stderr, "FAIL: %s\n", msg);
    ++g_failures;
  }
}

void test_per_side_orientation(bool childFlipped) {
  // Root is always a standard flipped AppKit surface view (so `capture_view_to_bgra` returns
  // top-down rows); `box` tests both flipped (`contentsAreFlipped == YES`) and unflipped
  // (`contentsAreFlipped == NO`) child AppKit views.
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;

  NSView *box = childFlipped ? [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)]
                             : [[NvUnflippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)];
  box.wantsLayer = YES;
  [root addSubview:box];

  nv::apple::NodeStyle style{};
  style.visible = true;
  style.opacity = 1.0f;
  style.background_rgba = 0xFFE6E6E6u;
  style.resolved_borders.sides[0] = nv::host::ResolvedSideBorder{6.0f, 0xFF0000FFu, NV_BORDER_STYLE_SOLID};  // red top
  style.resolved_borders.sides[2] = nv::host::ResolvedSideBorder{6.0f, 0xFFFF0000u, NV_BORDER_STYLE_SOLID};  // blue bottom
  nv::apple::apply_common_layer_style(box.layer, style, CGSizeMake(80, 80), false);
  nv::apple::sync_outline_layer_host(box.layer);

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  const bool ok = nv::apple::capture_view_to_bgra(root, 100, 100, 1.0f, bgra, pw, ph, &err);
  check(ok && pw == 100 && ph == 100, childFlipped ? "capture flipped view" : "capture unflipped view");
  if (!ok) { std::fprintf(stderr, "capture error: %s\n", err.c_str()); return; }

  const Px top = sample(bgra, pw, 50, 12);
  const Px bot = sample(bgra, pw, 50, 87);
  const Px mid = sample(bgra, pw, 50, 50);
  if (!(top.r > 220 && top.g < 30 && top.b < 30) || !(bot.b > 220 && bot.r < 30 && bot.g < 30)) {
    std::fprintf(stderr, "childFlipped=%d box.gf=%d box.caf=%d top=(%u,%u,%u,%u) bot=(%u,%u,%u,%u) mid=(%u,%u,%u,%u)\n",
                 childFlipped ? 1 : 0, (int)box.layer.geometryFlipped, (int)box.layer.contentsAreFlipped,
                 top.r, top.g, top.b, top.a, bot.r, bot.g, bot.b, bot.a, mid.r, mid.g, mid.b, mid.a);
  }
  check(top.r > 220 && top.g < 30 && top.b < 30,
        childFlipped ? "flipped: top edge must be red" : "unflipped: top edge must be red");
  check(bot.b > 220 && bot.r < 30 && bot.g < 30,
        childFlipped ? "flipped: bottom edge must be blue" : "unflipped: bottom edge must be blue");
  check(mid.r > 200 && mid.g > 200 && mid.b > 200,
        childFlipped ? "flipped: interior fill neutral" : "unflipped: interior fill neutral");
}

void test_standalone_unflipped_layer_cgcontext() {
  CALayer *layer = [CALayer layer];
  layer.bounds = CGRectMake(0, 0, 80, 80);
  nv::apple::NodeStyle style{};
  style.visible = true;
  style.opacity = 1.0f;
  style.background_rgba = 0xFFE6E6E6u;
  style.resolved_borders.sides[0] = nv::host::ResolvedSideBorder{6.0f, 0xFF0000FFu, NV_BORDER_STYLE_SOLID};
  style.resolved_borders.sides[2] = nv::host::ResolvedSideBorder{6.0f, 0xFFFF0000u, NV_BORDER_STYLE_SOLID};
  nv::apple::apply_common_layer_style(layer, style, CGSizeMake(80, 80), false);
  std::vector<uint8_t> rgba(80 * 80 * 4, 255u);
  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  CGContextRef ctx = CGBitmapContextCreate(rgba.data(), 80, 80, 8, 80 * 4, cs, kCGImageAlphaPremultipliedLast);
  [layer renderInContext:ctx];
  CGContextRelease(ctx);
  CGColorSpaceRelease(cs);
  const size_t topOff = (2u * 80u + 40u) * 4u;
  const size_t botOff = (77u * 80u + 40u) * 4u;
  check(rgba[topOff] > 220 && rgba[topOff + 1] < 30 && rgba[topOff + 2] < 30,
        "standalone unflipped CALayer: top edge red");
  check(rgba[botOff + 2] > 220 && rgba[botOff] < 30 && rgba[botOff + 1] < 30,
        "standalone unflipped CALayer: bottom edge blue");
}

void test_dotted_border_gaps_and_border_shape_per_side() {
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 120, 80)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;

  NSView *box = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 100, 60)];
  box.wantsLayer = YES;
  [root addSubview:box];

  nv::apple::NodeStyle style{};
  style.visible = true;
  style.opacity = 1.0f;
  style.background_rgba = 0xFFFFFFFFu;
  style.border_width = 4.0f;
  style.border_rgba = 0xFF0000FFu;
  style.border_style = NV_BORDER_STYLE_DOTTED;
  style.resolved_borders = nv::host::resolve_box_borders(4.0f, 0xFF0000FFu, NV_BORDER_STYLE_DOTTED, nullptr, false);
  nv::apple::apply_common_layer_style(box.layer, style, CGSizeMake(100, 60), false);
  nv::apple::sync_outline_layer_host(box.layer);

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  const bool ok = nv::apple::capture_view_to_bgra(root, 120, 80, 1.0f, bgra, pw, ph, &err);
  check(ok, "capture dotted view");
  if (ok) {
    int redPx = 0, whitePx = 0;
    for (uint32_t x = 18; x < 102; ++x) {
      const Px p = sample(bgra, pw, x, 12);
      if (p.r > 200 && p.g < 80 && p.b < 80) ++redPx;
      if (p.r > 230 && p.g > 230 && p.b > 230) ++whitePx;
    }
    check(redPx > 8, "dotted border paints visible red dots");
    check(whitePx > 8, "dotted border leaves visible white gaps");
  }

  // border_shape (20px rounded top corners) + per-side top red / bottom blue
  NSView *root2 = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  root2.wantsLayer = YES;
  root2.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *shaped = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)];
  shaped.wantsLayer = YES;
  [root2 addSubview:shaped];

  const uint32_t f20 = std::bit_cast<uint32_t>(20.0f);
  const uint32_t shapeWords[17] = {
      1u,
      0u, f20, 0u, 0u,
      0u, f20, 0u, 0u,
      0u, 0u, 0u, 0u,
      0u, 0u, 0u, 0u,
  };
  std::vector<uint8_t> shapeBytes(sizeof(shapeWords));
  std::memcpy(shapeBytes.data(), shapeWords, sizeof(shapeWords));

  nv::apple::NodeStyle st2{};
  st2.visible = true;
  st2.opacity = 1.0f;
  st2.background_rgba = 0xFFE6E6E6u;
  st2.border_shape_bytes = shapeBytes;
  st2.resolved_borders.sides[0] = nv::host::ResolvedSideBorder{6.0f, 0xFF0000FFu, NV_BORDER_STYLE_SOLID};
  st2.resolved_borders.sides[2] = nv::host::ResolvedSideBorder{6.0f, 0xFFFF0000u, NV_BORDER_STYLE_SOLID};
  nv::apple::apply_common_layer_style(shaped.layer, st2, CGSizeMake(80, 80), false);
  nv::apple::sync_outline_layer_host(shaped.layer);

  bgra.clear();
  const bool ok2 = nv::apple::capture_view_to_bgra(root2, 100, 100, 1.0f, bgra, pw, ph, &err);
  check(ok2, "capture border_shape per-side view");
  if (ok2) {
    const Px topMid = sample(bgra, pw, 50, 12);
    const Px botMid = sample(bgra, pw, 50, 87);
    const Px cornerOut = sample(bgra, pw, 11, 11);
    check(topMid.r > 220 && topMid.g < 30 && topMid.b < 30, "border_shape top red");
    check(botMid.b > 220 && botMid.r < 30 && botMid.g < 30, "border_shape bottom blue");
    check(cornerOut.r > 235 && cornerOut.g > 235 && cornerOut.b > 235, "border_shape corner clipped");
  }
}

void test_blend_mode_recycle_and_superview_ci_filters() {
  NSView *parent1 = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  parent1.wantsLayer = YES;
  NvAppleContainerView *child = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 50, 50)];
  child.wantsLayer = YES;

  // Apply blend mode BEFORE attach, then attach: superview MUST receive layerUsesCoreImageFilters = YES.
  nv::apple::apply_layer_blend_mode(child.layer, NV_BLEND_MODE_MULTIPLY);
  check(child.layer.compositingFilter != nil, "initial multiply compositingFilter set");
  [parent1 addSubview:child];
  nv::apple::sync_sublayer_transform_on_attach(child);
  check(parent1.layerUsesCoreImageFilters, "superview.layerUsesCoreImageFilters enabled on attach");

  // Recycle view: must reset associated NvAppliedFilters::blendMode + layer.compositingFilter + masks.
  [child removeFromSuperview];
  check(nv::apple::prepare_view_for_recycle(nv::apple::NodeKind::Container, child), "view recycled cleanly");
  check(child.layer.compositingFilter == nil, "compositingFilter cleared on recycle");

  // Re-apply identical blend mode after recycle: must NOT be skipped by stale NvAppliedFilters::blendMode.
  NSView *parent2 = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  parent2.wantsLayer = YES;
  [parent2 addSubview:child];
  nv::apple::apply_layer_blend_mode(child.layer, NV_BLEND_MODE_MULTIPLY);
  check(child.layer.compositingFilter != nil, "identical blend_mode re-applied after recycle");
  check(parent2.layerUsesCoreImageFilters, "new superview.layerUsesCoreImageFilters enabled");
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_per_side_orientation(true);
    test_per_side_orientation(false);
    test_standalone_unflipped_layer_cgcontext();
    test_dotted_border_gaps_and_border_shape_per_side();
    test_blend_mode_recycle_and_superview_ci_filters();
  }
  if (g_failures == 0) {
    std::printf("nv_apple_borders_pixel_test: all checks passed\n");
    return 0;
  }
  std::fprintf(stderr, "nv_apple_borders_pixel_test: %d failure(s)\n", g_failures);
  return 1;
}
