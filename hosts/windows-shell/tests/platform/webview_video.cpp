// Windows WebView (0x001B) & VideoPlayer (0x001C) Direct-FFI + `nv.web_view`/`nv.video_player`
// component integration tests: registration, honest capability reporting, URL/URI policy
// rejection, surface-scoped cleanup, and component mount/update/unmount lifecycle.
#include "../../DirectModules.hpp"
#include "../helpers.hpp"

#if defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/validation.hpp>
#endif
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW
#include <nv/webview/nv_webview_tables.generated.h>
#include <nv/webview/validation.hpp>
#endif

#include <limits>
#include <string>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
namespace hy = nv::hybrid;

[[maybe_unused]] constexpr NvSurfaceToken kSurfA{301u, 1u};  // module-gated tests only
[[maybe_unused]] constexpr NvSurfaceToken kSurfB{302u, 1u};

void test_win_webview_and_video_direct_ffi() {
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW && defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NV_CHECK(api != nullptr);

  NvWinDirectModules mods;
  NV_CHECK(mods.register_all(api, &nv_runtime_register_wire_bridge));

  const auto* wv_ops = static_cast<const NvModWebViewHostOps*>(api->get_host_ops(
      NV_MOD_WEB_VIEW_SERVICE_ID, NV_MOD_WEB_VIEW_SCHEMA_HASH, sizeof(NvModWebViewHostOps)));
  const auto* vid_ops = static_cast<const NvModVideoHostOps*>(api->get_host_ops(
      NV_MOD_VIDEO_SERVICE_ID, NV_MOD_VIDEO_SCHEMA_HASH, sizeof(NvModVideoHostOps)));
  NV_CHECK(wv_ops != nullptr && vid_ops != nullptr);

  NvHybridWebViewCapabilities wv_caps{};
  NV_CHECK(wv_ops->capabilities(wv_ops->host_ctx, kSurfA, &wv_caps) == NV_MOD_OK);
#if !defined(_WIN32)
  NV_CHECK(!wv_caps.supported);
#endif

  NvHybridVideoCapabilities vid_caps{};
  NV_CHECK(vid_ops->capabilities(vid_ops->host_ctx, kSurfA, &vid_caps) == NV_MOD_OK);
#if !defined(_WIN32)
  NV_CHECK(!vid_caps.supported);
#endif

  // Isolated WebView host tests.
  {
    auto reg = nv::webview_windows::create_isolated_registry();
    nv::webview_windows::WinWebViewHost host(reg);

    for (const char* bad : {"javascript:alert(1)", "file:///C:/Windows/win.ini",
                            "data:text/html,x", "//evil.example/a"}) {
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

    const std::string huge_url =
        "https://example.com/" + std::string(nv::webview_cxx::kMaxUrlBytes, 'x');
    {
      hy::WebViewConfig cfg{};
      cfg.initialUrl = huge_url;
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
      NV_CHECK(nv::webview_windows::registry_session_count(reg) == 0u);
    } else {
      const uint32_t sid = host.createSession(kSurfA, ok_cfg);
      NV_CHECK(sid != 0u && nv::webview_windows::registry_session_count(reg) == 1u);
      int32_t wrong_surface = 0;
      try {
        host.closeSession(kSurfB, sid);
      } catch (const h::DirectError& e) {
        wrong_surface = e.code();
      }
      NV_CHECK(wrong_surface == NV_MOD_NOT_FOUND);
      host.onSurfaceTeardown(kSurfA);
      NV_CHECK(nv::webview_windows::registry_session_count(reg) == 0u);
    }
  }

  // Isolated Video host tests.
  {
    auto reg = nv::video_windows::create_isolated_registry();
    nv::video_windows::WinVideoHost host(reg);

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

    {
      hy::VideoPlayerConfig bad_vol{};
      bad_vol.sourceUri = "https://example.com/v.mp4";
      bad_vol.volume = std::numeric_limits<float>::infinity();
      bad_vol.playbackRate = 1.0f;
      int32_t code = 0;
      try {
        (void)host.createSession(kSurfA, bad_vol);
      } catch (const h::DirectError& e) {
        code = e.code();
      }
      NV_CHECK(code == NV_MOD_INVALID_ARG);
    }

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
      NV_CHECK(nv::video_windows::registry_session_count(reg) == 0u);
    } else {
      const uint32_t sid = host.createSession(kSurfA, ok_cfg);
      NV_CHECK(sid != 0u && nv::video_windows::registry_session_count(reg) == 1u);
      int32_t wrong_surface = 0;
      try {
        host.closeSession(kSurfB, sid);
      } catch (const h::DirectError& e) {
        wrong_surface = e.code();
      }
      NV_CHECK(wrong_surface == NV_MOD_NOT_FOUND);
      host.onSurfaceTeardown(kSurfA);
      NV_CHECK(nv::video_windows::registry_session_count(reg) == 0u);
    }
  }

  mods.unregister_all();
  NV_CHECK(api->get_host_ops(NV_MOD_WEB_VIEW_SERVICE_ID, NV_MOD_WEB_VIEW_SCHEMA_HASH,
                             sizeof(NvModWebViewHostOps)) == nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_VIDEO_SERVICE_ID, NV_MOD_VIDEO_SCHEMA_HASH,
                             sizeof(NvModVideoHostOps)) == nullptr);
