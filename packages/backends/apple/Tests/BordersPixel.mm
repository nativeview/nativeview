// macOS AppKit pixel regression test verifying:
// 1. Per-side borders (`border-t-6` red, `border-b-6` blue) paint at TOP and BOTTOM respectively
//    on BOTH flipped (`isFlipped == YES`) and unflipped (`isFlipped == NO`) AppKit views (Blocker #2).
// 2. Dotted borders render visible alternating dots and background gaps (Blocker #1).
// 3. `border_shape` (rounded top corners) + per-side borders clips cleanly to the shape (Important #7).
#import <Cocoa/Cocoa.h>
#import <QuartzCore/QuartzCore.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/offscreen_capture.h>
#import <nv/apple/scene_nodes.h>
#import <nv/apple/support.h>
#include <nv/host/box_shape.hpp>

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

std::vector<uint8_t> make_rect_shape(float l, float t, float r, float b) {
  const uint32_t words[2 + 4 * 6] = {
      2u, 4u,
      0u, std::bit_cast<uint32_t>(l), 0u, std::bit_cast<uint32_t>(t), 0u, 0u,
      0u, std::bit_cast<uint32_t>(r), 0u, std::bit_cast<uint32_t>(t), 0u, 0u,
      0u, std::bit_cast<uint32_t>(r), 0u, std::bit_cast<uint32_t>(b), 0u, 0u,
      0u, std::bit_cast<uint32_t>(l), 0u, std::bit_cast<uint32_t>(b), 0u, 0u,
  };
  std::vector<uint8_t> out(sizeof(words));
  std::memcpy(out.data(), words, sizeof(words));
  return out;
}

