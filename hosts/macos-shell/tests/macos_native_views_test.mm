#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

#import "NveAppleBlurSurfaceView.h"
#import "NveAppleCamera.h"
#import "NveAppleComponentHost.h"
#import "NveAppleVideoPlayerView.h"
#import "NveAppleWebView.h"
#import "NveWebViewApple.h"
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
  __weak NveAppleWebViewContainer *weakWeb = nil;
  __weak WKWebView *weakWk = nil;
  __weak NveAppleCameraPreviewView *weakCam = nil;

  @autoreleasepool {
    nve::webview::apple::AppleWebViewHost webViewHost(/*isolated=*/true);
    const NveSurfaceToken webSurface{11u, 1u};
    const NveSurfaceToken otherSurface{12u, 1u};
    nve::hybrid::WebViewConfig wvCfg{};
    wvCfg.initialUrl = "https://example.com/start";
    wvCfg.allowsBackForward = true;
    wvCfg.javascriptEnabled = true;
    const uint32_t webSid = webViewHost.createSession(webSurface, wvCfg);
    CHECK(webSid != 0u);
    const uint32_t otherSid = webViewHost.createSession(otherSurface, wvCfg);
    CHECK(otherSid != 0u && otherSid != webSid);
    weakWk = nve_webview_apple_session_webview(webViewHost.registry(), webSid);
    CHECK(weakWk != nil);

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

    // Slim presentation-only WebView table (0 commands, 0 table events): bind Direct-FFI session_id.
    CHECK(w.set(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_SESSION_ID, webSid));
    CHECK(w.set_bool(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_SCROLLABLE, true));

    // Slim presentation-only CameraPreviewTable: session 11, Contain, Always mirror, Portrait, Ready + Error.
    CHECK(w.set_events(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_EVENTS_WORD,
                       NVE_CAMERA_PREVIEW_EVENT_SET_READY | NVE_CAMERA_PREVIEW_EVENT_SET_ERROR));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_SESSION_ID, 11u));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_FIT, NVE_CAMERA_RESIZE_MODE_CONTAIN));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_MIRROR, NVE_CAMERA_MIRROR_MODE_ALWAYS));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_ORIENTATION_LOCK,
                NVE_CAMERA_ORIENTATION_LOCK_PORTRAIT));

    CHECK([host submitNve2Frame:data_from_span(w.finish(1u))]);
    CHECK(![[host nativeViewForNodeId:kBlur] isKindOfClass:[NveAppleBlurSurfaceView class]]);
    CHECK(![[host nativeViewForNodeId:kVideo] isKindOfClass:[NveAppleVideoPlayerView class]]);
    CHECK(![[host nativeViewForNodeId:kWeb] isKindOfClass:[NveAppleWebViewContainer class]]);
    CHECK(![[host nativeViewForNodeId:kCam] isKindOfClass:[NveAppleCameraPreviewView class]]);

    // Register all 4 opt-in plugins -> automatic resync recreates module views cleanly.
    [rootView registerTablePlugin:nve::blur::apple::make_blur_table_plugin()];
    [rootView registerTablePlugin:nve::video::apple::make_video_table_plugin()];
    [rootView registerTablePlugin:nve::webview::apple::make_webview_table_plugin(webViewHost.registry())];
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

    // Verify WebView container attaches Direct-FFI session's WKWebView + 1-to-1 mount lock.
    NSView *webRaw = [host nativeViewForNodeId:kWeb];
    CHECK([webRaw isKindOfClass:[NveAppleWebViewContainer class]]);
    NveAppleWebViewContainer *webView = (NveAppleWebViewContainer *)webRaw;
    weakWeb = webView;
    CHECK(webView.nveSessionId == webSid && webView.nveAttached && webView.nveScrollEnabled);
    CHECK(weakWk.superview == webView);
    CHECK(webViewHost.navigationState(webSurface, webSid).attached);
    CHECK(webViewHost.currentUrl(webSurface, webSid) == "https://example.com/start");
    // 1-to-1 mount lock: a second container cannot steal the mounted WKWebView.
    NveAppleWebViewContainer *rival =
        [[NveAppleWebViewContainer alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)
                                               registry:webViewHost.registry()];
    [rival applySessionId:webSid scrollEnabled:YES];
    CHECK(!rival.nveAttached);
    CHECK(weakWk.superview == webView);
    [rival detachSession];
    CHECK(weakWk.superview == webView);

    // Verify slim CameraPreviewView bound to session_id and presentation fields.
    NSView *camRaw = [host nativeViewForNodeId:kCam];
    CHECK([camRaw isKindOfClass:[NveAppleCameraPreviewView class]]);
    NveAppleCameraPreviewView *camView = (NveAppleCameraPreviewView *)camRaw;
    weakCam = camView;
    CHECK(camView.nveSessionId == 11u);
    CHECK(camView.nveFit == nve::apple::CameraResizeMode::Contain);
    CHECK(camView.nveMirror == nve::apple::CameraMirrorMode::Always);
    CHECK(camView.nveOrientationLock == nve::apple::CameraOrientationLock::Portrait);
    CHECK(camView.nveEventMask == (NVE_CAMERA_PREVIEW_EVENT_SET_READY | NVE_CAMERA_PREVIEW_EVENT_SET_ERROR));

    // Frame 2: test visibility=hidden on BlurSurface, Progress event observer toggle on VideoPlayer,
    // CameraPreview presentation update, and imperative NveTableCommands across VideoPlayer and WebView!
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

    // Direct-FFI WebView control plane: unsafe URLs rejected, safe navigate/reload/back/forward/
    // loadHtml/postMessage/evaluateScript+cancel work cleanly.
    auto expect_direct_err = [](auto&& fn, int32_t expected) {
      try {
        fn();
        CHECK(false);
      } catch (const nve::host::DirectError& e) {
        CHECK(e.code() == expected);
      }
    };
    expect_direct_err([&] { webViewHost.navigate(webSurface, webSid, "javascript:alert(1)"); },
                      NVE_MOD_INVALID_ARG);
    expect_direct_err([&] { webViewHost.navigate(webSurface, webSid, "file:///etc/passwd"); },
                      NVE_MOD_INVALID_ARG);
    expect_direct_err([&] { webViewHost.navigate(otherSurface, webSid, "https://example.com/hijack"); },
                      NVE_MOD_NOT_FOUND);
    webViewHost.navigate(webSurface, webSid, "https://example.com/next");
    CHECK(webViewHost.currentUrl(webSurface, webSid) == "https://example.com/next");
    webViewHost.reload(webSurface, webSid);
    webViewHost.goBack(webSurface, webSid);
    webViewHost.goForward(webSurface, webSid);
    webViewHost.postMessage(webSurface, webSid, "{\"ping\":1}");

    // Camera presentation update (0-command table): rebind session_id=22 and Fit=Fill.
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_SESSION_ID, 22u));
    CHECK(w.set(kCam, NVE_TABLE_CAMERA_PREVIEW_DESC, NVE_TABLE_CAMERA_PREVIEW_FIT, NVE_CAMERA_RESIZE_MODE_FILL));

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

    // Camera presentation update applied cleanly.
    CHECK(camView.nveSessionId == 22u);
    CHECK(camView.nveFit == nve::apple::CameraResizeMode::Fill);

    // Exact-once delivery: duplicate sync + forceResync on the SAME frame MUST NOT re-dispatch
    // video commands or detach the mounted WebView session!
    [host syncNativeViewsFromHost];
    [host forceResync];
    CHECK(vidView.nvePlayCount == 1u);
    CHECK(webView.nveAttached && weakWk.superview == webView);
    CHECK(webViewHost.currentUrl(webSurface, webSid) == "https://example.com/next");

    // Frame 3: unsubscribe VideoPlayer progress observer, disable WebView back/forward via Direct-FFI,
    // toggle scrollable on the table, and remove Camera.
    CHECK(w.set_events(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_EVENTS_WORD, 0u));
    CHECK(w.set_bool(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_SCROLLABLE, false));
    webViewHost.setAllowsBackForward(webSurface, webSid, false);
    expect_direct_err([&] { webViewHost.goBack(webSurface, webSid); }, NVE_MOD_PERMISSION_DENIED);
    const std::array<uint32_t, 3> remainingKids{kBlur, kVideo, kWeb};
    w.set_children(kRoot, remainingKids);
    w.remove(kCam);
    CHECK([host submitNve2Frame:data_from_span(w.finish(3u))]);

    CHECK(!vidView.nveHasProgressObserver);
    CHECK(!webView.nveScrollEnabled && webView.nveAttached);
    CHECK([host nativeViewForNodeId:kCam] == nil);
    CHECK(camView.nveSessionId == 0u);

    // Direct-FFI push-event sink (load_start, load_end, message + SurfaceToken scoping),
    // live evaluateScript completion, cross-surface oracle protection, duplicate request_id
    // superseding, and cancel tombstone.
    struct RecordedWebEvent {
      NveSurfaceToken target;
      uint32_t event_id;
    };
    std::vector<RecordedWebEvent> wvEvents;
    NveDirectEventSink wvSink{
        &wvEvents,
        [](void *ctx, NveSurfaceToken target, uint32_t service_id, uint32_t event_id,
           uint32_t /*flags*/, const uint8_t * /*ptr*/, size_t /*len*/) noexcept -> int32_t {
          if (ctx != nullptr && service_id == NVE_MOD_WEB_VIEW_SERVICE_ID) {
            static_cast<std::vector<RecordedWebEvent> *>(ctx)->push_back(
                RecordedWebEvent{target, event_id});
          }
          return NVE_MOD_OK;
        },
    };
    webViewHost.setEventSink(wvSink);

    // Cross-surface oracle check: probing another surface's js-disabled session returns NOT_FOUND
    // (never PERMISSION_DENIED), while its owner receives PERMISSION_DENIED.
    nve::hybrid::WebViewConfig jsOffCfg{};
    jsOffCfg.initialUrl = "about:blank";
    jsOffCfg.allowsBackForward = true;
    jsOffCfg.javascriptEnabled = false;
    const uint32_t jsOffSid = webViewHost.createSession(otherSurface, jsOffCfg);
    int32_t oracleStatus = 0;
    webViewHost.evaluateScript(webSurface, 9002u, jsOffSid, "1 + 1",
                               [&](int32_t st, std::string) { oracleStatus = st; });
    CHECK(oracleStatus == NVE_MOD_NOT_FOUND);
    int32_t ownerDeniedStatus = 0;
    webViewHost.evaluateScript(otherSurface, 9003u, jsOffSid, "1 + 1",
                               [&](int32_t st, std::string) { ownerDeniedStatus = st; });
    CHECK(ownerDeniedStatus == NVE_MOD_PERMISSION_DENIED);
    webViewHost.closeSession(otherSurface, jsOffSid);

    // Null-owner session must never broadcast SurfaceToken::NULL events.
    nve::hybrid::WebViewConfig nullCfg{};
    nullCfg.initialUrl = "about:blank";
    nullCfg.allowsBackForward = true;
    nullCfg.javascriptEnabled = true;
    const uint32_t nullSid = webViewHost.createSession(NveSurfaceToken{0u, 0u}, nullCfg);
    webViewHost.loadHtml(NveSurfaceToken{0u, 0u}, nullSid, "<html><body>n</body></html>", std::nullopt);
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    for (const auto &ev : wvEvents) {
      CHECK(ev.target.surface_id != 0u);
    }
    webViewHost.closeSession(NveSurfaceToken{0u, 0u}, nullSid);

    // Live loadHtml + evaluateScript completion + script message bridge + surface-scoped events.
    wvEvents.clear();
    webViewHost.loadHtml(
        webSurface, webSid,
        "<html><body><script>window.webkit.messageHandlers.nve.postMessage('hi-nve');</script>ok</body></html>",
        std::nullopt);
    bool evalFinished = false;
    int32_t evalStatus = -999;
    std::string evalResult;
    webViewHost.evaluateScript(webSurface, 9004u, webSid, "20 + 22",
                               [&](int32_t st, std::string res) {
                                 evalStatus = st;
                                 evalResult = std::move(res);
                                 evalFinished = true;
                               });
    auto hasWebSurfaceEvent = [&] {
      for (const auto &ev : wvEvents) {
        if (ev.target.surface_id == webSurface.surface_id &&
            ev.target.reload_gen == webSurface.reload_gen) {
          return true;
        }
      }
      return false;
    };
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:3.0];
    while ((!evalFinished || !hasWebSurfaceEvent()) && [deadline timeIntervalSinceNow] > 0) {
      [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                               beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    }
    CHECK(evalFinished && evalStatus == NVE_MOD_OK && evalResult == "42");
    CHECK(hasWebSurfaceEvent());
    for (const auto &ev : wvEvents) {
      const bool isWeb = (ev.target.surface_id == webSurface.surface_id &&
                          ev.target.reload_gen == webSurface.reload_gen);
      const bool isOther = (ev.target.surface_id == otherSurface.surface_id &&
                            ev.target.reload_gen == otherSurface.reload_gen);
      CHECK(isWeb || isOther);
    }
    webViewHost.setEventSink(NveDirectEventSink{nullptr, nullptr});

    // Cancel tombstone prevents execution.
    int32_t cancelStatus = 0;
    webViewHost.cancel(webSurface, 9001u);
    webViewHost.evaluateScript(webSurface, 9001u, webSid, "1 + 1", [&](int32_t st, std::string) {
      cancelStatus = st;
    });
    CHECK(cancelStatus == NVE_MOD_CANCELLED);

    // Replacing blur plugin recreates blur view while keeping video/web views intact.
    NSView *prevBlur = [host nativeViewForNodeId:kBlur];
    [rootView registerTablePlugin:nve::blur::apple::make_blur_table_plugin()];
    NSView *nextBlur = [host nativeViewForNodeId:kBlur];
    CHECK(nextBlur != nil && nextBlur != prevBlur);
    CHECK([host nativeViewForNodeId:kVideo] == vidView);
    CHECK([host nativeViewForNodeId:kWeb] == webView);
    weakBlur = (NveAppleBlurSurfaceView *)nextBlur;

    // `onSurfaceTeardown(webSurface)` closes webSid (detaching WKWebView) while keeping otherSid alive.
    webViewHost.onSurfaceTeardown(webSurface);
    CHECK(nve_webview_apple_session_count(webViewHost.registry()) == 1u);
    CHECK(weakWk.superview == nil);
    CHECK(webViewHost.currentUrl(otherSurface, otherSid) == "https://example.com/start");
    webViewHost.closeSession(otherSurface, otherSid);
    CHECK(nve_webview_apple_session_count(webViewHost.registry()) == 0u);

    // Leave scope so `rootView` and `host` deallocate -> `NveAppleComponentHost -dealloc` must
    // tear down every plugin view (breaking WKWebView proxy/handler & AVPlayer KVO/observers).
  }

  // Verify zero retain cycles across all mounted native views & WKWebView after host dealloc!
  CHECK(weakBlur == nil);
  CHECK(weakVideo == nil);
  CHECK(weakWeb == nil);
  CHECK(weakWk == nil);
  CHECK(weakCam == nil);

  // Container-outlives-isolated-host refcount safety (no UAF when container deallocates after host).
  @autoreleasepool {
    NveAppleWebViewContainer *survivingContainer = nil;
    {
      nve::webview::apple::AppleWebViewHost isolatedHost(/*isolated=*/true);
      const NveSurfaceToken tok{99u, 1u};
      nve::hybrid::WebViewConfig cfg{};
      cfg.initialUrl = "about:blank";
      cfg.allowsBackForward = true;
      cfg.javascriptEnabled = true;
      const uint32_t sid = isolatedHost.createSession(tok, cfg);
      survivingContainer =
          [[NveAppleWebViewContainer alloc] initWithFrame:NSMakeRect(0, 0, 120, 80)
                                                 registry:isolatedHost.registry()];
      [survivingContainer applySessionId:sid scrollEnabled:YES];
      CHECK(survivingContainer.nveAttached);
    }
    // `isolatedHost` is destroyed; detaching & deallocating `survivingContainer` must stay clean under ASan.
    [survivingContainer detachSession];
    survivingContainer = nil;
  }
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
  CHECK(!is_safe_apple_webview_url("vbscript:msgbox(1)"));
  CHECK(!is_safe_apple_webview_url("//evil.example/path"));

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

  // Isolated Direct-FFI WebView registry deallocation without and with explicit `closeSession`.
  __weak WKWebView *weakNoClose = nil;
  __weak WKWebView *weakClosed = nil;
  @autoreleasepool {
    nve::webview::apple::AppleWebViewHost isolated(/*isolated=*/true);
    nve::hybrid::WebViewConfig cfg{};
    cfg.initialUrl = "about:blank";
    cfg.allowsBackForward = true;
    cfg.javascriptEnabled = true;
    const NveSurfaceToken surf{50u, 1u};
    const uint32_t s1 = isolated.createSession(surf, cfg);
    const uint32_t s2 = isolated.createSession(surf, cfg);
    weakNoClose = nve_webview_apple_session_webview(isolated.registry(), s1);
    weakClosed = nve_webview_apple_session_webview(isolated.registry(), s2);
    CHECK(weakNoClose != nil && weakClosed != nil);
    isolated.closeSession(surf, s2);
  }
  CHECK(weakNoClose == nil);
  CHECK(weakClosed == nil);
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
