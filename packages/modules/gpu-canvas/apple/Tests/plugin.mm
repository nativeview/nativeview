// Live macOS pixel, aspect-fit, IOSurface retain/release, and dlclose-safety test suite for
// `NvAppleGpuSurfaceView` + `make_gpu_surface_plugin` (`nv_apple_gpu_canvas_plugin_test`).
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <IOSurface/IOSurfaceRef.h>
#import <QuartzCore/QuartzCore.h>

#import <nv/apple/component_host.h>
#import <nv/gpu_canvas/apple/plugin.h>
#import <nv/macos_shell/component_view.h>

#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/host.hpp>
#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>
#include <nv/host/nv02_writer.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <vector>

namespace {

int g_failures = 0;

#define CHECK(cond)                                                                        \
  do {                                                                                     \
    if (!(cond)) {                                                                         \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);                 \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (false)

using nv::gpu_canvas::FrameStore;
using nv::gpu_canvas::GpuSurfaceDirectHost;
using nv::host::length_points;
using nv::host::Nv02Writer;
using nv::hybrid::CpuFrameDescriptor;
using nv::hybrid::GpuFrameDescriptor;
using nv::hybrid::GpuSurfaceBackingKind;
using nv::hybrid::GpuSurfacePixelFormat;

struct Rgba8 {
  uint8_t r, g, b, a;
};

void pump_main(int rounds = 10) {
  for (int i = 0; i < rounds; ++i) {
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
  }
}

void set_box(Nv02Writer &w, uint32_t nid, float width, float height) {
  CHECK(w.set(nid, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(width)));
  CHECK(w.set(nid, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(height)));
  CHECK(w.set(nid, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX));
}

void set_gpu_surface(Nv02Writer &w, uint32_t nid, uint32_t surface_id, uint32_t frame_rev) {
  CHECK(w.set(nid, NV_TABLE_GPU_SURFACE_DESC, NV_TABLE_GPU_SURFACE_SURFACE_ID, surface_id));
  CHECK(w.set(nid, NV_TABLE_GPU_SURFACE_DESC, NV_TABLE_GPU_SURFACE_FRAME_REV, frame_rev));
}

RCTNvMacComponentView *make_host_view(CGFloat w, CGFloat h, FrameStore *store) {
  RCTNvMacComponentView *view =
      [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
  [view registerTablePlugin:nv::gpu_canvas::apple::make_gpu_surface_plugin(store)];
  [view.nvHost updateSurfaceWidth:static_cast<float>(w) height:static_cast<float>(h) scaleFactor:1.0f];
  return view;
}

BOOL submit(RCTNvMacComponentView *view, Nv02Writer &w, uint64_t &frame) {
  const std::span<const uint8_t> bytes = w.finish(++frame);
  return [view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]];
}

// Renders `layer` into an sRGB RGBA8 top-down bitmap context.
std::vector<uint8_t> render_layer_rgba(CALayer *layer, int w, int h) {
  std::vector<uint8_t> out(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u, 0u);
  CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  CGContextRef ctx = CGBitmapContextCreate(
      out.data(), static_cast<size_t>(w), static_cast<size_t>(h), 8u, static_cast<size_t>(w) * 4u,
      cs,
      static_cast<CGBitmapInfo>(static_cast<uint32_t>(kCGBitmapByteOrder32Big) |
                                static_cast<uint32_t>(kCGImageAlphaPremultipliedLast)));
  CGColorSpaceRelease(cs);
  if (ctx != nullptr) {
    // Fill distinctive dark-blue backdrop so letterbox bars are distinguishable from black.
    CGContextSetRGBFillColor(ctx, 0.08, 0.16, 0.85, 1.0);
    CGContextFillRect(ctx, CGRectMake(0, 0, w, h));
    // Flip CGContext so y=0 is top-left matching `geometryFlipped = YES`.
    CGContextTranslateCTM(ctx, 0.0, static_cast<CGFloat>(h));
    CGContextScaleCTM(ctx, 1.0, -1.0);
    [layer renderInContext:ctx];
    CGContextRelease(ctx);
  }
  return out;
}

Rgba8 sample_rgba(const std::vector<uint8_t> &buf, int w, int x, int y) {
  const size_t i = (static_cast<size_t>(y) * static_cast<size_t>(w) + static_cast<size_t>(x)) * 4u;
  return {buf[i + 0u], buf[i + 1u], buf[i + 2u], buf[i + 3u]};
}

// 40x20 4-quadrant + center pattern in RGBA8:
//   TL=red(240,20,20), TR=green(20,230,20), BL=yellow(240,220,20), BR=magenta(220,20,230),
//   center 8x6 box=cyan(20,220,240).
std::vector<uint8_t> make_quadrant_rgba(uint32_t w, uint32_t h) {
  std::vector<uint8_t> px(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  for (uint32_t y = 0u; y < h; ++y) {
    for (uint32_t x = 0u; x < w; ++x) {
      uint8_t r = 0u, g = 0u, b = 0u;
      const bool in_cx = (x >= w / 2u - 4u && x < w / 2u + 4u);
      const bool in_cy = (y >= h / 2u - 3u && y < h / 2u + 3u);
      if (in_cx && in_cy) {
        r = 20u; g = 220u; b = 240u;
      } else if (y < h / 2u && x < w / 2u) {
        r = 240u; g = 20u; b = 20u;
      } else if (y < h / 2u && x >= w / 2u) {
        r = 20u; g = 230u; b = 20u;
      } else if (y >= h / 2u && x < w / 2u) {
        r = 240u; g = 220u; b = 20u;
      } else {
        r = 220u; g = 20u; b = 230u;
      }
      const size_t i = (static_cast<size_t>(y) * w + x) * 4u;
      px[i + 0u] = r; px[i + 1u] = g; px[i + 2u] = b; px[i + 3u] = 255u;
    }
  }
  return px;
}

IOSurfaceRef create_bgra_iosurface(uint32_t w, uint32_t h, const std::vector<uint8_t> &rgba_px) {
  const int32_t iw = static_cast<int32_t>(w);
  const int32_t ih = static_cast<int32_t>(h);
  const int32_t bpe = 4;
  const int32_t bpr = iw * 4;
  const uint32_t fmt = 'BGRA';
  CFNumberRef cf_w = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &iw);
  CFNumberRef cf_h = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &ih);
  CFNumberRef cf_bpe = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bpe);
  CFNumberRef cf_bpr = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bpr);
  CFNumberRef cf_fmt = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &fmt);
  const void *keys[] = {kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement,
                        kIOSurfaceBytesPerRow, kIOSurfacePixelFormat};
  const void *vals[] = {cf_w, cf_h, cf_bpe, cf_bpr, cf_fmt};
  CFDictionaryRef dict = CFDictionaryCreate(kCFAllocatorDefault, keys, vals, 5,
                                            &kCFTypeDictionaryKeyCallBacks,
                                            &kCFTypeDictionaryValueCallBacks);
  CFRelease(cf_w); CFRelease(cf_h); CFRelease(cf_bpe); CFRelease(cf_bpr); CFRelease(cf_fmt);
  IOSurfaceRef surf = IOSurfaceCreate(dict);
  CFRelease(dict);
  if (surf == nullptr) return nullptr;

  if (IOSurfaceLock(surf, 0, nullptr) != KERN_SUCCESS) {
    CFRelease(surf);
    return nullptr;
  }
  auto *dst = static_cast<uint8_t *>(IOSurfaceGetBaseAddress(surf));
  const size_t stride = IOSurfaceGetBytesPerRow(surf);
  for (uint32_t y = 0u; y < h; ++y) {
    for (uint32_t x = 0u; x < w; ++x) {
      const size_t si = (static_cast<size_t>(y) * w + x) * 4u;
      const size_t di = static_cast<size_t>(y) * stride + static_cast<size_t>(x) * 4u;
      dst[di + 0u] = rgba_px[si + 2u];  // B
      dst[di + 1u] = rgba_px[si + 1u];  // G
      dst[di + 2u] = rgba_px[si + 0u];  // R
      dst[di + 3u] = rgba_px[si + 3u];  // A
    }
  }
  (void)IOSurfaceUnlock(surf, 0, nullptr);
  return surf;
}

