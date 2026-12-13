// macOS headless `--screenshot` PNG capture + loopback `--ws` 2-tier hot-reload tests:
// (a) Offscreen capture at scale 2.0 verifying PNG signature, exact 2x IHDR dimensions,
//     AppKit control + `NvApplePaintHostView` + upright `IOSurfaceRef`-backed `CALayer`
//     sentinel pixels, and zero visible windows.
// (b) Gradient backgrounds through NV02, retained layers and offscreen compositing.
// (c) Loopback RFC-6455 WS server testing `ClientHello`, Tier-1 `TemplatePatch`,
//     Tier-2 state-preserving `DylibReload`, bad-dylib recovery, and `ReloadAck`.
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <IOSurface/IOSurfaceRef.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>

#import <nv/apple/offscreen_capture.h>
#import <nv/apple/paint_host_view.h>
#import <nv/macos_shell/testing/harness.hpp>
#import "../Modules.h"
#import "../Screenshot.h"

#include <nv/host/testing/loopback_ws_server.hpp>
#include <nv/host/testing/scratch_dir.hpp>

#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstring>
#include <future>
#include <memory>
#include <optional>
#include <string>
#include <thread>
#include <variant>
#include <vector>

namespace {

using nv::host::ClientHelloMsg;
using nv::host::HotPatchMsg;
using nv::host::ReloadAckMsg;
using nv::host::TemplatePatchMsg;
using nv::host::testing::LoopbackWsServer;
using nv::host::testing::ScratchDir;

/// Simple `PaintComponent` painting solid green (0, 255, 0) in `NvApplePaintHostView`.
class GreenPaintComponent final : public nv::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return 0xDEADBEEF00000001ULL; }
  void bind(const nv::host::SceneReader &) noexcept override {}
  void prepare_batch(const nv::host::SceneReader &, const nv::host::SceneTables &,
                     const nv::host::TableReader &, std::span<const uint32_t>,
                     std::span<const uint32_t>, std::span<const uint32_t>,
                     nv::host::ResourceBinder &, NvAppleResourceProvider _Nullable,
                     NvAppleInvalidateNode _Nullable, bool) override {}
  bool has_payload(uint32_t) const noexcept override { return true; }
  size_t payload_byte_length(uint32_t) const noexcept override { return 4u; }
  nv::apple::PaintPhase phase() const noexcept override { return nv::apple::PaintPhase::BeforeBorders; }
  void paint(const nv::apple::PaintContext &p) const noexcept override {
    if (p.ctx == nullptr) return;
    CGContextSetRGBFillColor(p.ctx, 0.0, 1.0, 0.0, 1.0);
    CGContextFillRect(p.ctx, p.bounds);
  }
};

struct DecodedRgba {
  uint32_t width = 0u;
  uint32_t height = 0u;
  std::vector<uint8_t> pixels;  // top-down RGBA8

  bool pixel_near(uint32_t x, uint32_t y, uint8_t r, uint8_t g, uint8_t b, int tol = 12) const {
    if (x >= width || y >= height) return false;
    const size_t off = (static_cast<size_t>(y) * width + x) * 4u;
    return std::abs(static_cast<int>(pixels[off + 0u]) - static_cast<int>(r)) <= tol &&
           std::abs(static_cast<int>(pixels[off + 1u]) - static_cast<int>(g)) <= tol &&
           std::abs(static_cast<int>(pixels[off + 2u]) - static_cast<int>(b)) <= tol;
  }
};

DecodedRgba decode_png_rgba(const std::string &path) {
  DecodedRgba out;
  NSString *nsPath = [NSString stringWithUTF8String:path.c_str()];
  NSURL *url = [NSURL fileURLWithPath:nsPath];
  CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)url, nullptr);
  if (src == nullptr) return out;
  CGImageRef img = CGImageSourceCreateImageAtIndex(src, 0u, nullptr);
  CFRelease(src);
  if (img == nullptr) return out;
  out.width = static_cast<uint32_t>(CGImageGetWidth(img));
  out.height = static_cast<uint32_t>(CGImageGetHeight(img));
  out.pixels.resize(static_cast<size_t>(out.width) * out.height * 4u, 0u);
  CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  CGContextRef ctx = CGBitmapContextCreate(
      out.pixels.data(), out.width, out.height, 8u, static_cast<size_t>(out.width) * 4u, cs,
      static_cast<CGBitmapInfo>(static_cast<uint32_t>(kCGBitmapByteOrder32Big) |
                                static_cast<uint32_t>(kCGImageAlphaPremultipliedLast)));
  CGColorSpaceRelease(cs);
  if (ctx != nullptr) {
    CGContextDrawImage(ctx, CGRectMake(0.0, 0.0, out.width, out.height), img);
    CGContextRelease(ctx);
  }
  CGImageRelease(img);
  return out;
}

