// Live macOS pixel, aspect-fit, root-hierarchy orientation, child-subview non-inversion,
// IOSurface retain/use-count, and dlclose-safety test suite for `NvAppleGpuSurfaceView`.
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

constexpr uint32_t kPixelFormat32Bgra = 0x42475241u;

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
  view.wantsLayer = YES;
  [view registerTablePlugin:nv::gpu_canvas::apple::make_gpu_surface_plugin(store)];
  [view.nvHost updateSurfaceWidth:static_cast<float>(w) height:static_cast<float>(h) scaleFactor:1.0f];
  return view;
}

BOOL submit(RCTNvMacComponentView *view, Nv02Writer &w, uint64_t &frame) {
  const std::span<const uint8_t> bytes = w.finish(++frame);
  return [view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]];
}

// Renders `rootView`'s full AppKit view/layer hierarchy into an sRGB RGBA8 top-down buffer via
// `cacheDisplayInRect:toBitmapImageRep:` (exercising real AppKit flipped coordinate composition).
std::vector<uint8_t> render_root_rgba(NSView *rootView, int w, int h) {
  rootView.wantsLayer = YES;
  if (rootView.layer != nil) {
    CGColorRef bg = CGColorCreateSRGB(0.08, 0.16, 0.85, 1.0);
    rootView.layer.backgroundColor = bg;
    CGColorRelease(bg);
  }
  [rootView layoutSubtreeIfNeeded];
  NSBitmapImageRep *rep =
      [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                              pixelsWide:w
                                              pixelsHigh:h
                                           bitsPerSample:8
                                         samplesPerPixel:4
                                                hasAlpha:YES
                                                isPlanar:NO
                                          colorSpaceName:NSDeviceRGBColorSpace
                                             bytesPerRow:0
                                            bitsPerPixel:0];
  rep.size = NSMakeSize(w, h);
  [rootView cacheDisplayInRect:NSMakeRect(0, 0, w, h) toBitmapImageRep:rep];

  std::vector<uint8_t> out(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u, 0u);
  for (int y = 0; y < h; ++y) {
    for (int x = 0; x < w; ++x) {
      NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      const size_t i = (static_cast<size_t>(y) * static_cast<size_t>(w) + static_cast<size_t>(x)) * 4u;
      if (c != nil) {
        out[i + 0u] = static_cast<uint8_t>(std::lround(std::clamp(c.redComponent, 0.0, 1.0) * 255.0));
        out[i + 1u] = static_cast<uint8_t>(std::lround(std::clamp(c.greenComponent, 0.0, 1.0) * 255.0));
        out[i + 2u] = static_cast<uint8_t>(std::lround(std::clamp(c.blueComponent, 0.0, 1.0) * 255.0));
        out[i + 3u] = static_cast<uint8_t>(std::lround(std::clamp(c.alphaComponent, 0.0, 1.0) * 255.0));
      }
    }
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
  const uint32_t fmt = kPixelFormat32Bgra;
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

void test_cpu_rgba_root_hierarchy_and_child_subview_not_inverted() {
  GpuSurfaceDirectHost host;
  FrameStore *store = host.frame_store();
  RCTNvMacComponentView *root = make_host_view(40, 40, store);
  const auto caps = store->capabilities();
  CHECK(caps.supportsIosurface && caps.supportsCpuFallback);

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
  CHECK(gv.layer.contents != nil);

  // Attach a child subview at y = [0..10] (top strip) with bright orange background to prove
  // `NvAppleGpuSurfaceView` does NOT double-flip child subviews inside AppKit's flipped root!
  NSView *topStrip = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 40, 10)];
  topStrip.wantsLayer = YES;
  CGColorRef orange = CGColorCreateSRGB(1.0, 0.5, 0.0, 1.0);
  topStrip.layer.backgroundColor = orange;
  CGColorRelease(orange);
  [gv addSubview:topStrip];

  // Render through the full root view hierarchy (`root.layer`).
  const auto pixels = render_root_rgba(root, 40, 40);

  // Top strip (y=4) must be orange (child subview at y=0..10 NOT inverted to bottom!).
  const Rgba8 topChild = sample_rgba(pixels, 40, 20, 4);
  CHECK(topChild.r > 220u && topChild.g > 100u && topChild.g < 170u && topChild.b < 40u);
  // Bottom letterbox bar (y=36) must stay backdrop blue (NOT overwritten by an inverted top strip!).
  const Rgba8 botBar = sample_rgba(pixels, 40, 20, 36);
  CHECK(botBar.b > 190u && botBar.r < 40u);

  // Exact upright quadrant corners & center inside y=[10..30].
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

void test_iosurface_retain_use_count_upright_dlclose_and_teardown() {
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
  CHECK(!IOSurfaceIsInUse(surf));

  // Publish via raw_handle + aux_handle so we verify retain count & IOSurfaceIsInUse!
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

  // Store now holds +1 retain AND IOSurfaceIsInUse(surf) == true!
  CHECK(CFGetRetainCount(surf) == rc_initial + 1);
  CHECK(IOSurfaceIsInUse(surf));

  // Pump main queue so observer updates `gv.layer.contents` to the IOSurface.
  pump_main();
  CHECK(gv.nvPresentedFrameSeq == 77u);
  CHECK(gv.layer.contents != nil);
  CHECK((__bridge IOSurfaceRef)gv.layer.contents == surf);
  CHECK(IOSurfaceIsInUse(surf));

  // Keep a test-only reference so we can assert IOSurfaceIsInUse drops back to false on teardown,
  // while still simulating producer drop via balanced CFRelease below.
  CFRetain(surf);
  // Simulate producer drop (`dlclose`):
  CFRelease(surf);

  const auto retained = store->latest(22u);
  CHECK(retained != nullptr && retained->iosurface_handle() != nullptr);
  {
    const auto view = retained->map_cpu_readonly();
    CHECK(view.valid());
    const size_t tl_off = 2u * view.stride_bytes() + 2u * 4u;
    CHECK(view.data()[tl_off + 0u] == 20u && view.data()[tl_off + 1u] == 20u &&
          view.data()[tl_off + 2u] == 240u && view.data()[tl_off + 3u] == 255u);
    const size_t tr_off = 2u * view.stride_bytes() + 38u * 4u;
    CHECK(view.data()[tr_off + 0u] == 20u && view.data()[tr_off + 1u] == 230u &&
          view.data()[tr_off + 2u] == 20u && view.data()[tr_off + 3u] == 255u);
    const size_t c_off = 10u * view.stride_bytes() + 20u * 4u;
    CHECK(view.data()[c_off + 0u] == 240u && view.data()[c_off + 1u] == 220u &&
          view.data()[c_off + 2u] == 20u && view.data()[c_off + 3u] == 255u);
  }

  // Render through `root.layer` and verify IOSurface renders upright + child subview not inverted.
  NSView *topStrip = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 40, 10)];
  topStrip.wantsLayer = YES;
  CGColorRef orange = CGColorCreateSRGB(1.0, 0.5, 0.0, 1.0);
  topStrip.layer.backgroundColor = orange;
  CGColorRelease(orange);
  [gv addSubview:topStrip];

  const auto rendered = render_root_rgba(root, 40, 40);
  const Rgba8 topChild = sample_rgba(rendered, 40, 20, 4);
  const Rgba8 botBar = sample_rgba(rendered, 40, 20, 36);
  const Rgba8 tl = sample_rgba(rendered, 40, 4, 13);
  const Rgba8 tr = sample_rgba(rendered, 40, 35, 13);
  const Rgba8 bl = sample_rgba(rendered, 40, 4, 26);
  const Rgba8 br = sample_rgba(rendered, 40, 35, 26);
  const Rgba8 ctr = sample_rgba(rendered, 40, 20, 20);
  CHECK(topChild.r > 220u && topChild.g > 100u && topChild.g < 170u && topChild.b < 40u);
  CHECK(botBar.b > 190u && botBar.r < 40u);
  CHECK(tl.r > 210u && tl.g < 45u && tl.b < 45u);
  CHECK(tr.g > 200u && tr.r < 45u && tr.b < 45u);
  CHECK(bl.r > 210u && bl.g > 190u && bl.b < 45u);
  CHECK(br.r > 190u && br.g < 45u && br.b > 200u);
  CHECK(ctr.r < 45u && ctr.g > 190u && ctr.b > 210u);

  // Surface teardown drops store frames and clears the mounted layer cleanly.
  host.onSurfaceTeardown(NvSurfaceToken{4u, 1u});
  pump_main();
  CHECK(store->latest(22u) == nullptr);
  CHECK(gv.layer.contents == nil);
  CHECK(gv.nvPresentedFrameSeq == 0u);
  // Release local `retained` shared_ptr so OwnedFrame destructs and decrements use count!
  const_cast<std::shared_ptr<const nv::gpu_canvas::OwnedFrame> &>(retained).reset();
  CHECK(!IOSurfaceIsInUse(surf));
  CFRelease(surf);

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
    test_cpu_rgba_root_hierarchy_and_child_subview_not_inverted();
    test_iosurface_retain_use_count_upright_dlclose_and_teardown();
  }
  if (g_failures > 0) {
    std::fprintf(stderr, "apple_gpu_canvas_plugin_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("apple_gpu_canvas_plugin_test: OK\n");
  return 0;
}
