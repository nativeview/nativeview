// Canonical 96x96 cross-host visual parity matrix for Apple CoreGraphics (`nv::canvas::apple`),
// encoding the identical 12-op, 68-word (`272`-byte) `DrawList` fixture verified against
// `nativeview-golden` on Skia (`packages/modules/canvas/skia/tests/golden_parity.rs`) and Flutter
// Canvas (`packages/modules/canvas/flutter/test/table_painter_test.dart`).
#import <AppKit/AppKit.h>
#import <nv/canvas/apple/plugin.h>
#import <nv/apple/paint_host_view.h>

#include <nv/canvas/canvas.hpp>
#include <nv/canvas/draw_list_encoder.hpp>
#include <nv/macos_shell/testing/harness.hpp>

#include <array>
#include <cmath>
#include <cstdint>
#include <vector>

namespace {

constexpr int kW = 96;
constexpr int kH = 96;

std::vector<uint8_t> build_canonical_parity_draw_list() {
  using namespace nv::canvas;
  const DrawPoint poly[] = {{6.0f, 62.0f}, {48.0f, 52.0f}, {90.0f, 62.0f}};
  const DrawPoint dot[] = {{84.0f, 80.0f}};
  DrawListEncoder enc;
  enc.clear(DrawColorRgba::rgb(10, 20, 30))
      .fill_rect(4.0f, 4.0f, 24.0f, 24.0f, DrawColorRgba::rgb(220, 38, 38))
      .fill_rounded_rect(34.0f, 4.0f, 24.0f, 24.0f, 6.0f, DrawColorRgba::rgb(16, 185, 129))
      .fill_circle(76.0f, 16.0f, 10.0f, DrawColorRgba::rgb(37, 99, 235))
      .fill_rect(4.0f, 30.0f, 24.0f, 8.0f, DrawColorRgba::rgba(255, 255, 255, 128))
      .stroke_line(4.0f, 42.0f, 92.0f, 42.0f, 4.0f, DrawColorRgba::rgb(245, 158, 11))
      .stroke_polyline(poly, 4.0f, DrawColorRgba::rgb(236, 72, 153))
      .stroke_polyline(dot, 6.0f, DrawColorRgba::rgb(251, 146, 60))
      .clip_rect(10.0f, 70.0f, 30.0f, 20.0f)
      .fill_rect(0.0f, 70.0f, 70.0f, 20.0f, DrawColorRgba::rgb(255, 255, 255))
      .restore_clip()
      .fill_rect(52.0f, 74.0f, 16.0f, 12.0f, DrawColorRgba::rgb(56, 189, 248));
  return enc.finish();
}

bool close_rgba(const std::array<uint8_t, 4> &px, int r, int g, int b, int a) {
  return std::abs(static_cast<int>(px[0]) - r) <= 2 &&
         std::abs(static_cast<int>(px[1]) - g) <= 2 &&
         std::abs(static_cast<int>(px[2]) - b) <= 2 &&
         std::abs(static_cast<int>(px[3]) - a) <= 2;
}

bool close_rgb(const std::array<uint8_t, 4> &px, int r, int g, int b) {
  return close_rgba(px, r, g, b, 255);
}

std::array<uint8_t, 4> sample_cg(const std::vector<uint8_t> &buf, int width, int x, int y) {
  const size_t off = static_cast<size_t>((y * width + x) * 4);
  const uint8_t a = buf[off + 3];
  if (a == 0u) return {0u, 0u, 0u, 0u};
  if (a == 255u) return {buf[off], buf[off + 1], buf[off + 2], 255u};
  auto unpremul = [a](uint8_t c) -> uint8_t {
    const uint32_t v = (static_cast<uint32_t>(c) * 255u + static_cast<uint32_t>(a) / 2u) / static_cast<uint32_t>(a);
    return static_cast<uint8_t>(v > 255u ? 255u : v);
  };
  return {unpremul(buf[off]), unpremul(buf[off + 1]), unpremul(buf[off + 2]), a};
}

std::array<uint8_t, 4> sample_rep(NSBitmapImageRep *rep, int x, int y) {
  NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  if (c == nil) return {0, 0, 0, 0};
  return {
      static_cast<uint8_t>(std::lround(c.redComponent * 255.0)),
      static_cast<uint8_t>(std::lround(c.greenComponent * 255.0)),
      static_cast<uint8_t>(std::lround(c.blueComponent * 255.0)),
      static_cast<uint8_t>(std::lround(c.alphaComponent * 255.0)),
  };
}

void assert_canonical_probes(auto &&fetch) {
  CHECK(close_rgb(fetch(2, 2), 10, 20, 30));
  CHECK(close_rgb(fetch(16, 16), 220, 38, 38));
  CHECK(close_rgb(fetch(46, 16), 16, 185, 129));
  CHECK(close_rgb(fetch(34, 4), 10, 20, 30));
  CHECK(close_rgb(fetch(76, 16), 37, 99, 235));
  CHECK(close_rgb(fetch(16, 34), 133, 138, 143));
  CHECK(close_rgb(fetch(48, 42), 245, 158, 11));
  const auto apex = fetch(48, 52);
  CHECK(apex[0] > 200u && apex[2] > 120u && apex[3] == 255u);
  CHECK(close_rgb(fetch(84, 80), 251, 146, 60));
  CHECK(close_rgb(fetch(25, 80), 255, 255, 255));
  CHECK(close_rgb(fetch(50, 80), 10, 20, 30));
  CHECK(close_rgb(fetch(60, 80), 56, 189, 248));
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    const std::vector<uint8_t> dl = build_canonical_parity_draw_list();
    CHECK(dl.size() == 68u * 4u);

    // 1. Direct CoreGraphics CGBitmapContext rasterization.
    std::vector<uint8_t> pixels(static_cast<size_t>(kW * kH * 4), 0u);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(
        pixels.data(), kW, kH, 8, kW * 4, cs,
        static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrder32Big));
    CGContextTranslateCTM(ctx, 0.0, kH);
    CGContextScaleCTM(ctx, 1.0, -1.0);
    const auto res = nv::canvas::apple::render_draw_list_to_cgcontext(ctx, CGRectMake(0, 0, kW, kH), dl);
    CGContextRelease(ctx);
    CHECK(res.ok() && res.ops_decoded == 12u);
    assert_canonical_probes([&](int x, int y) { return sample_cg(pixels, kW, x, y); });