IOSurfaceRef create_two_tone_iosurface(uint32_t w, uint32_t h) {
  NSDictionary *props = @{
    (__bridge NSString *)kIOSurfaceWidth : @(w),
    (__bridge NSString *)kIOSurfaceHeight : @(h),
    (__bridge NSString *)kIOSurfaceBytesPerElement : @4,
    (__bridge NSString *)kIOSurfaceBytesPerRow : @(w * 4u),
    (__bridge NSString *)kIOSurfacePixelFormat : @(static_cast<uint32_t>('BGRA')),
  };
  IOSurfaceRef surf = IOSurfaceCreate((__bridge CFDictionaryRef)props);
  if (surf == nullptr) return nullptr;
  IOSurfaceLock(surf, 0u, nullptr);
  auto *base = static_cast<uint8_t *>(IOSurfaceGetBaseAddress(surf));
  const size_t bpr = IOSurfaceGetBytesPerRow(surf);
  for (uint32_t y = 0u; y < h; ++y) {
    uint8_t *row = base + static_cast<size_t>(y) * bpr;
    const bool topHalf = (y < h / 2u);
    for (uint32_t x = 0u; x < w; ++x) {
      // BGRA: top half solid red (R=255,G=0,B=0), bottom half solid blue (R=0,G=0,B=255).
      row[x * 4u + 0u] = topHalf ? 0u : 255u;
      row[x * 4u + 1u] = 0u;
      row[x * 4u + 2u] = topHalf ? 255u : 0u;
      row[x * 4u + 3u] = 255u;
    }
  }
  IOSurfaceUnlock(surf, 0u, nullptr);
  return surf;
}

void test_offscreen_capture_hybrid_2x() {
  ScratchDir dir("nv-macos-offscreen-cap");
  const std::string pngPath = dir.file("hybrid.png");

  RCTNvMacComponentView *root = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 120)];
  root.wantsLayer = YES;
  CHECK([root attachNvInterface:&DemoApp::get_interface surfaceId:1u]);

  // 1. Native AppKit control (NSButton) on the left.
  NSButton *btn = [NSButton buttonWithTitle:@"OK" target:nil action:nil];
  btn.frame = NSMakeRect(4, 4, 56, 28);
  [root addSubview:btn];

  // 2. `NvApplePaintHostView` (custom CG `drawRect:` green sentinel) at x=[68..128], y=[10..110].
  NvApplePaintHostView *paintView = [[NvApplePaintHostView alloc] initWithFrame:NSMakeRect(68, 10, 60, 100)];
  [paintView setPaintComponent:std::make_shared<GreenPaintComponent>() forNodeId:900u];
  [root addSubview:paintView];

  // 3. `IOSurfaceRef`-backed `CALayer` sublayer (top half RED, bottom half BLUE) at x=[136..196], y=[10..110].
  IOSurfaceRef surf = create_two_tone_iosurface(60u, 100u);
  CHECK(surf != nullptr);
  NSView *gpuHost = [[NSView alloc] initWithFrame:NSMakeRect(136, 10, 60, 100)];
  gpuHost.wantsLayer = YES;
  gpuHost.layer.contents = (__bridge id)surf;
  gpuHost.layer.contentsGravity = kCAGravityResize;
  [root addSubview:gpuHost];

  std::string err;
  CHECK(nv::apple::capture_view_to_png(root, 200, 120, 2.0f, pngPath, &err));

  // Verify zero visible windows were opened.
  for (NSWindow *w in NSApp.windows) CHECK(!w.isVisible);

  // Verify PNG signature and exact 2x IHDR dimensions (400x240).
  uint32_t ihdrW = 0u, ihdrH = 0u;
  CHECK(nv::host::testing::read_png_ihdr(pngPath, ihdrW, ihdrH));
  CHECK(ihdrW == 400u && ihdrH == 240u);

  const DecodedRgba img = decode_png_rgba(pngPath);
  CHECK(img.width == 400u && img.height == 240u);
  // Green `NvApplePaintHostView` sentinel at center (98*2, 60*2) = (196, 120).
  CHECK(img.pixel_near(196u, 120u, 0u, 255u, 0u));
  // Upright `IOSurfaceRef` sentinel: top half RED at (166*2, 35*2) = (332, 70),
  // bottom half BLUE at (166*2, 85*2) = (332, 170).
  CHECK(img.pixel_near(332u, 70u, 255u, 0u, 0u));
  CHECK(img.pixel_near(332u, 170u, 0u, 0u, 255u));

  gpuHost.layer.contents = nil;
  CFRelease(surf);
  [root teardownNvSession];
}