#endif
}

void test_win_webview_and_video_components_mount_unmount() {
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW && defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
  const auto host_owner = make_host(WinHostConfig{.surface_id = 90u, .width = 400.0f, .height = 300.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);

  NV_CHECK(host.visual_tree().components().find_native_by_key(NV_TABLE_WEB_VIEW_KEY) != nullptr);
  NV_CHECK(host.visual_tree().components().find_native_by_key(NV_TABLE_VIDEO_PLAYER_KEY) != nullptr);

  ScriptedApp app;
  app.w.create(1u);
  app.w.create(2u);
  sized(app.w, 2u, 200.0f, 120.0f);
  app.w.set(2u, NV_TABLE_WEB_VIEW_DESC, NV_TABLE_WEB_VIEW_SESSION_ID, 0u);
  app.w.set_bool(2u, NV_TABLE_WEB_VIEW_DESC, NV_TABLE_WEB_VIEW_SCROLLABLE, true);
  (void)app.w.set_str(2u, NV_TABLE_WEB_VIEW_DESC, NV_TABLE_WEB_VIEW_INITIAL_URL,
                      "https://example.com");

  app.w.create(3u);
  sized(app.w, 3u, 200.0f, 120.0f);
  app.w.set(3u, NV_TABLE_VIDEO_PLAYER_DESC, NV_TABLE_VIDEO_PLAYER_SESSION_ID, 0u);
  app.w.set(3u, NV_TABLE_VIDEO_PLAYER_DESC, NV_TABLE_VIDEO_PLAYER_FIT, NV_VIDEO_RESIZE_MODE_COVER);
  app.w.set_bool(3u, NV_TABLE_VIDEO_PLAYER_DESC, NV_TABLE_VIDEO_PLAYER_CONTROLS, true);
  (void)app.w.set_str(3u, NV_TABLE_VIDEO_PLAYER_DESC, NV_TABLE_VIDEO_PLAYER_INITIAL_SRC,
                      "https://example.com/v.mp4");

  const uint32_t kids[] = {2u, 3u};
  app.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.visual_tree().find(2u) != nullptr);
  NV_CHECK(host.visual_tree().find(3u) != nullptr);

  app.w.set_children(1u, {});
  app.w.remove(2u);
  app.w.remove(3u);
  flush(host);
  NV_CHECK(host.visual_tree().find(2u) == nullptr);
  NV_CHECK(host.visual_tree().find(3u) == nullptr);
#endif
}

}  // namespace

void nv_test_win_webview_video() {
  test_win_webview_and_video_direct_ffi();
  test_win_webview_and_video_components_mount_unmount();
}
