#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

#import "NveAppleBlurSurfaceView.h"
#import "NveAppleCamera.h"
#import "NveAppleComponentHost.h"
#import "NveAppleVideoPlayerView.h"
#import "NveAppleWebView.h"
#import "NveVideoApple.h"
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

  struct ScopedVideoRegistry {
    NveVideoAppleRegistryRef ref;
    ~ScopedVideoRegistry() { nve_video_apple_registry_destroy(ref); }
  };
  ScopedVideoRegistry vidRegGuard{nve_video_apple_registry_create()};
  NveVideoAppleRegistryRef vidReg = vidRegGuard.ref;
  nve::video::apple::AppleVideoHost videoHost(vidReg);
  const NveSurfaceToken surface1{1u, 1u};
  uint32_t videoSessionId = 0u;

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

    // Create a Direct-FFI video session (progressIntervalMs=0 -> zero idle timers).
    nve::hybrid::VideoPlayerConfig vidCfg{};
    vidCfg.sourceUri = "https://example.com/demo.mp4";
    vidCfg.autoplay = false;
    vidCfg.muted = true;
    vidCfg.looping = true;
    vidCfg.allowBackgroundAudio = false;
    vidCfg.volume = 1.0f;
    vidCfg.playbackRate = 1.0f;
    vidCfg.progressIntervalMs = 0u;
    videoSessionId = videoHost.createSession(surface1, vidCfg);
    CHECK(videoSessionId != 0u);
    CHECK(!nve_video_apple_session_has_progress_observer(vidReg, videoSessionId));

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

    // Slim presentation-only VideoPlayer (0 commands, 0 table events): bind session_id, Cover, controls=false.
    CHECK(w.set(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_SESSION_ID, videoSessionId));
    CHECK(w.set(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_FIT, NVE_VIDEO_RESIZE_MODE_COVER));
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
    [rootView registerTablePlugin:nve::video::apple::make_video_table_plugin(vidReg)];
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

    // Verify slim VideoPlayerView attached to Direct-FFI session & videoGravity.
    NSView *vidRaw = [host nativeViewForNodeId:kVideo];
    CHECK([vidRaw isKindOfClass:[NveAppleVideoPlayerView class]]);
    NveAppleVideoPlayerView *vidView = (NveAppleVideoPlayerView *)vidRaw;
    weakVideo = vidView;
    CHECK(vidView.nveSessionId == videoSessionId);
    CHECK(vidView.nveFit == NVE_APPLE_VIDEO_FIT_COVER);
    CHECK(!vidView.nveControls);
    CHECK(vidView.nvePlayerLayer.player != nil);
    CHECK([vidView.nvePlayerLayer.videoGravity isEqualToString:AVLayerVideoGravityResizeAspectFill]);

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

    // Frame 2: visibility=hidden on BlurSurface, Direct-FFI Video controls, WebView commands,
    // and CameraPreview presentation update.
    CHECK(w.set(kBlur, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_VISIBILITY, NVE_VISIBILITY_HIDDEN));
    CHECK(w.set(kVideo, NVE_TABLE_VIDEO_PLAYER_DESC, NVE_TABLE_VIDEO_PLAYER_FIT, NVE_VIDEO_RESIZE_MODE_FILL));

    // Direct-FFI video control-plane calls (zero table commands!).
    videoHost.setProgressIntervalMs(surface1, videoSessionId, 250u);
    CHECK(nve_video_apple_session_has_progress_observer(vidReg, videoSessionId));
    videoHost.play(surface1, videoSessionId);
    videoHost.seekMs(surface1, videoSessionId, 12500u);
    videoHost.setVolume(surface1, videoSessionId, 0.45f);
    int32_t nanCode = 0;
    try { videoHost.setVolume(surface1, videoSessionId, std::numeric_limits<float>::quiet_NaN()); }
    catch (const nve::host::DirectError &e) { nanCode = e.code(); }
    CHECK(nanCode == NVE_MOD_INVALID_ARG);
    int32_t badUriCode = 0;
    try { videoHost.setSource(surface1, videoSessionId, "https:///no-host.mp4"); }
    catch (const nve::host::DirectError &e) { badUriCode = e.code(); }
    CHECK(badUriCode == NVE_MOD_INVALID_ARG);
    int32_t crossCode = 0;
    try { videoHost.setVolume(otherSurface, videoSessionId, std::numeric_limits<float>::quiet_NaN()); }
    catch (const nve::host::DirectError &e) { crossCode = e.code(); }
    CHECK(crossCode == NVE_MOD_NOT_FOUND);
    videoHost.setVolume(surface1, videoSessionId, 2.5f);
    videoHost.setPlaybackRate(surface1, videoSessionId, 1.5f);
    videoHost.pause(surface1, videoSessionId);
    const auto snap = videoHost.playbackState(surface1, videoSessionId);
    CHECK(snap.state == nve::hybrid::VideoPlaybackState::Paused);
    CHECK(snap.positionMs == 12500u);
    CHECK(std::fabs(snap.volume - 1.0f) < 1e-4f);
    CHECK(std::fabs(snap.playbackRate - 1.5f) < 1e-4f);
    videoHost.seekMs(surface1, videoSessionId, 0u);
    CHECK(videoHost.playbackState(surface1, videoSessionId).positionMs == 0u);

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

    // Video fit updated to Fill.
    CHECK(vidView.nveFit == NVE_APPLE_VIDEO_FIT_FILL);
    CHECK([vidView.nvePlayerLayer.videoGravity isEqualToString:AVLayerVideoGravityResize]);

    // Camera presentation update applied cleanly.
    CHECK(camView.nveSessionId == 22u);
    CHECK(camView.nveFit == nve::apple::CameraResizeMode::Fill);

    // Exact-once delivery: duplicate sync + forceResync on the SAME frame MUST NOT re-dispatch
    // video commands or detach the mounted WebView session!
    [host syncNativeViewsFromHost];
    [host forceResync];
    CHECK(webView.nveAttached && weakWk.superview == webView);
    CHECK(webViewHost.currentUrl(webSurface, webSid) == "https://example.com/next");

    // Frame 3: disable video progress observer via Direct-FFI (0 -> removed), disable WebView back/forward
    // via Direct-FFI, toggle scrollable on the table, and remove Camera.
    videoHost.setProgressIntervalMs(surface1, videoSessionId, 0u);
    CHECK(!nve_video_apple_session_has_progress_observer(vidReg, videoSessionId));
    CHECK(w.set_bool(kWeb, NVE_TABLE_WEB_VIEW_DESC, NVE_TABLE_WEB_VIEW_SCROLLABLE, false));
    webViewHost.setAllowsBackForward(webSurface, webSid, false);
    expect_direct_err([&] { webViewHost.goBack(webSurface, webSid); }, NVE_MOD_PERMISSION_DENIED);
    const std::array<uint32_t, 3> remainingKids{kBlur, kVideo, kWeb};
    w.set_children(kRoot, remainingKids);
    w.remove(kCam);
    CHECK([host submitNve2Frame:data_from_span(w.finish(3u))]);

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

    // Play before host dealloc -> view detach must auto-pause since allowBackgroundAudio == false!
    videoHost.play(surface1, videoSessionId);
    CHECK(videoHost.playbackState(surface1, videoSessionId).state == nve::hybrid::VideoPlaybackState::Playing);

    // Leave scope so `rootView` and `host` deallocate -> `NveAppleComponentHost -dealloc` must
    // tear down every plugin view (breaking WKWebView proxy/handler & AVPlayer KVO/observers).
  }

  // Verify zero retain cycles across all mounted native views & WKWebView after host dealloc!
  CHECK(weakBlur == nil);
  CHECK(weakVideo == nil);
  CHECK(weakWeb == nil);
  CHECK(weakWk == nil);
  CHECK(weakCam == nil);

  // Detaching the last view auto-paused the session because allowBackgroundAudio == false.
  CHECK(videoHost.playbackState(surface1, videoSessionId).state == nve::hybrid::VideoPlaybackState::Paused);
  videoHost.onSurfaceTeardown(surface1);
  CHECK(nve_video_apple_session_count(vidReg) == 0u);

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

  // Video allowed & rejected schemes (strict parity with Rust `nve-video::policy`).
  CHECK(is_safe_apple_media_uri("https://example.com/v.mp4"));
  CHECK(is_safe_apple_media_uri("HTTPS://Example.COM/v.mp4"));
  CHECK(is_safe_apple_media_uri("  http://example.com/v.mp4"));
  CHECK(is_safe_apple_media_uri("file:///tmp/demo.mp4"));
  CHECK(is_safe_apple_media_uri("  FILE:///tmp/demo.mp4"));
  CHECK(!is_safe_apple_media_uri(""));
  CHECK(!is_safe_apple_media_uri("   "));
  CHECK(!is_safe_apple_media_uri("https:///no-host.mp4"));
  CHECK(!is_safe_apple_media_uri("https://   "));
  CHECK(!is_safe_apple_media_uri("file:///tmp/my video.mp4"));
  CHECK(!is_safe_apple_media_uri("https://example.com/v.mp4 "));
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

