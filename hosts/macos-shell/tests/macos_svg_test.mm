// `nve.svg` on Apple (`nve_macos_svg_test`): the shared cross-host fixture painted through
// CoreGraphics paths (`render_svg_to_cgcontext`: even-odd vs non-zero rings, open stroke, true
// quadratic/cubic curves, unpainted and empty shapes, `xMidYMid meet`, tint, hostile payloads), and
// a live `nve.svg` mount: `NveApplePaintHostView` realized from the table, real AppKit `drawRect:`,
// tint changes, dirty-resource redraws, skipped-frame (`!incremental`) rewrites & pruning,
// foreground overlay z-order over overlapping children, interactive self-hit, and off-main redraws.
#import <AppKit/AppKit.h>
#import "NveAppleComponentHost.h"
#import "NveAppleNodePress.h"
#import "NveApplePaintHostView.h"
#import "NveAppleSvgPlugin.h"
#import "NveAppleTopLayer.h"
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
  return nve::svg::apple::render_svg_to_cgcontext(b.ctx, CGRectMake(0, 0, b.w, b.h), bytes, tint);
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
  CHECK(!nve::svg::apple::render_svg_to_cgcontext(nullptr, CGRectMake(0, 0, 10, 10), bytes, std::nullopt));
  CHECK(!nve::svg::apple::render_svg_to_cgcontext(b.ctx, CGRectMake(0, 0, 0, 10), bytes, std::nullopt));
  CHECK(!nve::svg::apple::render_svg_to_cgcontext(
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
              NVE_TABLE_SVG_RESOURCE_WORDS, NVE_TABLE_SVG_NAME,
              static_cast<uint8_t>(NVE_TABLE_SVG_REALIZATION_PRIORITY)});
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
  [host registerTablePlugin:nve::svg::apple::make_svg_paint_component()];
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);
  NSView *mounted = [host nativeViewForNodeId:2u];
  CHECK([mounted isKindOfClass:[NveApplePaintHostView class]]);
  CHECK([mounted isKindOfClass:[NveAppleContainerView class]]);
  if (![mounted isKindOfClass:[NveApplePaintHostView class]]) return;
  NveApplePaintHostView *view = (NveApplePaintHostView *)mounted;
  CHECK(!view.hasForegroundOverlay);
  CHECK(view.hasPaintPayload && view.redrawCount == 1u && view.paintPayloadLength == bytes.size());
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

  // Skipped-frame (`!incremental`) in-place resource rewrite restores valid bytes on a clean row,
  // and a subsequent skipped frame with identical bytes avoids redundant redraws.
  Nve2FrameBuilder f6(6u);
  f6.define_resource(kPicture, nve::svg::kSvgPictureKind, bytes);
  const std::vector<uint8_t> raw6 = f6.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw6.data() length:raw6.size()]]);
  CHECK(view.redrawCount == 4u);
  NSBitmapImageRep *restored = render_view(view);
  CHECK(fixture::check_pixels([&](int x, int y) { return rep_at(restored, x, y); }, 0, true, "appkit full resync") == 0);

  Nve2FrameBuilder f8(8u);
  const std::vector<uint8_t> raw8 = f8.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw8.data() length:raw8.size()]]);
  CHECK(view.redrawCount == 4u);

  // Corner-radius clipping on `NveApplePaintHostView` clips SVG corners cleanly.
  Nve2FrameBuilder f9(9u);
  const float cornerRadius = 40.0f;
  uint32_t rad_bits = 0u;
  std::memcpy(&rad_bits, &cornerRadius, sizeof rad_bits);
  f9.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_VISUAL_KEY}), 2u,
           set_field(vis, NVE_TABLE_VISUAL_BORDER_RADIUS, rad_bits), vis);
  const std::vector<uint8_t> raw9 = f9.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw9.data() length:raw9.size()]]);
  CHECK(view.redrawCount == 5u);
  NSBitmapImageRep *rounded = render_view(view);
  CHECK(rep_at(rounded, 2, 2).a == 0u);

  // Node removal across a skipped (`!incremental`) frame prunes cached plugin payloads (no leak).
  auto svgPlugin = nve::svg::apple::make_svg_paint_component();
  RCTNveMacComponentView *pruneHost = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 200)];
  [pruneHost registerTablePlugin:svgPlugin];
  CHECK([pruneHost.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);
  CHECK(svgPlugin->has_payload(2u));
  Nve2FrameBuilder fSkipRemove(3u);
  fSkipRemove.set_children(1u, {});
  fSkipRemove.remove_nodes({2u});
  const std::vector<uint8_t> rawSkipRemove = fSkipRemove.finish();
  CHECK([pruneHost.nveHost submitNve2Frame:[NSData dataWithBytes:rawSkipRemove.data() length:rawSkipRemove.size()]]);
  CHECK([pruneHost nativeViewForNodeId:2u] == nil);
  CHECK(!svgPlugin->has_payload(2u));
}