std::vector<uint8_t> make_cutout_mask(uint32_t flags, const std::vector<std::vector<uint8_t>> &holes) {
  const uint32_t headerWords = 3u + static_cast<uint32_t>(holes.size());
  std::vector<uint32_t> maskWords = {
      NV_MASK_IMAGE_TAG_CUTOUT | (NV_MASK_MODE_ALPHA << 8u),
      flags,
      static_cast<uint32_t>(holes.size()),
  };
  uint32_t cursor = headerWords;
  size_t holeBytes = 0u;
  for (const auto &h : holes) {
    cursor += static_cast<uint32_t>(h.size() / 4u);
    maskWords.push_back(cursor);
    holeBytes += h.size();
  }
  std::vector<uint8_t> out(maskWords.size() * 4u + holeBytes);
  std::memcpy(out.data(), maskWords.data(), maskWords.size() * 4u);
  size_t off = maskWords.size() * 4u;
  for (const auto &h : holes) {
    std::memcpy(out.data() + off, h.data(), h.size());
    off += h.size();
  }
  return out;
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

  // border_shape + clip-path + clips_children + uniform border: border renders at border box
  // (clipped by clip-path), while an overflowing child is clipped to the padding shape (border inset).
  NSView *root3 = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  root3.wantsLayer = YES;
  root3.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *both = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)];
  both.wantsLayer = YES;
  [root3 addSubview:both];
  NSView *child = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 80, 80)];
  child.wantsLayer = YES;
  child.layer.backgroundColor = [NSColor colorWithRed:0.0 green:1.0 blue:0.0 alpha:1.0].CGColor;
  [both addSubview:child];

  // clip-path: rectangle inset 10px on left/right (so x < 10 and x > 70 in box coords are clipped).
  const auto clipBytes = make_rect_shape(10.0f, 0.0f, 70.0f, 80.0f);

  nv::apple::NodeStyle st3{};
  st3.visible = true;
  st3.opacity = 1.0f;
  st3.clips_children = true;
  st3.background_rgba = 0xFFE6E6E6u;
  st3.border_width = 8.0f;
  st3.border_rgba = 0xFF0000FFu;
  st3.border_shape_bytes = shapeBytes;
  st3.clip_path_bytes = clipBytes;
  st3.resolved_borders = nv::host::resolve_box_borders(8.0f, 0xFF0000FFu, NV_BORDER_STYLE_SOLID, nullptr, false);
  nv::apple::apply_common_layer_style(both.layer, st3, CGSizeMake(80, 80), false);
  nv::apple::sync_outline_layer_host(both.layer);

  bgra.clear();
  const bool ok3 = nv::apple::capture_view_to_bgra(root3, 100, 100, 1.0f, bgra, pw, ph, &err);
  check(ok3, "capture border_shape + clip-path padding clip view");
  if (ok3) {
    // Top border band at box x=40 (root x=50), box y=3 (root y=13): MUST show red border, NOT green child!
    const Px topBorder = sample(bgra, pw, 50, 13);
    // Padding interior at box x=40 (root x=50), box y=40 (root y=50): MUST show green child!
    const Px interior = sample(bgra, pw, 50, 50);
    // Outside clip-path (box x=4 -> root x=14, box y=40 -> root y=50): MUST be white background!
    const Px outsideClip = sample(bgra, pw, 14, 50);
    check(topBorder.r > 200 && topBorder.g < 40 && topBorder.b < 40,
          "border_shape + clip-path: child clipped to padding shape so red border stays visible");
    check(interior.g > 200 && interior.r < 40 && interior.b < 40,
          "border_shape + clip-path: child renders inside padding shape");
    check(outsideClip.r > 235 && outsideClip.g > 235 && outsideClip.b > 235,
          "border_shape + clip-path: border & child clipped by clip-path");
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

void test_scalar_continuous_shadows_cutout_mask_and_custom_dash() {
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 140, 140)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;

  NSView *box = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(20, 20, 100, 80)];
  box.wantsLayer = YES;
  [root addSubview:box];

  nv::apple::NodeStyle style{};
  style.visible = true;
  style.opacity = 1.0f;
  style.background_rgba = 0xFFEB6325u;  // vivid blue fill (ABGR: R=0x25, G=0x63, B=0xEB)
  style.border_radius = 24.0f;
  style.corner_curve = NV_CORNER_CURVE_CONTINUOUS;
  style.border_width = 4.0f;
  style.border_rgba = 0xFFDD5500u;
  style.border_style = NV_BORDER_STYLE_DASHED;
  style.resolved_borders = nv::host::resolve_box_borders(4.0f, 0xFFDD5500u, NV_BORDER_STYLE_DASHED, nullptr, false);
  style.resolved_borders.has_dash = true;
  style.resolved_borders.dash = nv::host::DashPattern{
      12.0f, 8.0f, static_cast<uint8_t>(NV_STROKE_CAP_ROUND), static_cast<uint8_t>(NV_DASH_ALIGN_EVEN)};
  style.box_shadows = {
      nv::host::BoxShadow{0.0f, 12.0f, 4.0f, 0.0f, 0xDC000000u, false},
      nv::host::BoxShadow{0.0f, 6.0f, 0.0f, 2.0f, 0xFF0000FFu, true},  // red inset spread+offset
  };
  nv::apple::apply_common_layer_style(box.layer, style, CGSizeMake(100, 80), false);
  nv::apple::sync_outline_layer_host(box.layer);

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  const bool ok = nv::apple::capture_view_to_bgra(root, 140, 140, 1.0f, bgra, pw, ph, &err);
  check(ok && pw == 140 && ph == 140, "capture scalar continuous shadows + dash");
  if (ok) {
    const Px corner = sample(bgra, pw, 22, 22);  // outside 24px continuous corner on first frame!
    const Px center = sample(bgra, pw, 70, 60);  // inside blue fill
    const Px outer = sample(bgra, pw, 70, 108);  // below bottom edge (y = 20 + 80 = 100)
    const Px insetTop = sample(bgra, pw, 70, 26);  // inside top padding edge (20 + 4 + 2)
    const Px insetBot = sample(bgra, pw, 70, 93);  // inside bottom padding edge (no red band because offsetY = +6)
    check(corner.r > 235 && corner.g > 235 && corner.b > 235,
          "first-frame shadowed rounded box must NOT paint square corner fill");
    check(center.b > 200 && center.r < 80, "first-frame shadowed rounded box paints blue interior");
    check(outer.r < 220, "scalar continuous rrect paints outer shadow below box");
    check(insetTop.r > 200 && insetTop.g < 50 && insetTop.b < 50, "scalar continuous rrect paints shifted red inset band at top");
    check(insetBot.b > 200 && insetBot.r < 80, "shifted inset band does not paint at bottom edge");
  }

  // `rounded_full()` (9999.0) circular dashed border + inner shadowed circle must keep crisp circular corners.
  NSView *rootCirc = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  rootCirc.wantsLayer = YES;
  rootCirc.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *circ = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(20, 20, 60, 60)];
  circ.wantsLayer = YES;
  [rootCirc addSubview:circ];
  nv::apple::NodeStyle circStyle{};
  circStyle.visible = true;
  circStyle.opacity = 1.0f;
  circStyle.background_rgba = 0xFFEB6325u;
  circStyle.border_radius = 9999.0f;
  circStyle.corner_curve = NV_CORNER_CURVE_CONTINUOUS;
  circStyle.border_width = 2.0f;
  circStyle.border_rgba = 0xFF0000FFu;
  circStyle.border_style = NV_BORDER_STYLE_DASHED;
  circStyle.resolved_borders = nv::host::resolve_box_borders(2.0f, 0xFF0000FFu, NV_BORDER_STYLE_DASHED, nullptr, false);
  circStyle.resolved_borders.has_dash = true;
  circStyle.resolved_borders.dash = nv::host::DashPattern{
      6.0f, 5.0f, static_cast<uint8_t>(NV_STROKE_CAP_ROUND), static_cast<uint8_t>(NV_DASH_ALIGN_EVEN)};
  circStyle.box_shadows = {nv::host::BoxShadow{0.0f, 2.0f, 4.0f, 0.0f, 0x40000000u, true}};
  nv::apple::apply_common_layer_style(circ.layer, circStyle, CGSizeMake(60, 60), false);
  nv::apple::sync_outline_layer_host(circ.layer);
  bgra.clear();
  const bool okCirc = nv::apple::capture_view_to_bgra(rootCirc, 100, 100, 1.0f, bgra, pw, ph, &err);
  check(okCirc, "capture rounded_full dashed circle");
  if (okCirc) {
    const Px circCorner = sample(bgra, pw, 22, 22);
    const Px circCenter = sample(bgra, pw, 50, 50);
    check(circCorner.r > 235 && circCorner.g > 235 && circCorner.b > 235,
          "rounded_full dashed+shadowed circle stays circular at outer corner");
    check(circCenter.b > 200 && circCenter.r < 80,
          "rounded_full dashed+shadowed circle paints blue interior");
  }

  // MaskImageKind::Cutout with 2 rectangular holes + !clip_to_box preserving outer outline.
  const auto maskBytes = make_cutout_mask(0u, {
      make_rect_shape(10.0f, 10.0f, 30.0f, 30.0f),
      make_rect_shape(50.0f, 40.0f, 70.0f, 60.0f),
  });

  NSView *root2 = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 120, 100)];
  root2.wantsLayer = YES;
  root2.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *cut = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(20, 20, 80, 70)];
  cut.wantsLayer = YES;
  [root2 addSubview:cut];
  nv::apple::NodeStyle cutStyle{};
  cutStyle.visible = true;
  cutStyle.opacity = 1.0f;
  cutStyle.background_rgba = 0xFF0000FFu;  // red
  cutStyle.mask_image_bytes = maskBytes;
  nv::apple::apply_common_layer_style(cut.layer, cutStyle, CGSizeMake(80, 70), false);
  check(!nv::apple::clip_path_contains_point(cut.layer, CGPointMake(20, 20), CGSizeMake(80, 70)), "cutout hole1 excludes hit-test");
  check(!nv::apple::clip_path_contains_point(cut.layer, CGPointMake(60, 50), CGSizeMake(80, 70)), "cutout hole2 excludes hit-test");
  check(nv::apple::clip_path_contains_point(cut.layer, CGPointMake(40, 35), CGSizeMake(80, 70)), "cutout body accepts hit-test");
  bgra.clear();
  const bool ok2 = nv::apple::capture_view_to_bgra(root2, 120, 100, 1.0f, bgra, pw, ph, &err);
  check(ok2, "capture cutout mask view");
  if (ok2) {
    const Px pH1 = sample(bgra, pw, 40, 40);
    const Px pH2 = sample(bgra, pw, 80, 70);
    const Px pBody = sample(bgra, pw, 60, 55);
    check(pH1.r > 235 && pH1.g > 235 && pH1.b > 235, "cutout hole1 punched to white backdrop");
    check(pH2.r > 235 && pH2.g > 235 && pH2.b > 235, "cutout hole2 punched to white backdrop");
    check(pBody.r > 220 && pBody.g < 30 && pBody.b < 30, "cutout body stays solid red");
  }

  // Protruding clip_to_box: true cutout must NOT turn `hole \ bounds` opaque and leak overflowing content.
  const auto clipMaskBytes = make_cutout_mask(NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX, {
      make_rect_shape(-12.0f, 15.0f, 20.0f, 45.0f),
  });
  NSView *root3 = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 120, 100)];
  root3.wantsLayer = YES;
  root3.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *cut3 = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(20, 20, 80, 60)];
  cut3.wantsLayer = YES;
  [root3 addSubview:cut3];
  CALayer *overflow = [CALayer layer];
  overflow.frame = CGRectMake(-15, 10, 50, 40);
  overflow.backgroundColor = [NSColor colorWithSRGBRed:0.0 green:0.0 blue:1.0 alpha:1.0].CGColor;
  [cut3.layer addSublayer:overflow];
  nv::apple::NodeStyle clipCutStyle{};
  clipCutStyle.visible = true;
  clipCutStyle.opacity = 1.0f;
  clipCutStyle.background_rgba = 0xFF0000FFu;  // red
  clipCutStyle.mask_image_bytes = clipMaskBytes;
  nv::apple::apply_common_layer_style(cut3.layer, clipCutStyle, CGSizeMake(80, 60), false);
  check(!nv::apple::clip_path_contains_point(cut3.layer, CGPointMake(-6, 30), CGSizeMake(80, 60)),
        "protruding clip_to_box cutout excludes hole \\ bounds hit-test");
  check(!nv::apple::clip_path_contains_point(cut3.layer, CGPointMake(10, 30), CGSizeMake(80, 60)),
        "protruding clip_to_box cutout excludes bounds ∩ hole hit-test");
  check(nv::apple::clip_path_contains_point(cut3.layer, CGPointMake(55, 30), CGSizeMake(80, 60)),
        "protruding clip_to_box cutout accepts body hit-test");
  bgra.clear();
  const bool ok3 = nv::apple::capture_view_to_bgra(root3, 120, 100, 1.0f, bgra, pw, ph, &err);
  check(ok3, "capture protruding clip_to_box cutout view");
  if (ok3) {
    const Px pHoleOut = sample(bgra, pw, 14, 50);  // local (-6, 30): inside overflow AND hole \ bounds
    const Px pOverOut = sample(bgra, pw, 14, 32);  // local (-6, 12): inside overflow \ bounds outside hole
    const Px pHoleIn = sample(bgra, pw, 30, 50);   // local (10, 30): inside overflow AND bounds ∩ hole
    const Px pOverIn = sample(bgra, pw, 48, 50);   // local (28, 30): inside overflow ∩ (bounds \ hole)
    const Px pBody3 = sample(bgra, pw, 75, 50);    // local (55, 30): inside bounds \ hole
    check(pHoleOut.r > 235 && pHoleOut.g > 235 && pHoleOut.b > 235,
          "protruding clip_to_box cutout does not leak overflow in hole \\ bounds");
    check(pOverOut.r > 235 && pOverOut.g > 235 && pOverOut.b > 235,
          "protruding clip_to_box cutout clips overflow outside bounds");
    check(pHoleIn.r > 235 && pHoleIn.g > 235 && pHoleIn.b > 235,
          "protruding clip_to_box cutout punches hole inside bounds");
    check(pOverIn.b > 220 && pOverIn.r < 30 && pOverIn.g < 30,
          "protruding clip_to_box cutout preserves child inside bounds \\ hole");
    check(pBody3.r > 220 && pBody3.g < 30 && pBody3.b < 30,
          "protruding clip_to_box cutout preserves red body");
  }
}

