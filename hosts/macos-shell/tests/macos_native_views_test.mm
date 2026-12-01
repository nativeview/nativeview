#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

#import "NveAppleBlurSurfaceView.h"
#import "NveAppleCamera.h"
#import "NveAppleComponentHost.h"
#import "NveAppleVideoPlayerView.h"
#import "NveAppleWebView.h"
#import "RCTNveMacComponentView.h"

#include <nve/blur/nve_blur_tables.generated.h>
#include <nve/camera/nve_camera_tables.generated.h>
#include <nve/host/bound_table.hpp>
#include <nve/host/nve2_writer.hpp>
#include <nve/video/nve_video_tables.generated.h>
#include <nve/webview/nve_webview_tables.generated.h>

#include <array>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <span>
#include <string_view>
#include <vector>

#define CHECK(expr)                                                                  \
  do {                                                                               \
    if (!(expr)) {                                                                   \
      std::fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr); \
      std::abort();                                                                  \
    }                                                                                \
  } while (false)

@interface TestVisionCameraBridge : NSObject <NveVisionCameraAppleBridge>
@property (nonatomic) NSUInteger createCount;
@property (nonatomic) NSUInteger updateCount;
@property (nonatomic) NSUInteger commandCount;
@property (nonatomic) NSUInteger unmountCount;
@property (nonatomic) nve::apple::CameraPreviewFacing lastFacing;
@property (nonatomic) nve::apple::TorchMode lastTorch;
@property (nonatomic) float lastZoom;
@property (nonatomic) uint16_t lastFps;
@property (nonatomic) uint32_t lastEventMask;
@property (nonatomic, copy, nullable) NSString *lastDeviceId;
@property (nonatomic, copy, nullable) NSString *lastRecordingPath;
@end

@implementation TestVisionCameraBridge
- (NvePlatformView *)createVisionCameraViewForNodeId:(uint32_t)nodeId frame:(CGRect)frame {
  (void)nodeId;
  ++self.createCount;
  return [[NSView alloc] initWithFrame:frame];
}
- (void)updateVisionCameraView:(NvePlatformView *)view props:(const nve::apple::CameraPreviewProps &)props {
  (void)view;
  ++self.updateCount;
  self.lastFacing = props.facing;
  self.lastTorch = props.torch;
  self.lastZoom = props.zoom;
  self.lastFps = props.fps;
  self.lastEventMask = props.event_mask;
  self.lastDeviceId = props.device_id ? nve::apple::nsstring_from_utf8_or_empty(*props.device_id) : nil;
}
- (BOOL)dispatchVisionCameraCommand:(NvePlatformView *)view command:(const nve::apple::CameraPreviewCommand &)cmd {
  (void)view;
  ++self.commandCount;
  if (cmd.kind == nve::apple::CameraPreviewCommandKind::SwitchFacing) {
    self.lastFacing = cmd.facing;
  } else if (cmd.kind == nve::apple::CameraPreviewCommandKind::StartRecording) {
    self.lastRecordingPath = nve::apple::nsstring_from_utf8_or_empty(cmd.output_path);
  }
  return YES;
}
- (void)unmountVisionCameraView:(NvePlatformView *)view {
  (void)view;
  ++self.unmountCount;
}
@end

namespace {

NSData *data_from_span(std::span<const uint8_t> s) {
  return [NSData dataWithBytes:s.data() length:s.size()];
}

std::vector<uint8_t> le_u64(uint64_t v) {
  std::vector<uint8_t> out(sizeof(v));
  std::memcpy(out.data(), &v, sizeof(v));
  return out;
}

std::vector<uint8_t> le_f32(float v) {
  std::vector<uint8_t> out(sizeof(v));
  std::memcpy(out.data(), &v, sizeof(v));
  return out;
}

std::vector<uint8_t> le_f32_pair(float a, float b) {
  std::vector<uint8_t> out(2u * sizeof(float));
  std::memcpy(out.data(), &a, sizeof(a));
  std::memcpy(out.data() + sizeof(float), &b, sizeof(b));
  return out;
}

std::span<const uint8_t> sv_bytes(std::string_view sv) {
  return std::span<const uint8_t>(reinterpret_cast<const uint8_t *>(sv.data()), sv.size());
}

void set_box_size(nve::host::Nve2Writer &w, uint32_t node, float width, float height) {
  CHECK(w.set(node, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_WIDTH, nve::host::length_points(width)));
  CHECK(w.set(node, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_HEIGHT, nve::host::length_points(height)));
}

void test_end_to_end_plugins_and_commands() {
  constexpr uint32_t kRoot = 1u;
  constexpr uint32_t kBlur = 2u;
  constexpr uint32_t kBlurChild = 3u;
  constexpr uint32_t kVideo = 4u;
  constexpr uint32_t kWeb = 5u;
  constexpr uint32_t kCam = 6u;

  __weak NveAppleBlurSurfaceView *weakBlur = nil;
  __weak NveAppleVideoPlayerView *weakVideo = nil;
  __weak NveAppleWebView *weakWeb = nil;
  TestVisionCameraBridge *bridge = [[TestVisionCameraBridge alloc] init];

  @autoreleasepool {
    nve::apple::set_vision_camera_apple_bridge(nil);

    RCTNveMacComponentView *rootView = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 800, 600)];
    NveAppleComponentHost *host = rootView.nveHost;
    CHECK(host != nil);
    [host updateSurfaceWidth:800.0f height:600.0f scaleFactor:2.0f];

