// `nve.svg` on Apple (`nve_macos_svg_test`): the shared cross-host fixture painted through
// CoreGraphics paths (`render_svg_to_cgcontext`: even-odd vs non-zero rings, open stroke, true
// quadratic/cubic curves, unpainted and empty shapes, `xMidYMid meet`, tint, hostile payloads), and
// a live `nve.svg` mount: `NveAppleSvgView` realized from the table, real AppKit `drawRect:`,
// tint changes, dirty-resource redraws, and no redraw on unrelated frames.
#import <AppKit/AppKit.h>
#import "NveAppleComponentHost.h"
#import "NveAppleSvgView.h"
#import "RCTNveMacComponentView.h"

#include <nve/host/nve2_builder.hpp>
#include <nve/svg/svg.hpp>
#include <nve_svg_native_fixture.hpp>

#include <array>
#include <cstdio>
#include <cstring>
#include <limits>
#include <vector>

static int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

namespace fixture = nve::svg::fixture;
using nve::host::Key64;
using nve::host::Nve2FrameBuilder;
using nve::host::set_field;

namespace {

/// Top-left-origin premultiplied sRGB bitmap `w x h` (1 pixel per point).
struct Bitmap {
  int w, h;
  std::vector<uint8_t> px;
  CGContextRef ctx;

  Bitmap(int width, int height) : w(width), h(height), px(static_cast<size_t>(width * height * 4), 0u) {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    ctx = CGBitmapContextCreate(px.data(), static_cast<size_t>(w), static_cast<size_t>(h), 8,
                                static_cast<size_t>(w * 4), cs,
                                static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) |
                                    static_cast<uint32_t>(kCGBitmapByteOrder32Big));
    CGColorSpaceRelease(cs);
    CGContextTranslateCTM(ctx, 0.0, h);
    CGContextScaleCTM(ctx, 1.0, -1.0);
  }
  ~Bitmap() { CGContextRelease(ctx); }

  fixture::Rgba8 at(int x, int y) const {
    const uint8_t *p = &px[static_cast<size_t>((y * w + x) * 4)];
    const auto un = [&](uint8_t c) { return p[3] == 0u ? uint8_t{0u} : static_cast<uint8_t>(c * 255 / p[3]); };
    return {un(p[0]), un(p[1]), un(p[2]), p[3]};
  }
};

bool render(Bitmap &b, const std::vector<uint8_t> &bytes, std::optional<uint32_t> tint) {
  return nve::apple::render_svg_to_cgcontext(b.ctx, CGRectMake(0, 0, b.w, b.h), bytes, tint);
}

void test_fixture_pixels() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const auto sampler = [](const Bitmap &b) { return [&b](int x, int y) { return b.at(x, y); }; };

  Bitmap square(100, 100);
  CHECK(render(square, bytes, std::nullopt));
  CHECK(fixture::check_pixels(sampler(square), 0, false, "cg 100x100") == 0);

  Bitmap wide(200, 100);  // xMidYMid meet: centered at +50
  CHECK(render(wide, bytes, std::nullopt));
  CHECK(fixture::check_pixels(sampler(wide), 50, false, "cg 200x100") == 0);
  CHECK(wide.at(20, 20).a == 0u && wide.at(180, 20).a == 0u);  // letterbox stays empty

  const uint32_t tint = fixture::tint();
  Bitmap tinted(100, 100);
  CHECK(render(tinted, bytes, tint));
  CHECK(fixture::check_pixels(sampler(tinted), 0, true, "cg tinted") == 0);

  Bitmap doubled(200, 200);  // strokes scale with the picture: width 4 -> 8 px
  CHECK(render(doubled, bytes, std::nullopt));
  // The untinted `currentColor` stroke: black at 60 % (alpha 153).
  CHECK(fixture::near_rgba8(doubled.at(50, 122), {0u, 0u, 0u, 153u}));
  CHECK(fixture::near_rgba8(doubled.at(50, 117), {0u, 0u, 0u, 153u}) && doubled.at(50, 127).a == 0u);
}

void test_hostile_payloads() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  Bitmap b(32, 32);
  CHECK(!render(b, {}, std::nullopt));
  CHECK(!render(b, std::vector<uint8_t>(bytes.begin(), bytes.end() - 4), std::nullopt));
  std::vector<uint8_t> bad = bytes;
  bad[28] = 77u;
  CHECK(!render(b, bad, std::nullopt));
  CHECK(!nve::apple::render_svg_to_cgcontext(nullptr, CGRectMake(0, 0, 10, 10), bytes, std::nullopt));
  CHECK(!nve::apple::render_svg_to_cgcontext(b.ctx, CGRectMake(0, 0, 0, 10), bytes, std::nullopt));
  CHECK(!nve::apple::render_svg_to_cgcontext(
      b.ctx, CGRectMake(std::numeric_limits<CGFloat>::quiet_NaN(), 0, 10, 10), bytes, std::nullopt));
  for (uint8_t v : b.px) CHECK(v == 0u);
}

/// `drawRect:` through AppKit at an explicit 1x scale (independent of the screen's backing scale).
NSBitmapImageRep *render_view(NSView *view) {
  NSBitmapImageRep *one = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                  pixelsWide:static_cast<NSInteger>(view.bounds.size.width)
                                                                  pixelsHigh:static_cast<NSInteger>(view.bounds.size.height)
                                                               bitsPerSample:8
                                                             samplesPerPixel:4
                                                                    hasAlpha:YES
                                                                    isPlanar:NO
                                                              colorSpaceName:NSDeviceRGBColorSpace
                                                                 bytesPerRow:0
                                                                bitsPerPixel:0];
  one.size = view.bounds.size;
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:one];
  return one;
}