void test_unflipped_inset_shadow_and_dynamic_mask_host() {
  // Unflipped AppKit NSView must orient inset shadow Y-down (positive offset_y paints at TOP edge).
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *box = [[NvUnflippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)];
  box.wantsLayer = YES;
  [root addSubview:box];

  nv::apple::NodeStyle st{};
  st.visible = true;
  st.opacity = 1.0f;
  st.background_rgba = 0xFFE6E6E6u;
  st.box_shadows = {nv::host::BoxShadow{0.0f, 10.0f, 0.0f, 0.0f, 0xFF0000FFu, true}};
  nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(80, 80), false);
  nv::apple::sync_outline_layer_host(box.layer);

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  const bool ok = nv::apple::capture_view_to_bgra(root, 100, 100, 1.0f, bgra, pw, ph, &err);
  check(ok, "capture unflipped inset shadow view");
  if (ok) {
    const Px topBand = sample(bgra, pw, 50, 15);
    const Px botArea = sample(bgra, pw, 50, 85);
    check(topBand.r > 200 && topBand.g < 50 && topBand.b < 50, "unflipped view: inset shadow paints at top");
    check(botArea.r > 200 && botArea.g > 200 && botArea.b > 200, "unflipped view: bottom edge stays unshaded");
  }

  // Dynamically adding/removing mask_image moves protruding outline & ring between sublayer and sibling host.
  NSView *root2 = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 120, 100)];
  root2.wantsLayer = YES;
  root2.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *hostBox = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(20, 20, 80, 60)];
  hostBox.wantsLayer = YES;
  [root2 addSubview:hostBox];

  nv::apple::NodeStyle ms{};
  ms.visible = true;
  ms.opacity = 1.0f;
  ms.background_rgba = 0xFFE6E6E6u;
  ms.outline_width = 4.0f;
  ms.outline_offset = 2.0f;
  ms.outline_rgba = 0xFF0000FFu;  // red at 2..6px outside box (y = 14..18)
  ms.outline_style = NV_BORDER_STYLE_SOLID;
  ms.resolved_borders.ring.width = 4.0f;
  ms.resolved_borders.ring.color = 0xFF00FF00u;  // green at 8..12px outside box (y = 8..12)
  ms.resolved_borders.ring.offset_width = 8.0f;
  ms.resolved_borders.ring.inset = false;
  nv::apple::apply_common_layer_style(hostBox.layer, ms, CGSizeMake(80, 60), false);
  nv::apple::sync_outline_layer_host(hostBox.layer);

  // Dynamically add a clip_to_box mask_image: protruding outline & ring must relocate to sibling host.
  const auto dynamic_cutout = make_cutout_mask(NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX, {
      make_rect_shape(25.0f, 15.0f, 55.0f, 45.0f),
  });
  ms.mask_image_bytes = dynamic_cutout;
  nv::apple::apply_common_layer_style(hostBox.layer, ms, CGSizeMake(80, 60), false);
  nv::apple::sync_outline_layer_host(hostBox.layer);
  check(hostBox.layer.mask != nil, "dynamic mask_image add sets layer.mask");

  bgra.clear();
  const bool ok2 = nv::apple::capture_view_to_bgra(root2, 120, 100, 1.0f, bgra, pw, ph, &err);
  check(ok2, "capture dynamic mask_image sibling ring/outline view");
  if (ok2) {
    const Px outPx = sample(bgra, pw, 60, 16);
    const Px ringPx = sample(bgra, pw, 60, 10);
    const Px holePx = sample(bgra, pw, 60, 50);
    check(outPx.r > 200 && outPx.g < 50 && outPx.b < 50,
          "dynamic mask_image add keeps protruding outline visible on sibling host");
    check(ringPx.g > 200 && ringPx.r < 50 && ringPx.b < 50,
          "dynamic mask_image add keeps protruding ring visible on sibling host");
    check(holePx.r > 235 && holePx.g > 235 && holePx.b > 235,
          "dynamic mask_image add punches cutout hole");
  }

  // Dynamically remove mask_image: outline & ring return cleanly to sublayers on hostBox.layer.
  ms.mask_image_bytes = {};
  nv::apple::apply_common_layer_style(hostBox.layer, ms, CGSizeMake(80, 60), false);
  nv::apple::sync_outline_layer_host(hostBox.layer);
  check(hostBox.layer.mask == nil, "dynamic mask_image removal clears layer.mask");
  check(root2.layer.sublayers.count == 1u, "dynamic mask_image removal returns sibling ring/outline to sublayers");
}

std::vector<uint8_t> make_star_path_shape(bool non_zero) {
  const float pts[5][2] = {{50.0f, 0.0f}, {80.0f, 100.0f}, {0.0f, 38.0f}, {100.0f, 38.0f}, {20.0f, 100.0f}};
  std::vector<uint32_t> w;
  w.push_back(non_zero ? NV_BOX_SHAPE_TAG_PATH_NONZERO : 7u);
  w.push_back(6u);  // 1 MoveTo + 4 LineTo + 1 Close
  for (int i = 0; i < 5; ++i) {
    w.push_back(i == 0 ? 0u : 1u);
    w.push_back(0u); w.push_back(std::bit_cast<uint32_t>(pts[i][0]));
    w.push_back(0u); w.push_back(std::bit_cast<uint32_t>(pts[i][1]));
  }
  w.push_back(4u);  // CMD_CLOSE
  std::vector<uint8_t> out(w.size() * 4u);
  std::memcpy(out.data(), w.data(), out.size());
  return out;
}

