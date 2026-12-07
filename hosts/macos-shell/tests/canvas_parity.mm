// Canonical 96x96 cross-host visual parity matrix for Apple CoreGraphics (`nv::canvas::apple`),
// using the single-sourced 12-op, 68-word (`272`-byte) fixture in `nv/canvas/testing/parity_96x96.hpp`.
#import <AppKit/AppKit.h>
#import <nv/canvas/apple/plugin.h>
#import <nv/apple/paint_host_view.h>

#include <nv/canvas/canvas.hpp>
#include <nv/canvas/draw_list_encoder.hpp>
#include <nv/canvas/testing/parity_96x96.hpp>
#include <nv/macos_shell/testing/harness.hpp>

#include <array>
#include <cmath>
#include <cstdint>
#include <string>
#include <vector>

namespace {

using nv::canvas::testing::close_rgba;
using nv::canvas::testing::kParityByteLen;
using nv::canvas::testing::kParityHeight;
using nv::canvas::testing::kParityOpCount;
using nv::canvas::testing::kParityWidth;
using nv::canvas::testing::unpremul_rgba;
using nv::canvas::testing::verify_canonical_parity_96x96;

std::array<uint8_t, 4> sample_cg(const std::vector<uint8_t> &buf, int width, int x, int y) {
  const size_t off = static_cast<size_t>((y * width + x) * 4);
  return unpremul_rgba(buf[off], buf[off + 1], buf[off + 2], buf[off + 3]);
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

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    const std::vector<uint8_t> dl = nv::canvas::testing::build_canonical_parity_96x96();
    CHECK(dl.size() == kParityByteLen);

    // 1. Direct CoreGraphics CGBitmapContext rasterization.
    std::vector<uint8_t> pixels(static_cast<size_t>(kParityWidth * kParityHeight * 4), 0u);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(
        pixels.data(), kParityWidth, kParityHeight, 8, kParityWidth * 4, cs,
        static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrder32Big));
    CGContextTranslateCTM(ctx, 0.0, kParityHeight);
    CGContextScaleCTM(ctx, 1.0, -1.0);
    const auto res =
        nv::canvas::apple::render_draw_list_to_cgcontext(ctx, CGRectMake(0, 0, kParityWidth, kParityHeight), dl);
    CGContextRelease(ctx);
    CHECK(res.ok() && res.ops_decoded == kParityOpCount);
    std::string err;
    CHECK(verify_canonical_parity_96x96([&](int x, int y) { return sample_cg(pixels, kParityWidth, x, y); }, &err));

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
                                                                    pixelsWide:kParityWidth
                                                                    pixelsHigh:kParityHeight
                                                                 bitsPerSample:8
                                                               samplesPerPixel:4
                                                                      hasAlpha:YES
                                                                      isPlanar:NO
                                                                colorSpaceName:NSDeviceRGBColorSpace
                                                                   bytesPerRow:0
                                                                  bitsPerPixel:0];
    rep.size = NSMakeSize(kParityWidth, kParityHeight);
    [mounted cacheDisplayInRect:mounted.bounds toBitmapImageRep:rep];
    CHECK(verify_canonical_parity_96x96([&](int x, int y) { return sample_rep(rep, x, y); }, &err));
    [hostView teardownNvSession];
  }
  return g_failures == 0 ? 0 : 1;
}