    // Frame 1: mount all 4 module tables BEFORE registering any TablePlugin -> plain NSViews.
    nve::host::Nve2Writer w;
    w.create(kRoot);
    w.create(kBlur);
    w.create(kBlurChild);
    w.create(kVideo);
    w.create(kWeb);
    w.create(kCam);
    const std::array<uint32_t, 4> rootKids{kBlur, kVideo, kWeb, kCam};
    const std::array<uint32_t, 1> blurKids{kBlurChild};
    w.set_children(kRoot, rootKids);
    w.set_children(kBlur, blurKids);
    set_box_size(w, kRoot, 800.0f, 600.0f);
    set_box_size(w, kBlur, 200.0f, 100.0f);
    set_box_size(w, kBlurChild, 50.0f, 20.0f);
    set_box_size(w, kVideo, 320.0f, 180.0f);
    set_box_size(w, kWeb, 400.0f, 300.0f);
    set_box_size(w, kCam, 240.0f, 180.0f);

    // Visual opacity=0.8 on blur to verify composition with intensity=0.5 -> alpha=0.4.
    CHECK(w.set_f32(kBlur, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OPACITY, 0.8f));

    // BlurSurface: UltraThin, intensity=0.5, LE Rgba(r=0x10, g=0x20, b=0x30, a=0x80) = 0x80302010.
    CHECK(w.set(kBlur, NVE_TABLE_BLUR_SURFACE_DESC, NVE_TABLE_BLUR_SURFACE_MATERIAL, NVE_BLUR_MATERIAL_ULTRA_THIN));
    CHECK(w.set_f32(kBlur, NVE_TABLE_BLUR_SURFACE_DESC, NVE_TABLE_BLUR_SURFACE_INTENSITY, 0.5f));
    CHECK(w.set(kBlur, NVE_TABLE_BLUR_SURFACE_DESC, NVE_TABLE_BLUR_SURFACE_TINT, 0x80302010u));

    // VideoPlayer: safe URL, muted, looping, controls=false, no Progress listener initially.
    CHECK(w.set_str(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_SOURCE_URI,
                    "https://example.com/demo.mp4"));
    CHECK(w.set_bool(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_AUTOPLAY, false));
    CHECK(w.set_bool(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_MUTED, true));
    CHECK(w.set_bool(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_LOOPING, true));
    CHECK(w.set_bool(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_CONTROLS, false));

    // WebView: safe URL + LoadEnd & Message event mask.
    CHECK(w.set_events(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_EVENTS_WORD,
                       NVE_WEB_VIEW_EVENT_SET_LOAD_END | NVE_WEB_VIEW_EVENT_SET_MESSAGE));
    CHECK(w.set_str(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_URL, "https://example.com/start"));
    CHECK(w.set_bool(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_ALLOWS_BACK_FORWARD, true));