void define_linear(nv::host::Nv02Writer &w, uint32_t resource, float angle) {
  using nv::host::BackgroundFill;
  using nv::host::rgba;
  nv::host::BinWriter fill;
  fill.u32(static_cast<uint32_t>(BackgroundFill::Kind::Linear));
  fill.f32(angle);
  fill.u32(2u);
  fill.f32(0.0f);
  fill.u32(rgba(255, 0, 0));
  fill.f32(1.0f);
  fill.u32(rgba(0, 0, 255));
  w.define_resource(resource, nv::host::kBackgroundFillKind, fill.bytes());
}

void test_gradient_backgrounds() {
  using nv::host::BackgroundFill;
  using nv::host::length_points;
  using nv::host::rgba;
  ScratchDir dir("nv-macos-gradients");
  const std::string path = dir.file("boxes.png");
  RCTNvMacComponentView *root = make_view();
  [root.nvHost updateSurfaceWidth:400.0f height:300.0f scaleFactor:1.0f];
  auto capture = [&] {
    CHECK(nv::apple::capture_view_to_png(root, 400, 300, 1.0f, path));
    return decode_png_rgba(path);
  };
  nv::host::Nv02Writer w;
  auto submit = [&](uint64_t revision) {
    const auto frame = w.finish(revision);
    CHECK([root.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);
  };
  for (uint32_t node : {1u, 2u, 3u, 4u, 5u}) w.create(node);
  w.set_children(1u, std::array{2u, 3u, 5u});
  CHECK(w.set_str(5u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Native text"));
  CHECK(w.set(5u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, rgba(255, 255, 255)));
  CHECK(w.set_f32(5u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 22.0f));
  CHECK(w.set(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 1u));
  CHECK(w.set(5u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(200)));
  CHECK(w.set(5u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(100)));
  w.set_children(2u, std::array{4u});
  CHECK(w.set(4u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE));
  CHECK(w.set(4u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, length_points(180)));
  CHECK(w.set(4u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, length_points(20)));
  CHECK(w.set(4u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(40)));
  CHECK(w.set(4u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(20)));
  CHECK(w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, static_cast<uint32_t>(-3)));
  CHECK(w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, rgba(255, 255, 255)));
  CHECK(w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, rgba(0, 0, 0)));
  define_linear(w, 1u, 90.0f);
  for (uint32_t node : {2u, 3u}) {
    CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(200)));
    CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(100)));
    CHECK(w.set(node, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 1u));
    CHECK(w.set_f32(node, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 32));
  }
  CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, rgba(0, 255, 0)));
  submit(1u);
  const auto img = capture();
  CHECK(img.pixel_near(190, 30, 255, 255, 255));  // negative z-index still paints above the box fill
  CHECK(img.pixel_near(210, 30, 255, 255, 255));  // rounding the fill leaves overflow visible
  CHECK(img.pixel_near(194, 250, 0, 0, 255, 60));
  int whiteText = 0;
  for (uint32_t y = 200; y < 230; ++y) {
    for (uint32_t x = 0; x < 120; ++x) whiteText += img.pixel_near(x, y, 255, 255, 255);
  }
  CHECK(whiteText > 30);  // the gradient must not cover the label's own contents
  for (uint32_t node : {2u, 3u}) {
    NSView *box = [root nativeViewForNodeId:node];
    CHECK(box != nil && near(box.frame.size.width, 200) && near(box.frame.size.height, 100));
    const auto rect = [box convertRect:box.bounds toView:root];
    const uint32_t x = rect.origin.x, y = rect.origin.y;
    CHECK(img.pixel_near(x + 1, y + 1, 0, 0, 0));
    CHECK(img.pixel_near(x + 5, y + 50, 255, 0, 0, 60));
    CHECK(img.pixel_near(x + 194, y + 50, 0, 0, 255, 60));
  }
  w.define_resource(2u, nv::host::kBoxShapeKind, std::array<uint8_t, 4>{3u});  // BoxShape::Capsule
  CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, 2u));
  submit(2u);
  const auto shaped = capture();
  CHECK(shaped.pixel_near(5, 50, 255, 0, 0, 60));
  CHECK(shaped.pixel_near(194, 50, 0, 0, 255, 60));
  CHECK(shaped.pixel_near(10, 10, 0, 0, 0));
  CHECK(shaped.pixel_near(190, 30, 255, 255, 255));

  // Return to a rectangle with a clip path and replace the shared fill. Node 3 gets only
  // resource dirtiness. The transparent edge must show the black backdrop on both cards.
  CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, 0u));
  CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_CLIP_PATH, 2u));
  CHECK(w.set_f32(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 0));
  nv::host::BinWriter fill;
  fill.u32(static_cast<uint32_t>(BackgroundFill::Kind::Radial));
  fill.f32(0.25f);
  fill.f32(0.25f);
  fill.f32(1.0f);
  fill.u32(2u);
  fill.f32(0.0f);
  fill.u32(rgba(255, 255, 255));
  fill.f32(1.0f);
  fill.u32(rgba(255, 255, 255, 0));
  w.define_resource(1u, nv::host::kBackgroundFillKind, fill.bytes());
  submit(3u);
  const auto radial = capture();
  CHECK(radial.pixel_near(10, 10, 0, 0, 0));
  CHECK(radial.pixel_near(210, 30, 0, 0, 0));  // clip-path now clips the overflowing child
  for (uint32_t y : {25u, 125u}) {
    CHECK(radial.pixel_near(50, y, 255, 255, 255));
    CHECK(radial.pixel_near(175, y, 0, 0, 0));
  }

  w.set_children(1u, std::array{2u, 3u});
  w.remove(5u);  // the label's gradient sibling must disappear with its owner
  const auto wide = nv::host::encode_wide_solid_fill({1, 0, 0, 0.75f, nv::host::ColorSpace::DisplayP3});
  w.define_resource(1u, nv::host::kBackgroundFillKind, wide);
  submit(4u);
  NSView *card = [root nativeViewForNodeId:2u];
  CGColorRef color = card.layer.backgroundColor;
  CHECK(color != nil && std::abs(CGColorGetAlpha(color) - 0.75) < 0.01);
  CHECK(color != nil && CFEqual(CGColorSpaceGetName(CGColorGetColorSpace(color)), kCGColorSpaceDisplayP3));
  CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 0u));
  CHECK(w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 0u));
  submit(5u);
  const auto solid = capture();
  CHECK(solid.pixel_near(50, 25, 0, 255, 0));
  CHECK(solid.pixel_near(50, 125, 0, 0, 0));
  CHECK(solid.pixel_near(50, 225, 0, 0, 0));
}

