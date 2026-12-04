// Focused Track 1B-2/3B Apple Native Parity suite (`nve_macos_parity_test`):
// - `nve.canvas` CoreGraphics 8-opcode + 1-pt polyline + 66-clip overflow + malformed (NaN/Inf/
//   negative/unaligned/trailing/non-finite bounds) + live `NveApplePaintHostView` `drawRect:` & dirty
//   resource redraws + zero-alloc `hasPaintPayload`.
// - Shared typography: bold/italic named family (`Menlo`), cached `platform_font`, `white_space: pre`
//   multi-line preservation on `NSTextField`, `overline` pixels, `letter_spacing`, `line_height`
//   (points & percent), and `max_lines`.
// - ABI v6 Frame-0: persistence, cold boot (file & bytes), mismatch auto-remove, corrupt/missing/
//   empty/attached errors with `NveAppleRuntimeStatusErrorKey`.
// - `--pair-transport` & `parse_pair_url` edge cases (canonical `nve://pair?...cert_hash=...`,
//   `auto` stripping `transport=`, non-`nve://` query stripping, `NVE://` case folding, scheme rejection).
// - `TextInput` parity: decoupled `read_only` vs `disabled`, `ControlledText` echo suppression +
//   `A -> B -> A` race + IME `Composition*` + blur composition end.
#import <AppKit/AppKit.h>
#import "NveAppleCanvasPlugin.h"
#import "NveAppleComponentHost.h"
#import "NveApplePaintHostView.h"
#import "NveMacLabelField.h"
#import "RCTNveMacComponentView.h"

#include "NveAppleDemoApp.hpp"

#include <nve/canvas/canvas.hpp>
#include <nve/canvas/draw_list_encoder.hpp>
#include <nve/host/nve2_builder.hpp>

#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <limits>
#include <string>
#include <vector>

static int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

using nve::apple::DemoApp;
using nve::host::Key64;
using nve::host::Nve2FrameBuilder;
using nve::host::set_field;

namespace {

RCTNveMacComponentView *make_view() {
  return [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
}

NSString *label_text(RCTNveMacComponentView *view, uint32_t node) {
  NSView *v = [view nativeViewForNodeId:node];
  return [v isKindOfClass:[NSTextField class]] ? ((NSTextField *)v).stringValue : nil;
}

bool near(CGFloat a, CGFloat b) { return std::fabs(a - b) < 0.5; }

/// Renders `view` through real AppKit `drawRect:` at an explicit backing `scale`, so pixel
/// assertions never depend on the host machine's main-screen `backingScaleFactor`
/// (`bitmapImageRepForCachingDisplayInRect:` silently follows it: 1x CI vs 2x Retina).
NSBitmapImageRep *render_view(NSView *view, NSInteger scale) {
  const NSSize size = view.bounds.size;
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                 pixelsWide:static_cast<NSInteger>(size.width) * scale
                                                                 pixelsHigh:static_cast<NSInteger>(size.height) * scale
                                                              bitsPerSample:8
                                                            samplesPerPixel:4
                                                                   hasAlpha:YES
                                                                   isPlanar:NO
                                                             colorSpaceName:NSDeviceRGBColorSpace
                                                                bytesPerRow:0
                                                               bitsPerPixel:0];
  rep.size = size;
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
  return rep;
}

/// Pixels in bitmap row `y` over `[x0, x1)` points with alpha above 0.2.
int inked_pixels(NSBitmapImageRep *rep, NSInteger scale, NSInteger y, NSInteger x0, NSInteger x1) {
  int ink = 0;
  for (NSInteger x = x0 * scale; x < std::min<NSInteger>(rep.pixelsWide, x1 * scale); ++x) {
    NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if (c != nil && c.alphaComponent > 0.2) ++ink;
  }
  return ink;
}

void patch_u32(std::vector<uint8_t> &buf, size_t word, uint32_t v) {
  for (unsigned i = 0; i < 4u; ++i) buf[word * 4u + i] = static_cast<uint8_t>((v >> (8u * i)) & 0xFFu);
}

void patch_f32(std::vector<uint8_t> &buf, size_t word, float v) {
  uint32_t bits = 0u;
  std::memcpy(&bits, &v, sizeof bits);
  patch_u32(buf, word, bits);
}

void test_canvas_parity() {
  using namespace nve::canvas;
  constexpr int kW = 64, kH = 64;
  auto make_bitmap = [&](std::vector<uint8_t> &buf) -> CGContextRef {
    buf.assign(static_cast<size_t>(kW * kH * 4), 0u);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(
        buf.data(), kW, kH, 8, kW * 4, cs,
        static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrder32Big));
    CGColorSpaceRelease(cs);
    CGContextTranslateCTM(ctx, 0.0, kH);
    CGContextScaleCTM(ctx, 1.0, -1.0);
    return ctx;
  };
  auto pixel = [](const std::vector<uint8_t> &buf, int x, int y) -> std::array<uint8_t, 4> {
    const size_t off = static_cast<size_t>((y * kW + x) * 4);
    return {buf[off], buf[off + 1], buf[off + 2], buf[off + 3]};
  };

  // All 8 opcodes + 1-point polyline round dot.
  std::vector<uint8_t> pixels;
  CGContextRef ctx = make_bitmap(pixels);
  const DrawPoint poly[] = {{4.0f, 54.0f}, {20.0f, 54.0f}, {20.0f, 60.0f}};
  const DrawPoint singleDot[] = {{56.0f, 56.0f}};
  DrawListEncoder enc;
  enc.clear(DrawColorRgba::rgb(10, 20, 30))
      .fill_rect(2.0f, 2.0f, 12.0f, 12.0f, DrawColorRgba::rgb(255, 0, 0))
      .fill_rounded_rect(20.0f, 2.0f, 16.0f, 16.0f, 4.0f, DrawColorRgba::rgb(0, 255, 0))
      .fill_circle(48.0f, 10.0f, 8.0f, DrawColorRgba::rgb(0, 0, 255))
      .stroke_line(4.0f, 30.0f, 28.0f, 30.0f, 4.0f, DrawColorRgba::rgb(255, 255, 0))
      .stroke_polyline(poly, 4.0f, DrawColorRgba::rgb(0, 255, 255))
      .stroke_polyline(singleDot, 6.0f, DrawColorRgba::rgb(255, 128, 0))
      .clip_rect(36.0f, 36.0f, 12.0f, 12.0f)
      .fill_rect(32.0f, 32.0f, 24.0f, 24.0f, DrawColorRgba::rgb(255, 0, 255))
      .restore_clip();
  const std::vector<uint8_t> dl = enc.finish();
  const DrawListDecodeResult r_ok = nve::canvas::apple::render_draw_list_to_cgcontext(ctx, CGRectMake(0, 0, kW, kH), dl);
  CGContextRelease(ctx);
  CHECK(r_ok.ok() && r_ok.ops_decoded == 10u);
  CHECK(pixel(pixels, 0, 0)[0] == 10 && pixel(pixels, 0, 0)[1] == 20 && pixel(pixels, 0, 0)[2] == 30);
  CHECK(pixel(pixels, 8, 8)[0] > 240 && pixel(pixels, 8, 8)[1] < 10);
  CHECK(pixel(pixels, 28, 10)[1] > 240 && pixel(pixels, 28, 10)[0] < 10);
  CHECK(pixel(pixels, 48, 10)[2] > 240 && pixel(pixels, 48, 10)[0] < 10);
  CHECK(pixel(pixels, 16, 30)[0] > 240 && pixel(pixels, 16, 30)[1] > 240);
  CHECK(pixel(pixels, 12, 54)[1] > 240 && pixel(pixels, 12, 54)[2] > 240);
  CHECK(pixel(pixels, 56, 56)[0] > 240 && pixel(pixels, 56, 56)[1] > 110 && pixel(pixels, 56, 56)[2] < 10);
  CHECK(pixel(pixels, 42, 42)[0] > 240 && pixel(pixels, 42, 42)[2] > 240);
  CHECK(pixel(pixels, 33, 33)[0] == 10 && pixel(pixels, 33, 33)[2] == 30);