void test_video_direct_ffi_background_end_and_background_audio() {
  struct EventCapture {
    std::atomic<uint32_t> ended_count{0u};
    std::atomic<uint32_t> state_count{0u};
    std::atomic<uint32_t> last_surface_id{0u};
    std::atomic<bool> all_on_main{true};
  };
  EventCapture cap{};
  NveDirectEventSink sink{};
  sink.sink_ctx = &cap;
  sink.emit_fn = [](void *ctx, NveSurfaceToken target, uint32_t service_id, uint32_t event_id,
                    uint32_t /*flags*/, const uint8_t * /*ptr*/, size_t /*len*/) -> int32_t {
    CHECK(service_id == NVE_MOD_VIDEO_SERVICE_ID);
    auto *c = static_cast<EventCapture *>(ctx);
    if (![NSThread isMainThread]) c->all_on_main.store(false);
    c->last_surface_id.store(target.surface_id);
    if (event_id == NVE_MOD_VIDEO_EVENT_ENDED) c->ended_count.fetch_add(1u);
    if (event_id == NVE_MOD_VIDEO_EVENT_STATE_CHANGED) c->state_count.fetch_add(1u);
    return NVE_MOD_OK;
  };

  @autoreleasepool {
    struct ScopedVideoRegistry {
      NveVideoAppleRegistryRef ref;
      ~ScopedVideoRegistry() { nve_video_apple_registry_destroy(ref); }
    };
    ScopedVideoRegistry regGuard{nve_video_apple_registry_create()};
    NveVideoAppleRegistryRef reg = regGuard.ref;
    nve::video::apple::AppleVideoHost host(reg);
    host.setEventSink(sink);

    const NveSurfaceToken s1{42u, 1u};
    const NveSurfaceToken s2{43u, 1u};

    nve::hybrid::VideoPlayerConfig cfg{};
    cfg.sourceUri = "https://example.com/bg-a.mp4";
    cfg.autoplay = true;
    cfg.looping = false;
    cfg.allowBackgroundAudio = true;
    cfg.volume = 1.0f;
    cfg.playbackRate = 1.0f;
    const uint32_t sid1 = host.createSession(s1, cfg);
    nve::hybrid::VideoPlayerConfig cfg2{};
    cfg2.autoplay = false;
    cfg2.volume = 0.65f;
    cfg2.playbackRate = 1.0f;
    const uint32_t sid2 = host.createSession(s2, cfg2);

    // Attach & detach view when allowBackgroundAudio == true -> playback MUST stay Playing!
    NveAppleVideoPlayerView *v = [[NveAppleVideoPlayerView alloc] initWithFrame:NSMakeRect(0, 0, 320, 180)
                                                                       registry:reg];
    [v attachSessionId:sid1 fit:NVE_APPLE_VIDEO_FIT_CONTAIN controls:YES];
    AVPlayerItem *itemA = v.nvePlayerLayer.player.currentItem;
    CHECK(itemA != nil);
    [v detachSession];
    CHECK(host.playbackState(s1, sid1).state == nve::hybrid::VideoPlaybackState::Playing);

    // Background-thread AVPlayerItemDidPlayToEndTimeNotification marshals onto main thread.
    dispatch_semaphore_t postedA = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      [[NSNotificationCenter defaultCenter] postNotificationName:AVPlayerItemDidPlayToEndTimeNotification
                                                          object:itemA];
      dispatch_semaphore_signal(postedA);
    });
    CHECK(dispatch_semaphore_wait(postedA, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) == 0);
    EventCapture *capPtr = &cap;
    CHECK(spin_main_runloop_until(2.0, ^BOOL { return capPtr->ended_count.load() == 1u; }));
    CHECK(cap.all_on_main.load());
    CHECK(cap.last_surface_id.load() == 42u);
    CHECK(host.playbackState(s1, sid1).state == nve::hybrid::VideoPlaybackState::Ended);

    // Switch source to itemB, then post stale notification for detached itemA -> ignored.
    host.setSource(s1, sid1, "https://example.com/bg-b.mp4");
    dispatch_semaphore_t postedStale = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      [[NSNotificationCenter defaultCenter] postNotificationName:AVPlayerItemDidPlayToEndTimeNotification
                                                          object:itemA];
      dispatch_semaphore_signal(postedStale);
    });
    CHECK(dispatch_semaphore_wait(postedStale, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) == 0);
    drain_main_runloop(0.05);
    CHECK(cap.ended_count.load() == 1u);

    // Null-owner session must never broadcast SurfaceToken::NULL events.
    nve::hybrid::VideoPlayerConfig nullCfg{};
    nullCfg.sourceUri = "https://example.com/null.mp4";
    nullCfg.autoplay = true;
    nullCfg.volume = 1.0f;
    nullCfg.playbackRate = 1.0f;
    const uint32_t nullSid = host.createSession(NveSurfaceToken{0u, 0u}, nullCfg);
    host.pause(NveSurfaceToken{0u, 0u}, nullSid);
    host.closeSession(NveSurfaceToken{0u, 0u}, nullSid);
    CHECK(cap.last_surface_id.load() != 0u || cap.state_count.load() == 0u);

    // View outliving an isolated AppleVideoHost must stay ASan-clean (atomic refcount).
    {
      NveAppleVideoPlayerView *surviving = nil;
      {
        nve::video::apple::AppleVideoHost isolated(/*isolated=*/true);
        const uint32_t isid = isolated.createSession(s1, cfg);
        surviving = [[NveAppleVideoPlayerView alloc] initWithFrame:NSMakeRect(0, 0, 100, 60)
                                                          registry:isolated.registry()];
        [surviving attachSessionId:isid fit:NVE_APPLE_VIDEO_FIT_CONTAIN controls:YES];
      }
      [surviving detachSession];
      surviving = nil;
    }

    // Surface teardown on s1 closes sid1 only, leaving sid2 intact.
    host.onSurfaceTeardown(s1);
    CHECK(nve_video_apple_session_count(reg) == 1u);
    bool sid1_gone = false;
    try { (void)host.playbackState(s1, sid1); } catch (const nve::host::DirectError &e) {
      sid1_gone = (e.code() == NVE_MOD_NOT_FOUND);
    }
    CHECK(sid1_gone);
    const auto snap2 = host.playbackState(s2, sid2);
    CHECK(snap2.state == nve::hybrid::VideoPlaybackState::Idle);
    CHECK(std::fabs(snap2.volume - 0.65f) < 1e-4f);
    host.onSurfaceTeardown(s2);
    CHECK(nve_video_apple_session_count(reg) == 0u);
    host.setEventSink(NveDirectEventSink{nullptr, nullptr});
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
    test_video_direct_ffi_background_end_and_background_audio();
    test_reentrant_resync_and_plugin_registration();
    std::puts("nve_macos_native_views_test: ALL PASSED");
  }
  return 0;
}