void test_gradient_sibling_order() {
  using nv::host::length_points;
  using nv::host::rgba;
  ScratchDir dir("nv-macos-sibling-paint");
  const auto file = dir.file("overlap.png");
  RCTNvMacComponentView *root = make_view();
  [root.nvHost updateSurfaceWidth:400.0f height:300.0f scaleFactor:1.0f];
  nv::host::Nv02Writer w;
  auto capture = [&](uint64_t revision) {
    const auto frame = w.finish(revision);
    CHECK([root.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);
    CHECK(nv::apple::capture_view_to_png(root, 400, 300, 1.0f, file));
    return decode_png_rgba(file);
  };
  w.create(1u);
  for (uint32_t node : {2u, 3u, 4u, 5u}) {
    w.create(node);
    CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE));
    CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(node == 5u ? 300 : 200)));
    CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(100)));
    CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, length_points(0)));
    CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, length_points(node >= 4u ? 100 * (node - 3) : 0)));
  }
  CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, rgba(0, 255, 0)));
  CHECK(w.set_str(3u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Native label"));
  define_linear(w, 1u, 180.0f);
  define_linear(w, 2u, 135.0f);
  define_linear(w, 3u, 90.0f);
  CHECK(w.set(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 3u));
  CHECK(w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 1u));
  CHECK(w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 2u));
  w.set_children(1u, std::array{2u, 3u, 4u, 5u});
  auto check_label = [](const DecodedRgba &img) {
    CHECK(img.pixel_near(180, 3, 255, 0, 0, 55));
    CHECK(img.pixel_near(180, 96, 0, 0, 255, 55));
  };
  const auto first = capture(1u);
  check_label(first);
  // A 135-degree normal on a 2:1 box projects the right edge twice as far as the bottom.
  // Compare to an axis-aligned reference in the same color space. Projection
  // along (1, 1) has parameter (x + y) / 300 over a 200 x 100 rectangle.
  CHECK(first.width == 400 && first.height == 300);
  if (first.width == 400 && first.height == 300) {
    for (uint32_t x : {2u, 50u, 100u, 150u, 197u}) {
      for (uint32_t y : {2u, 50u, 97u}) {
        const auto *ref = first.pixels.data() + (250u * first.width + x + y) * 4u;
        CHECK(first.pixel_near(x, 100u + y, ref[0], ref[1], ref[2]));
      }
    }
  }

  w.set_children(1u, std::array{3u, 2u, 4u});
  CHECK(capture(2u).pixel_near(180, 3, 0, 255, 0));
  w.set_children(1u, std::array{2u, 3u, 4u});
  check_label(capture(3u));
  CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u));
  CHECK(capture(4u).pixel_near(180, 3, 0, 255, 0));
  CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 0u));
  w.set_children(1u, std::array{2u, 4u, 3u});
  check_label(capture(5u));
  [root teardownNvSession];
}

