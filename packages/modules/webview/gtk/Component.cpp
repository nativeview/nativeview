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

std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_webview_component(
    std::shared_ptr<GtkWebViewRegistry> registry) {
  return std::make_unique<nv::gtk::GtkSessionViewComponent<WebViewTraits>>(std::move(registry));
}

}  // namespace nv::webview_gtk