  // `kMaxClipDepth = 64` overflow balancing + caller gstate restoration.
  {
    std::vector<uint8_t> clipBuf;
    CGContextRef cctx = make_bitmap(clipBuf);
    DrawListEncoder deep;
    deep.clear(DrawColorRgba::rgb(0, 0, 0));
    for (uint32_t i = 0u; i < kMaxClipDepth + 2u; ++i) deep.clip_rect(10.0f, 10.0f, 10.0f, 10.0f);
    deep.restore_clip().restore_clip();
    deep.fill_rect(0.0f, 0.0f, 64.0f, 64.0f, DrawColorRgba::rgb(255, 255, 255));
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(cctx, CGRectMake(0, 0, kW, kH), deep.finish()).ok());
    CGContextSetRGBFillColor(cctx, 1.0, 0.0, 0.0, 1.0);
    CGContextFillRect(cctx, CGRectMake(0.0, 0.0, 4.0, 4.0));
    CGContextRelease(cctx);
    CHECK(pixel(clipBuf, 15, 15)[0] == 255 && pixel(clipBuf, 40, 40)[0] == 0);
    CHECK(pixel(clipBuf, 2, 2)[0] > 240 && pixel(clipBuf, 2, 2)[1] < 10);
  }

  // Malformed payloads (Truncated, Unaligned, TrailingBytes, NonFiniteFloat, NegativeFloat) & non-finite bounds.
  {
    std::vector<uint8_t> badBuf;
    CGContextRef bctx = make_bitmap(badBuf);
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(bctx, CGRectMake(0, 0, kW, kH), std::vector<uint8_t>{1, 0, 0, 0, 1, 0, 0, 0})
              .error == DrawListError::Truncated);
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(bctx, CGRectMake(0, 0, kW, kH), std::vector<uint8_t>{0, 0, 0, 0, 1})
              .error == DrawListError::Unaligned);
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(bctx, CGRectMake(0, 0, kW, kH), std::vector<uint8_t>{0, 0, 0, 0, 0, 0, 0, 0})
              .error == DrawListError::TrailingBytes);

    DrawListEncoder rectEnc;
    rectEnc.fill_rect(1.0f, 2.0f, 10.0f, 10.0f, DrawColorRgba::rgb(255, 0, 0));
    std::vector<uint8_t> nanRect = rectEnc.finish();
    patch_f32(nanRect, 2u, std::numeric_limits<float>::quiet_NaN());
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(bctx, CGRectMake(0, 0, kW, kH), nanRect).error == DrawListError::NonFiniteFloat);
    std::vector<uint8_t> infRect = rectEnc.finish();
    patch_f32(infRect, 4u, std::numeric_limits<float>::infinity());
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(bctx, CGRectMake(0, 0, kW, kH), infRect).error == DrawListError::NonFiniteFloat);
    DrawListEncoder circleEnc;
    circleEnc.fill_circle(10.0f, 10.0f, 5.0f, DrawColorRgba::rgb(255, 0, 0));
    std::vector<uint8_t> negCircle = circleEnc.finish();
    patch_f32(negCircle, 4u, -5.0f);
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(bctx, CGRectMake(0, 0, kW, kH), negCircle).error == DrawListError::NegativeFloat);

    // Non-finite bounds guard: returns Ok validation but performs zero CG drawing.
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(bctx, CGRectMake(0, 0, INFINITY, kH), dl).ok());
    CHECK(nve::canvas::apple::render_draw_list_to_cgcontext(bctx, CGRectMake(NAN, 0, kW, kH), dl).ok());
    CGContextRelease(bctx);
    CHECK(pixel(badBuf, 8, 8)[3] == 0u);
  }

  // Live `nve.canvas` table mounting, `hasDrawList`, `drawRect:` bitmap rendering, dedup & dirty-resource redraw.
  {
    constexpr uint8_t kCanvasSlot = 28u;
    const std::array<uint32_t, NVE_TABLE_CANVAS_WORDS> cdef{NVE_TABLE_CANVAS_DEFAULTS[0], NVE_TABLE_CANVAS_DEFAULTS[1]};
    const std::array<uint8_t, NVE_TABLE_CANVAS_WORDS> cfx{NVE_TABLE_CANVAS_WORD_EFFECTS[0], NVE_TABLE_CANVAS_WORD_EFFECTS[1]};
    DrawListEncoder dl1, dl2;
    dl1.clear(DrawColorRgba::rgb(240, 10, 10));
    dl2.clear(DrawColorRgba::rgb(10, 240, 10));
    const std::vector<uint8_t> bytes1 = dl1.finish(), bytes2 = dl2.finish();

    Nve2FrameBuilder f1(1u);
    f1.declare_core_tables();
    f1.declare({Key64{NVE_TABLE_CANVAS_KEY}, Key64{NVE_TABLE_CANVAS_SCHEMA_HASH}, kCanvasSlot, true,
                static_cast<uint8_t>(NVE_TABLE_CANVAS_FLAGS), cdef, cfx,
                NVE_TABLE_CANVAS_STR_WORDS, NVE_TABLE_CANVAS_RESOURCE_WORDS, NVE_TABLE_CANVAS_NAME,
                static_cast<uint8_t>(NVE_TABLE_CANVAS_REALIZATION_PRIORITY)});
    f1.create_nodes({1u, 2u});
    f1.define_resource(42u, kDrawListKind, bytes1);
    std::array<uint32_t, NVE_TABLE_CANVAS_WORDS> crow = cdef;
    f1.patch(kCanvasSlot, 2u, set_field(crow, NVE_TABLE_CANVAS_DRAW_LIST, 42u) | set_field(crow, NVE_TABLE_CANVAS_GENERATION, 1u), crow);
    std::array<uint32_t, NVE_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f1.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_LAYOUT_KEY}), 2u,
             set_field(lay, NVE_TABLE_LAYOUT_WIDTH, 0x42000000u) | set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, 0x42000000u), lay);
    f1.set_children(1u, {2u});
    const std::vector<uint8_t> raw1 = f1.finish();

    RCTNveMacComponentView *cvHost = make_view();
    [cvHost registerTablePlugin:nve::canvas::apple::make_canvas_paint_component()];
    CHECK([cvHost.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);
    NSView *mounted = [cvHost nativeViewForNodeId:2u];
    CHECK([mounted isKindOfClass:[NveApplePaintHostView class]]);
    if ([mounted isKindOfClass:[NveApplePaintHostView class]]) {
      NveApplePaintHostView *canvasView = (NveApplePaintHostView *)mounted;
      CHECK(!canvasView.hasForegroundOverlay);
      CHECK(canvasView.hasPaintPayload && canvasView.redrawCount == 1u && canvasView.paintPayloadLength == bytes1.size());

      // Exercise real AppKit `drawRect:` onto an NSBitmapImageRep.
      NSBitmapImageRep *rep = render_view(canvasView, 1);
      NSColor *c1 = [[rep colorAtX:8 y:8] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(c1 != nil && c1.redComponent > 0.85 && c1.greenComponent < 0.15);

      // Frame 2: touch unrelated visual opacity -> zero spurious redraws.
      Nve2FrameBuilder f2(2u);
      std::array<uint32_t, NVE_TABLE_VISUAL_WORDS> vis{};
      std::copy(std::begin(NVE_TABLE_VISUAL_DEFAULTS), std::end(NVE_TABLE_VISUAL_DEFAULTS), vis.begin());
      uint32_t op_bits = 0u;
      const float half = 0.75f;
      std::memcpy(&op_bits, &half, sizeof op_bits);
      f2.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_VISUAL_KEY}), 2u, set_field(vis, NVE_TABLE_VISUAL_OPACITY, op_bits), vis);
      const std::vector<uint8_t> raw2 = f2.finish();
      CHECK([cvHost.nveHost submitNve2Frame:[NSData dataWithBytes:raw2.data() length:raw2.size()]]);
      CHECK(canvasView.redrawCount == 1u);

      // Frame 3: rewrite resource 42 in-place while node 2 is clean -> dirty-resource redraw.
      Nve2FrameBuilder f3(3u);
      f3.define_resource(42u, kDrawListKind, bytes2);
      const std::vector<uint8_t> raw3 = f3.finish();
      CHECK([cvHost.nveHost submitNve2Frame:[NSData dataWithBytes:raw3.data() length:raw3.size()]]);
      CHECK([cvHost nativeViewForNodeId:2u] == canvasView && canvasView.redrawCount == 2u);
      NSBitmapImageRep *rep2 = render_view(canvasView, 1);
      NSColor *c2 = [[rep2 colorAtX:8 y:8] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(c2 != nil && c2.greenComponent > 0.85 && c2.redComponent < 0.15);
    }
  }
}