void test_cpu_rgba_pixels_and_aspect_fit() {
  GpuSurfaceDirectHost host;
  FrameStore *store = host.frame_store();
  RCTNvMacComponentView *root = make_host_view(40, 40, store);

  // Publish 40x20 CpuRgba frame for surface 10 -> aspect-fit inside 40x40 occupies y=[10..30].
  const auto quad = make_quadrant_rgba(40u, 20u);
  CpuFrameDescriptor desc{};
  desc.surfaceId = 10u;
  desc.width = 40u;
  desc.height = 20u;
  desc.strideBytes = 40u * 4u;
  desc.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  desc.frameSeq = 1u;
  host.publishCpuFrame(NvSurfaceToken{1u, 1u}, desc, quad);

  Nv02Writer w;
  uint64_t frame = 0u;
  w.create(1u);
  set_box(w, 1u, 40.0f, 40.0f);
  w.create(2u);
  set_box(w, 2u, 40.0f, 40.0f);
  set_gpu_surface(w, 2u, 10u, 1u);
  const std::array<uint32_t, 1> kids = {2u};
  w.set_children(1u, kids);
  CHECK(submit(root, w, frame));

  NvAppleGpuSurfaceView *gv = (NvAppleGpuSurfaceView *)[root nativeViewForNodeId:2u];
  CHECK([gv isKindOfClass:[NvAppleGpuSurfaceView class]]);
  CHECK(gv.nvSurfaceId == 10u);
  CHECK(gv.nvPresentedFrameSeq == 1u);
  CHECK(gv.layer != nil);
  CHECK([gv.layer.contentsGravity isEqualToString:kCAGravityResizeAspect]);
  CHECK(gv.layer.geometryFlipped);
  CHECK(gv.layer.contents != nil);

  const auto pixels = render_layer_rgba(gv.layer, 40, 40);
  // Top & bottom letterbox bars (y=3, y=36) remain backdrop blue.
  const Rgba8 topBar = sample_rgba(pixels, 40, 20, 3);
  const Rgba8 botBar = sample_rgba(pixels, 40, 20, 36);
  CHECK(topBar.b > 190u && topBar.r < 40u);
  CHECK(botBar.b > 190u && botBar.r < 40u);

  // Exact quadrant corners & center inside y=[10..30].
  const Rgba8 tl = sample_rgba(pixels, 40, 4, 13);   // red
  const Rgba8 tr = sample_rgba(pixels, 40, 35, 13);  // green
  const Rgba8 bl = sample_rgba(pixels, 40, 4, 26);   // yellow
  const Rgba8 br = sample_rgba(pixels, 40, 35, 26);  // magenta
  const Rgba8 ctr = sample_rgba(pixels, 40, 20, 20); // cyan
  CHECK(tl.r > 210u && tl.g < 45u && tl.b < 45u);
  CHECK(tr.g > 200u && tr.r < 45u && tr.b < 45u);
  CHECK(bl.r > 210u && bl.g > 190u && bl.b < 45u);
  CHECK(br.r > 190u && br.g < 45u && br.b > 200u);
  CHECK(ctr.r < 45u && ctr.g > 190u && ctr.b > 210u);
}

