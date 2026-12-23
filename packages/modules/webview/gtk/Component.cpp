// `nv.web_view` GTK4 component: a `GtkSessionViewComponent` mounting a clipping `GtkBox` the
// session's `WebKitWebView` is inserted into.
#include <nv/webview/gtk/component.hpp>

#include <nv/gtk/session_view.hpp>
#include <nv/webview/helpers.hpp>
#include <nv/webview/nv_webview_tables.generated.h>

#include <memory>
#include <utility>

static_assert(NV_TABLE_WEB_VIEW_EVENTS_WORD == 0xFFu,
              "WebView table must carry zero table events (events live on Direct-FFI 0x001B)");

namespace nv::webview_gtk {

namespace {

struct WebViewTraits : nv::gtk::GtkSessionViewContainer {
  using Registry = GtkWebViewRegistry;
  using Row = nv::webview_cxx::WebViewRowState;
  static constexpr uint64_t kTableKey = NV_TABLE_WEB_VIEW_KEY;

  static std::shared_ptr<Registry> shared_registry() { return webview_gtk::shared_registry(); }
  static GtkWidget* mount(View& view) noexcept {
    GtkWidget* box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_widget_set_overflow(box, GTK_OVERFLOW_HIDDEN);
    return track(view, box);
  }
  static bool read_row(const host::SceneReader& scene, const host::TableReader& table,
                       uint32_t index, Row& row) {
    return nv::webview_cxx::read_view_row(scene, table, index, row);
  }
  static bool attach(const std::shared_ptr<Registry>& registry, uint32_t session, GtkWidget* view,
                     const Row& row) noexcept {
    return attach_session_widget(registry, session, view, row.scrollable);
  }
  static void detach(const std::shared_ptr<Registry>& registry, uint32_t session,
                     GtkWidget* view) noexcept {
    detach_session_widget(registry, session, view);
  }
};

}  // namespace

NvWebView::NvWebView(std::shared_ptr<GtkWebViewRegistry> registry)
    : registry_(registry ? std::move(registry) : shared_registry()) {
  container_ = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
  if (container_) {
    g_object_ref_sink(container_);
    gtk_widget_set_overflow(container_, GTK_OVERFLOW_HIDDEN);
  }
}

NvWebView::~NvWebView() {
  detach();
  if (container_) {
    g_object_unref(container_);
    container_ = nullptr;
  }
}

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

std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_webview_component(
    std::shared_ptr<GtkWebViewRegistry> registry) {
  return std::make_unique<nv::gtk::GtkSessionViewComponent<WebViewTraits>>(std::move(registry));
}

}  // namespace nv::webview_gtk
