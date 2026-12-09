// Qt 6 WebView (0x001B) & VideoPlayer (0x001C) Direct-FFI + `nv.web_view`/`nv.video_player`
// component integration tests: registration, honest capability reporting, URL/URI policy
// rejection, surface-scoped cleanup, and component mount/update/unmount lifecycle.
#include "../../DirectModules.hpp"
#include <nv/qt/widget.hpp>
#include "../helpers.hpp"

#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/validation.hpp>
#include <nv/webview/nv_webview_tables.generated.h>
#include <nv/webview/validation.hpp>

#include <limits>
#include <string>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
namespace hy = nv::hybrid;

constexpr NvSurfaceToken kSurfA{201u, 1u};
constexpr NvSurfaceToken kSurfB{202u, 1u};

void test_qt_webview_and_video_direct_ffi() {
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW && defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NV_CHECK(api != nullptr);

  NvQtDirectModules mods;
  NV_CHECK(mods.register_all(api, &nv_runtime_register_wire_bridge));

  const auto* wv_ops = static_cast<const NvModWebViewHostOps*>(api->get_host_ops(
      NV_MOD_WEB_VIEW_SERVICE_ID, NV_MOD_WEB_VIEW_SCHEMA_HASH, sizeof(NvModWebViewHostOps)));
  const auto* vid_ops = static_cast<const NvModVideoHostOps*>(api->get_host_ops(
      NV_MOD_VIDEO_SERVICE_ID, NV_MOD_VIDEO_SCHEMA_HASH, sizeof(NvModVideoHostOps)));
  NV_CHECK(wv_ops != nullptr && vid_ops != nullptr);

  // Honest capability reporting matches build-time optional Qt6 WebEngine/Multimedia availability.
  NvHybridWebViewCapabilities wv_caps{};
  NV_CHECK(wv_ops->capabilities(wv_ops->host_ctx, kSurfA, &wv_caps) == NV_MOD_OK);
  NV_CHECK(wv_caps.supported == (NV_HAS_QT_WEBENGINE != 0));

  NvHybridVideoCapabilities vid_caps{};
  NV_CHECK(vid_ops->capabilities(vid_ops->host_ctx, kSurfA, &vid_caps) == NV_MOD_OK);
  NV_CHECK(vid_caps.supported == (NV_HAS_QT_MULTIMEDIA != 0));

  // Isolated WebView host tests.
  {
    auto reg = nv::webview_qt::create_isolated_registry();
    nv::webview_qt::QtWebViewHost host(reg);

    for (const char* bad : {"javascript:alert(1)", "file:///etc/passwd", "data:text/html,x",
                            "//evil.example/a"}) {
      hy::WebViewConfig cfg{};
      cfg.initialUrl = bad;
      int32_t code = 0;
      try {
        (void)host.createSession(kSurfA, cfg);
      } catch (const h::DirectError& e) {
        code = e.code();
      }
      NV_CHECK(code == NV_MOD_INVALID_ARG);
    }

    hy::WebViewConfig ok_cfg{};
    ok_cfg.initialUrl = "https://example.com";
    ok_cfg.allowsBackForward = true;
    ok_cfg.javascriptEnabled = true;
    if (!wv_caps.supported) {
      int32_t code = 0;
      try {
        (void)host.createSession(kSurfA, ok_cfg);
      } catch (const h::DirectError& e) {
        code = e.code();
      }
      NV_CHECK(code == NV_MOD_UNSUPPORTED);
      NV_CHECK(nv::webview_qt::registry_session_count(reg) == 0u);
    } else {
      const uint32_t sid = host.createSession(kSurfA, ok_cfg);
      NV_CHECK(sid != 0u && nv::webview_qt::registry_session_count(reg) == 1u);
      int32_t wrong_surface = 0;
      try {
        host.closeSession(kSurfB, sid);
      } catch (const h::DirectError& e) {
        wrong_surface = e.code();
      }
      NV_CHECK(wrong_surface == NV_MOD_NOT_FOUND);
      host.onSurfaceTeardown(kSurfA);
      spin(6);
      NV_CHECK(nv::webview_qt::registry_session_count(reg) == 0u);
    }

    int32_t not_found = 0;
    try {
      host.closeSession(kSurfA, 9999u);
    } catch (const h::DirectError& e) {
      not_found = e.code();
    }
    NV_CHECK(not_found == NV_MOD_NOT_FOUND);
    host.onSurfaceTeardown(kSurfA);
  }

  // Isolated Video host tests.
  {
    auto reg = nv::video_qt::create_isolated_registry();
    nv::video_qt::QtVideoHost host(reg);

    for (const char* bad : {"", "javascript:alert(1)", "blob:https://example.com/1", "about:blank",
                            "https:///no-host.mp4"}) {
      hy::VideoPlayerConfig cfg{};
      cfg.sourceUri = bad;
      cfg.volume = 1.0f;
      cfg.playbackRate = 1.0f;
      int32_t code = 0;
      try {
        (void)host.createSession(kSurfA, cfg);
      } catch (const h::DirectError& e) {
        code = e.code();
      }
      NV_CHECK(code == NV_MOD_INVALID_ARG);
    }

    hy::VideoPlayerConfig bad_rate{};
    bad_rate.sourceUri = "https://example.com/v.mp4";
    bad_rate.volume = 1.0f;
    bad_rate.playbackRate = 0.0f;
    int32_t rate_code = 0;
    try {
      (void)host.createSession(kSurfA, bad_rate);
    } catch (const h::DirectError& e) {
      rate_code = e.code();
    }
    NV_CHECK(rate_code == NV_MOD_INVALID_ARG);

    hy::VideoPlayerConfig ok_cfg{};
    ok_cfg.sourceUri = "https://example.com/v.mp4";
    ok_cfg.volume = 0.75f;
    ok_cfg.playbackRate = 1.0f;
    ok_cfg.progressIntervalMs = 0u;
    if (!vid_caps.supported) {
      int32_t code = 0;
      try {
        (void)host.createSession(kSurfA, ok_cfg);
      } catch (const h::DirectError& e) {
        code = e.code();
      }
      NV_CHECK(code == NV_MOD_UNSUPPORTED);
      NV_CHECK(nv::video_qt::registry_session_count(reg) == 0u);
    } else {
      const uint32_t sid = host.createSession(kSurfA, ok_cfg);
      NV_CHECK(sid != 0u && nv::video_qt::registry_session_count(reg) == 1u);
      int32_t wrong_surface = 0;
      try {
        host.closeSession(kSurfB, sid);
      } catch (const h::DirectError& e) {
        wrong_surface = e.code();
      }
      NV_CHECK(wrong_surface == NV_MOD_NOT_FOUND);
      host.onSurfaceTeardown(kSurfA);
      spin(6);
      NV_CHECK(nv::video_qt::registry_session_count(reg) == 0u);
    }
  }

  mods.unregister_all();
  NV_CHECK(api->get_host_ops(NV_MOD_WEB_VIEW_SERVICE_ID, NV_MOD_WEB_VIEW_SCHEMA_HASH,
                             sizeof(NvModWebViewHostOps)) == nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_VIDEO_SERVICE_ID, NV_MOD_VIDEO_SCHEMA_HASH,
                             sizeof(NvModVideoHostOps)) == nullptr);