void test_typography_parity() {
  const auto measure = [](std::string_view sv, NveTextRun run, uint32_t max_lines, float max_w) {
    run.text_off = 0u;
    run.text_len = static_cast<uint32_t>(sv.size());
    NveTextParagraphView pv{};
    pv.max_lines = max_lines;
    pv.run_count = 1u;
    pv.text = NveStrSlice{reinterpret_cast<const uint8_t *>(sv.data()), sv.size()};
    pv.runs = &run;
    float w = 0.0f, h = 0.0f;
    nve::apple::native_paragraph_measure(nullptr, &pv, max_w, &w, &h);
    return std::pair{w, h};
  };

  // Named family resolution + weight 700 bold trait + font caching.
  NSFont *menloReg = nve::apple::platform_font(15.0f, 400u, false, "NonexistentNveFont, Menlo, monospace");
  NSFont *menloReg2 = nve::apple::platform_font(15.0f, 400u, false, "NonexistentNveFont, Menlo, monospace");
  NSFont *menloBold = nve::apple::platform_font(15.0f, 700u, false, "NonexistentNveFont, Menlo, monospace");
  NSFont *menloBoldItalic = nve::apple::platform_font(15.0f, 700u, true, "Menlo");
  CHECK([menloReg.familyName isEqualToString:@"Menlo"] && menloReg == menloReg2);  // cached instance
  CHECK([menloBold.familyName isEqualToString:@"Menlo"]);
  CHECK(![menloBold.fontName isEqualToString:menloReg.fontName]);
  CHECK((menloBold.fontDescriptor.symbolicTraits & NSFontDescriptorTraitBold) != 0u);
  CHECK((menloBoldItalic.fontDescriptor.symbolicTraits & NSFontDescriptorTraitBold) != 0u);
  CHECK((menloBoldItalic.fontDescriptor.symbolicTraits & NSFontDescriptorTraitItalic) != 0u);

  // Letter spacing, line height (points & percent), and max_lines.
  NveTextRun base{};
  base.font_size = 14.0f;
  base.font_weight = 400u;
  base.line_height_unit = NVE_LINE_HEIGHT_AUTO;
  NveTextRun wide = base;
  wide.letter_spacing = 6.0f;
  CHECK(measure("Typography", wide, 0u, INFINITY).first > measure("Typography", base, 0u, INFINITY).first + 30.0f);

  NveTextRun ptsLH = base;
  ptsLH.line_height_unit = NVE_LINE_HEIGHT_POINTS;
  ptsLH.line_height = 40.0f;
  NveTextRun pctLH = base;
  pctLH.line_height_unit = NVE_LINE_HEIGHT_PERCENT;
  pctLH.line_height = 250.0f;
  constexpr std::string_view kMulti = "Line one\nLine two\nLine three";
  const float bh = measure(kMulti, base, 0u, INFINITY).second;
  CHECK(measure(kMulti, ptsLH, 0u, INFINITY).second > bh + 40.0f);
  CHECK(measure(kMulti, pctLH, 0u, INFINITY).second > bh + 20.0f);
  CHECK(measure(kMulti, base, 1u, INFINITY).second > 0.0f && measure(kMulti, base, 1u, INFINITY).second < bh);

  // Live mounted NSTextField: bold Menlo, kern, line_height, max_lines, underline + strikethrough + overline,
  // AND a second label testing `white_space: pre` (must preserve multiple lines, NOT collapse to 1!).
  auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
  Nve2FrameBuilder tb(1u);
  tb.declare_core_tables().create_nodes({1u, 2u, 3u});
  tb.set_string(slot(NVE_TABLE_TEXT_KEY), 2u, NVE_TABLE_TEXT_TEXT.word, "Styled label");
  tb.set_string(slot(NVE_TABLE_TEXT_KEY), 3u, NVE_TABLE_TEXT_TEXT.word, "Pre line 1\nPre line 2\nPre line 3");
  std::array<uint32_t, NVE_TABLE_TYPOGRAPHY_WORDS> trow{};
  std::copy(std::begin(NVE_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NVE_TABLE_TYPOGRAPHY_DEFAULTS), trow.begin());
  uint32_t sz_bits = 0u, ls_bits = 0u, lh_bits = 0u;
  const float sz = 16.0f, ls = 4.0f, lh = 36.0f;
  std::memcpy(&sz_bits, &sz, sizeof sz_bits);
  std::memcpy(&ls_bits, &ls, sizeof ls_bits);
  std::memcpy(&lh_bits, &lh, sizeof lh_bits);
  const uint32_t mask =
      set_field(trow, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, sz_bits) |
      set_field(trow, NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u) |
      set_field(trow, NVE_TABLE_TYPOGRAPHY_LETTER_SPACING, ls_bits) |
      set_field(trow, NVE_TABLE_TYPOGRAPHY_LINE_HEIGHT, (lh_bits & ~3u) | static_cast<uint32_t>(NVE_LENGTH_POINTS)) |
      set_field(trow, NVE_TABLE_TYPOGRAPHY_MAX_LINES, 2u) |
      set_field(trow, NVE_TABLE_TYPOGRAPHY_TEXT_DECORATION,
                NVE_TEXT_DECORATION_UNDERLINE | NVE_TEXT_DECORATION_LINE_THROUGH | NVE_TEXT_DECORATION_OVERLINE);
  trow[0] |= uint32_t{1} << NVE_TABLE_TYPOGRAPHY_FONT_FAMILY.explicit_bit;
  tb.patch(slot(NVE_TABLE_TYPOGRAPHY_KEY), 2u, mask | 1u, trow);
  tb.set_string(slot(NVE_TABLE_TYPOGRAPHY_KEY), 2u, NVE_TABLE_TYPOGRAPHY_FONT_FAMILY.word, "NonexistentNveFont, Menlo, monospace");

  std::array<uint32_t, NVE_TABLE_TYPOGRAPHY_WORDS> preRow{};
  std::copy(std::begin(NVE_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NVE_TABLE_TYPOGRAPHY_DEFAULTS), preRow.begin());
  tb.patch(slot(NVE_TABLE_TYPOGRAPHY_KEY), 3u, set_field(preRow, NVE_TABLE_TYPOGRAPHY_WHITE_SPACE, NVE_WHITE_SPACE_PRE), preRow);
  tb.set_children(1u, {2u, 3u});
  const std::vector<uint8_t> tframe = tb.finish();

  RCTNveMacComponentView *tview = make_view();
  CHECK([tview.nveHost submitNve2Frame:[NSData dataWithBytes:tframe.data() length:tframe.size()]]);
  NveLabelTextField *lbl = (NveLabelTextField *)[tview nativeViewForNodeId:2u];
  CHECK([lbl isKindOfClass:[NveLabelTextField class]]);
  CHECK(lbl.nveMaxLines == 2u);
  NSDictionary<NSAttributedStringKey, id> *attrs = [lbl.attributedStringValue attributesAtIndex:0 effectiveRange:nullptr];
  NSFont *lblFont = attrs[NSFontAttributeName];
  CHECK([lblFont.familyName isEqualToString:@"Menlo"]);
  CHECK((lblFont.fontDescriptor.symbolicTraits & NSFontDescriptorTraitBold) != 0u);
  CHECK(near([attrs[NSKernAttributeName] doubleValue], 4.0));
  NSParagraphStyle *ps = attrs[NSParagraphStyleAttributeName];
  CHECK(ps != nil && near(ps.minimumLineHeight, 36.0));
  CHECK([attrs[NSUnderlineStyleAttributeName] integerValue] != 0);
  CHECK([attrs[NSStrikethroughStyleAttributeName] integerValue] != 0);
  // Overline paints a crisp, pixel-aligned 1 pt line over the label's top point at every backing
  // scale: every device row of that point is inked, independent of the main screen's scale.
  for (const NSInteger scale : {NSInteger{1}, NSInteger{2}, NSInteger{3}}) {
    NSBitmapImageRep *lblRep = render_view(lbl, scale);
    for (NSInteger row = 0; row < scale; ++row) CHECK(inked_pixels(lblRep, scale, row, 4, 60) > 10 * scale);
  }

  // `white_space: pre` must NOT force single-line mode or 1-line cap!
  NSTextField *preLbl = (NSTextField *)[tview nativeViewForNodeId:3u];
  CHECK([preLbl isKindOfClass:[NSTextField class]]);
  CHECK(!preLbl.usesSingleLineMode && [preLbl isKindOfClass:[NveLabelTextField class]] &&
        ((NveLabelTextField *)preLbl).nveMaxLines == 0u);
  CHECK(preLbl.frame.size.height > 40.0);  // 3 lines tall, not collapsed to 1 line

  // Mixed LTR + RTL BiDi hit-test: clicking the right half of the first RTL glyph MUST hit the
  // RTL run (node 20), NEVER shift left into the preceding LTR run (node 10).
  const std::string bidiText = "ABC \xD7\xA9\xD7\x9C\xD7\x95\xD7\x9D";  // "ABC שלום"
  NveTextRun bidiRuns[2]{};
  bidiRuns[0].text_off = 0u;
  bidiRuns[0].text_len = 4u;
  bidiRuns[0].node_id = 10u;
  bidiRuns[0].color = 0xFF000000u;
  bidiRuns[0].font_size = 18.0f;
  bidiRuns[0].font_weight = 400u;
  bidiRuns[0].line_height_unit = NVE_LINE_HEIGHT_AUTO;
  bidiRuns[1].text_off = 4u;
  bidiRuns[1].text_len = static_cast<uint32_t>(bidiText.size() - 4u);
  bidiRuns[1].node_id = 20u;
  bidiRuns[1].color = 0xFF0000FFu;
  bidiRuns[1].font_size = 18.0f;
  bidiRuns[1].font_weight = 400u;
  bidiRuns[1].line_height_unit = NVE_LINE_HEIGHT_AUTO;
  NveTextParagraphView bidiPv{};
  bidiPv.text = NveStrSlice{reinterpret_cast<const uint8_t *>(bidiText.data()), bidiText.size()};
  bidiPv.runs = bidiRuns;
  bidiPv.run_count = 2u;
  bidiPv.base_direction = NVE_BASE_DIR_LTR;
  float bidiW = 0.0f, bidiH = 0.0f;
  nve::apple::native_paragraph_measure(nullptr, &bidiPv, 300.0f, &bidiW, &bidiH);
  CHECK(bidiW > 40.0f && bidiH > 12.0f);
  const float midY = bidiH * 0.5f;
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &bidiPv, 300.0f, 4.0f, midY) == 10u);
  // The measured box ends at the line's ink (no inset): probing inside the first RTL glyph (`ש`,
  // visually rightmost) at `bidiW - 2pt` and `bidiW - 6pt` MUST hit run 20, never shifting left
  // into the preceding LTR run (10).
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &bidiPv, 300.0f, bidiW - 2.0f, midY) == 20u);
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &bidiPv, 300.0f, bidiW - 6.0f, midY) == 20u);
  // Trailing whitespace past the line ink width must miss (0).
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &bidiPv, 300.0f, bidiW + 20.0f, midY) == 0u);

  // P1-B: Explicit RTL `START` aligns right and `END` aligns left in CoreText hit-testing.
  const std::string rtlWord = "\xD7\xA9\xD7\x9C\xD7\x95\xD7\x9D";  // "שלום"
  NveTextRun rtlRun{};
  rtlRun.text_off = 0u;
  rtlRun.text_len = static_cast<uint32_t>(rtlWord.size());
  rtlRun.node_id = 30u;
  rtlRun.color = 0xFF000000u;
  rtlRun.font_size = 18.0f;
  rtlRun.font_weight = 400u;
  rtlRun.line_height_unit = NVE_LINE_HEIGHT_AUTO;
  NveTextParagraphView rtlPv{};
  rtlPv.text = NveStrSlice{reinterpret_cast<const uint8_t *>(rtlWord.data()), rtlWord.size()};
  rtlPv.runs = &rtlRun;
  rtlPv.run_count = 1u;
  rtlPv.base_direction = NVE_BASE_DIR_RTL;
  rtlPv.text_align = NVE_TEXT_ALIGN_START;
  float rtlW = 0.0f, rtlH = 0.0f;
  nve::apple::native_paragraph_measure(nullptr, &rtlPv, 300.0f, &rtlW, &rtlH);
  const float rtlMidY = rtlH * 0.5f;
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &rtlPv, 300.0f, 290.0f, rtlMidY) == 30u);
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &rtlPv, 300.0f, 4.0f, rtlMidY) == 0u);
  rtlPv.text_align = NVE_TEXT_ALIGN_END;
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &rtlPv, 300.0f, 4.0f, rtlMidY) == 30u);
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &rtlPv, 300.0f, 290.0f, rtlMidY) == 0u);

  // P2-C: `max_lines = 1` must clamp hit-testing so hidden lines past `max_lines` cannot hit.
  const std::string clampText = "First line\nSecond line";
  NveTextRun clampRuns[2]{};
  clampRuns[0].text_off = 0u;
  clampRuns[0].text_len = 11u;
  clampRuns[0].node_id = 40u;
  clampRuns[0].color = 0xFF000000u;
  clampRuns[0].font_size = 16.0f;
  clampRuns[0].font_weight = 400u;
  clampRuns[0].line_height_unit = NVE_LINE_HEIGHT_AUTO;
  clampRuns[1].text_off = 11u;
  clampRuns[1].text_len = 11u;
  clampRuns[1].node_id = 41u;
  clampRuns[1].color = 0xFF000000u;
  clampRuns[1].font_size = 16.0f;
  clampRuns[1].font_weight = 400u;
  clampRuns[1].line_height_unit = NVE_LINE_HEIGHT_AUTO;
  NveTextParagraphView clampPv{};
  clampPv.text = NveStrSlice{reinterpret_cast<const uint8_t *>(clampText.data()), clampText.size()};
  clampPv.runs = clampRuns;
  clampPv.run_count = 2u;
  clampPv.max_lines = 1u;
  float clampW = 0.0f, clampH = 0.0f;
  nve::apple::native_paragraph_measure(nullptr, &clampPv, 300.0f, &clampW, &clampH);
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &clampPv, 300.0f, 8.0f, clampH * 0.5f) == 40u);
  CHECK(nve::apple::native_paragraph_hit_test(nullptr, &clampPv, 300.0f, 8.0f, clampH * 1.5f) == 0u);

  // P1-A: Single-run paragraph whose inline child overrides root style (red, bold, underline, kern)
  // MUST produce an attributed string carrying the child run's attributes (never falling back to root).
  Nve2FrameBuilder oneRunFb(1u);
  oneRunFb.declare_core_tables().create_nodes({1u, 2u, 3u});
  oneRunFb.set_string(slot(NVE_TABLE_TEXT_KEY), 2u, NVE_TABLE_TEXT_TEXT.word, "");
  oneRunFb.set_string(slot(NVE_TABLE_TEXT_KEY), 3u, NVE_TABLE_TEXT_TEXT.word, "InlineChild");
  std::array<uint32_t, NVE_TABLE_TYPOGRAPHY_WORDS> childTypo{};
  std::copy(std::begin(NVE_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NVE_TABLE_TYPOGRAPHY_DEFAULTS), childTypo.begin());
  uint32_t childLsBits = 0u;
  const float childLs = 3.0f;
  std::memcpy(&childLsBits, &childLs, sizeof childLsBits);
  const uint32_t childMask =
      set_field(childTypo, NVE_TABLE_TYPOGRAPHY_COLOR, 0xFF0000FFu) |
      set_field(childTypo, NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u) |
      set_field(childTypo, NVE_TABLE_TYPOGRAPHY_LETTER_SPACING, childLsBits) |
      set_field(childTypo, NVE_TABLE_TYPOGRAPHY_TEXT_DECORATION, NVE_TEXT_DECORATION_UNDERLINE);
  oneRunFb.patch(slot(NVE_TABLE_TYPOGRAPHY_KEY), 3u, childMask, childTypo);
  oneRunFb.set_children(2u, {3u});
  oneRunFb.set_children(1u, {2u});
  const std::vector<uint8_t> oneRunFrame = oneRunFb.finish();
  RCTNveMacComponentView *oneRunView = make_view();
  CHECK([oneRunView.nveHost submitNve2Frame:[NSData dataWithBytes:oneRunFrame.data() length:oneRunFrame.size()]]);
  NSTextField *oneRunLbl = (NSTextField *)[oneRunView nativeViewForNodeId:2u];
  CHECK([oneRunLbl isKindOfClass:[NSTextField class]]);
  CHECK(oneRunLbl.attributedStringValue.length > 0u);
  NSDictionary<NSAttributedStringKey, id> *oneAttrs =
      [oneRunLbl.attributedStringValue attributesAtIndex:0 effectiveRange:nullptr];
  NSColor *oneFg = [(NSColor *)oneAttrs[NSForegroundColorAttributeName] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  CHECK(oneFg != nil && oneFg.redComponent > 0.9 && oneFg.blueComponent < 0.1);
  CHECK([oneAttrs[NSUnderlineStyleAttributeName] integerValue] != 0);
  CHECK(near([oneAttrs[NSKernAttributeName] doubleValue], 3.0));
}