class ForegroundPaintTestComponent final : public nve::apple::PaintComponent {
 public:
  NveAppleInvalidateNode last_invalidate = nil;
  uint64_t table_key() const noexcept override { return NVE_TABLE_SVG_KEY; }
  nve::apple::PaintPhase phase() const noexcept override { return nve::apple::PaintPhase::Foreground; }
  void bind(const nve::host::SceneReader &) noexcept override {}
  void prepare_batch(const nve::host::SceneReader &, const nve::host::SceneTables &,
                     const nve::host::TableReader &, std::span<const uint32_t> dirty,
                     std::span<const uint32_t>, std::span<const uint32_t>,
                     nve::host::ResourceBinder &, NveAppleResourceProvider,
                     NveAppleInvalidateNode invalidate, bool) override {
    last_invalidate = invalidate;
    for (const uint32_t nid : dirty) {
      if (invalidate) invalidate(nid);
    }
  }
  void paint(const nve::apple::PaintContext &p) const noexcept override {
    if (p.ctx == nullptr || p.phase != nve::apple::PaintPhase::Foreground) return;
    CGContextSetRGBFillColor(p.ctx, 0.0, 0.0, 1.0, 1.0);
    CGContextFillRect(p.ctx, CGRectMake(p.bounds.origin.x, p.bounds.origin.y, 20.0, 20.0));
  }
  bool has_payload(uint32_t) const noexcept override { return true; }
};

void test_paint_host_container_hit_test_and_foreground_overlay() {
  NveAppleContainerView *parent = [[NveAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 200, 200)];
  NveApplePaintHostView *host = [[NveApplePaintHostView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)];
  [parent addSubview:host];

  // Non-interactive paint host gates self-hit to nil, yet still hits its child (including overflowing child).
  CHECK([host hitTest:NSMakePoint(20, 20)] == nil);
  // Interactive self-hit (`takes_node_presses == true`) returns `host` itself.
  NveAppleNodePressRecognizer *press = [[NveAppleNodePressRecognizer alloc] initWithTarget:nil action:nil];
  [host addGestureRecognizer:press];
  CHECK([host hitTest:NSMakePoint(20, 20)] == host);
  [host removeGestureRecognizer:press];
  CHECK([host hitTest:NSMakePoint(20, 20)] == nil);

  // Overlapping solid red child at (0,0)-(20,20) + overflowing child at (60,10)-(100,50).
  NveAppleContainerView *overlapChild = [[NveAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 20, 20)];
  overlapChild.wantsLayer = YES;
  overlapChild.layer.backgroundColor = NSColor.redColor.CGColor;
  [host addSubview:overlapChild];
  NveAppleContainerView *child = [[NveAppleContainerView alloc] initWithFrame:NSMakeRect(60, 10, 40, 40)];
  [host addSubview:child];
  CHECK([host hitTest:NSMakePoint(75, 25)] == child);
  CHECK([host hitTest:NSMakePoint(95, 25)] == child);  // overflows host's 80pt width while !masksToBounds

  // Lazy Foreground overlay only attaches when component requests Foreground, paints ABOVE the
  // overlapping red child, passes hit-tests through, and survives `stack_views` z-order restacking.
  CHECK(!host.hasForegroundOverlay);
  auto fg = std::make_shared<ForegroundPaintTestComponent>();
  [host setPaintComponent:fg forNodeId:2u];
  CHECK(host.hasForegroundOverlay);
  CHECK([host hitTest:NSMakePoint(75, 25)] == child);
  CHECK([host hitTest:NSMakePoint(20, 20)] == overlapChild);  // Foreground overlay passes hit-test through to overlapping child
  CHECK([host hitTest:NSMakePoint(45, 45)] == nil);           // Non-interactive paint host gates empty background self-hit
  NSBitmapImageRep *rep = render_view(host);
  const fixture::Rgba8 px = rep_at(rep, 5, 5);
  CHECK(px.b > 240u && px.r < 10u && px.a > 240u);

  // Restacking children via `stack_views` must NOT bury the Foreground overlay behind children.
  std::vector<NSView *> desired = {child, overlapChild};
  nve::apple::stack_views(host, desired, [&](NSView *v) { return v == child || v == overlapChild; });
  CHECK(host.subviews.lastObject != overlapChild && host.subviews.lastObject != child);
  NSBitmapImageRep *afterRestack = render_view(host);
  const fixture::Rgba8 pxRestack = rep_at(afterRestack, 5, 5);
  CHECK(pxRestack.b > 240u && pxRestack.r < 10u && pxRestack.a > 240u);

  // Switching back to BeforeBorders detaches the lazy foreground overlay.
  [host setPaintComponent:nve::svg::apple::make_svg_paint_component() forNodeId:2u];
  CHECK(!host.hasForegroundOverlay);
}