void test_gradient_updates() {
  using nv::host::BackgroundFill;
  using nv::host::rgba;
  CALayer *layer = [CALayer layer];
  nv::apple::NodeStyle style;
  auto &fill = style.background_gradient.emplace();
  fill.kind = BackgroundFill::Kind::Linear;
  fill.angle_deg = 135;
  fill.stops = {{0, rgba(255, 0, 0)}, {0.6f, rgba(0, 255, 0)}, {1, rgba(0, 0, 255)}};
  style.border_radius = 999;
  style.border_width = 2;
  style.border_rgba = rgba(255, 255, 255);
  auto apply = [&] { nv::apple::apply_common_layer_style(layer, style, layer.bounds.size); };
  apply();  // style can precede placement
  CHECK(layer.sublayers.count == 1 && [layer.sublayers.firstObject isKindOfClass:CAGradientLayer.class]);
  if (![layer.sublayers.firstObject isKindOfClass:CAGradientLayer.class]) return;
  CAGradientLayer *g = static_cast<CAGradientLayer *>(layer.sublayers.firstObject);
  NSArray *colors = g.colors;
  CHECK(colors.count == 3 && std::abs(g.locations[1].floatValue - 0.6f) < 0.001f);
  auto place = [&](CGRect bounds) {
    layer.bounds = bounds;
    nv::apple::apply_corner_radius(layer, style.border_radius, bounds.size);
    nv::apple::sync_box_paint(layer, bounds.size);
    CHECK(CGRectEqualToRect(g.frame, bounds) && g.colors == colors);
  };
  place(CGRectMake(0, 0, 200, 100));
  CHECK(near(g.cornerRadius, 50) && g.masksToBounds && !layer.masksToBounds);
  CHECK(std::abs(g.startPoint.x + 0.1) < 0.001 && std::abs(g.startPoint.y - 0.2) < 0.001);
  place(CGRectMake(0, 0, 40, 80));
  CHECK(near(g.cornerRadius, 20) && near(layer.borderWidth, 2));
  CHECK(std::abs(g.endPoint.x - 0.8) < 0.001 && std::abs(g.endPoint.y - 1.1) < 0.001);
  place(CGRectMake(5, 25, 40, 80));  // scrolling moves the viewport without resizing it
  style.opacity = 0.4f;
  style.z_index = 7;
  apply();
  CHECK(g.colors == colors && g.superlayer == layer && g.opacity == 1 && layer.opacity == 0.4f);
  style.border_radius = 8;
  style.corner_curve = NV_CORNER_CURVE_CONTINUOUS;
  style.clips_children = true;
  apply();
  CHECK(layer.masksToBounds && near(g.cornerRadius, 8) && [g.cornerCurve isEqual:kCACornerCurveContinuous]);
  fill.kind = BackgroundFill::Kind::Radial;
  apply();
  CHECK([g.type isEqual:kCAGradientLayerRadial]);
  fill.kind = BackgroundFill::Kind::Linear;
  fill.angle_deg = 180;
  apply();
  CHECK([g.type isEqual:kCAGradientLayerAxial] && g.startPoint.y < g.endPoint.y);
  CHECK(g.animationKeys.count == 0 && layer.sublayers.count == 1);
  style.background_rgba = rgba(0, 255, 0);
  fill.stops.clear();
  apply();
  CHECK(g.superlayer == nil && layer.backgroundColor != nil);
  fill.stops = {{0.5f, rgba(255, 255, 255)}};
  apply();
  CHECK(layer.sublayers.count == 0 &&
        CGColorEqualToColor(layer.backgroundColor, nv::apple::color_from_rgba(fill.stops.back().color).CGColor));
  fill.kind = BackgroundFill::Kind::Radial;
  fill.radius = 0;
  fill.stops.push_back({1, rgba(0, 0, 255)});
  apply();
  CHECK(layer.sublayers.count == 0 &&
        CGColorEqualToColor(layer.backgroundColor, nv::apple::color_from_rgba(fill.stops.back().color).CGColor));
  fill.radius = 1;
  apply();
  CHECK(layer.sublayers.count == 1 && layer.backgroundColor == nil);
  nv::apple::remove_layer_style(layer);
  CHECK(layer.sublayers.count == 0);
  apply();
  CHECK(layer.sublayers.count == 1);
}