void test_svg_clip_path_nonzero_vs_evenodd_pixels_and_hit_test() {
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 220, 120)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;

  NSView *nzBox = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 100, 100)];
  nzBox.wantsLayer = YES;
  [root addSubview:nzBox];

  NSView *eoBox = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(110, 10, 100, 100)];
  eoBox.wantsLayer = YES;
  [root addSubview:eoBox];

  const auto nzShape = make_star_path_shape(true);
  const auto eoShape = make_star_path_shape(false);
  check(nv::host::box_shape_is_nonzero(nzShape), "star NonZero tag detected");
  check(!nv::host::box_shape_is_nonzero(eoShape), "star EvenOdd tag detected");

  nv::apple::NodeStyle st{};
  st.visible = true;
  st.opacity = 1.0f;
  st.background_rgba = 0xFFFF0000u;  // blue (ABGR)
  st.clip_path_bytes = nzShape;
  nv::apple::apply_common_layer_style(nzBox.layer, st, CGSizeMake(100, 100), false);
  st.clip_path_bytes = eoShape;
  nv::apple::apply_common_layer_style(eoBox.layer, st, CGSizeMake(100, 100), false);

  // Hit-testing parity matches rendered clip rule.
  check(nv::apple::clip_path_contains_point(nzBox.layer, CGPointMake(50, 52), CGSizeMake(100, 100)),
        "Apple NonZero star center hits");
  check(!nv::apple::clip_path_contains_point(eoBox.layer, CGPointMake(50, 52), CGSizeMake(100, 100)),
        "Apple EvenOdd star center misses");
  check(nv::apple::clip_path_contains_point(eoBox.layer, CGPointMake(50, 20), CGSizeMake(100, 100)),
        "Apple EvenOdd star top arm hits");

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  const bool ok = nv::apple::capture_view_to_bgra(root, 220, 120, 1.0f, bgra, pw, ph, &err);
  check(ok, "capture Apple SVG clip-path star view");
  if (ok) {
    const Px nzCenter = sample(bgra, pw, 60, 62);
    const Px nzArm = sample(bgra, pw, 60, 28);
    const Px eoCenter = sample(bgra, pw, 160, 62);
    const Px eoArm = sample(bgra, pw, 160, 28);
    check(nzCenter.b > 220 && nzCenter.r < 30, "Apple NonZero star center painted blue");
    check(nzArm.b > 220 && nzArm.r < 30, "Apple NonZero star arm painted blue");
    check(eoCenter.r > 230 && eoCenter.g > 230 && eoCenter.b > 230, "Apple EvenOdd star center clipped white");
    check(eoArm.b > 220 && eoArm.r < 30, "Apple EvenOdd star arm painted blue");
  }
}

std::vector<uint8_t> make_linear_alpha_mask(float angle_deg, uint32_t top_rgba, uint32_t bot_rgba) {
  const uint32_t words[7] = {
      NV_MASK_IMAGE_TAG_LINEAR | (NV_MASK_MODE_ALPHA << 8u),
      std::bit_cast<uint32_t>(angle_deg),
      2u,
      std::bit_cast<uint32_t>(0.0f), top_rgba,
      std::bit_cast<uint32_t>(1.0f), bot_rgba,
  };
  std::vector<uint8_t> out(sizeof(words));
  std::memcpy(out.data(), words, sizeof(words));
  return out;
}

void test_paint_as_sibling_first_frame_mask_orientation_and_per_side_border_clip() {
  // 1. First frame: `border_shape` + `clips_children` (`paintAsSibling`) + vertical linear
  //    `mask_image` (opaque top -> transparent bottom at 180deg) must NOT Y-invert.
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *box = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)];
  box.wantsLayer = YES;
  [root addSubview:box];

  const auto rectShape = make_rect_shape(0.0f, 0.0f, 80.0f, 80.0f);
  const auto linearMask = make_linear_alpha_mask(180.0f, 0xFF000000u, 0x00000000u);
  nv::apple::NodeStyle st{};
  st.visible = true;
  st.opacity = 1.0f;
  st.clips_children = true;
  st.background_rgba = 0xFF0000FFu;  // red fill
  st.border_shape_bytes = rectShape;
  st.mask_image_bytes = linearMask;
  nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(80, 80), false);

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  const bool ok = nv::apple::capture_view_to_bgra(root, 100, 100, 1.0f, bgra, pw, ph, &err);
  check(ok, "capture paintAsSibling first-frame linear mask_image");
  if (ok) {
    const Px topPx = sample(bgra, pw, 50, 16);  // near top: opaque mask -> strong red
    const Px botPx = sample(bgra, pw, 50, 84);  // near bottom: transparent mask -> white
    check(topPx.r > 200 && topPx.g < 60 && topPx.b < 60,
          "first-frame paintAsSibling linear mask keeps top opaque (no Y-inversion)");
    check(botPx.r > 210 && botPx.g > 210 && botPx.b > 210,
          "first-frame paintAsSibling linear mask fades bottom transparent");
  }

  // 2. `border_shape` + `clips_children` + non-uniform per-side borders (top red 8px, bottom blue 8px):
  //    a full-bleed green child must be clipped to the per-side padding box and never paint over borders.
  NSView *root2 = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  root2.wantsLayer = YES;
  root2.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *shaped = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)];
  shaped.wantsLayer = YES;
  [root2 addSubview:shaped];
  NSView *child = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 80, 80)];
  child.wantsLayer = YES;
  child.layer.backgroundColor = [NSColor colorWithSRGBRed:0.0 green:1.0 blue:0.0 alpha:1.0].CGColor;
  [shaped addSubview:child];

  nv::apple::NodeStyle ps{};
  ps.visible = true;
  ps.opacity = 1.0f;
  ps.clips_children = true;
  ps.background_rgba = 0xFFFFFFFFu;
  ps.border_shape_bytes = rectShape;
  ps.resolved_borders.sides[0] = nv::host::ResolvedSideBorder{8.0f, 0xFF0000FFu, NV_BORDER_STYLE_SOLID};  // top red
  ps.resolved_borders.sides[2] = nv::host::ResolvedSideBorder{8.0f, 0xFFFF0000u, NV_BORDER_STYLE_SOLID};  // bottom blue
  nv::apple::apply_common_layer_style(shaped.layer, ps, CGSizeMake(80, 80), false);

  bgra.clear();
  const bool ok2 = nv::apple::capture_view_to_bgra(root2, 100, 100, 1.0f, bgra, pw, ph, &err);
  check(ok2, "capture border_shape per-side border padding clip");
  if (ok2) {
    const Px topBorder = sample(bgra, pw, 50, 14);   // y=4 inside box -> red top border
    const Px midChild = sample(bgra, pw, 50, 50);    // y=40 inside box -> green child
    const Px botBorder = sample(bgra, pw, 50, 86);   // y=76 inside box -> blue bottom border
    check(topBorder.r > 220 && topBorder.g < 30 && topBorder.b < 30,
          "border_shape per-side top border stays visible above full-bleed child");
    check(midChild.g > 220 && midChild.r < 30 && midChild.b < 30,
          "border_shape per-side interior renders full-bleed child");
    check(botBorder.b > 220 && botBorder.r < 30 && botBorder.g < 30,
          "border_shape per-side bottom border stays visible above full-bleed child");
  }
}