void test_frame0_parity() {
  constexpr uint64_t kBuild = 0x123456789ABCDEF0ULL, kEnv = 0xCAFEBABE00000042ULL;
  const std::filesystem::path tmpPath = std::filesystem::temp_directory_path() / "nve_macos_parity_frame0.nve2";
  std::error_code ec;
  std::filesystem::remove(tmpPath, ec);
  NSString *nsPath = [NSString stringWithUTF8String:tmpPath.c_str()];

  RCTNveMacComponentView *producer = make_view();
  CHECK([producer attachNveInterface:&DemoApp::get_interface surfaceId:9u]);
  CHECK([producer applyPropsDictionary:@{@"title" : @"Frame0 Saved"}]);
  NSError *f0Err = nil;
  CHECK([producer saveFrame0ToPath:nsPath appBuildId:kBuild envHash:kEnv error:&f0Err]);
  NSData *envelope = [NSData dataWithContentsOfFile:nsPath];
  CHECK(envelope != nil && envelope.length > 0u);

  // Missing file & empty bytes report `NVE_RUNTIME_NOT_FOUND` / `NVE_RUNTIME_INVALID_ARG` clearly.
  RCTNveMacComponentView *coldBytes = make_view();
  CHECK(![coldBytes bootFrame0FromPath:@"/nonexistent/frame0.nve2" appBuildId:kBuild envHash:kEnv error:&f0Err]);
  CHECK(f0Err != nil && f0Err.code == static_cast<NSInteger>(NVE_RUNTIME_NOT_FOUND));
  CHECK([f0Err.userInfo[NveAppleRuntimeStatusErrorKey] integerValue] == static_cast<NSInteger>(NVE_RUNTIME_NOT_FOUND));
  CHECK(![coldBytes bootFrame0FromBytes:[NSData data] appBuildId:kBuild envHash:kEnv error:&f0Err]);
  CHECK(f0Err != nil && f0Err.code == static_cast<NSInteger>(NVE_RUNTIME_INVALID_ARG));

  // Build/env mismatch & corrupt bytes fail cleanly; matching bytes succeed.
  CHECK(![coldBytes bootFrame0FromBytes:envelope appBuildId:(kBuild ^ 1ULL) envHash:kEnv error:&f0Err]);
  CHECK(!coldBytes.hasReplayedFrame0);
  CHECK(![coldBytes bootFrame0FromBytes:envelope appBuildId:kBuild envHash:(kEnv ^ 1ULL) error:&f0Err]);
  NSMutableData *corrupt = [envelope mutableCopy];
  static_cast<uint8_t *>(corrupt.mutableBytes)[corrupt.length - 1u] ^= 0xFFu;
  CHECK(![coldBytes bootFrame0FromBytes:corrupt appBuildId:kBuild envHash:kEnv error:&f0Err]);
  CHECK([coldBytes bootFrame0FromBytes:envelope appBuildId:kBuild envHash:kEnv error:&f0Err]);
  CHECK(coldBytes.hasReplayedFrame0 && [label_text(coldBytes, DemoApp::kTitle) isEqualToString:@"Frame0 Saved"]);

  // File boot succeeds, then mismatch auto-removes the stale file.
  RCTNveMacComponentView *coldFile = make_view();
  CHECK([coldFile bootFrame0FromPath:nsPath appBuildId:kBuild envHash:kEnv error:&f0Err]);
  CHECK(coldFile.hasReplayedFrame0 && [label_text(coldFile, DemoApp::kTitle) isEqualToString:@"Frame0 Saved"]);
  RCTNveMacComponentView *coldMismatch = make_view();
  CHECK(![coldMismatch bootFrame0FromPath:nsPath appBuildId:(kBuild + 1ULL) envHash:kEnv error:&f0Err]);
  CHECK(f0Err.code == static_cast<NSInteger>(NVE_RUNTIME_NOT_FOUND));
  CHECK(!coldMismatch.hasReplayedFrame0 && !std::filesystem::exists(tmpPath));

  // Attached app refuses Frame-0 boot with `NVE_RUNTIME_BUSY`.
  CHECK(![producer bootFrame0FromBytes:envelope appBuildId:kBuild envHash:kEnv error:&f0Err]);
  CHECK(f0Err.code == static_cast<NSInteger>(NVE_RUNTIME_BUSY));
  std::filesystem::remove(tmpPath, ec);
}

