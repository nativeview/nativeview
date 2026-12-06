// Pixel & lifecycle verification suite for `NvAppleImagePlugin` (`nv_apple_image_plugin_test`):
// Exercises all 5 `ImageFit` modes (`Cover`, `Contain`, `Fill`, `None`, `ScaleDown`), tint set/clear
// without mutating shared cached images, `Nearest` vs `Linear` sampling, rounded clips, async
// decode + resize bucket upgrade + zero waiter storm + stale-seq/detach cancellation,
// `notifyMemoryPressure` isolation, interactive press top-down coordinates, and `alt`/clear/`aria-hidden`.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

#import <nv/apple/component_host.h>
#import <nv/image/apple/plugin.h>
#import <nv/apple/node_press.h>
#import <nv/apple/scene_reconciler.h>
#import <nv/apple/support.h>
#import <nv/macos_shell/component_view.h>

#include <nv/host/nv02_writer.hpp>
#include <nv/image/source.hpp>
#include <nv/image/nv_image_tables.generated.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <string>
#include <vector>

@interface NvAppleImageView (TestHook)
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvHost;
- (void)_nvHandleImagePress:(NvAppleNodePressRecognizer *)recognizer;
@end

@interface NvRecordingPressHost : NvAppleComponentHost
@property (nonatomic, assign) uint32_t lastPressNodeId;
@property (nonatomic, assign) float lastPressX;
@property (nonatomic, assign) float lastPressY;
@end

@implementation NvRecordingPressHost
- (void)dispatchPressOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y {
  _lastPressNodeId = nodeId;
  _lastPressX = x;
  _lastPressY = y;
}
@end

@interface NvFakeClickRecognizer : NvAppleNodePressRecognizer
@property (nonatomic, assign) CGPoint fakeLocation;
@end

@implementation NvFakeClickRecognizer
- (NSPoint)locationInView:(NSView *)view { (void)view; return self.fakeLocation; }
@end

