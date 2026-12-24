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

NvWebView::NvWebView(void* host_hwnd, std::shared_ptr<WinWebViewRegistry> registry)
    : registry_(registry ? std::move(registry) : shared_registry()), hwnd_(host_hwnd) {}

NvWebView::~NvWebView() { detach(); }

bool NvWebView::attach(uint32_t session_id, int width, int height, bool visible) noexcept {
  if (session_id == session_id_) {
    if (session_id_ != 0) update_bounds(width, height, visible);
    return session_id_ != 0;
  }
  detach();
  if (session_id == 0 || !hwnd_) return false;
  if (attach_session_hwnd(registry_, session_id, hwnd_, width, height, visible)) {
    session_id_ = session_id;
    return true;
  }
  return false;
}

void NvWebView::update_bounds(int width, int height, bool visible) noexcept {
  if (session_id_ != 0) {
    update_session_bounds(registry_, session_id_, width, height, visible);
  }
}

void NvWebView::detach() noexcept {
  if (session_id_ != 0 && hwnd_) {
    detach_session_hwnd(registry_, session_id_, hwnd_);
  }
  session_id_ = 0;
}

std::unique_ptr<nv::win::WinNativeViewComponent> make_webview_component(
    std::shared_ptr<WinWebViewRegistry> registry) {
  return std::make_unique<nv::win::WinSessionViewComponent<WebViewTraits>>(std::move(registry));
}

}  // namespace nv::webview_windows