fixture::Rgba8 rep_at(NSBitmapImageRep *rep, int x, int y) {
  NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  if (c == nil) return {};
  const auto u8 = [](CGFloat v) { return static_cast<uint8_t>(std::lround(std::clamp(v, 0.0, 1.0) * 255.0)); };
  return {u8(c.redComponent), u8(c.greenComponent), u8(c.blueComponent), u8(c.alphaComponent)};
}

void test_live_mount() {
  constexpr uint8_t kSvgSlot = 29u;
  constexpr uint32_t kPicture = 42u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  std::array<uint32_t, NVE_TABLE_SVG_WORDS> def{};
  std::array<uint8_t, NVE_TABLE_SVG_WORDS> fx{};
  std::copy(std::begin(NVE_TABLE_SVG_DEFAULTS), std::end(NVE_TABLE_SVG_DEFAULTS), def.begin());
  std::copy(std::begin(NVE_TABLE_SVG_WORD_EFFECTS), std::end(NVE_TABLE_SVG_WORD_EFFECTS), fx.begin());

  Nve2FrameBuilder f1(1u);
  f1.declare_core_tables();
  f1.declare({Key64{NVE_TABLE_SVG_KEY}, Key64{NVE_TABLE_SVG_SCHEMA_HASH}, kSvgSlot, true,
              static_cast<uint8_t>(NVE_TABLE_SVG_FLAGS), def, fx, NVE_TABLE_SVG_STR_WORDS,
              NVE_TABLE_SVG_RESOURCE_WORDS, NVE_TABLE_SVG_NAME});
  f1.create_nodes({1u, 2u});
  f1.define_resource(kPicture, nve::svg::kSvgPictureKind, bytes);
  std::array<uint32_t, NVE_TABLE_SVG_WORDS> row = def;
  f1.patch(kSvgSlot, 2u, set_field(row, NVE_TABLE_SVG_PICTURE, kPicture), row);
  std::array<uint32_t, NVE_TABLE_LAYOUT_WORDS> lay{};
  std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), lay.begin());
  f1.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_LAYOUT_KEY}), 2u,
           set_field(lay, NVE_TABLE_LAYOUT_WIDTH, 0x42C80000u) | set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, 0x42C80000u),
           lay);
  f1.set_children(1u, {2u});
  const std::vector<uint8_t> raw1 = f1.finish();

  RCTNveMacComponentView *host = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);
  NSView *mounted = [host nativeViewForNodeId:2u];
  CHECK([mounted isKindOfClass:[NveAppleSvgView class]]);
  if (![mounted isKindOfClass:[NveAppleSvgView class]]) return;
  NveAppleSvgView *view = (NveAppleSvgView *)mounted;
  CHECK(view.hasDrawList && view.redrawCount == 1u && view.drawListData.length == bytes.size());
  CHECK(NSEqualSizes(view.bounds.size, NSMakeSize(100, 100)));
  NSBitmapImageRep *rep = render_view(view);
  CHECK(fixture::check_pixels([&](int x, int y) { return rep_at(rep, x, y); }, 0, false, "appkit") == 0);

  // Unrelated visual change: no redraw.
  Nve2FrameBuilder f2(2u);
  std::array<uint32_t, NVE_TABLE_VISUAL_WORDS> vis{};
  std::copy(std::begin(NVE_TABLE_VISUAL_DEFAULTS), std::end(NVE_TABLE_VISUAL_DEFAULTS), vis.begin());
  const float opacity = 0.75f;
  uint32_t op_bits = 0u;
  std::memcpy(&op_bits, &opacity, sizeof op_bits);
  f2.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_VISUAL_KEY}), 2u,
           set_field(vis, NVE_TABLE_VISUAL_OPACITY, op_bits), vis);
  const std::vector<uint8_t> raw2 = f2.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw2.data() length:raw2.size()]]);
  CHECK(view.redrawCount == 1u);

  // Tint set (opacity restored): one redraw; `currentColor` pixels take the tint, fixed ones stay.
  const uint32_t tint = fixture::tint();
  Nve2FrameBuilder f3(3u);
  f3.patch(kSvgSlot, 2u, set_field(row, NVE_TABLE_SVG_TINT, tint), row);
  f3.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_VISUAL_KEY}), 2u,
           set_field(vis, NVE_TABLE_VISUAL_OPACITY, 0x3F800000u), vis);
  const std::vector<uint8_t> raw3 = f3.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw3.data() length:raw3.size()]]);
  CHECK([host nativeViewForNodeId:2u] == view && view.redrawCount == 2u);
  NSBitmapImageRep *tinted = render_view(view);
  CHECK(fixture::check_pixels([&](int x, int y) { return rep_at(tinted, x, y); }, 0, true, "appkit tint") == 0);

  // Resource 42 redefined in place while the row is clean: dirty-resource redraw with new bytes.
  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;  // malformed: the view keeps the bytes but paints nothing
  Nve2FrameBuilder f4(4u);
  f4.define_resource(kPicture, nve::svg::kSvgPictureKind, broken);
  const std::vector<uint8_t> raw4 = f4.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw4.data() length:raw4.size()]]);
  CHECK(view.redrawCount == 3u);
  NSBitmapImageRep *empty = render_view(view);
  CHECK(rep_at(empty, 15, 15).a == 0u);
}

}  // namespace

int main() {
  @autoreleasepool {
    test_fixture_pixels();
    test_hostile_payloads();
    test_live_mount();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("macos_svg_test: ok");
  return 0;
}