namespace {

int g_failures = 0;

#define CHECK(cond)                                                                        \
  do {                                                                                     \
    if (!(cond)) {                                                                         \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);                 \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (false)

using nv::host::length_points;
using nv::host::Nv02Writer;
using nv::host::rgba;

struct Rgba8 { uint8_t r, g, b, a; };

std::vector<uint8_t> encode_png_rgba(size_t w, size_t h, const std::vector<uint8_t> &px) {
  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  CGDataProviderRef prov = CGDataProviderCreateWithData(nullptr, px.data(), px.size(), nullptr);
  CGImageRef cg = CGImageCreate(
      w, h, 8, 32, w * 4u, cs,
      static_cast<CGBitmapInfo>(static_cast<uint32_t>(kCGBitmapByteOrder32Big) |
                                static_cast<uint32_t>(kCGImageAlphaLast)),
      prov, nullptr, false, kCGRenderingIntentDefault);
  NSMutableData *out = [NSMutableData data];
  CGImageDestinationRef dest = CGImageDestinationCreateWithData(
      (__bridge CFMutableDataRef)out, (__bridge CFStringRef)UTTypePNG.identifier, 1, nullptr);
  CGImageDestinationAddImage(dest, cg, nullptr);
  CGImageDestinationFinalize(dest);
  CFRelease(dest);
  CGImageRelease(cg);
  CGDataProviderRelease(prov);
  CGColorSpaceRelease(cs);
  const auto *p = static_cast<const uint8_t *>(out.bytes);
  return std::vector<uint8_t>(p, p + out.length);
}

std::vector<uint8_t> make_solid_png(size_t w, size_t h, uint8_t r, uint8_t g, uint8_t b, uint8_t a = 255u) {
  std::vector<uint8_t> px(w * h * 4u);
  for (size_t i = 0u; i < w * h; ++i) {
    px[i * 4u + 0u] = r; px[i * 4u + 1u] = g; px[i * 4u + 2u] = b; px[i * 4u + 3u] = a;
  }
  return encode_png_rgba(w, h, px);
}

// 80x40 pattern: outer 20px bands RED, middle 40px GREEN (separates Cover vs Contain vs Fill).
std::vector<uint8_t> make_band_png(size_t w, size_t h) {
  std::vector<uint8_t> px(w * h * 4u);
  for (size_t y = 0u; y < h; ++y) {
    for (size_t x = 0u; x < w; ++x) {
      const bool center = (x >= w / 4u && x < (w * 3u) / 4u);
      const size_t i = (y * w + x) * 4u;
      px[i + 0u] = center ? 20u : 235u;
      px[i + 1u] = center ? 220u : 25u;
      px[i + 2u] = 20u;
      px[i + 3u] = 255u;
    }
  }
  return encode_png_rgba(w, h, px);
}

// 2x1 PNG: left pixel pure black, right pixel pure white (tests Nearest vs Linear interpolation).
std::vector<uint8_t> make_bw_2x1_png() {
  return encode_png_rgba(2u, 1u, {0, 0, 0, 255, 255, 255, 255, 255});
}

// 16x16 PNG: transparent outer 4px border, opaque white inner 8x8 square (tests alpha-masked tint).
std::vector<uint8_t> make_alpha_box_png() {
  std::vector<uint8_t> px(16u * 16u * 4u, 0u);
  for (size_t y = 4u; y < 12u; ++y) {
    for (size_t x = 4u; x < 12u; ++x) {
      const size_t i = (y * 16u + x) * 4u;
      px[i + 0u] = 255u; px[i + 1u] = 255u; px[i + 2u] = 255u; px[i + 3u] = 255u;
    }
  }
  return encode_png_rgba(16u, 16u, px);
}

void set_box(Nv02Writer &w, uint32_t nid, float width, float height, bool row_flex = false) {
  CHECK(w.set(nid, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(width)));
  CHECK(w.set(nid, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(height)));
  CHECK(w.set(nid, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX));
  if (row_flex) CHECK(w.set(nid, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW));
}

void set_image(Nv02Writer &w, uint32_t nid, uint32_t src_id, uint32_t fit,
               uint32_t sampling = NV_IMAGE_SAMPLING_AUTO, uint32_t tint_rgba = 0u,
               std::string_view alt = {}) {
  CHECK(w.set(nid, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, src_id));
  CHECK(w.set(nid, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_FIT, fit));
  CHECK(w.set(nid, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SAMPLING, sampling));
  if (tint_rgba != 0u) CHECK(w.set(nid, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT, tint_rgba));
  else CHECK(w.set_none(nid, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT));
  CHECK(w.set_str(nid, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_ALT, alt));
}

RCTNvMacComponentView *make_host_view(CGFloat w, CGFloat h) {
  RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
  [view registerTablePlugin:nv::image::apple::make_image_view_component()];
  [view.nvHost updateSurfaceWidth:static_cast<float>(w) height:static_cast<float>(h) scaleFactor:1.0f];
  return view;
}

BOOL submit(RCTNvMacComponentView *view, Nv02Writer &w, uint64_t &frame) {
  const std::span<const uint8_t> bytes = w.finish(++frame);
  return [view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]];
}

NSBitmapImageRep *render_view_1x(NSView *view) {
  const NSInteger w = static_cast<NSInteger>(std::lround(view.bounds.size.width));
  const NSInteger h = static_cast<NSInteger>(std::lround(view.bounds.size.height));
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                  pixelsWide:w pixelsHigh:h
                                                               bitsPerSample:8 samplesPerPixel:4
                                                                    hasAlpha:YES isPlanar:NO
                                                              colorSpaceName:NSDeviceRGBColorSpace
                                                                 bytesPerRow:0 bitsPerPixel:0];
  rep.size = view.bounds.size;
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
  return rep;
}

Rgba8 px_at(NSBitmapImageRep *rep, int x, int y) {
  NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  if (c == nil) return {0, 0, 0, 0};
  const auto u8 = [](CGFloat v) { return static_cast<uint8_t>(std::lround(std::clamp(v, 0.0, 1.0) * 255.0)); };
  return {u8(c.redComponent), u8(c.greenComponent), u8(c.blueComponent), u8(c.alphaComponent)};
}

size_t max_backing_edge(NSImage *img) {
  if (img == nil) return 0u;
  CGImageRef cg = [img CGImageForProposedRect:nullptr context:nil hints:nil];
  return cg != nullptr ? std::max(CGImageGetWidth(cg), CGImageGetHeight(cg)) : 0u;
}