    // CameraPreviewTable: Front, Torch On, zoom 1.75, 60 fps, Ready + Frame event mask.
    CHECK(w.set_events(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_EVENTS_WORD,
                       NVE_CAMERA_PREVIEW_EVENT_SET_READY | NVE_CAMERA_PREVIEW_EVENT_SET_FRAME));
    CHECK(w.set_str(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_DEVICE_ID, "mac-cam-0"));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_FACING, NVE_CAMERA_FACING_FRONT));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_TORCH, NVE_CAMERA_TORCH_ON));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_STABILIZATION,
                NVE_CAMERA_STABILIZATION_STANDARD));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_FPS, 60u));
    CHECK(w.set_f32(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_ZOOM, 1.75f));
    CHECK(w.set_bool(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_AUDIO, true));
    CHECK(w.set_bool(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_ACTIVE, true));

    CHECK([host submitNve2Frame:data_from_span(w.finish(1u))]);
    CHECK(![[host nativeViewForNodeId:kBlur] isKindOfClass:[NveAppleBlurSurfaceView class]]);
    CHECK(![[host nativeViewForNodeId:kVideo] isKindOfClass:[NveAppleVideoPlayerView class]]);
    CHECK(![[host nativeViewForNodeId:kWeb] isKindOfClass:[NveAppleWebView class]]);

    // Register all 4 opt-in plugins -> automatic resync recreates module views cleanly.
    [rootView registerTablePlugin:nve::blur::apple::make_blur_table_plugin()];
    [rootView registerTablePlugin:nve::video::apple::make_video_table_plugin()];
    [rootView registerTablePlugin:nve::webview::apple::make_webview_table_plugin()];
    [rootView registerTablePlugin:nve::apple::make_camera_table_plugin()];

    // Verify BlurSurface view, LE RGBA tint, opacity composition, click-through overlay, and child.
    NSView *blurRaw = [host nativeViewForNodeId:kBlur];
    CHECK([blurRaw isKindOfClass:[NveAppleBlurSurfaceView class]]);
    NveAppleBlurSurfaceView *blurView = (NveAppleBlurSurfaceView *)blurRaw;
    weakBlur = blurView;
    CHECK(blurView.nveBlurMaterial == nve::blur::apple::BlurMaterial::UltraThin);
    CHECK(std::fabs(blurView.nveBlurIntensity - 0.5f) < 1e-4f);
    CHECK(std::fabs(blurView.nveEffectiveAlpha - 0.4f) < 1e-4f);
    CHECK(std::fabs(static_cast<float>(blurView.alphaValue) - 0.4f) < 1e-4f);
    CHECK(blurView.nveHasTint && blurView.nveTintRgba == 0x80302010u);
    CHECK(blurView.nveTintOverlayView != nil);
    CHECK([blurView.nveTintOverlayView hitTest:NSMakePoint(10.0, 10.0)] == nil);
    // Verify LE Rgba(0x10, 0x20, 0x30, 0x80) decoded into CGColor without RRGGBBAA byte-swap.
    CGColorRef tintCg = blurView.nveTintOverlayView.layer.backgroundColor;
    CHECK(tintCg != nullptr);
    NSColor *tintColor = [[NSColor colorWithCGColor:tintCg] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    CHECK(tintColor != nil);
    CHECK(std::fabs(tintColor.redComponent - (0x10 / 255.0)) < 0.01);
    CHECK(std::fabs(tintColor.greenComponent - (0x20 / 255.0)) < 0.01);
    CHECK(std::fabs(tintColor.blueComponent - (0x30 / 255.0)) < 0.01);
    CHECK(std::fabs(tintColor.alphaComponent - (0x80 / 255.0)) < 0.01);
    NSView *blurChildView = [host nativeViewForNodeId:kBlurChild];
    CHECK(blurChildView != nil && blurChildView.superview == blurView);

    // Verify VideoPlayer view & listener-gated progress observer (off initially).
    NSView *vidRaw = [host nativeViewForNodeId:kVideo];
    CHECK([vidRaw isKindOfClass:[NveAppleVideoPlayerView class]]);
    NveAppleVideoPlayerView *vidView = (NveAppleVideoPlayerView *)vidRaw;
    weakVideo = vidView;
    CHECK([vidView.nveSourceUri isEqualToString:@"https://example.com/demo.mp4"]);
    CHECK(vidView.nveMuted && vidView.nveLooping && !vidView.nveControls && !vidView.nveAutoplay);
    CHECK(!vidView.nveHasProgressObserver);

    // Verify WebView view & safe URL + event mask.
    NSView *webRaw = [host nativeViewForNodeId:kWeb];
    CHECK([webRaw isKindOfClass:[NveAppleWebView class]]);
    NveAppleWebView *webView = (NveAppleWebView *)webRaw;
    weakWeb = webView;
    CHECK([webView.nveLastRequestedUrl isEqualToString:@"https://example.com/start"]);
    CHECK(webView.nveAllowsBackForward);
    CHECK(webView.nveEventMask == (NVE_WEB_VIEW_EVENT_SET_LOAD_END | NVE_WEB_VIEW_EVENT_SET_MESSAGE));
    CHECK(webView.navigationDelegate != nil);

    // Verify Camera fallback container when no VisionCamera bridge is registered.
    NSView *camFallback = [host nativeViewForNodeId:kCam];
    CHECK(camFallback != nil);
    CHECK(bridge.createCount == 0u);

    // Install VisionCamera bridge + forceResync -> subtag flips -> live camera view created & updated.
    nve::apple::set_vision_camera_apple_bridge(bridge);
    [host forceResync];
    NSView *camLive = [host nativeViewForNodeId:kCam];
    CHECK(camLive != nil && camLive != camFallback);
    CHECK(bridge.createCount == 1u && bridge.updateCount == 1u);
    CHECK([bridge.lastDeviceId isEqualToString:@"mac-cam-0"]);
    CHECK(bridge.lastFacing == nve::apple::CameraPreviewFacing::Front);
    CHECK(bridge.lastTorch == nve::apple::TorchMode::On);
    CHECK(bridge.lastFps == 60u && std::fabs(bridge.lastZoom - 1.75f) < 1e-4f);
    CHECK(bridge.lastEventMask == (NVE_CAMERA_PREVIEW_EVENT_SET_READY | NVE_CAMERA_PREVIEW_EVENT_SET_FRAME));

    // Frame 2: test visibility=hidden on BlurSurface, Progress event observer toggle on VideoPlayer,
    // and imperative NveTableCommands across VideoPlayer, WebView, and CameraPreviewTable!
    CHECK(w.set(kBlur, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_VISIBILITY, NVE_VISIBILITY_HIDDEN));
    CHECK(w.set_events(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_EVENTS_WORD,
                       NVE_VIDEO_PLAYER_EVENT_SET_PROGRESS));

    // Video commands: Play, SeekMs(12500), SetVolume(0.45), SetVolume(NaN - rejected), SetVolume(2.5 -> 1.0), Pause.
    w.command(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, 1u, {});
    w.command(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, 3u, le_u64(12500u));
    w.command(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, 4u, le_f32(0.45f));
    w.command(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, 4u, le_f32(std::numeric_limits<float>::quiet_NaN()));
    w.command(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, 4u, le_f32(2.5f));
    w.command(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, 2u, {});

    // WebView commands: unsafe javascript:/file: (rejected), safe https:, Reload, GoBack, GoForward, EvaluateScript.
    w.command(kWeb, NVE_TABLE_WEB_VIEW_DESC, 1u, sv_bytes("javascript:alert(1)"));
    w.command(kWeb, NVE_TABLE_WEB_VIEW_DESC, 1u, sv_bytes("file:///etc/passwd"));
    w.command(kWeb, NVE_TABLE_WEB_VIEW_DESC, 1u, sv_bytes("https://example.com/next"));
    w.command(kWeb, NVE_TABLE_WEB_VIEW_DESC, 2u, {});
    w.command(kWeb, NVE_TABLE_WEB_VIEW_DESC, 3u, {});
    w.command(kWeb, NVE_TABLE_WEB_VIEW_DESC, 4u, {});
    w.command(kWeb, NVE_TABLE_WEB_VIEW_DESC, 5u, sv_bytes("window.postMessage('ok')"));

    // Camera commands: all 7 valid ops + 1 invalid negative zoom (rejected).
    const std::array<uint8_t, 1> facingExt{NVE_CAMERA_FACING_EXTERNAL};
    const std::array<uint8_t, 1> torchAuto{NVE_CAMERA_TORCH_AUTO};
    const std::array<uint8_t, 2> photoArgs{92u, 1u};
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 1u, facingExt);
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 2u, torchAuto);
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 3u, le_f32(3.0f));
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 3u, le_f32(-1.0f));
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 4u, le_f32_pair(0.25f, 0.75f));
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 5u, photoArgs);
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 6u, sv_bytes("/tmp/nve_rec.mp4"));
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 7u, {});

    CHECK([host submitNve2Frame:data_from_span(w.finish(2u))]);

    // Blur hidden -> alpha 0.
    CHECK(std::fabs(blurView.nveEffectiveAlpha) < 1e-6f);
    CHECK(std::fabs(static_cast<float>(blurView.alphaValue)) < 1e-6f);

    // Video commands & progress observer installed.
    CHECK(vidView.nveHasProgressObserver);
    CHECK(vidView.nvePlayCount == 1u);
    CHECK(vidView.nvePauseCount == 1u);
    CHECK(!vidView.nveIsPlaying);
    CHECK(vidView.nveSeekCount == 1u && vidView.nvePositionMs == 12500u);
    CHECK(vidView.nveVolumeChangeCount == 2u && std::fabs(vidView.nveVolume - 1.0f) < 1e-4f);

    // WebView commands & unsafe URLs rejected.
    CHECK([webView.nveLastRequestedUrl isEqualToString:@"https://example.com/next"]);
    CHECK(webView.nveNavigationCount == 2u);  // initial + /next only (javascript: and file: rejected)
    CHECK(webView.nveReloadCount == 1u);
    CHECK(webView.nveGoBackCount == 1u);
    CHECK(webView.nveGoForwardCount == 1u);
    CHECK([webView.nveLastEvaluatedScript isEqualToString:@"window.postMessage('ok')"]);

    // Camera commands: 7 valid accepted, 1 invalid rejected.
    CHECK(bridge.commandCount == 7u);
    CHECK(bridge.lastFacing == nve::apple::CameraPreviewFacing::External);
    CHECK([bridge.lastRecordingPath isEqualToString:@"/tmp/nve_rec.mp4"]);

    // Exact-once delivery: duplicate sync + forceResync on the SAME frame MUST NOT re-dispatch
    // commands OR clobber imperative WebView navigation back to the unchanged declarative prop URL!
    [host syncNativeViewsFromHost];
    [host forceResync];
    CHECK(vidView.nvePlayCount == 1u);
    CHECK(webView.nveReloadCount == 1u);
    CHECK([webView.nveLastRequestedUrl isEqualToString:@"https://example.com/next"]);
    CHECK(webView.nveNavigationCount == 2u);
    CHECK(bridge.commandCount == 7u);

    // Frame 3: unsubscribe VideoPlayer progress observer, edit an unrelated WebView prop
    // (`allows_back_forward = false` with unchanged declarative `props.url`), and queue a command
    // on Camera while removing Camera in the same frame.
    CHECK(w.set_events(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_EVENTS_WORD, 0u));
    CHECK(w.set_bool(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_ALLOWS_BACK_FORWARD, false));
    const std::array<uint32_t, 3> remainingKids{kBlur, kVideo, kWeb};
    w.set_children(kRoot, remainingKids);
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 7u, {});
    w.remove(kCam);
    CHECK([host submitNve2Frame:data_from_span(w.finish(3u))]);

    CHECK(!vidView.nveHasProgressObserver);
    CHECK(!webView.nveAllowsBackForward);
    CHECK([webView.nveLastRequestedUrl isEqualToString:@"https://example.com/next"]);
    CHECK(webView.nveNavigationCount == 2u);
    CHECK([host nativeViewForNodeId:kCam] == nil);
    CHECK(bridge.unmountCount == 1u);
    CHECK(bridge.commandCount == 7u);  // dead-node command filtered!

    // Frame 4: changing declarative `props.url` DOES navigate again.
    CHECK(w.set_str(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_URL,
                    "https://example.com/prop-changed"));
    CHECK([host submitNve2Frame:data_from_span(w.finish(4u))]);
    CHECK([webView.nveLastRequestedUrl isEqualToString:@"https://example.com/prop-changed"]);
    CHECK(webView.nveNavigationCount == 3u);

    // Replacing blur plugin recreates blur view while keeping video/web views intact.
    NSView *prevBlur = [host nativeViewForNodeId:kBlur];
    [rootView registerTablePlugin:nve::blur::apple::make_blur_table_plugin()];
    NSView *nextBlur = [host nativeViewForNodeId:kBlur];
    CHECK(nextBlur != nil && nextBlur != prevBlur);
    CHECK([host nativeViewForNodeId:kVideo] == vidView);
    CHECK([host nativeViewForNodeId:kWeb] == webView);
    weakBlur = (NveAppleBlurSurfaceView *)nextBlur;

    // Leave scope so `rootView` and `host` deallocate -> `NveAppleComponentHost -dealloc` must
    // tear down every plugin view (breaking WKWebView proxy/handler & AVPlayer KVO/observers).
  }

  // Verify zero retain cycles across all mounted native views after host dealloc!
  CHECK(weakBlur == nil);
  CHECK(weakVideo == nil);
  CHECK(weakWeb == nil);
  nve::apple::set_vision_camera_apple_bridge(nil);
}

}  // namespace