void test_pair_transport_and_deep_links() {
  CHECK(nve::apple::canonical_pair_transport("auto") == std::optional<std::string_view>{"auto"});
  CHECK(nve::apple::canonical_pair_transport("happy-eyeballs") == std::optional<std::string_view>{"auto"});
  CHECK(nve::apple::canonical_pair_transport("UDP") == std::optional<std::string_view>{"quic"});
  CHECK(nve::apple::canonical_pair_transport("webtransport") == std::optional<std::string_view>{"webtransport"});
  CHECK(nve::apple::canonical_pair_transport("H3") == std::optional<std::string_view>{"webtransport"});
  CHECK(nve::apple::canonical_pair_transport("tls") == std::optional<std::string_view>{"wss"});
  CHECK(nve::apple::canonical_pair_transport("tcp") == std::optional<std::string_view>{"ws"});
  CHECK(!nve::apple::canonical_pair_transport("bogus").has_value());

  // `nve://` query rewrite + `auto` stripping existing `transport=` + uppercase `NVE://` folding.
  CHECK(nve::apple::apply_pair_transport("nve://pair?host=127.0.0.1&port=9400", "quic") ==
        std::optional<std::string>{"nve://pair?host=127.0.0.1&port=9400&transport=quic"});
  CHECK(nve::apple::apply_pair_transport("NVE://pair?host=127.0.0.1&transport=ws&port=9400", "wt") ==
        std::optional<std::string>{"nve://pair?host=127.0.0.1&port=9400&transport=webtransport"});
  CHECK(nve::apple::apply_pair_transport("nve://pair?host=127.0.0.1&transport=ws&port=9400", "auto") ==
        std::optional<std::string>{"nve://pair?host=127.0.0.1&port=9400"});

  // Non-`nve://` scheme rewrites + `?transport=` query stripping + unrecognized scheme rejection.
  CHECK(nve::apple::apply_pair_transport("127.0.0.1:9400", "quic") ==
        std::optional<std::string>{"quic://127.0.0.1:9400"});
  CHECK(nve::apple::apply_pair_transport("ws://127.0.0.1:9400/pair?transport=ws&k=1", "quic") ==
        std::optional<std::string>{"quic://127.0.0.1:9400/pair?k=1"});
  CHECK(nve::apple::apply_pair_transport("wss://127.0.0.1:9400?transport=wss", "auto") ==
        std::optional<std::string>{"wss://127.0.0.1:9400"});
  CHECK(nve::apple::apply_pair_transport("udp://127.0.0.1:8091", "auto") ==
        std::optional<std::string>{"quic://127.0.0.1:8091"});
  CHECK(nve::apple::apply_pair_transport("TCP://127.0.0.1:8092?transport=ws", "auto") ==
        std::optional<std::string>{"ws://127.0.0.1:8092"});
  CHECK(!nve::apple::apply_pair_transport("http://127.0.0.1:9400", "ws").has_value());
  CHECK(!nve::apple::apply_pair_transport("ftp://127.0.0.1:9400", "quic").has_value());
  CHECK(!nve::apple::apply_pair_transport("ws://127.0.0.1:9400", "invalid").has_value());

  // Canonical `format_wire_uri()` iOS deep link preserves `quic`, `wss`, `cert_hash`, and `token` intact!
  const auto canonical = nve::apple::parse_pair_url(
      "NVE://pair?host=192.168.1.5&quic=8091&wss=8092&token=secret42&cert_hash=deadbeef0123");
  CHECK(canonical.has_value());
  CHECK(canonical->endpoint == "nve://pair?host=192.168.1.5&quic=8091&wss=8092&token=secret42&cert_hash=deadbeef0123");
  CHECK(canonical->token == "secret42");
  CHECK(canonical->transport.empty());
  CHECK(!nve::apple::parse_pair_url("nve://pair").has_value());
  CHECK(!nve::apple::parse_pair_url("https://example.com").has_value());
}