void pump_main(int rounds = 20) {
  for (int i = 0; i < rounds; ++i) {
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
  }
}

void test_fit_modes_and_rounded_clip() {
  RCTNvMacComponentView *view = make_host_view(280, 40);
  const auto band = nv::image::encode_image_bytes(make_band_png(80u, 40u));
  const auto small = nv::image::encode_image_bytes(make_solid_png(16u, 16u, 240u, 230u, 20u));
  const auto red = nv::image::encode_image_bytes(make_solid_png(40u, 40u, 235u, 20u, 20u));

  Nv02Writer w;
  uint64_t frame = 0u;
  w.create(1u);
  w.define_resource(1u, nv::image::kImageSrcKind, band);
  w.define_resource(2u, nv::image::kImageSrcKind, small);
  w.define_resource(3u, nv::image::kImageSrcKind, red);
  set_box(w, 1u, 280.0f, 40.0f, true);
  CHECK(w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, rgba(20u, 40u, 230u)));

  // Nodes 2..8: Cover, Contain, Fill, None(small), ScaleDown(small), ScaleDown(large), RoundedClip.
  const uint32_t fits[7] = {
      NV_IMAGE_FIT_COVER, NV_IMAGE_FIT_CONTAIN, NV_IMAGE_FIT_FILL,
      NV_IMAGE_FIT_NONE, NV_IMAGE_FIT_SCALE_DOWN, NV_IMAGE_FIT_SCALE_DOWN, NV_IMAGE_FIT_FILL};
  const uint32_t srcs[7] = {1u, 1u, 1u, 2u, 2u, 1u, 3u};
  const std::array<uint32_t, 7> kids = {2u, 3u, 4u, 5u, 6u, 7u, 8u};
  for (uint32_t i = 0u; i < 7u; ++i) {
    const uint32_t nid = kids[i];
    w.create(nid);
    set_box(w, nid, 40.0f, 40.0f);
    if (i == 6u) CHECK(w.set_f32(nid, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 16.0f));
    set_image(w, nid, srcs[i], fits[i]);
  }
  w.set_children(1u, kids);
  CHECK(submit(view, w, frame));

  NSBitmapImageRep *rep = render_view_1x(view);
  // 0: Cover — 80x40 in 40x40 crops out red bands, leaving pure green across the box.
  const Rgba8 covL = px_at(rep, 4, 20), covC = px_at(rep, 20, 20), covR = px_at(rep, 36, 20);
  CHECK(covL.g > 180u && covL.r < 60u && covC.g > 180u && covR.g > 180u && covR.r < 60u);
  // 1: Contain — 80x40 in 40x40 renders 40x20 centered at y=[10..30]; top/bottom stay blue, sides red, center green.
  const Rgba8 conTop = px_at(rep, 60, 4), conL = px_at(rep, 44, 20), conC = px_at(rep, 60, 20);
  CHECK(conTop.b > 180u && conTop.g < 70u && conL.r > 180u && conC.g > 180u);
  // 2: Fill — stretches 80x40 to 40x40; top-left is red, top-center is green.
  const Rgba8 fillTL = px_at(rep, 84, 4), fillTC = px_at(rep, 100, 4);
  CHECK(fillTL.r > 180u && fillTL.g < 60u && fillTC.g > 180u && fillTC.r < 60u);
  // 3: None (16x16 yellow in 40x40) — center yellow, corner blue.
  const Rgba8 noneCorner = px_at(rep, 124, 4), noneMid = px_at(rep, 140, 20);
  CHECK(noneCorner.b > 180u && noneMid.r > 180u && noneMid.g > 180u && noneMid.b < 60u);
  // 4: ScaleDown (16x16 yellow in 40x40) — unscaled centered like None.
  const Rgba8 sdSmallCorner = px_at(rep, 164, 4), sdSmallMid = px_at(rep, 180, 20);
  CHECK(sdSmallCorner.b > 180u && sdSmallMid.r > 180u && sdSmallMid.g > 180u);
  // 5: ScaleDown (80x40 in 40x40) — shrinks like Contain.
  const Rgba8 sdBigTop = px_at(rep, 220, 4), sdBigL = px_at(rep, 204, 20), sdBigC = px_at(rep, 220, 20);
  CHECK(sdBigTop.b > 180u && sdBigL.r > 180u && sdBigC.g > 180u);
  // 6: Rounded clip (radius 16 on 40x40 red image over blue backdrop).
  const Rgba8 clipCorner = px_at(rep, 241, 1), clipCenter = px_at(rep, 260, 20);
  CHECK(clipCorner.b > 180u && clipCorner.r < 60u && clipCenter.r > 180u && clipCenter.b < 60u);
}