@interface TestRecordingEventHost : NveAppleComponentHost
@property (nonatomic) NSUInteger dispatchedCount;
@property (nonatomic) uint32_t lastEventId;
@property (nonatomic) uint64_t lastTableKey;
@property (nonatomic) uint32_t lastNodeId;
@property (nonatomic) BOOL allOnMainThread;
@end

@implementation TestRecordingEventHost
- (void)dispatchTableEvent:(uint32_t)eventId
                  forTable:(uint64_t)tableKey
                    nodeId:(uint32_t)nodeId
                     flags:(uint32_t)flags
                   payload:(nullable const uint32_t *)payloadWords
              payloadCount:(NSUInteger)payloadCount
                     bytes:(nullable NSData *)bytes {
  (void)flags;
  (void)payloadWords;
  (void)payloadCount;
  (void)bytes;
  if (![NSThread isMainThread]) self.allOnMainThread = NO;
  ++self.dispatchedCount;
  self.lastEventId = eventId;
  self.lastTableKey = tableKey;
  self.lastNodeId = nodeId;
}
@end

namespace {

bool spin_main_runloop_until(NSTimeInterval timeoutSec, BOOL (^cond)(void)) {
  NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:timeoutSec];
  while (!cond() && [deadline timeIntervalSinceNow] > 0.0) {
    [[NSRunLoop mainRunLoop] runMode:NSDefaultRunLoopMode
                          beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
  }
  return cond() == YES;
}

void drain_main_runloop(NSTimeInterval durationSec) {
  NSDate *until = [NSDate dateWithTimeIntervalSinceNow:durationSec];
  while ([until timeIntervalSinceNow] > 0.0) {
    [[NSRunLoop mainRunLoop] runMode:NSDefaultRunLoopMode
                          beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
  }
}

void test_adversarial_urls_clamped_ms_and_webview_dealloc() {
  using nve::video::apple::is_safe_apple_media_uri;
  using nve::video::apple::seconds_to_clamped_ms;
  using nve::webview::apple::is_safe_apple_webview_url;

  // WebView allowed schemes (strict case-insensitive prefix / exact about:blank, leading spaces only).
  CHECK(is_safe_apple_webview_url("https://example.com"));
  CHECK(is_safe_apple_webview_url("HTTPS://Example.COM/path?q=1"));
  CHECK(is_safe_apple_webview_url("  HtTp://example.com/a"));
  CHECK(is_safe_apple_webview_url("about:blank"));
  CHECK(is_safe_apple_webview_url("ABOUT:BLANK"));
  CHECK(is_safe_apple_webview_url("  about:blank"));

  // WebView rejected adversarial URLs.
  CHECK(!is_safe_apple_webview_url(""));
  CHECK(!is_safe_apple_webview_url("   "));
  CHECK(!is_safe_apple_webview_url("ht tps://x"));
  CHECK(!is_safe_apple_webview_url("https ://x"));
  CHECK(!is_safe_apple_webview_url("about:blank\t"));
  CHECK(!is_safe_apple_webview_url("about:blank "));
  CHECK(!is_safe_apple_webview_url("about:srcdoc"));
  CHECK(!is_safe_apple_webview_url("\thttps://example.com"));
  CHECK(!is_safe_apple_webview_url("\nhttps://example.com"));
  CHECK(!is_safe_apple_webview_url("https://example.com/\r\nX:1"));
  CHECK(!is_safe_apple_webview_url("https://example.com/\x01"));
  CHECK(!is_safe_apple_webview_url("https://example.com/\x1f"));
  CHECK(!is_safe_apple_webview_url("https://example.com/\x7f"));
  CHECK(!is_safe_apple_webview_url(std::string_view("https://a\0b", 11u)));
  CHECK(!is_safe_apple_webview_url("javascript:alert(1)"));
  CHECK(!is_safe_apple_webview_url("JAVASCRIPT:alert(1)"));
  CHECK(!is_safe_apple_webview_url("data:text/html,hi"));
  CHECK(!is_safe_apple_webview_url("file:///etc/passwd"));

  // Video allowed & rejected schemes.
  CHECK(is_safe_apple_media_uri("https://example.com/v.mp4"));
  CHECK(is_safe_apple_media_uri("HTTPS://Example.COM/v.mp4"));
  CHECK(is_safe_apple_media_uri("  http://example.com/v.mp4"));
  CHECK(is_safe_apple_media_uri("file:///tmp/demo.mp4"));
  CHECK(is_safe_apple_media_uri("  FILE:///tmp/demo.mp4"));
  CHECK(!is_safe_apple_media_uri(""));
  CHECK(!is_safe_apple_media_uri("   "));
  CHECK(!is_safe_apple_media_uri("ht tps://x"));
  CHECK(!is_safe_apple_media_uri("fi le:///tmp/demo.mp4"));
  CHECK(!is_safe_apple_media_uri("\thttps://example.com/v.mp4"));
  CHECK(!is_safe_apple_media_uri("https://example.com/v.mp4\r\n"));
  CHECK(!is_safe_apple_media_uri("https://example.com/v.mp4\x7f"));
  CHECK(!is_safe_apple_media_uri(std::string_view("https://a\0b", 11u)));
  CHECK(!is_safe_apple_media_uri("about:blank"));
  CHECK(!is_safe_apple_media_uri("javascript:alert(1)"));

  // UBSan-safe CMTime seconds -> clamped u64 ms conversion.
  CHECK(seconds_to_clamped_ms(std::numeric_limits<double>::quiet_NaN()) == 0u);
  CHECK(seconds_to_clamped_ms(-std::numeric_limits<double>::infinity()) == 0u);
  CHECK(seconds_to_clamped_ms(-5.0) == 0u);
  CHECK(seconds_to_clamped_ms(-0.0) == 0u);
  CHECK(seconds_to_clamped_ms(0.0) == 0u);
  CHECK(seconds_to_clamped_ms(12.5) == 12500u);
  CHECK(seconds_to_clamped_ms(1e16) == 10000000000000000000ull);
  CHECK(seconds_to_clamped_ms(1e20) == std::numeric_limits<uint64_t>::max());
  CHECK(seconds_to_clamped_ms(std::numeric_limits<double>::max()) ==
        std::numeric_limits<uint64_t>::max());
  CHECK(seconds_to_clamped_ms(std::numeric_limits<double>::infinity()) == 0u);

  // Standalone WKWebView deallocation both without and with explicit `stopAndCleanup`.
  __weak NveAppleWebView *weakNoStop = nil;
  __weak NveAppleWebView *weakDoubleStop = nil;
  @autoreleasepool {
    NveAppleWebView *v1 = [NveAppleWebView makeDefaultWithFrame:NSMakeRect(0, 0, 100, 100)];
    weakNoStop = v1;
    NveAppleWebView *v2 = [NveAppleWebView makeDefaultWithFrame:NSMakeRect(0, 0, 100, 100)];
    weakDoubleStop = v2;
    [v2 stopAndCleanup];
    [v2 stopAndCleanup];
  }
  CHECK(weakNoStop == nil);
  CHECK(weakDoubleStop == nil);
}

void test_video_background_end_notification_and_autoplay_latch() {
  // Part A: AVPlayerItemDidPlayToEndTimeNotification posted from a background thread must marshal
  // onto the main thread and ignore stale AVPlayerItems (both detached and raced in-flight).
  @autoreleasepool {
    RCTNveMacComponentView *dummyRoot = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
    TestRecordingEventHost *recorder =
        [[TestRecordingEventHost alloc] initWithAdapter:(id<NveAppleComponentViewAdapter>)dummyRoot
                                            errorDomain:@"dev.nve.test"];
    CHECK(recorder != nil);
    recorder.allOnMainThread = YES;

    NveAppleVideoPlayerView *vid = [[NveAppleVideoPlayerView alloc] initWithFrame:NSMakeRect(0, 0, 320, 180)];
    [vid configureEventHost:recorder nodeId:42u eventMask:NVE_VIDEO_PLAYER_EVENT_SET_ENDED];

    nve::video::apple::VideoPlayerProps props{};
    props.source_uri = "https://example.com/bg-a.mp4";
    props.autoplay = true;
    props.looping = false;
    [vid applyVideoProps:props];
    CHECK(vid.nveIsPlaying);
    CHECK(vid.nvePlayCount == 1u);
    AVPlayerItem *itemA = vid.nvePlayer.currentItem;
    CHECK(itemA != nil);

    // 1. Background-thread end notification for active itemA -> delivered on main thread.
    dispatch_semaphore_t postedA = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      [[NSNotificationCenter defaultCenter] postNotificationName:AVPlayerItemDidPlayToEndTimeNotification
                                                          object:itemA];
      dispatch_semaphore_signal(postedA);
    });
    CHECK(dispatch_semaphore_wait(postedA, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) == 0);
    CHECK(spin_main_runloop_until(2.0, ^BOOL { return vid.nveEndedCount == 1u; }));
    CHECK(recorder.allOnMainThread);
    CHECK(recorder.dispatchedCount == 1u);
    CHECK(recorder.lastEventId == 2u);
    CHECK(recorder.lastTableKey == NVE_TABLE_VIDEO_PLAYER_KEY);
    CHECK(recorder.lastNodeId == 42u);
    CHECK(!vid.nveIsPlaying);

    // 2. Switch to itemB, then post stale notification for detached itemA from background thread -> ignored.
    props.source_uri = "https://example.com/bg-b.mp4";
    [vid applyVideoProps:props];
    CHECK(vid.nveIsPlaying);
    CHECK(vid.nvePlayCount == 2u);
    AVPlayerItem *itemB = vid.nvePlayer.currentItem;
    CHECK(itemB != nil && itemB != itemA);

    dispatch_semaphore_t postedStaleA = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      [[NSNotificationCenter defaultCenter] postNotificationName:AVPlayerItemDidPlayToEndTimeNotification
                                                          object:itemA];
      dispatch_semaphore_signal(postedStaleA);
    });
    CHECK(dispatch_semaphore_wait(postedStaleA, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) == 0);
    drain_main_runloop(0.05);
    CHECK(vid.nveEndedCount == 1u);
    CHECK(recorder.dispatchedCount == 1u);
    CHECK(vid.nveIsPlaying);

    // 3. In-flight race: background thread posts end for itemB (queuing main-queue block), then
    // main thread swaps source to itemC BEFORE spinning the runloop -> stale block must be ignored!
    dispatch_semaphore_t postedRaceB = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      [[NSNotificationCenter defaultCenter] postNotificationName:AVPlayerItemDidPlayToEndTimeNotification
                                                          object:itemB];
      dispatch_semaphore_signal(postedRaceB);
    });
    CHECK(dispatch_semaphore_wait(postedRaceB, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) == 0);
    props.source_uri = "https://example.com/bg-c.mp4";
    [vid applyVideoProps:props];
    CHECK(vid.nveIsPlaying);
    drain_main_runloop(0.05);
    CHECK(vid.nveEndedCount == 1u);
    CHECK(recorder.dispatchedCount == 1u);
    CHECK(vid.nveIsPlaying);

    [vid stopAndCleanup];
  }

  // Part B: Autoplay latches per source — pausing or reaching end with looping=false stays paused
  // across unrelated prop edits and forceResync, while URI change or autoplay NO->YES plays again.
  @autoreleasepool {
    constexpr uint32_t kRoot = 1u;
    constexpr uint32_t kVid = 2u;
    RCTNveMacComponentView *rootView = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    NveAppleComponentHost *host = rootView.nveHost;
    [host updateSurfaceWidth:400.0f height:300.0f scaleFactor:1.0f];
    [rootView registerTablePlugin:nve::video::apple::make_video_table_plugin()];

    nve::host::Nve2Writer w;
    w.create(kRoot);
    w.create(kVid);
    const std::array<uint32_t, 1> kids{kVid};
    w.set_children(kRoot, kids);
    set_box_size(w, kRoot, 400.0f, 300.0f);
    set_box_size(w, kVid, 320.0f, 180.0f);
    CHECK(w.set_str(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_SOURCE_URI,
                    "https://example.com/ap1.mp4"));
    CHECK(w.set_bool(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_AUTOPLAY, true));
    CHECK(w.set_bool(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_LOOPING, false));
    CHECK(w.set_bool(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_MUTED, false));
    CHECK([host submitNve2Frame:data_from_span(w.finish(1u))]);

    NveAppleVideoPlayerView *vid = (NveAppleVideoPlayerView *)[host nativeViewForNodeId:kVid];
    CHECK([vid isKindOfClass:[NveAppleVideoPlayerView class]]);
    CHECK(vid.nveIsPlaying && vid.nvePlayCount == 1u);

    // Pause command -> stays paused across unrelated prop update + forceResync.
    w.command(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, 2u, {});
    CHECK([host submitNve2Frame:data_from_span(w.finish(2u))]);
    CHECK(!vid.nveIsPlaying && vid.nvePauseCount == 1u && vid.nvePlayCount == 1u);

    CHECK(w.set_bool(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_MUTED, true));
    CHECK([host submitNve2Frame:data_from_span(w.finish(3u))]);
    [host forceResync];
    CHECK(!vid.nveIsPlaying && vid.nvePlayCount == 1u);

    // Play then reach end (looping=false) -> stays paused across unrelated prop update + forceResync.
    w.command(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, 1u, {});
    CHECK([host submitNve2Frame:data_from_span(w.finish(4u))]);
    CHECK(vid.nveIsPlaying && vid.nvePlayCount == 2u);

    [[NSNotificationCenter defaultCenter] postNotificationName:AVPlayerItemDidPlayToEndTimeNotification
                                                        object:vid.nvePlayer.currentItem];
    CHECK(!vid.nveIsPlaying && vid.nveEndedCount == 1u);

    CHECK(w.set_bool(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_CONTROLS, false));
    CHECK([host submitNve2Frame:data_from_span(w.finish(5u))]);
    [host forceResync];
    CHECK(!vid.nveIsPlaying && vid.nvePlayCount == 2u);

    // Changing URI while autoplay=true autoplays the new source.
    CHECK(w.set_str(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_SOURCE_URI,
                    "https://example.com/ap2.mp4"));
    CHECK([host submitNve2Frame:data_from_span(w.finish(6u))]);
    CHECK(vid.nveIsPlaying && vid.nvePlayCount == 3u);

    // Pause, toggle autoplay YES->NO then NO->YES on same URI -> autoplays again.
    w.command(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, 2u, {});
    CHECK([host submitNve2Frame:data_from_span(w.finish(7u))]);
    CHECK(!vid.nveIsPlaying && vid.nvePlayCount == 3u);

    CHECK(w.set_bool(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_AUTOPLAY, false));
    CHECK([host submitNve2Frame:data_from_span(w.finish(8u))]);
    CHECK(!vid.nveIsPlaying && vid.nvePlayCount == 3u);

    CHECK(w.set_bool(kVid, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_AUTOPLAY, true));
    CHECK([host submitNve2Frame:data_from_span(w.finish(9u))]);
    CHECK(vid.nveIsPlaying && vid.nvePlayCount == 4u);
  }
}