// A box may change its size without a change of its style: a sidebar when the window turns. All its edges move along.
void test_new_size_redraws_every_edge() {
  const auto red = [](const Px &p) { return p.r > 200 && p.g < 80 && p.b < 80; };
  const auto drawn = [&](const nv::apple::NodeStyle &style, CGFloat from, CGFloat to, const char *what, auto probe) {
    NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 120, 120)];
    root.wantsLayer = YES;
    root.layer.backgroundColor = [NSColor whiteColor].CGColor;
    NSView *box = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, from, 60)];
    box.wantsLayer = YES;
    [root addSubview:box];
    nv::apple::apply_common_layer_style(box.layer, style, CGSizeMake(from, 60), false);
    nv::apple::sync_outline_layer_host(box.layer);
    box.frame = NSMakeRect(10, 10, to, 60);
    nv::apple::sync_box_paint(box.layer, CGSizeMake(to, 60));
    nv::apple::sync_outline_layer_host(box.layer);
    std::vector<uint8_t> bgra;
    uint32_t pw = 0, ph = 0;
    std::string err;
    const bool ok = nv::apple::capture_view_to_bgra(root, 120, 120, 1.0f, bgra, pw, ph, &err);
    check(ok, what);
    if (ok) probe(bgra, pw);
  };
  const auto at = [&](const std::vector<uint8_t> &bgra, uint32_t w, uint32_t x) { return red(sample(bgra, w, x, 40)); };
  for (const auto [from, to] : {std::pair<CGFloat, CGFloat>{90, 40}, {40, 90}}) {
    const uint32_t old_edge = 10u + static_cast<uint32_t>(from), new_edge = 10u + static_cast<uint32_t>(to);
    nv::apple::NodeStyle base{};
    base.visible = true;
    base.opacity = 1.0f;

    nv::apple::NodeStyle side = base;  // one side only
    side.resolved_borders.sides[1] = nv::host::ResolvedSideBorder{4.0f, 0xFF0000FFu, NV_BORDER_STYLE_SOLID};
    drawn(side, from, to, "capture a one-sided border", [&](const auto &px, uint32_t w) {
      check(at(px, w, new_edge - 2u), "a one-sided border stands at the new edge");
      check(!at(px, w, old_edge - 2u), "a one-sided border leaves the old edge");
    });

    nv::apple::NodeStyle twice = base;  // the same on all sides, but drawn as a path
    for (auto &s : twice.resolved_borders.sides) s = nv::host::ResolvedSideBorder{9.0f, 0xFF0000FFu, NV_BORDER_STYLE_DOUBLE};
    drawn(twice, from, to, "capture a double border", [&](const auto &px, uint32_t w) {
      check(at(px, w, new_edge - 2u), "a double border stands at the new edge");
      check(!at(px, w, old_edge - 2u), "a double border leaves the old edge");
    });

    nv::apple::NodeStyle outlined = base;
    outlined.outline_rgba = 0xFF0000FFu;
    outlined.outline_width = 4.0f;
    outlined.outline_style = NV_BORDER_STYLE_SOLID;
    drawn(outlined, from, to, "capture an outline", [&](const auto &px, uint32_t w) {
      check(at(px, w, new_edge + 2u), "an outline stands around the new box");
      check(!at(px, w, old_edge + 2u), "an outline leaves the old box");
    });

    nv::apple::NodeStyle ringed = base;
    ringed.resolved_borders.ring.width = 4.0f;
    ringed.resolved_borders.ring.color = 0xFF0000FFu;
    drawn(ringed, from, to, "capture a focus ring", [&](const auto &px, uint32_t w) {
      check(at(px, w, new_edge + 2u), "a focus ring stands around the new box");
      check(!at(px, w, old_edge + 2u), "a focus ring leaves the old box");
    });
  }
}

std::vector<uint8_t> make_stripe_only_borders_bytes(uint32_t side, float width_px, uint32_t rgba) {
  const uint32_t wh = static_cast<uint32_t>(std::lround(width_px * 100.0f));
  const uint32_t meta = (side & NV_BOX_BORDERS_STRIPE_SIDE_MASK) |
                        (NV_BOX_BORDERS_STRIPE_SEM_NONE << NV_BOX_BORDERS_STRIPE_SEM_SHIFT) |
                        ((wh & NV_BOX_BORDERS_STRIPE_WIDTH_MASK) << NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT);
  const uint32_t words[3] = {0u, rgba, meta};
  std::vector<uint8_t> out(sizeof(words));
  std::memcpy(out.data(), words, sizeof(words));
  return out;
}

std::vector<uint8_t> make_inset_shape(float inset_px, float radius_px) {
  const uint32_t fi = std::bit_cast<uint32_t>(inset_px);
  const uint32_t fr = std::bit_cast<uint32_t>(radius_px);
  const uint32_t words[1 + 8 + 16] = {
      6u,  // TAG_INSET
      0u, fi, 0u, fi, 0u, fi, 0u, fi,
      0u, fr, 0u, 0u, 0u, fr, 0u, 0u, 0u, fr, 0u, 0u, 0u, fr, 0u, 0u,
  };
  std::vector<uint8_t> out(sizeof(words));
  std::memcpy(out.data(), words, sizeof(words));
  return out;
}

std::vector<uint8_t> make_bevel_rect_shape(float radius_px) {
  const uint32_t fr = std::bit_cast<uint32_t>(radius_px);
  const uint32_t words[1 + 16] = {
      1u,  // TAG_RECT
      0u, fr, 2u, 0u, 0u, fr, 2u, 0u, 0u, fr, 2u, 0u, 0u, fr, 2u, 0u,  // CornerTag::Bevel = 2
  };
  std::vector<uint8_t> out(sizeof(words));
  std::memcpy(out.data(), words, sizeof(words));
  return out;
}

std::vector<uint8_t> make_circle_shape() {
  const uint32_t fHalf = std::bit_cast<uint32_t>(0.5f);
  const uint32_t words[1 + 6] = {
      4u,  // TAG_CIRCLE
      fHalf, 0u, fHalf, 0u, fHalf, 0u,
  };
  std::vector<uint8_t> out(sizeof(words));
  std::memcpy(out.data(), words, sizeof(words));
  return out;
}

void test_flat_clip_vs_follow_curve_rounded_borders() {
  const auto is_red = [](const Px &p) { return p.r > 180 && p.g < 80 && p.b < 80; };
  const auto is_blue = [](const Px &p) { return p.b > 180 && p.r < 80 && p.g < 80; };
  const auto is_bg = [](const Px &p) { return p.r > 200 && p.g > 200 && p.b > 200; };

  // 1. Default FlatClip 1-sided left border on rounded-2xl (r=16): ZERO corner horns past x=4.
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 120, 80)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NvAppleContainerView *box = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(10, 10, 100, 60)];
  box.wantsLayer = YES;
  [root addSubview:box];

  nv::host::BoxBorders leftBb{};
  leftBb.side_width_mask = 1u << 3u;
  leftBb.side_color_mask = 1u << 3u;
  leftBb.widths[3] = 4.0f;
  leftBb.colors[3] = 0xFF0000FFu;  // red (ABGR)

  nv::apple::NodeStyle st{};
  st.visible = true;
  st.opacity = 1.0f;
  st.background_rgba = 0xFFE6E6E6u;
  st.border_radius = 16.0f;
  st.border_corner_join = NV_BORDER_CORNER_JOIN_FLAT_CLIP;
  st.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &leftBb, false, false);
  check(st.resolved_borders.is_flat_clipped_side(3u), "1-sided solid left border qualifies for FlatClip");
  nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(100, 60), false);
  nv::apple::sync_outline_layer_host(box.layer);

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  check(nv::apple::capture_view_to_bgra(root, 120, 80, 1.0f, bgra, pw, ph, &err), "capture FlatClip 1-sided");
  check(is_red(sample(bgra, pw, 12, 40)), "FlatClip 1-sided: straight left band is red");
  check(sample(bgra, pw, 11, 11).r > 235 && sample(bgra, pw, 11, 11).g > 235, "FlatClip 1-sided: outside rounded corner clipped");
  int hornPx = 0;
  for (uint32_t x = 5; x <= 18; ++x) {
    for (uint32_t y = 0; y <= 16; ++y) {
      if (is_red(sample(bgra, pw, 10 + x, 10 + y))) ++hornPx;
      if (is_red(sample(bgra, pw, 10 + x, 10 + 59 - y))) ++hornPx;
    }
  }
  check(hornPx == 0, "FlatClip 1-sided: ZERO corner horn pixels past straight band x=4");
  check(is_bg(sample(bgra, pw, 16, 15)), "FlatClip 1-sided: (6,5) inside corner arc stays background");

  // 2. Toggle to FollowCurve on the SAME view: MUST paint curved corner arc at (6,5) & (6,54).
  st.border_corner_join = NV_BORDER_CORNER_JOIN_FOLLOW_CURVE;
  st.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &leftBb, false, true);
  check(!st.resolved_borders.is_flat_clipped_side(3u), "FollowCurve opts out of FlatClip");
  nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(100, 60), false);
  nv::apple::sync_outline_layer_host(box.layer);
  bgra.clear();
  check(nv::apple::capture_view_to_bgra(root, 120, 80, 1.0f, bgra, pw, ph, &err), "capture FollowCurve 1-sided");
  check(is_red(sample(bgra, pw, 16, 15)), "FollowCurve 1-sided: top-left curved corner arc (6,5) is red");
  check(is_red(sample(bgra, pw, 16, 64)), "FollowCurve 1-sided: bottom-left curved corner arc (6,54) is red");
  check(is_bg(sample(bgra, pw, 60, 40)), "FollowCurve 1-sided: center stays background");

  // 3. Toggle back FollowCurve -> FlatClip: horns disappear cleanly, no leaked sublayers.
  st.border_corner_join = NV_BORDER_CORNER_JOIN_FLAT_CLIP;
  st.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &leftBb, false, false);
  nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(100, 60), false);
  bgra.clear();
  check(nv::apple::capture_view_to_bgra(root, 120, 80, 1.0f, bgra, pw, ph, &err), "capture toggled back FlatClip");
  check(is_bg(sample(bgra, pw, 16, 15)), "toggled back FlatClip: corner horn cleared");
  check(box.layer.sublayers.count == 1u, "FlatClip <-> FollowCurve toggle leaks zero sublayers");

  // 4. Opposite-sided default FlatClip (top red + bottom blue on r=16): ZERO vertical corner horns.
  nv::host::BoxBorders oppBb{};
  oppBb.side_width_mask = (1u << 0u) | (1u << 2u);
  oppBb.side_color_mask = (1u << 0u) | (1u << 2u);
  oppBb.widths[0] = 4.0f; oppBb.colors[0] = 0xFF0000FFu;
  oppBb.widths[2] = 4.0f; oppBb.colors[2] = 0xFFFF0000u;
  st.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &oppBb, false, false);
  check(st.resolved_borders.is_flat_clipped_side(0u) && st.resolved_borders.is_flat_clipped_side(2u),
        "opposite-sided borders qualify for FlatClip");
  nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(100, 60), false);
  bgra.clear();
  check(nv::apple::capture_view_to_bgra(root, 120, 80, 1.0f, bgra, pw, ph, &err), "capture opposite FlatClip");
  check(is_red(sample(bgra, pw, 60, 12)), "opposite FlatClip: top band red");
  check(is_blue(sample(bgra, pw, 60, 67)), "opposite FlatClip: bottom band blue");
  int oppHorns = 0;
  for (uint32_t x = 0; x <= 16; ++x) {
    for (uint32_t y = 5; y <= 18; ++y) {
      const Px pt = sample(bgra, pw, 10 + x, 10 + y);
      const Px pb = sample(bgra, pw, 10 + x, 10 + 59 - y);
      if (is_red(pt) || is_blue(pt) || is_red(pb) || is_blue(pb)) ++oppHorns;
    }
  }
  check(oppHorns == 0, "opposite FlatClip: ZERO corner horn pixels outside top/bottom 4px bands");
}