void test_tint_shared_cache_and_sampling() {
  RCTNvMacComponentView *view = make_host_view(200, 40);
  const auto white = nv::image::encode_image_bytes(make_solid_png(16u, 16u, 255u, 255u, 255u));
  const auto alphaBox = nv::image::encode_image_bytes(make_alpha_box_png());
  const auto bw = nv::image::encode_image_bytes(make_bw_2x1_png());

  Nv02Writer w;
  uint64_t frame = 0u;
  w.create(1u);
  w.define_resource(1u, nv::image::kImageSrcKind, white);
  w.define_resource(2u, nv::image::kImageSrcKind, alphaBox);
  w.define_resource(3u, nv::image::kImageSrcKind, bw);
  set_box(w, 1u, 200.0f, 40.0f, true);
  CHECK(w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, rgba(20u, 30u, 220u)));

  const std::array<uint32_t, 5> kids = {2u, 3u, 4u, 5u, 6u};
  for (uint32_t nid : kids) { w.create(nid); set_box(w, nid, 40.0f, 40.0f); }
  set_image(w, 2u, 1u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_AUTO, rgba(20u, 220u, 40u));
  set_image(w, 3u, 1u, NV_IMAGE_FIT_FILL);
  set_image(w, 4u, 2u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_AUTO, rgba(235u, 30u, 190u));
  set_image(w, 5u, 3u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  set_image(w, 6u, 3u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_LINEAR);
  w.set_children(1u, kids);
  CHECK(submit(view, w, frame));

  NSBitmapImageRep *rep1 = render_view_1x(view);
  const Rgba8 tinted = px_at(rep1, 20, 20);
  const Rgba8 untinted = px_at(rep1, 60, 20);
  CHECK(tinted.g > 180u && tinted.r < 60u);
  CHECK(untinted.r > 230u && untinted.g > 230u && untinted.b > 230u);  // shared cache not mutated
  const Rgba8 alphaOuter = px_at(rep1, 82, 20), alphaInner = px_at(rep1, 100, 20);
  CHECK(alphaOuter.b > 180u && alphaInner.r > 180u && alphaInner.b > 150u && alphaInner.g < 70u);

  // Nearest vs Linear on 2x1 black|white stretched to 40x40.
  int nearestMidGray = 0, linearMidGray = 0;
  for (int x = 0; x < 40; ++x) {
    const Rgba8 np = px_at(rep1, 120 + x, 20);
    if (np.r > 30u && np.r < 225u) ++nearestMidGray;
    const Rgba8 lp = px_at(rep1, 160 + x, 20);
    if (lp.r > 30u && lp.r < 225u) ++linearMidGray;
  }
  CHECK(nearestMidGray == 0);
  CHECK(linearMidGray > 4);

  // Clear tint on node 2 in delta frame -> turns white again.
  CHECK(w.set_none(2u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT));
  CHECK(submit(view, w, frame));
  NSBitmapImageRep *rep2 = render_view_1x(view);
  const Rgba8 cleared = px_at(rep2, 20, 20);
  CHECK(cleared.r > 230u && cleared.g > 230u && cleared.b > 230u);
}