    // 1b. Straight-alpha unpremultiplication verification over a transparent backdrop.
    {
      nv::canvas::DrawListEncoder alpha_enc;
      alpha_enc.fill_rect(0.0f, 0.0f, 16.0f, 16.0f, nv::canvas::DrawColorRgba::rgba(200, 100, 50, 128));
      const std::vector<uint8_t> alpha_dl = alpha_enc.finish();
      std::vector<uint8_t> alpha_px(16u * 16u * 4u, 0u);
      CGContextRef actx = CGBitmapContextCreate(
          alpha_px.data(), 16, 16, 8, 16 * 4, cs,
          static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrder32Big));
      CGContextTranslateCTM(actx, 0.0, 16.0);
      CGContextScaleCTM(actx, 1.0, -1.0);
      const auto ares = nv::canvas::apple::render_draw_list_to_cgcontext(actx, CGRectMake(0, 0, 16, 16), alpha_dl);
      CGContextRelease(actx);
      CHECK(ares.ok() && ares.ops_decoded == 1u);
      CHECK(close_rgba(sample_cg(alpha_px, 16, 8, 8), 200, 100, 50, 128));
    }
    CGColorSpaceRelease(cs);

    // 2. Live AppKit `NvApplePaintHostView` (`nv.canvas` table plugin) offscreen `drawRect:` parity.
    constexpr uint8_t kCanvasSlot = 28u;
    const std::array<uint32_t, NV_TABLE_CANVAS_WORDS> cdef{NV_TABLE_CANVAS_DEFAULTS[0], NV_TABLE_CANVAS_DEFAULTS[1]};
    const std::array<uint8_t, NV_TABLE_CANVAS_WORDS> cfx{NV_TABLE_CANVAS_WORD_EFFECTS[0], NV_TABLE_CANVAS_WORD_EFFECTS[1]};
    Nv02FrameBuilder f(1u);
    f.declare_core_tables();
    f.declare({Key64{NV_TABLE_CANVAS_KEY}, Key64{NV_TABLE_CANVAS_SCHEMA_HASH}, kCanvasSlot, true,
               static_cast<uint8_t>(NV_TABLE_CANVAS_FLAGS), cdef, cfx,
               NV_TABLE_CANVAS_STR_WORDS, NV_TABLE_CANVAS_RESOURCE_WORDS, NV_TABLE_CANVAS_NAME,
               static_cast<uint8_t>(NV_TABLE_CANVAS_REALIZATION_PRIORITY)});
    f.create_nodes({1u, 2u});
    f.define_resource(7u, nv::canvas::kDrawListKind, dl);
    std::array<uint32_t, NV_TABLE_CANVAS_WORDS> crow = cdef;
    f.patch(kCanvasSlot, 2u,
            set_field(crow, NV_TABLE_CANVAS_DRAW_LIST, 7u) | set_field(crow, NV_TABLE_CANVAS_GENERATION, 1u), crow);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 2u,
            set_field(lay, NV_TABLE_LAYOUT_WIDTH, 0x42C00000u) | set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x42C00000u),
            lay);
    f.set_children(1u, {2u});
    const std::vector<uint8_t> raw = f.finish();

    RCTNvMacComponentView *hostView = make_view();
    [hostView registerTablePlugin:nv::canvas::apple::make_canvas_paint_component()];
    CHECK([hostView.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
    NSView *mounted = [hostView nativeViewForNodeId:2u];
    CHECK([mounted isKindOfClass:[NvApplePaintHostView class]]);

    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                    pixelsWide:kW
                                                                    pixelsHigh:kH
                                                                 bitsPerSample:8
                                                               samplesPerPixel:4
                                                                      hasAlpha:YES
                                                                      isPlanar:NO
                                                                colorSpaceName:NSDeviceRGBColorSpace
                                                                   bytesPerRow:0
                                                                  bitsPerPixel:0];
    rep.size = NSMakeSize(kW, kH);
    [mounted cacheDisplayInRect:mounted.bounds toBitmapImageRep:rep];
    assert_canonical_probes([&](int x, int y) { return sample_rep(rep, x, y); });
    [hostView teardownNvSession];
  }
  return g_failures == 0 ? 0 : 1;
}
