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
#include <nve/host/nve2_writer.hpp>
#include <nve/video/nve_video_tables.generated.h>
#include <nve/webview/nve_webview_tables.generated.h>

#include <array>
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
  self.lastDeviceId = props.device_id ? nve::apple::nsstring_from_sv(*props.device_id) : nil;
}
- (BOOL)dispatchVisionCameraCommand:(NvePlatformView *)view command:(const nve::apple::CameraPreviewCommand &)cmd {
  (void)view;
  ++self.commandCount;
  if (cmd.kind == nve::apple::CameraPreviewCommandKind::SwitchFacing) {
    self.lastFacing = cmd.facing;
  } else if (cmd.kind == nve::apple::CameraPreviewCommandKind::StartRecording) {
    self.lastRecordingPath = nve::apple::nsstring_from_sv(cmd.output_path);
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

    // Exact-once delivery: duplicate sync + forceResync on the SAME frame MUST NOT re-dispatch!
    [host syncNativeViewsFromHost];
    [host forceResync];
    CHECK(vidView.nvePlayCount == 1u);
    CHECK(webView.nveReloadCount == 1u);
    CHECK(bridge.commandCount == 7u);

    // Frame 3: unsubscribe VideoPlayer progress observer + queue a command on Camera and remove
    // Camera in the same frame -> writer filters the dead-node command cleanly and unmounts bridge.
    CHECK(w.set_events(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_EVENTS_WORD, 0u));
    const std::array<uint32_t, 3> remainingKids{kBlur, kVideo, kWeb};
    w.set_children(kRoot, remainingKids);
    w.command(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, 7u, {});
    w.remove(kCam);
    CHECK([host submitNve2Frame:data_from_span(w.finish(3u))]);

    CHECK(!vidView.nveHasProgressObserver);
    CHECK([host nativeViewForNodeId:kCam] == nil);
    CHECK(bridge.unmountCount == 1u);
    CHECK(bridge.commandCount == 7u);  // dead-node command filtered!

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

int main() {
  @autoreleasepool {
    // Ensure AppKit is initialized for NSVisualEffectView / WKWebView offscreen creation.
    (void)[NSApplication sharedApplication];
    test_end_to_end_plugins_and_commands();
    std::puts("nve_macos_native_views_test: ALL PASSED");
  }
  return 0;
}