void test_async_no_waiter_storm_resize_and_cancel() {
  const auto p1 = std::filesystem::temp_directory_path() / ("nv_img_plug_1_" + std::to_string(getpid()) + ".png");
  const auto p2 = std::filesystem::temp_directory_path() / ("nv_img_plug_2_" + std::to_string(getpid()) + ".png");
  const auto big1 = make_solid_png(1024u, 768u, 30u, 90u, 220u);
  const auto big2 = make_solid_png(1024u, 768u, 220u, 40u, 40u);
  [[NSData dataWithBytes:big1.data() length:big1.size()] writeToFile:@(p1.c_str()) atomically:YES];
  [[NSData dataWithBytes:big2.data() length:big2.size()] writeToFile:@(p2.c_str()) atomically:YES];
  const auto url1 = nv::image::encode_image_url("file://" + p1.string());
  const auto url2 = nv::image::encode_image_url("file://" + p2.string());

  nv::image::apple::shared_image_cache().clear();
  RCTNvMacComponentView *view = make_host_view(600, 450);
  // The plugin decodes for device pixels (`backing_scale`: window, else main screen); boxes are
  // sized so the decode targets 100x75 px and 512x384 px at any scale.
  const float px = 1.0f / static_cast<float>(nv::apple::backing_scale(view));

  Nv02Writer w;
  uint64_t frame = 0u;
  w.create(1u);
  w.define_resource(10u, nv::image::kImageSrcKind, url1);
  set_box(w, 1u, 600.0f, 450.0f);
  w.create(2u);
  set_box(w, 2u, 100.0f * px, 75.0f * px);
  set_image(w, 2u, 10u, NV_IMAGE_FIT_CONTAIN);
  const std::array<uint32_t, 1> kOne = {2u};
  w.set_children(1u, kOne);
  CHECK(submit(view, w, frame));

  NvAppleImageView *iv = (NvAppleImageView *)[view nativeViewForNodeId:2u];
  CHECK([iv isKindOfClass:[NvAppleImageView class]]);

  // 4 delta updates touching unrelated node chrome (same src, epoch, fit, bucket) while decode is
  // in flight: must NOT invalidate request_seq or trigger a waiter storm.
  for (int i = 0; i < 4; ++i) {
    CHECK(w.set_f32(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.9f + 0.02f * static_cast<float>(i)));
    CHECK(submit(view, w, frame));
  }
  nv::image::apple::shared_image_cache().drain();
  pump_main(30);
  CHECK(iv.image != nil);
  CHECK(max_backing_edge(iv.image) <= 128u);

  // Resize box from 100x75 -> 512x384 in delta frame: crosses bucket (128 -> 512) and upgrades decode.
  set_box(w, 2u, 512.0f * px, 384.0f * px);
  CHECK(submit(view, w, frame));
  nv::image::apple::shared_image_cache().drain();
  pump_main(30);
  CHECK(iv.image != nil && max_backing_edge(iv.image) > 128u && max_backing_edge(iv.image) <= 512u);

  // Start async load of url2 then immediately remove node 2 -> destroy_view clears & cancels stale delivery.
  w.define_resource(11u, nv::image::kImageSrcKind, url2);
  CHECK(w.set(2u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, 11u));
  CHECK(submit(view, w, frame));
  w.set_children(1u, {});
  w.remove(2u);
  CHECK(submit(view, w, frame));
  CHECK(iv.image == nil);
  CHECK(iv.nvHost == nil);
  CHECK(!nv::apple::takes_node_presses(iv));
  nv::image::apple::shared_image_cache().drain();
  pump_main(20);
  CHECK(iv.image == nil);

  std::error_code ec;
  std::filesystem::remove(p1, ec);
  std::filesystem::remove(p2, ec);
}