class ReentrantTriggerPlugin final : public nve::apple::TablePlugin {
 public:
  explicit ReentrantTriggerPlugin(std::atomic<uint32_t> *triggers) : triggers_(triggers) {}
  uint64_t table_key() const noexcept override { return NVE_TABLE_BLUR_SURFACE_KEY; }
  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_BLUR_SURFACE_DESC);
  }
  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }
  NvePlatformView *_Nullable create_view(const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [[NSView alloc] initWithFrame:CGRectZero];
  }
  void update_view(NvePlatformView *_Nonnull view, const nve::apple::TablePluginContext &ctx) override {
    (void)view;
    if (triggers_->fetch_add(1u) == 0u && ctx.host != nil) {
      // Both calls happen while `_reconciling == YES` and must defer cleanly to the next turn.
      [ctx.host forceResync];
      [ctx.host registerTablePlugin:nve::blur::apple::make_blur_table_plugin()];
    }
  }

 private:
  std::atomic<uint32_t> *triggers_;
  nve::host::BoundTable table_;
};

void test_reentrant_resync_and_plugin_registration() {
  @autoreleasepool {
    constexpr uint32_t kRoot = 1u;
    constexpr uint32_t kBlur = 2u;
    std::atomic<uint32_t> triggers{0u};
    RCTNveMacComponentView *rootView = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 300, 200)];
    NveAppleComponentHost *host = rootView.nveHost;
    [host updateSurfaceWidth:300.0f height:200.0f scaleFactor:1.0f];
    [rootView registerTablePlugin:std::make_shared<ReentrantTriggerPlugin>(&triggers)];

    nve::host::Nve2Writer w;
    w.create(kRoot);
    w.create(kBlur);
    const std::array<uint32_t, 1> kids{kBlur};
    w.set_children(kRoot, kids);
    set_box_size(w, kRoot, 300.0f, 200.0f);
    set_box_size(w, kBlur, 120.0f, 80.0f);
    CHECK(w.set(kBlur, NVE_TABLE_BLUR_SURFACE_DESC, NVE_TABLE_BLUR_SURFACE_MATERIAL, NVE_BLUR_MATERIAL_THIN));
    CHECK([host submitNve2Frame:data_from_span(w.finish(1u))]);
    CHECK(triggers.load() == 1u);
    CHECK(![[host nativeViewForNodeId:kBlur] isKindOfClass:[NveAppleBlurSurfaceView class]]);

    // Pumping the main runloop runs the deferred plugin replacement + resync cleanly.
    CHECK(spin_main_runloop_until(2.0, ^BOOL {
      return [[host nativeViewForNodeId:kBlur] isKindOfClass:[NveAppleBlurSurfaceView class]];
    }));
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    // Ensure AppKit is initialized for NSVisualEffectView / WKWebView offscreen creation.
    (void)[NSApplication sharedApplication];
    test_end_to_end_plugins_and_commands();
    test_adversarial_urls_clamped_ms_and_webview_dealloc();
    test_video_background_end_notification_and_autoplay_latch();
    test_reentrant_resync_and_plugin_registration();
    std::puts("nve_macos_native_views_test: ALL PASSED");
  }
  return 0;
}