void test_loopback_ws_hot_reload_and_recovery() {
  LoopbackWsServer server;
  CHECK(server.valid());

  const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  auto modOpt = nv::host::AppModule::load(api, NV_TEST_STATEFUL_DYLIB);
  CHECK(modOpt.has_value() && modOpt->valid());
  nv::host::AppModule sharedMod = std::move(*modOpt);

  NvMacWindowManager *wm = [[NvMacWindowManager alloc] init];
  NvAppKitSurfaceView *view =
      [wm openWindowWithSurfaceId:1u title:@"HR" frame:NSMakeRect(0, 0, 320, 200) present:NO];
  CHECK(view != nil);
  NSError *err = nil;
  CHECK([view.nvHost attachModule:sharedMod.handle() surfaceId:1u surfaceKey:@"main" initialProps:nil error:&err]);
  [view simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointZero];
  CHECK([label_text(view, DemoApp::kLabel) isEqualToString:@"Clicks: 1"]);

  // Secondary window (surfaceId 2) must NOT receive `launchProps` on Tier-2 DylibReload.
  NvAppKitSurfaceView *secondaryView =
      [wm openWindowWithSurfaceId:2u title:@"Secondary" frame:NSMakeRect(0, 0, 320, 200) present:NO];
  CHECK(secondaryView != nil);
  CHECK([secondaryView.nvHost attachModule:sharedMod.handle() surfaceId:2u surfaceKey:@"flyout" initialProps:nil error:&err]);
  NSString *secondaryInitialTitle = label_text(secondaryView, DemoApp::kTitle);
  CHECK(secondaryInitialTitle != nil && ![secondaryInitialTitle isEqualToString:@"PrimaryOnlyTitle"]);

  std::atomic<bool> serverOk{false};
  std::thread srv([&]() {
    if (!server.accept_and_handshake()) return;
    LoopbackWsServer::ClientFrame helloF;
    if (!server.recv_frame(helloF) || helloF.opcode != 0x2u) return;
    HotPatchMsg helloMsg;
    if (!nv::host::decode_hot_patch(helloF.payload, helloMsg)) return;
    const auto *hello = std::get_if<ClientHelloMsg>(&helloMsg);
    if (hello == nullptr || hello->client_kind != "macos") return;

    // 1. Tier-1 TemplatePatch -> expect ReloadAck(gen=1, ok=true).
    const auto tpBytes = nv::host::encode_template_patch(TemplatePatchMsg{.generation = 1u});
    if (!tpBytes || !server.send_binary(*tpBytes)) return;
    LoopbackWsServer::ClientFrame ack1F;
    if (!server.recv_frame(ack1F) || ack1F.opcode != 0x2u) return;
    HotPatchMsg ack1Msg;
    if (!nv::host::decode_hot_patch(ack1F.payload, ack1Msg)) return;
    const auto *ack1 = std::get_if<ReloadAckMsg>(&ack1Msg);
    if (ack1 == nullptr || ack1->generation != 1u || !ack1->ok) return;

    // 2. Tier-2 state-preserving DylibReload -> expect ReloadAck(gen=2, ok=true, applied=true).
    const auto dr2 = nv::host::encode_dylib_reload(2u, NV_TEST_STATEFUL_DYLIB, 42u);
    if (!server.send_binary(dr2)) return;
    LoopbackWsServer::ClientFrame ack2F;
    if (!server.recv_frame(ack2F) || ack2F.opcode != 0x2u) return;
    HotPatchMsg ack2Msg;
    if (!nv::host::decode_hot_patch(ack2F.payload, ack2Msg)) return;
    const auto *ack2 = std::get_if<ReloadAckMsg>(&ack2Msg);
    if (ack2 == nullptr || ack2->generation != 2u || !ack2->ok || !ack2->applied) return;

    // 3. Bad-dylib DylibReload -> expect ReloadAck(gen=3, ok=false, applied=false) & app survives.
    const auto dr3 = nv::host::encode_dylib_reload(3u, NV_TEST_NO_SURFACE_DYLIB, 10u);
    if (!server.send_binary(dr3)) return;
    LoopbackWsServer::ClientFrame ack3F;
    if (!server.recv_frame(ack3F) || ack3F.opcode != 0x2u) return;
    HotPatchMsg ack3Msg;
    if (!nv::host::decode_hot_patch(ack3F.payload, ack3Msg)) return;
    const auto *ack3 = std::get_if<ReloadAckMsg>(&ack3Msg);
    if (ack3 == nullptr || ack3->generation != 3u || ack3->ok || ack3->applied) return;

    serverOk.store(true, std::memory_order_release);
  });

  auto alive = std::make_shared<std::atomic<bool>>(true);
  std::unique_ptr<nv::host::HotReloadClient> hr;
  NSString *wsUrl = [NSString stringWithUTF8String:server.url().c_str()];
  NSDictionary<NSString *, id> *launchProps = @{@"title" : @"PrimaryOnlyTitle"};
  hr = nv::macos_shell::make_hot_reload_client(wsUrl, wm, 1u, &sharedMod, nullptr, launchProps, alive, &hr);
  CHECK(hr != nullptr && hr->valid_url());

  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
  while (!serverOk.load(std::memory_order_acquire) && std::chrono::steady_clock::now() < deadline) {
    [[NSRunLoop mainRunLoop] runMode:NSDefaultRunLoopMode
                          beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
  }
  srv.join();
  CHECK(serverOk.load(std::memory_order_acquire));
  CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"PrimaryOnlyTitle"]);
  CHECK([label_text(secondaryView, DemoApp::kTitle) isEqualToString:secondaryInitialTitle]);
  CHECK([label_text(view, DemoApp::kLabel) isEqualToString:@"Clicks: 1"]);
  [view simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointZero];
  CHECK([label_text(view, DemoApp::kLabel) isEqualToString:@"Clicks: 2"]);

  alive->store(false, std::memory_order_release);
  const auto t0 = std::chrono::steady_clock::now();
  hr.reset();
  const auto stopMs =
      std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - t0).count();
  CHECK(stopMs < 100);
  [wm closeAllWindows];
  sharedMod.reset();
}

