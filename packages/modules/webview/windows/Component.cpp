// `nv.web_view` Windows component: a `WinSessionViewComponent` whose child HWND hosts the
// session's WebView2 controller.
#include <nv/webview/windows/component.hpp>

#include <nv/webview/helpers.hpp>
#include <nv/webview/nv_webview_tables.generated.h>
#include <nv/windows/session_view.hpp>

#include <memory>
#include <utility>

namespace nv::webview_windows {

namespace {

struct WebViewTraits {
  using Registry = WinWebViewRegistry;
  using Row = nv::webview_cxx::WebViewRowState;
  static constexpr uint64_t kTableKey = NV_TABLE_WEB_VIEW_KEY;

  static std::shared_ptr<Registry> shared_registry() { return webview_windows::shared_registry(); }
  static bool read_row(const host::SceneReader& scene, const host::TableReader& table,
                       uint32_t index, Row& row) {
    return nv::webview_cxx::read_view_row(scene, table, index, row);
  }
  static bool attach(const std::shared_ptr<Registry>& registry, uint32_t session, void* hwnd,
                     const Row&, const nv::win::WinSessionViewBounds& b) noexcept {
    return attach_session_hwnd(registry, session, hwnd, b.width, b.height, b.visible);
  }
  static void update(const std::shared_ptr<Registry>& registry, uint32_t session, const Row&,
                     const nv::win::WinSessionViewBounds& b) noexcept {
    update_session_bounds(registry, session, b.width, b.height, b.visible);
  }
  static void detach(const std::shared_ptr<Registry>& registry, uint32_t session,
                     void* hwnd) noexcept {
    detach_session_hwnd(registry, session, hwnd);
  }
};

}  // namespace

std::unique_ptr<nv::win::WinNativeViewComponent> make_webview_component(
    std::shared_ptr<WinWebViewRegistry> registry) {
  return std::make_unique<nv::win::WinSessionViewComponent<WebViewTraits>>(std::move(registry));
}

}  // namespace nv::webview_windows