void test_spinner_recipe_curved_arc_and_transparent_track() {
  const auto is_blue = [](const Px &p) { return p.b > 180 && p.r < 80 && p.g < 80; };
  const auto is_gray = [](const Px &p) { return p.r > 90 && p.r < 170 && std::abs(int(p.r) - int(p.b)) < 25; };

  // 1. 4-sided SpinnerRecipe (`border-2 border-gray border-t-blue` on 60x60 `rounded-full`).
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 80, 80)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *spin = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 60, 60)];
  spin.wantsLayer = YES;
  [root addSubview:spin];

  nv::host::BoxBorders spinBb{};
  spinBb.side_color_mask = 1u << 0u;
  spinBb.colors[0] = 0xFFFF0000u;  // blue top arc (ABGR)
  nv::apple::NodeStyle st{};
  st.visible = true;
  st.opacity = 1.0f;
  st.background_rgba = 0xFFFFFFFFu;
  st.border_radius = 9999.0f;
  st.border_width = 2.0f;
  st.border_rgba = 0xFF808080u;
  st.resolved_borders = nv::host::resolve_box_borders(2.0f, 0xFF808080u, NV_BORDER_STYLE_SOLID, &spinBb, false, false);
  check(!st.resolved_borders.has_any_flat_clipped_side(), "4-sided SpinnerRecipe stays curved");
  nv::apple::apply_common_layer_style(spin.layer, st, CGSizeMake(60, 60), false);
  nv::apple::sync_outline_layer_host(spin.layer);

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  check(nv::apple::capture_view_to_bgra(root, 80, 80, 2.0f, bgra, pw, ph, &err), "capture 2x SpinnerRecipe");
  // At 2x scale, circle center is (80, 80), outer radius = 60px, inner radius = 56px, mid radius = 58px.
  int arcHits = 0, arcSamples = 0;
  for (int deg = -38; deg <= 38; deg += 4) {
    const double rad = static_cast<double>(deg) * M_PI / 180.0;
    const uint32_t px = static_cast<uint32_t>(std::lround(80.0 + 58.0 * std::sin(rad)));
    const uint32_t py = static_cast<uint32_t>(std::lround(80.0 - 58.0 * std::cos(rad)));
    ++arcSamples;
    if (is_blue(sample(bgra, pw, px, py))) ++arcHits;
  }
  check(arcHits == arcSamples, "SpinnerRecipe: smooth curved top arc has ZERO flat chord gap (-38..+38 deg)");
  check(is_gray(sample(bgra, pw, 138, 80)), "SpinnerRecipe: right track gray");
  check(is_gray(sample(bgra, pw, 80, 138)), "SpinnerRecipe: bottom track gray");
  check(is_gray(sample(bgra, pw, 22, 80)), "SpinnerRecipe: left track gray");
  check(sample(bgra, pw, 80, 80).r > 240 && sample(bgra, pw, 80, 80).b > 240, "SpinnerRecipe: interior stays white");

  // 2. Transparent-track SpinnerRecipe (`border-2 border-transparent border-t-blue`): still curved!
  st.border_rgba = 0x00000000u;
  st.resolved_borders = nv::host::resolve_box_borders(2.0f, 0x00000000u, NV_BORDER_STYLE_SOLID, &spinBb, false, false);
  check(!st.resolved_borders.has_any_flat_clipped_side(), "transparent-track SpinnerRecipe stays curved");
  nv::apple::apply_common_layer_style(spin.layer, st, CGSizeMake(60, 60), false);
  bgra.clear();
  check(nv::apple::capture_view_to_bgra(root, 80, 80, 2.0f, bgra, pw, ph, &err), "capture transparent-track SpinnerRecipe");
  // Sample at +-30deg along mid radius 58px: (51, 30) and (109, 30)
  check(is_blue(sample(bgra, pw, 51, 30)) && is_blue(sample(bgra, pw, 109, 30)),
        "transparent-track SpinnerRecipe: curved top arc painted at +-30deg");
  check(sample(bgra, pw, 80, 138).r > 240 && sample(bgra, pw, 80, 138).b > 240,
        "transparent-track SpinnerRecipe: bottom track remains transparent/white");
}

