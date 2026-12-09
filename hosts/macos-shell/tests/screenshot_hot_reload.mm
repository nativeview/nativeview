// macOS headless `--screenshot` PNG capture + loopback `--ws` 2-tier hot-reload tests:
// (a) Offscreen capture at scale 2.0 verifying PNG signature, exact 2x IHDR dimensions,
//     AppKit control + `NvApplePaintHostView` + upright `IOSurfaceRef`-backed `CALayer`
//     sentinel pixels, and zero visible windows.
// (b) Loopback RFC-6455 WS server testing `ClientHello`, Tier-1 `TemplatePatch`,
//     Tier-2 state-preserving `DylibReload`, bad-dylib recovery, and `ReloadAck`.
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <IOSurface/IOSurfaceRef.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>

#import <nv/apple/offscreen_capture.h>
#import <nv/apple/paint_host_view.h>
#import <nv/macos_shell/testing/harness.hpp>
#import "../Screenshot.h"

#include <nv/host/testing/loopback_ws_server.hpp>
#include <nv/host/testing/scratch_dir.hpp>

#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstring>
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
  RCTNvMacComponentView *secondaryView =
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

}  // namespace

int main() {
  @autoreleasepool {
    NSApplication *app = [NSApplication sharedApplication];
    [app setActivationPolicy:NSApplicationActivationPolicyProhibited];
    test_offscreen_capture_hybrid_2x();
    test_loopback_ws_hot_reload_and_recovery();
  }
  std::printf("nv_macos_screenshot_hot_reload_test: ok\n");
  return 0;
}