void test_memory_pressure_press_and_a11y() {
  // 1. Two windows: Background pressure on w1 must NOT wipe w2's caches.
  RCTNvMacComponentView *w1 = make_host_view(120, 80);
  RCTNvMacComponentView *w2 = make_host_view(120, 80);
  const auto bigEnc = nv::image::encode_image_bytes(make_solid_png(300u, 300u, 90u, 150u, 210u));
  for (RCTNvMacComponentView *win : {w1, w2}) {
    Nv02Writer w;
    uint64_t frame = 0u;
    w.create(1u);
    w.define_resource(1u, nv::image::kImageSrcKind, bigEnc);
    set_box(w, 1u, 120.0f, 80.0f);
    w.create(2u);
    set_box(w, 2u, 100.0f, 80.0f);
    set_image(w, 2u, 1u, NV_IMAGE_FIT_COVER);
    const std::array<uint32_t, 1> kids = {2u};
    w.set_children(1u, kids);
    CHECK(submit(win, w, frame));
  }
  pump_main(20);
  [w1.nvHost notifyMemoryPressure:NV_MEMORY_PRESSURE_BACKGROUND];
  CHECK(((NvAppleImageView *)[w2 nativeViewForNodeId:2u]).image != nil);
  [w1.nvHost notifyMemoryPressure:NV_MEMORY_PRESSURE_CRITICAL];

  // 2. Interactive press top-down coordinates, alt clear, and aria-hidden.
  RCTNvMacComponentView *pv = make_host_view(100, 100);
  const auto icon = nv::image::encode_image_bytes(make_solid_png(16u, 16u, 50u, 200u, 50u));
  Nv02Writer w;
  uint64_t frame = 0u;
  w.create(1u);
  w.define_resource(1u, nv::image::kImageSrcKind, icon);
  set_box(w, 1u, 100.0f, 100.0f);
  w.create(2u);
  set_box(w, 2u, 60.0f, 40.0f);
  set_image(w, 2u, 1u, NV_IMAGE_FIT_CONTAIN, NV_IMAGE_SAMPLING_AUTO, 0u, "Hero Banner");
  CHECK(w.set_events(2u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
                     NV_INTERACTION_EVENT_SET_PRESS));
  const std::array<uint32_t, 1> kids = {2u};
  w.set_children(1u, kids);
  CHECK(submit(pv, w, frame));

  NvAppleImageView *imgView = (NvAppleImageView *)[pv nativeViewForNodeId:2u];
  CHECK([imgView isKindOfClass:[NvAppleImageView class]]);
  CHECK(imgView.isFlipped);
  CHECK(nv::apple::takes_node_presses(imgView));
  CHECK(imgView.accessibilityElement);
  CHECK([imgView.accessibilityRole isEqualToString:NSAccessibilityButtonRole]);
  CHECK([imgView.accessibilityLabel isEqualToString:@"Hero Banner"]);

  NvRecordingPressHost *recHost = [[NvRecordingPressHost alloc] initWithAdapter:pv errorDomain:@"test"];
  NvAppleComponentHost *origHost = imgView.nvHost;
  imgView.nvHost = recHost;
  NvFakeClickRecognizer *fake = [[NvFakeClickRecognizer alloc] init];
  fake.fakeLocation = CGPointMake(12.0, 7.0);
  [imgView _nvHandleImagePress:fake];
  CHECK(recHost.lastPressNodeId == 2u);
  CHECK(std::abs(recHost.lastPressX - 12.0f) < 0.01f && std::abs(recHost.lastPressY - 7.0f) < 0.01f);
  imgView.nvHost = origHost;
  CHECK([imgView hitTest:NSMakePoint(12.0, 7.0)] == imgView);

  // Delta frame 2: detach interaction -> recognizer removed and role falls back to NSAccessibilityImageRole.
  w.detach(2u, NV_TABLE_INTERACTION_DESC);
  CHECK(submit(pv, w, frame));
  CHECK(!nv::apple::takes_node_presses(imgView));
  CHECK(imgView.accessibilityElement);
  CHECK([imgView.accessibilityRole isEqualToString:NSAccessibilityImageRole]);
  CHECK([imgView.accessibilityLabel isEqualToString:@"Hero Banner"]);

  // Delta frame 3: clear alt -> label clears to nil (no stale "Hero Banner").
  CHECK(w.set_str(2u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_ALT, ""));
  CHECK(submit(pv, w, frame));
  CHECK(imgView.accessibilityLabel == nil);

  // Delta frame 4: aria-hidden=true must NOT be overridden to accessibilityElement = YES.
  CHECK(w.set_str(2u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_ALT, "Hidden Alt"));
  CHECK(w.set_bool(2u, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_HIDDEN, true));
  CHECK(submit(pv, w, frame));
  CHECK(!imgView.accessibilityElement);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_fit_modes_and_rounded_clip();
    test_tint_shared_cache_and_sampling();
    test_async_no_waiter_storm_resize_and_cancel();
    test_memory_pressure_press_and_a11y();
  }
  if (g_failures > 0) {
    std::fprintf(stderr, "apple_image_plugin_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("apple_image_plugin_test: OK\n");
  return 0;
}