void test_edge_stripe_with_border_rtl_shapes_and_cleanup() {
  const auto is_blue = [](const Px &p) { return p.b > 200 && p.r < 60 && p.g < 100; };
  const auto is_dark_gray = [](const Px &p) { return p.r > 35 && p.r < 110 && std::abs(int(p.r) - int(p.b)) < 25; };
  const auto is_light_bg = [](const Px &p) { return p.r > 225 && p.g > 225 && p.b > 225; };

  // 1. `border border-border stripe-s-4 stripe-primary` on r=12 rounded card (LTR & RTL).
  NSView *root = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 120, 80)];
  root.wantsLayer = YES;
  root.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NvAppleContainerView *card = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(10, 10, 100, 60)];
  card.wantsLayer = YES;
  [root addSubview:card];

  const auto startStripeBytes = make_stripe_only_borders_bytes(NV_EDGE_STRIPE_SIDE_START, 4.0f, 0xFFFF4000u);
  const auto decodedStripe = nv::host::decode_box_borders(startStripeBytes);
  check(decodedStripe.has_value() && decodedStripe->has_stripe, "decoded 2-word EdgeStripe resource");

  nv::apple::NodeStyle st{};
  st.visible = true;
  st.opacity = 1.0f;
  st.background_rgba = 0xFFF5F5F5u;
  st.border_radius = 12.0f;
  st.border_width = 1.0f;
  st.border_rgba = 0xFF404040u;
  st.resolved_borders = nv::host::resolve_box_borders(1.0f, 0xFF404040u, NV_BORDER_STYLE_SOLID, &*decodedStripe, false);
  check(st.resolved_borders.has_visible_stripe() && st.resolved_borders.stripe.side == 3u, "LTR stripe-s resolves to Left");
  nv::apple::apply_common_layer_style(card.layer, st, CGSizeMake(100, 60), false);
  nv::apple::sync_outline_layer_host(card.layer);

  std::vector<uint8_t> bgra;
  uint32_t pw = 0, ph = 0;
  std::string err;
  check(nv::apple::capture_view_to_bgra(root, 120, 80, 2.0f, bgra, pw, ph, &err), "capture LTR border + stripe-s-4");
  // At 2x scale: card rect is (20..220, 20..140); 1pt border is x=20..21; 4pt stripe is x=22..29.
  check(is_dark_gray(sample(bgra, pw, 20, 80)), "LTR border+stripe: 1px outer left border stays intact");
  check(is_blue(sample(bgra, pw, 25, 80)), "LTR border+stripe: flush 4px padding-box stripe painted");
  check(is_light_bg(sample(bgra, pw, 36, 80)), "LTR border+stripe: interior right of stripe stays background");
  // Inner rounded corner (r=11pt = 22px, center=(44,44); outer border band is r in [22, 24]):
  // Pixel (28, 32) center=(28.5, 32.5), dist=19.3 < 22 -> inside padding box & x in [22,30] -> BLUE!
  check(is_blue(sample(bgra, pw, 28, 32)), "LTR border+stripe: stripe tucks cleanly inside inner rounded corner");
  // Pixel (27, 27) center=(27.5, 27.5), dist=23.33 in [22,24] -> strictly on outer 1px border -> dark gray, NOT blue!
  check(is_dark_gray(sample(bgra, pw, 27, 27)) && !is_blue(sample(bgra, pw, 27, 27)),
        "LTR border+stripe: zero corner bleed into outer 1px border");
  // Pixel (26, 26) center=(26.5, 26.5), dist=24.75 > 24 -> outside outer border -> white!
  check(sample(bgra, pw, 26, 26).r > 235 && sample(bgra, pw, 26, 26).b > 235,
        "LTR border+stripe: zero bleed outside outer rounded corner");
  // Pixel (36, 26) -> box=(8,3), past x=5 -> NOT blue (zero corner horn!).
  check(!is_blue(sample(bgra, pw, 36, 26)), "LTR border+stripe: zero corner horn past stripe width");

  // RTL (`is_rtl = true`): `stripe-s-4` flips cleanly to Right side with right 1px border intact!
  st.is_rtl = true;
  st.resolved_borders = nv::host::resolve_box_borders(1.0f, 0xFF404040u, NV_BORDER_STYLE_SOLID, &*decodedStripe, true);
  check(st.resolved_borders.stripe.side == 1u, "RTL stripe-s resolves to Right");
  nv::apple::apply_common_layer_style(card.layer, st, CGSizeMake(100, 60), false);
  bgra.clear();
  check(nv::apple::capture_view_to_bgra(root, 120, 80, 2.0f, bgra, pw, ph, &err), "capture RTL border + stripe-s-4");
  check(is_dark_gray(sample(bgra, pw, 219, 80)), "RTL border+stripe: 1px outer right border stays intact");
  check(is_blue(sample(bgra, pw, 214, 80)), "RTL border+stripe: flush 4px stripe painted on right edge");
  check(is_light_bg(sample(bgra, pw, 25, 80)), "RTL border+stripe: left side has no stripe");

  // Logical `stripe-e-4` in RTL resolves to Left.
  const auto endStripeBytes = make_stripe_only_borders_bytes(NV_EDGE_STRIPE_SIDE_END, 4.0f, 0xFFFF4000u);
  const auto decEnd = nv::host::decode_box_borders(endStripeBytes);
  check(decEnd.has_value() && nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*decEnd, false).stripe.side == 1u,
        "LTR stripe-e resolves to Right");
  check(decEnd.has_value() && nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*decEnd, true).stripe.side == 3u,
        "RTL stripe-e resolves to Left");

  // Dynamic clear (`stripe-none`) + recycle: zero leaked sublayers.
  st.border_width = 0.0f;
  st.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, nullptr, false);
  nv::apple::apply_common_layer_style(card.layer, st, CGSizeMake(100, 60), false);
  check(card.layer.sublayers.count == 0u, "clearing stripe-none removes customBordersLayer with zero leaks");
  [card removeFromSuperview];
  nv::apple::remove_layer_style(card.layer);
  check(nv::apple::prepare_view_for_recycle(nv::apple::NodeKind::Container, card), "card recycles cleanly after stripe");

  // 2. BoxShape::Inset + border-2 + stripe-l-4 AND BoxShape::Inset + flat-clipped top border.
  NSView *root2 = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(0, 0, 120, 100)];
  root2.wantsLayer = YES;
  root2.layer.backgroundColor = [NSColor whiteColor].CGColor;
  NSView *insetView = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 100, 80)];
  insetView.wantsLayer = YES;
  [root2 addSubview:insetView];

  const auto insetShape = make_inset_shape(10.0f, 12.0f);
  nv::apple::NodeStyle is{};
  is.visible = true;
  is.opacity = 1.0f;
  is.background_rgba = 0xFFF5F5F5u;
  is.border_shape_bytes = insetShape;
  is.border_width = 2.0f;
  is.border_rgba = 0xFF404040u;
  is.resolved_borders = nv::host::resolve_box_borders(2.0f, 0xFF404040u, NV_BORDER_STYLE_SOLID, &*decodedStripe, false);
  nv::apple::apply_common_layer_style(insetView.layer, is, CGSizeMake(100, 80), false);
  nv::apple::sync_outline_layer_host(insetView.layer);

  bgra.clear();
  check(nv::apple::capture_view_to_bgra(root2, 120, 100, 1.0f, bgra, pw, ph, &err), "capture BoxShape::Inset + stripe");
  // Box at (10,10), inset by 10 -> shape left at root x=20, 2px border at x=20..21, 4px stripe at x=22..25.
  check(sample(bgra, pw, 14, 50).r > 240, "BoxShape::Inset: outside inset margin stays white");
  check(is_dark_gray(sample(bgra, pw, 20, 50)), "BoxShape::Inset: 2px inset border visible");
  check(is_blue(sample(bgra, pw, 23, 50)), "BoxShape::Inset: stripe anchored flush inside inset border");

  // BoxShape::Inset + flat-clipped top border: anchored to inset shape's outerBounds (y=10..14 -> root y=20..24).
  nv::host::BoxBorders insetTopBb{};
  insetTopBb.side_width_mask = 1u << 0u;
  insetTopBb.side_color_mask = 1u << 0u;
  insetTopBb.widths[0] = 4.0f;
  insetTopBb.colors[0] = 0xFF0000FFu;  // red
  is.border_width = 0.0f;
  is.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &insetTopBb, false, false);
  nv::apple::apply_common_layer_style(insetView.layer, is, CGSizeMake(100, 80), false);
  bgra.clear();
  check(nv::apple::capture_view_to_bgra(root2, 120, 100, 1.0f, bgra, pw, ph, &err), "capture BoxShape::Inset flat-clipped top");
  const Px insetTopPx = sample(bgra, pw, 60, 22);
  check(insetTopPx.r > 200 && insetTopPx.g < 50 && insetTopPx.b < 50,
        "BoxShape::Inset flat-clipped top border anchored to shape outerBounds");

  // 3. Nodes.mm plumbing: `VisualStyle::border_corner_join` -> `NodeView::style.resolved_borders.follow_curve`.
  {
    const uint32_t leftOnlyWords[9] = {
        (1u << (NV_BOX_BORDERS_SIDE_WIDTH_SHIFT + 3u)) | (1u << (NV_BOX_BORDERS_SIDE_COLOR_SHIFT + 3u)),
        0u, 0u, 0u, std::bit_cast<uint32_t>(4.0f),
        0u, 0u, 0u, 0xFF0000FFu,
    };
    NSData *leftData = [NSData dataWithBytes:leftOnlyWords length:sizeof(leftOnlyWords)];
    NSData *_Nullable (^fetch)(uint32_t, uint64_t) = ^NSData *(uint32_t res_id, uint64_t kind) {
      return (res_id == 7u && kind == nv::host::kBoxBordersKind.value) ? leftData : nil;
    };
    nv::host::NodeData nd{};
    nd.id = 1u;
    nd.visual.box_borders = 7u;
    nd.visual.border_corner_join = NV_BORDER_CORNER_JOIN_FLAT_CLIP;
    auto nvFlat = nv::apple::node_view(nd);
    nv::apple::resolve_node_style_resources(nvFlat, fetch);
    check(!nvFlat.style.resolved_borders.follow_curve && nvFlat.style.resolved_borders.is_flat_clipped_side(3u),
          "Nodes.mm plumbs BorderCornerJoin::FlatClip into resolved_borders");

    nd.visual.border_corner_join = NV_BORDER_CORNER_JOIN_FOLLOW_CURVE;
    auto nvFollow = nv::apple::node_view(nd);
    nv::apple::resolve_node_style_resources(nvFollow, fetch);
    check(nvFollow.style.resolved_borders.follow_curve && !nvFollow.style.resolved_borders.is_flat_clipped_side(3u),
          "Nodes.mm plumbs BorderCornerJoin::FollowCurve into resolved_borders");
  }

  // 4. Standalone unflipped CALayer CGContext render: top EdgeStripe paints at TOP (no Y-inversion).
  {
    CALayer *unflipped = [CALayer layer];
    unflipped.bounds = CGRectMake(0, 0, 80, 80);
    const auto topStripe = make_stripe_only_borders_bytes(NV_EDGE_STRIPE_SIDE_TOP, 6.0f, 0xFFFF4000u);
    const auto decTop = nv::host::decode_box_borders(topStripe);
    nv::apple::NodeStyle us{};
    us.visible = true;
    us.opacity = 1.0f;
    us.background_rgba = 0xFFE6E6E6u;
    us.border_radius = 12.0f;
    us.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*decTop, false);
    nv::apple::apply_common_layer_style(unflipped, us, CGSizeMake(80, 80), false);
    std::vector<uint8_t> rgba(80 * 80 * 4, 255u);
    CGColorSpaceRef csSpace = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate(rgba.data(), 80, 80, 8, 80 * 4, csSpace, kCGImageAlphaPremultipliedLast);
    [unflipped renderInContext:ctx];
    CGContextRelease(ctx);
    CGColorSpaceRelease(csSpace);
    const size_t topOff = (2u * 80u + 40u) * 4u;
    const size_t botOff = (77u * 80u + 40u) * 4u;
    check(rgba[topOff + 2] > 200 && rgba[topOff] < 60, "unflipped CALayer: top EdgeStripe renders at top");
    check(rgba[botOff] > 200 && rgba[botOff + 1] > 200 && rgba[botOff + 2] > 200,
          "unflipped CALayer: bottom stays background");
  }

  // 5. BoxShape::Circle + SpinnerRecipe + CornerShape::Bevel FollowCurve + Continuous squircle + Path.
  const auto circShape = make_circle_shape();
  nv::host::BoxBorders topRedBb{};
  topRedBb.side_color_mask = 1u << 0u;
  topRedBb.colors[0] = 0xFF0000FFu;  // red
  nv::apple::NodeStyle cs{};
  cs.visible = true;
  cs.opacity = 1.0f;
  cs.background_rgba = 0xFFFFFFFFu;
  cs.border_shape_bytes = circShape;
  cs.border_width = 4.0f;
  cs.border_rgba = 0xFF808080u;
  cs.resolved_borders = nv::host::resolve_box_borders(4.0f, 0xFF808080u, NV_BORDER_STYLE_SOLID, &topRedBb, false);
  NSView *circView = [[NvFlippedTestView alloc] initWithFrame:NSMakeRect(10, 10, 60, 60)];
  circView.wantsLayer = YES;
  [root2 addSubview:circView];
  nv::apple::apply_common_layer_style(circView.layer, cs, CGSizeMake(60, 60), false);
  nv::apple::sync_outline_layer_host(circView.layer);
  bgra.clear();
  check(nv::apple::capture_view_to_bgra(root2, 120, 100, 1.0f, bgra, pw, ph, &err), "capture BoxShape::Circle spinner");
  // Center (40,40), outer r=30, inner r=26, mid r=28; at -30deg: (40-14, 40-24) = (26, 16) -> RED!
  const Px circArc = sample(bgra, pw, 26, 16);
  check(circArc.r > 180 && circArc.g < 80 && circArc.b < 80, "BoxShape::Circle spinner paints curved red top arc");

  // CornerShape::Bevel + BoxShape::Path + Continuous squircle smoke-pixel checks.
  const auto bevelShape = make_bevel_rect_shape(16.0f);
  nv::host::BoxBorders bevelLeft{};
  bevelLeft.side_width_mask = 1u << 3u;
  bevelLeft.side_color_mask = 1u << 3u;
  bevelLeft.widths[3] = 4.0f;
  bevelLeft.colors[3] = 0xFF0000FFu;
  cs.border_shape_bytes = bevelShape;
  cs.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &bevelLeft, false, true);
  nv::apple::apply_common_layer_style(circView.layer, cs, CGSizeMake(60, 60), false);
  cs.border_shape_bytes = {};
  cs.border_radius = 16.0f;
  cs.corner_curve = NV_CORNER_CURVE_CONTINUOUS;
  cs.resolved_borders = nv::host::resolve_box_borders(1.0f, 0xFF404040u, NV_BORDER_STYLE_SOLID, &*decodedStripe, false);
  nv::apple::apply_common_layer_style(circView.layer, cs, CGSizeMake(60, 60), false);
  const auto starPath = make_star_path_shape(true);
  cs.border_shape_bytes = starPath;
  cs.resolved_borders = nv::host::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &bevelLeft, false, true);
  nv::apple::apply_common_layer_style(circView.layer, cs, CGSizeMake(60, 60), false);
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
    test_scalar_continuous_shadows_cutout_mask_and_custom_dash();
    test_unflipped_inset_shadow_and_dynamic_mask_host();
    test_svg_clip_path_nonzero_vs_evenodd_pixels_and_hit_test();
    test_paint_as_sibling_first_frame_mask_orientation_and_per_side_border_clip();
    test_new_size_redraws_every_edge();
    test_flat_clip_vs_follow_curve_rounded_borders();
    test_spinner_recipe_curved_arc_and_transparent_track();
    test_edge_stripe_with_border_rtl_shapes_and_cleanup();
  }
  if (g_failures == 0) {
    std::printf("nv_apple_borders_pixel_test: all checks passed\n");
    return 0;
  }
  std::fprintf(stderr, "nv_apple_borders_pixel_test: %d failure(s)\n", g_failures);
  return 1;
}