#endif
}

void test_qt_webview_and_video_components_mount_unmount() {
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW && defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
  NvQtWidget widget(QtHostConfig{.surface_id = 89u, .width = 400.0f, .height = 300.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);

  ScriptedApp app;
  app.w.create(1u);
  app.w.create(2u);
  size_node(app.w, 2u, 200.0f, 120.0f);
  app.w.set(2u, NV_TABLE_WEB_VIEW_DESC, NV_TABLE_WEB_VIEW_SESSION_ID, 0u);
  app.w.set_bool(2u, NV_TABLE_WEB_VIEW_DESC, NV_TABLE_WEB_VIEW_SCROLLABLE, true);
  (void)app.w.set_str(2u, NV_TABLE_WEB_VIEW_DESC, NV_TABLE_WEB_VIEW_INITIAL_URL,
                      "https://example.com");

  app.w.create(3u);
  size_node(app.w, 3u, 200.0f, 120.0f);
  app.w.set(3u, NV_TABLE_VIDEO_PLAYER_DESC, NV_TABLE_VIDEO_PLAYER_SESSION_ID, 0u);
  app.w.set(3u, NV_TABLE_VIDEO_PLAYER_DESC, NV_TABLE_VIDEO_PLAYER_FIT, NV_VIDEO_RESIZE_MODE_COVER);
  app.w.set_bool(3u, NV_TABLE_VIDEO_PLAYER_DESC, NV_TABLE_VIDEO_PLAYER_CONTROLS, true);
  (void)app.w.set_str(3u, NV_TABLE_VIDEO_PLAYER_DESC, NV_TABLE_VIDEO_PLAYER_INITIAL_SRC,
                      "https://example.com/v.mp4");

  const uint32_t kids[] = {2u, 3u};
  app.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(widget.nativeWidgetForNodeId(2u) != nullptr);
  NV_CHECK(widget.nativeWidgetForNodeId(3u) != nullptr);

  // Unmount cleanly and flush deferred deletes under ASan.
  app.w.set_children(1u, {});
  app.w.remove(2u);
  app.w.remove(3u);
  flush(host);
  spin(6);
  NV_CHECK(widget.nativeWidgetForNodeId(2u) == nullptr);
  NV_CHECK(widget.nativeWidgetForNodeId(3u) == nullptr);
#endif
}

}  // namespace

void nv_test_qt_webview_video() {
  test_qt_webview_and_video_direct_ffi();
  test_qt_webview_and_video_components_mount_unmount();
}