void test_iosurface_retain_count_dlclose_and_teardown() {
  GpuSurfaceDirectHost host;
  FrameStore *store = host.frame_store();
  RCTNvMacComponentView *root = make_host_view(40, 40, store);

  Nv02Writer w;
  uint64_t frame = 0u;
  w.create(1u);
  set_box(w, 1u, 40.0f, 40.0f);
  w.create(2u);
  set_box(w, 2u, 40.0f, 40.0f);
  set_gpu_surface(w, 2u, 22u, 1u);
  const std::array<uint32_t, 1> kids = {2u};
  w.set_children(1u, kids);
  CHECK(submit(root, w, frame));

  NvAppleGpuSurfaceView *gv = (NvAppleGpuSurfaceView *)[root nativeViewForNodeId:2u];
  CHECK([gv isKindOfClass:[NvAppleGpuSurfaceView class]]);
  CHECK(gv.layer.contents == nil);

  const auto quad = make_quadrant_rgba(40u, 20u);
  IOSurfaceRef surf = create_bgra_iosurface(40u, 20u, quad);
  CHECK(surf != nullptr);
  const CFIndex rc_initial = CFGetRetainCount(surf);

  // Publish via raw_handle (aux_handle = 0) so we can assert exact CFGetRetainCount increment.
  GpuFrameDescriptor gdesc{};
  gdesc.surfaceId = 22u;
  gdesc.width = 40u;
  gdesc.height = 20u;
  gdesc.strideBytes = static_cast<uint32_t>(IOSurfaceGetBytesPerRow(surf));
  gdesc.backingKind = GpuSurfaceBackingKind::Iosurface;
  gdesc.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  gdesc.frameSeq = 77u;
  gdesc.rawHandle = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(surf));
  gdesc.auxHandle = 0u;
  host.publishGpuFrame(NvSurfaceToken{4u, 1u}, gdesc);

  // Store now holds +1 retain on `surf`.
  CHECK(CFGetRetainCount(surf) == rc_initial + 1);

  // Pump main queue so observer updates `gv.layer.contents` to the IOSurface.
  pump_main();
  CHECK(gv.nvPresentedFrameSeq == 77u);
  CHECK(gv.layer.contents != nil);
  CHECK((__bridge IOSurfaceRef)gv.layer.contents == surf);

  // Simulate Tier-2 `dlclose`: producer immediately drops its own IOSurfaceRef!
  CFRelease(surf);

  // The view and FrameStore still hold kernel-owned retains: lock & verify exact pixels AND
  // verify CALayer renders without UAF.
  const auto retained = store->latest(22u);
  CHECK(retained != nullptr && retained->iosurface_handle() != nullptr);
  {
    const auto view = retained->map_cpu_readonly();
    CHECK(view.valid());
    // BGRA at (2,2) -> TL red (B=20, G=20, R=240, A=255)
    const size_t tl_off = 2u * view.stride_bytes() + 2u * 4u;
    CHECK(view.data()[tl_off + 0u] == 20u && view.data()[tl_off + 1u] == 20u &&
          view.data()[tl_off + 2u] == 240u && view.data()[tl_off + 3u] == 255u);
    // BGRA at (38,2) -> TR green (B=20, G=230, R=20, A=255)
    const size_t tr_off = 2u * view.stride_bytes() + 38u * 4u;
    CHECK(view.data()[tr_off + 0u] == 20u && view.data()[tr_off + 1u] == 230u &&
          view.data()[tr_off + 2u] == 20u && view.data()[tr_off + 3u] == 255u);
    // BGRA at (20,10) -> center cyan (B=240, G=220, R=20, A=255)
    const size_t c_off = 10u * view.stride_bytes() + 20u * 4u;
    CHECK(view.data()[c_off + 0u] == 240u && view.data()[c_off + 1u] == 220u &&
          view.data()[c_off + 2u] == 20u && view.data()[c_off + 3u] == 255u);
  }

  // Render the live CALayer backed by the IOSurface and verify corner/center pixels + letterbox.
  const auto rendered = render_layer_rgba(gv.layer, 40, 40);
  const Rgba8 topBar = sample_rgba(rendered, 40, 20, 3);
  const Rgba8 tl = sample_rgba(rendered, 40, 4, 13);
  const Rgba8 tr = sample_rgba(rendered, 40, 35, 13);
  const Rgba8 ctr = sample_rgba(rendered, 40, 20, 20);
  CHECK(topBar.b > 190u && topBar.r < 40u);
  CHECK(tl.r > 210u && tl.g < 45u && tl.b < 45u);
  CHECK(tr.g > 200u && tr.r < 45u && tr.b < 45u);
  CHECK(ctr.r < 45u && ctr.g > 190u && ctr.b > 210u);

  // Surface teardown drops store frames and clears the mounted layer cleanly.
  host.onSurfaceTeardown(NvSurfaceToken{4u, 1u});
  pump_main();
  CHECK(store->latest(22u) == nullptr);
  CHECK(gv.layer.contents == nil);
  CHECK(gv.nvPresentedFrameSeq == 0u);

  // Remove node from tree -> destroy_view runs cleanly without UAF.
  w.set_children(1u, {});
  w.remove(2u);
  CHECK(submit(root, w, frame));
  CHECK(gv.nvSurfaceId == 0u);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_cpu_rgba_pixels_and_aspect_fit();
    test_iosurface_retain_count_dlclose_and_teardown();
  }
  if (g_failures > 0) {
    std::fprintf(stderr, "apple_gpu_canvas_plugin_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("apple_gpu_canvas_plugin_test: OK\n");
  return 0;
}