/// Spy app wrapping `DemoApp` that counts exact `NV_IFACE_SURFACE::render` invocations.
struct RenderCountingApp {
  static inline std::atomic<uint32_t> render_calls{0u};
  static inline const NvSurfaceApi *base_surface() {
    return static_cast<const NvSurfaceApi *>(DemoApp::get_interface(NV_IFACE_SURFACE));
  }
  static NvAppHandle create(uint32_t s) { return base_surface()->create(s); }
  static void destroy(NvAppHandle h) { base_surface()->destroy(h); }
  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    render_calls.fetch_add(1u, std::memory_order_relaxed);
    return base_surface()->render(h, frame_id);
  }
  static uint32_t dispatch(NvAppHandle h, NvEventBatch b) { return base_surface()->dispatch_events(h, b); }
  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSpy{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSpy : DemoApp::get_interface(id);
  }
};

extern "C" __attribute__((visibility("default"))) const void *nv_get_interface_test_static_launch(uint32_t id) {
  return RenderCountingApp::get_interface(id);
}

void test_single_render_bg_dylib_and_static_symbol() {
  const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  CHECK(api != nullptr);

  // 1. In-process interface + launchProps renders frame 1 ONCE with final props already applied.
  {
    RenderCountingApp::render_calls.store(0u, std::memory_order_relaxed);
    RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    BOOL rejected = YES;
    NSError *err = nil;
    CHECK(nv::macos::attach_surface_with_props(
        view, api, nullptr, 1u, @"main", nil, @{@"title" : @"SingleFrameTitle"}, nil,
        &RenderCountingApp::get_interface, &rejected, &err));
    CHECK(!rejected && err == nil);
    CHECK(RenderCountingApp::render_calls.load(std::memory_order_relaxed) == 1u);
    CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"SingleFrameTitle"]);
    [view teardownNvSession];
  }

  // 2. Statically linked symbol (`nv_get_interface_*`) + launchProps renders frame 1 ONCE.
  {
    RenderCountingApp::render_calls.store(0u, std::memory_order_relaxed);
    RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    BOOL rejected = YES;
    NSError *err = nil;
    CHECK(nv::macos::attach_surface_with_props(
        view, api, nullptr, 2u, @"main", nil, @{@"title" : @"StaticSymbolTitle"},
        @"nv_get_interface_test_static_launch", nullptr, &rejected, &err));
    CHECK(!rejected && err == nil);
    CHECK(RenderCountingApp::render_calls.load(std::memory_order_relaxed) == 1u);
    CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"StaticSymbolTitle"]);
    [view teardownNvSession];
  }

  // 3. Background `AppModule::load` at `QOS_CLASS_USER_INITIATED` + main-thread single-render attach.
  {
    auto promise = std::make_shared<std::promise<std::optional<nv::host::AppModule>>>();
    auto fut = promise->get_future();
    std::string dylibPath(NV_TEST_STATEFUL_DYLIB);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      promise->set_value(nv::host::AppModule::load(api, dylibPath));
    });
    auto modOpt = fut.get();
    CHECK(modOpt.has_value() && modOpt->valid());
    if (modOpt.has_value() && modOpt->valid()) {
      RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
      BOOL rejected = YES;
      NSError *err = nil;
      CHECK(nv::macos::attach_surface_with_props(
          view, api, modOpt->handle(), 3u, @"main", nil, @{@"title" : @"BgDylibTitle"}, nil,
          nullptr, &rejected, &err));
      CHECK(!rejected && err == nil);
      CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"BgDylibTitle"]);
      [view teardownNvSession];
    }
  }
}

