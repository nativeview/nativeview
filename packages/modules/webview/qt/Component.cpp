// `nv.web_view` Qt 6 Widgets component: a `QtSessionViewComponent` whose container hosts the
// session's `QWebEngineView`.
#include <nv/webview/qt/component.hpp>

#include <nv/qt/session_view.hpp>
#include <nv/webview/helpers.hpp>
#include <nv/webview/nv_webview_tables.generated.h>

#include <memory>
#include <utility>

namespace nv::webview_qt {

namespace {

struct WebViewTraits : nv::qt::QtSessionViewContainer {
  using Registry = QtWebViewRegistry;
  using Row = nv::webview_cxx::WebViewRowState;
  static constexpr uint64_t kTableKey = NV_TABLE_WEB_VIEW_KEY;

  static std::shared_ptr<Registry> shared_registry() { return webview_qt::shared_registry(); }
  static bool read_row(const host::SceneReader& scene, const host::TableReader& table,
                       uint32_t index, Row& row) {
    return nv::webview_cxx::read_view_row(scene, table, index, row);
  }
  static bool attach(const std::shared_ptr<Registry>& registry, uint32_t session, QWidget* view,
                     const Row& row) noexcept {
    return attach_session_widget(registry, session, view, row.scrollable);
  }
  static void detach(const std::shared_ptr<Registry>& registry, uint32_t session,
                     QWidget* view) noexcept {
    detach_session_widget(registry, session, view);
  }
};

}  // namespace

NvWebView::NvWebView(QWidget* container, std::shared_ptr<QtWebViewRegistry> registry)
    : registry_(registry ? std::move(registry) : shared_registry()), container_(container) {}

NvWebView::~NvWebView() { detach(); }

bool NvWebView::attach(uint32_t session_id, bool scrollable) noexcept {
  if (session_id != session_id_) detach();
  if (session_id == 0 || !container_) return false;
  if (attach_session_widget(registry_, session_id, container_, scrollable)) {
    session_id_ = session_id;
    return true;
  }
  return false;
}

void NvWebView::detach() noexcept {
  if (session_id_ != 0 && container_) {
    detach_session_widget(registry_, session_id_, container_);
  }
  session_id_ = 0;
}

std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_webview_component(
    std::shared_ptr<QtWebViewRegistry> registry) {
  return std::make_unique<nv::qt::QtSessionViewComponent<WebViewTraits>>(std::move(registry));
}

}  // namespace nv::webview_qt