void test_off_main_invalidate_node_and_prepare_dedup() {
  constexpr uint8_t kSvgSlot = 29u;
  std::array<uint32_t, NVE_TABLE_SVG_WORDS> def{};
  std::array<uint8_t, NVE_TABLE_SVG_WORDS> fx{};
  std::copy(std::begin(NVE_TABLE_SVG_DEFAULTS), std::end(NVE_TABLE_SVG_DEFAULTS), def.begin());
  std::copy(std::begin(NVE_TABLE_SVG_WORD_EFFECTS), std::end(NVE_TABLE_SVG_WORD_EFFECTS), fx.begin());

  Nve2FrameBuilder f1(1u);
  f1.declare_core_tables();
  f1.declare({Key64{NVE_TABLE_SVG_KEY}, Key64{NVE_TABLE_SVG_SCHEMA_HASH}, kSvgSlot, true,
              static_cast<uint8_t>(NVE_TABLE_SVG_FLAGS), def, fx, NVE_TABLE_SVG_STR_WORDS,
              NVE_TABLE_SVG_RESOURCE_WORDS, NVE_TABLE_SVG_NAME,
              static_cast<uint8_t>(NVE_TABLE_SVG_REALIZATION_PRIORITY)});
  f1.create_nodes({1u, 2u});
  f1.define_resource(77u, nve::svg::kSvgPictureKind, fixture::picture_bytes());
  std::array<uint32_t, NVE_TABLE_SVG_WORDS> row = def;
  f1.patch(kSvgSlot, 2u, set_field(row, NVE_TABLE_SVG_PICTURE, 77u), row);
  f1.set_children(1u, {2u});
  const std::vector<uint8_t> raw1 = f1.finish();

  auto fg = std::make_shared<ForegroundPaintTestComponent>();
  RCTNveMacComponentView *host = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  [host registerTablePlugin:fg];
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);
  NveApplePaintHostView *view = (NveApplePaintHostView *)[host nativeViewForNodeId:2u];
  CHECK([view isKindOfClass:[NveApplePaintHostView class]] && fg->last_invalidate != nil);
  const uint64_t before = view.redrawCount;
  dispatch_semaphore_t dispatched = dispatch_semaphore_create(0);
  NveAppleInvalidateNode inv = fg->last_invalidate;
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
    inv(2u);
    dispatch_semaphore_signal(dispatched);
  });
  dispatch_semaphore_wait(dispatched, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC));
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
  CHECK(view.redrawCount == before + 1u);

  // `for_each_unique_owner` deduplicates owners appearing in both `dirty_owners` and `resource_dirty_owners`.
  std::vector<uint32_t> dirty = {2u, 3u};
  std::vector<uint32_t> resDirty = {2u, 4u};
  std::vector<std::pair<uint32_t, bool>> visited;
  nve::apple::for_each_unique_owner(dirty, resDirty, false, [&](uint32_t nid, bool force) {
    visited.emplace_back(nid, force);
  });
  CHECK(visited.size() == 3u);
  CHECK(visited[0] == std::make_pair(2u, true));
  CHECK(visited[1] == std::make_pair(4u, true));
  CHECK(visited[2] == std::make_pair(3u, false));

  // Multi-plugin priority fallback: when a higher-priority PaintComponent owns `primary_slot`,
  // `SvgPaintComponent` must NOT cache inactive payloads, and when the higher-priority table
  // detaches, fallback to `nve.svg` must cache fresh bytes and trigger a redraw.
  {
    constexpr uint8_t kCanvasSlot = 28u;
    constexpr uint8_t kSvgSlot2 = 29u;
    constexpr uint32_t kPicId = 91u;
    const std::vector<uint8_t> picBytes = fixture::picture_bytes();
    auto svg = nve::svg::apple::make_svg_paint_component();
    // Use a custom higher-priority dummy table at slot 28 with priority 20 > svg's priority 10.
    class HighPrioCanvasDummy final : public nve::apple::PaintComponent {
     public:
      uint64_t table_key() const noexcept override { return Key64::of("nve.test.high_paint").value; }
      void bind(const nve::host::SceneReader &) noexcept override {}
      void prepare_batch(const nve::host::SceneReader &, const nve::host::SceneTables &,
                         const nve::host::TableReader &, std::span<const uint32_t>,
                         std::span<const uint32_t>, std::span<const uint32_t>,
                         nve::host::ResourceBinder &, NveAppleResourceProvider,
                         NveAppleInvalidateNode, bool) override {}
      void paint(const nve::apple::PaintContext &) const noexcept override {}
    };
    const Key64 highKey = Key64::of("nve.test.high_paint");
    std::array<uint32_t, 1> highDef{0u};
    std::array<uint8_t, 1> highFx{4u};

    Nve2FrameBuilder m1(1u);
    m1.declare_core_tables();
    m1.declare({highKey, Key64{1u}, kCanvasSlot, true, 0u, highDef, highFx, 0u, 0u, "nve.test.high_paint",
                static_cast<uint8_t>(NVE_TABLE_SVG_REALIZATION_PRIORITY + 10u)});
    m1.declare({Key64{NVE_TABLE_SVG_KEY}, Key64{NVE_TABLE_SVG_SCHEMA_HASH}, kSvgSlot2, true,
                static_cast<uint8_t>(NVE_TABLE_SVG_FLAGS), def, fx, NVE_TABLE_SVG_STR_WORDS,
                NVE_TABLE_SVG_RESOURCE_WORDS, NVE_TABLE_SVG_NAME,
                static_cast<uint8_t>(NVE_TABLE_SVG_REALIZATION_PRIORITY)});
    m1.create_nodes({1u, 2u});
    m1.define_resource(kPicId, nve::svg::kSvgPictureKind, picBytes);
    std::array<uint32_t, 1> hrow{1u};
    m1.patch(kCanvasSlot, 2u, 1u, hrow);
    std::array<uint32_t, NVE_TABLE_SVG_WORDS> srow = def;
    m1.patch(kSvgSlot2, 2u, set_field(srow, NVE_TABLE_SVG_PICTURE, kPicId), srow);
    m1.set_children(1u, {2u});
    const std::vector<uint8_t> mraw1 = m1.finish();

    RCTNveMacComponentView *mh = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
    [mh registerTablePlugin:std::make_shared<HighPrioCanvasDummy>()];
    [mh registerTablePlugin:svg];
    CHECK([mh.nveHost submitNve2Frame:[NSData dataWithBytes:mraw1.data() length:mraw1.size()]]);
    CHECK(!svg->has_payload(2u));  // inactive while higher-priority table owns primary_slot

    // Detach higher-priority table: `primary_slot` falls back to `nve.svg` -> fresh cache + redraw.
    Nve2FrameBuilder m2(2u);
    m2.detach(kCanvasSlot, {2u});
    const std::vector<uint8_t> mraw2 = m2.finish();
    CHECK([mh.nveHost submitNve2Frame:[NSData dataWithBytes:mraw2.data() length:mraw2.size()]]);
    NveApplePaintHostView *fallbackView = (NveApplePaintHostView *)[mh nativeViewForNodeId:2u];
    CHECK([fallbackView isKindOfClass:[NveApplePaintHostView class]]);
    CHECK(svg->has_payload(2u) && fallbackView.hasPaintPayload && fallbackView.redrawCount >= 1u);
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    test_fixture_pixels();
    test_hostile_payloads();
    test_live_mount();
    test_paint_host_container_hit_test_and_foreground_overlay();
    test_off_main_invalidate_node_and_prepare_dedup();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("macos_svg_test: ok");
  return 0;
}