void test_frame0_roundtrip_and_invalidation() {
  ScratchDir dir("nv-macos-frame0-test");
  NSString *f0Path = [NSString stringWithUTF8String:dir.file("nested/frame0.nv02").c_str()];
  NSString *dylibNs = @NV_TEST_STATEFUL_DYLIB;
  NSDictionary<NSString *, id> *plistA = @{
    @"CFBundleIdentifier" : @"io.github.nativeview.test",
    @"CFBundleShortVersionString" : @"1.0.0",
    @"CFBundleVersion" : @"10",
  };
  NSDictionary<NSString *, id> *plistB = @{
    @"CFBundleIdentifier" : @"io.github.nativeview.test",
    @"CFBundleShortVersionString" : @"1.0.1",
    @"CFBundleVersion" : @"11",
  };
  const uint64_t buildA = nv::macos::compute_frame0_build_id(dylibNs, plistA, nil);
  const uint64_t buildA2 = nv::macos::compute_frame0_build_id(dylibNs, plistA, nil);
  const uint64_t buildB = nv::macos::compute_frame0_build_id(dylibNs, plistB, nil);
  CHECK(buildA != 0u && buildA == buildA2 && buildA != buildB);

  const uint64_t envLight = nv::macos::compute_frame0_env_hash(NO, 2.0, @{@"title" : @"CachedTitle"});
  const uint64_t envDark = nv::macos::compute_frame0_env_hash(YES, 2.0, @{@"title" : @"CachedTitle"});
  const uint64_t envScale = nv::macos::compute_frame0_env_hash(NO, 1.0, @{@"title" : @"CachedTitle"});
  const uint64_t envOtherProp = nv::macos::compute_frame0_env_hash(NO, 2.0, @{@"title" : @"OtherTitle"});
  CHECK(envLight != envDark && envLight != envScale && envLight != envOtherProp);

  // Save Frame-0 from a live app surface.
  const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  {
    RCTNvMacComponentView *src = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    CHECK(nv::macos::attach_surface_with_props(
        src, api, nullptr, 1u, @"main", nil, @{@"title" : @"CachedTitle"}, nil,
        &DemoApp::get_interface, nullptr, nullptr));
    CHECK(nv::macos::ensure_parent_directory(f0Path));
    NSError *err = nil;
    CHECK([src saveFrame0ToPath:f0Path appBuildId:buildA envHash:envLight error:&err]);
    CHECK(err == nil);
    [src teardownNvSession];
  }

  // Cold view boots Frame-0 immediately, then attaches live app seamlessly.
  {
    RCTNvMacComponentView *cold = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    NSError *err = nil;
    CHECK([cold bootFrame0FromPath:f0Path appBuildId:buildA envHash:envLight error:&err]);
    CHECK(cold.hasReplayedFrame0 && cold.nvNodeCount == 5u);
    CHECK([label_text(cold, DemoApp::kTitle) isEqualToString:@"CachedTitle"]);

    CHECK(nv::macos::attach_surface_with_props(
        cold, api, nullptr, 1u, @"main", nil, @{@"title" : @"LiveTitle"}, nil,
        &DemoApp::get_interface, nullptr, &err));
    CHECK([label_text(cold, DemoApp::kTitle) isEqualToString:@"LiveTitle"]);
    [cold simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointMake(4, 4)];
    CHECK([label_text(cold, DemoApp::kLabel) isEqualToString:@"Clicks: 1"]);
    [cold teardownNvSession];
  }

  // Mismatched envHash fails silently and removes stale NV02 file without breaking subsequent live attach.
  {
    RCTNvMacComponentView *mismatch = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    CHECK(![mismatch bootFrame0FromPath:f0Path appBuildId:buildA envHash:envDark error:nil]);
    CHECK(!mismatch.hasReplayedFrame0);
    CHECK([mismatch attachNvInterface:&DemoApp::get_interface surfaceId:1u]);
    CHECK([label_text(mismatch, DemoApp::kLabel) isEqualToString:@"Clicks: 0"]);
    [mismatch teardownNvSession];
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    NSApplication *app = [NSApplication sharedApplication];
    [app setActivationPolicy:NSApplicationActivationPolicyProhibited];
    test_offscreen_capture_hybrid_2x();
    test_gradient_backgrounds();
    test_gradient_sibling_order();
    test_gradient_updates();
    test_loopback_ws_hot_reload_and_recovery();
    test_single_render_bg_dylib_and_static_symbol();
    test_frame0_roundtrip_and_invalidation();
  }
  if (g_failures != 0) return 1;
  std::printf("nv_macos_screenshot_hot_reload_test: ok\n");
  return 0;
}