void test_text_input_parity() {
  // Decoupled `read_only` vs `disabled` on mounted AppKit NSTextField.
  auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
  Nve2FrameBuilder b(1u);
  b.declare_core_tables().create_nodes({1u, 2u, 3u});
  std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> ro{};
  std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), ro.begin());
  b.patch(slot(NVE_TABLE_TEXT_INPUT_KEY), 2u, set_field(ro, NVE_TABLE_TEXT_INPUT_READ_ONLY, 1u), ro);
  b.set_string(slot(NVE_TABLE_TEXT_INPUT_KEY), 2u, NVE_TABLE_TEXT_INPUT_VALUE.word, "readonly-val");
  std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> rw{};
  std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), rw.begin());
  b.patch(slot(NVE_TABLE_TEXT_INPUT_KEY), 3u, 0u, rw);
  b.set_string(slot(NVE_TABLE_TEXT_INPUT_KEY), 3u, NVE_TABLE_TEXT_INPUT_VALUE.word, "a");
  b.set_children(1u, {2u, 3u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNveMacComponentView *v = make_view();
  CHECK([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  NSTextField *roField = (NSTextField *)[v nativeViewForNodeId:2u];
  CHECK([roField isKindOfClass:[NSTextField class]]);
  CHECK(roField.enabled && !roField.editable && roField.selectable);  // read-only != disabled

  // ControlledText `A -> B -> A` echo suppression + IME guard + deferred pendingAppValue.
  NveAppleComponentHost *host = v.nveHost;
  CHECK(![host shouldApplyAppText:@"a" toNodeId:3u shownText:@"a" hasMarkedText:NO]);
  __block NSString *written = nil;
  [host handleTextInputEditOnNodeId:3u text:@"ab" hasMarkedText:NO markedText:nil writeBack:^(NSString *t) { written = t; }];
  [host handleTextInputEditOnNodeId:3u text:@"a" hasMarkedText:NO markedText:nil writeBack:^(NSString *t) { written = t; }];
  // Unrelated frame still carrying "a" MUST NOT evict "ab" from in_flight_!
  CHECK(![host shouldApplyAppText:@"a" toNodeId:3u shownText:@"a" hasMarkedText:NO]);
  // Delayed echo "ab" is absorbed without overwriting user's "a"!
  CHECK(![host shouldApplyAppText:@"ab" toNodeId:3u shownText:@"a" hasMarkedText:NO]);
  CHECK(![host shouldApplyAppText:@"a" toNodeId:3u shownText:@"a" hasMarkedText:NO]);

  // IME composition guard & deferred app reset flush on cancel.
  [host handleTextInputEditOnNodeId:3u text:@"ani" hasMarkedText:YES markedText:@"ni" writeBack:^(NSString *t) { written = t; }];
  CHECK(![host shouldApplyAppText:@"reset" toNodeId:3u shownText:@"ani" hasMarkedText:YES]);
  CHECK(![host handleTextInputSubmitOnNodeId:3u text:@"ani" hasMarkedText:YES]);  // Return suppressed during IME
  // Cancel IME back to "a" -> deferred "reset" is flushed cleanly via writeBack!
  written = nil;
  [host handleTextInputEditOnNodeId:3u text:@"a" hasMarkedText:NO markedText:nil writeBack:^(NSString *t) { written = t; }];
  CHECK([written isEqualToString:@"reset"]);
}

struct RecordedImeEvent {
  uint32_t kind;
  std::string text;
};

struct ImeLifecycleApp {
  static constexpr uint32_t kInput = 2u;
  static inline std::vector<std::vector<RecordedImeEvent>> batches;
  static inline bool remove_on_comp_end = false;

  bool dirty = true;
  bool built = false;
  bool alive = true;
  std::string value = "hello";
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NveSurfaceApi kSurface{&create, &destroy, &render, &dispatch};
    return id == NVE_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NveAppHandle create(uint32_t) { return new ImeLifecycleApp(); }
  static void destroy(NveAppHandle h) { delete static_cast<ImeLifecycleApp *>(h); }

  static NveBufferSlice render(NveAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<ImeLifecycleApp *>(h);
    if (!app->dirty) return NveBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
    Nve2FrameBuilder b(frame_id);
    if (!app->built) {
      app->built = true;
      b.declare_core_tables().create_nodes({1u, kInput});
      std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> row{};
      std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
      const uint32_t m = set_field(row, NVE_TABLE_TEXT_INPUT_MAX_LENGTH, 6u);
      b.patch(slot(NVE_TABLE_TEXT_INPUT_KEY), kInput, m, row);
      b.set_string(slot(NVE_TABLE_TEXT_INPUT_KEY), kInput, NVE_TABLE_TEXT_INPUT_VALUE.word, app->value);
      b.set_children(1u, {kInput});
    } else if (!app->alive) {
      b.set_children(1u, {}).remove_nodes({kInput});
    } else {
      b.set_string(slot(NVE_TABLE_TEXT_INPUT_KEY), kInput, NVE_TABLE_TEXT_INPUT_VALUE.word, app->value);
    }
    app->frame = b.finish();
    return NveBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NveAppHandle h, NveEventBatch batch) {
    auto *app = static_cast<ImeLifecycleApp *>(h);
    std::vector<RecordedImeEvent> rec;
    for (const NveEvent &ev : nve::host::batch_events(batch)) {
      if (ev.table != NVE_TABLE_TEXT_INPUT) continue;
      const std::string_view payload =
          (ev.flags & NVE_EVENT_FLAG_UTF8_BYTES) != 0u && batch.bytes != nullptr &&
                  static_cast<size_t>(ev.bytes.offset) + ev.bytes.len <= batch.bytes_len
              ? std::string_view(reinterpret_cast<const char *>(batch.bytes + ev.bytes.offset), ev.bytes.len)
              : std::string_view{};
      rec.push_back({ev.event, std::string(payload)});
      if (ev.event == NVE_TEXT_INPUT_EVENT_COMPOSITION_END && remove_on_comp_end) {
        app->alive = false;
        app->dirty = true;
      } else if (ev.event == NVE_TEXT_INPUT_EVENT_CHANGE && app->alive) {
        app->value = std::string(payload);
        app->dirty = true;
      }
    }
    if (!rec.empty()) batches.push_back(std::move(rec));
    return app->dirty ? 1u : 0u;
  }
};

void test_live_attached_app_ime_uaf_prefix_and_max_length() {
  // 1. Node destroyed synchronously inside CompositionEnd: single atomic [CompositionEnd, TextChange] batch, zero UAF!
  ImeLifecycleApp::batches.clear();
  ImeLifecycleApp::remove_on_comp_end = true;
  RCTNveMacComponentView *v1 = make_view();
  CHECK([v1 attachNveInterface:&ImeLifecycleApp::get_interface surfaceId:71u]);
  CHECK([v1 nativeViewForNodeId:ImeLifecycleApp::kInput] != nil);

  __block NSString *wb = nil;
  [v1.nveHost handleTextInputEditOnNodeId:ImeLifecycleApp::kInput text:@"hellok" hasMarkedText:YES markedText:@"k" writeBack:^(NSString *t) { wb = t; }];
  ImeLifecycleApp::batches.clear();
  [v1.nveHost handleTextInputEditOnNodeId:ImeLifecycleApp::kInput text:@"hello!" hasMarkedText:NO markedText:nil writeBack:^(NSString *t) { wb = t; }];
  CHECK(ImeLifecycleApp::batches.size() == 1u);
  CHECK(ImeLifecycleApp::batches[0].size() == 2u);
  CHECK(ImeLifecycleApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END && ImeLifecycleApp::batches[0][0].text == "!");
  CHECK(ImeLifecycleApp::batches[0][1].kind == NVE_TEXT_INPUT_EVENT_CHANGE && ImeLifecycleApp::batches[0][1].text == "hello!");
  CHECK([v1 nativeViewForNodeId:ImeLifecycleApp::kInput] == nil);  // removed synchronously without UAF

  // 2. Strict non-empty prefix deletion in IME (`pre_comp = "hello"` -> `after = "he"`) + `max_length` + Submit `TextChange` + silent IME end.
  ImeLifecycleApp::batches.clear();
  ImeLifecycleApp::remove_on_comp_end = false;
  RCTNveMacComponentView *v2 = make_view();
  CHECK([v2 attachNveInterface:&ImeLifecycleApp::get_interface surfaceId:72u]);
  [v2.nveHost handleTextInputEditOnNodeId:ImeLifecycleApp::kInput text:@"hellox" hasMarkedText:YES markedText:@"x" writeBack:^(NSString *t) { wb = t; }];
  ImeLifecycleApp::batches.clear();
  [v2.nveHost handleTextInputEditOnNodeId:ImeLifecycleApp::kInput text:@"he" hasMarkedText:NO markedText:nil writeBack:^(NSString *t) { wb = t; }];
  CHECK(ImeLifecycleApp::batches.size() == 1u && ImeLifecycleApp::batches[0].size() == 2u);
  CHECK(ImeLifecycleApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END && ImeLifecycleApp::batches[0][0].text.empty());
  CHECK(ImeLifecycleApp::batches[0][1].kind == NVE_TEXT_INPUT_EVENT_CHANGE && ImeLifecycleApp::batches[0][1].text == "he");

  // `max_length = 6` clamps `"12345678"` -> `"123456"` via writeBack and dispatches clamped value.
  wb = nil;
  ImeLifecycleApp::batches.clear();
  [v2.nveHost handleTextInputEditOnNodeId:ImeLifecycleApp::kInput text:@"12345678" hasMarkedText:NO markedText:nil writeBack:^(NSString *t) { wb = t; }];
  CHECK([wb isEqualToString:@"123456"]);
  CHECK(ImeLifecycleApp::batches.size() == 1u && ImeLifecycleApp::batches[0][0].text == "123456");

  // Submit with diverged text after silent IME end dispatches [CompositionEnd, TextChange, Submit] in one batch.
  [v2.nveHost handleTextInputEditOnNodeId:ImeLifecycleApp::kInput text:@"123456z" hasMarkedText:YES markedText:@"z" writeBack:^(NSString *t) { wb = t; }];
  ImeLifecycleApp::batches.clear();
  CHECK([v2.nveHost handleTextInputSubmitOnNodeId:ImeLifecycleApp::kInput text:@"12345z" hasMarkedText:NO]);
  CHECK(ImeLifecycleApp::batches.size() == 1u && ImeLifecycleApp::batches[0].size() == 3u);
  CHECK(ImeLifecycleApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END);
  CHECK(ImeLifecycleApp::batches[0][1].kind == NVE_TEXT_INPUT_EVENT_CHANGE && ImeLifecycleApp::batches[0][1].text == "12345z");
  CHECK(ImeLifecycleApp::batches[0][2].kind == NVE_TEXT_INPUT_EVENT_SUBMIT && ImeLifecycleApp::batches[0][2].text == "12345z");

  // `shouldApplyAppText` with `hasMarkedText == NO` while composing dispatches `CompositionEnd` (never drops silently).
  [v2.nveHost handleTextInputEditOnNodeId:ImeLifecycleApp::kInput text:@"12345zq" hasMarkedText:YES markedText:@"q" writeBack:^(NSString *t) { wb = t; }];
  ImeLifecycleApp::batches.clear();
  (void)[v2.nveHost shouldApplyAppText:@"12345z" toNodeId:ImeLifecycleApp::kInput shownText:@"12345z" hasMarkedText:NO];
  CHECK(ImeLifecycleApp::batches.size() == 1u && ImeLifecycleApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_canvas_parity();
    test_typography_parity();
    test_frame0_parity();
    test_pair_transport_and_deep_links();
    test_text_input_parity();
    test_live_attached_app_ime_uaf_prefix_and_max_length();
    std::printf("macos_parity_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
