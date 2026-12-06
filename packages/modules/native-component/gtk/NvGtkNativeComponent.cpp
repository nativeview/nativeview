// GTK4 toolkit adapter of `nv::native_component::Component`: custom events through
// `NvGtkHost::dispatch_custom`, a CSS-styled `GtkLabel` placeholder, `g_warning` diagnostics.
#include <nv/native_component/gtk/native_component.hpp>

#include <cstdio>
#include <string>

namespace nv::native_component_gtk {
namespace {

using nv::gtk::GtkNativeSyncContext;
using nv::gtk::NvGtkHost;

constexpr const char* kPlaceholderClass = "nv-native-component-placeholder";

std::string css_color(nv::native_component::Rgba8 c) {
  char buf[48];
  std::snprintf(buf, sizeof(buf), "rgba(%u,%u,%u,%.3f)", c.r, c.g, c.b, c.a / 255.0);
  return buf;
}

/// Installs the placeholder style once per display.
void ensure_placeholder_css(GtkWidget* widget) {
  GdkDisplay* display = gtk_widget_get_display(widget);
  if (display == nullptr || g_object_get_data(G_OBJECT(display), kPlaceholderClass) != nullptr) return;
  const std::string css = std::string(".") + kPlaceholderClass + " { background-color: " +
                          css_color(nv::native_component::kPlaceholderFill) + "; border: 1px dashed " +
                          css_color(nv::native_component::kPlaceholderStroke) + "; color: " +
                          css_color(nv::native_component::kPlaceholderStroke) + "; padding: 4px; }";
  GtkCssProvider* provider = gtk_css_provider_new();
  gtk_css_provider_load_from_string(provider, css.c_str());
  gtk_style_context_add_provider_for_display(display, GTK_STYLE_PROVIDER(provider),
                                             GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
  g_object_set_data_full(G_OBJECT(display), kPlaceholderClass, provider, g_object_unref);
}

struct GtkToolkit {
  using Host = NvGtkHost*;
  using Parent = GtkWidget*;
  static Host host(GtkNativeSyncContext& ctx) noexcept { return ctx.host; }
  static Parent parent(GtkNativeSyncContext& ctx) noexcept { return ctx.root_widget; }
  static bool send_event(Host host, uint32_t node_id, std::string_view name, std::span<const uint8_t> data) {
    return host != nullptr && host->dispatch_custom(node_id, name, data);
  }
  static GtkWidget* make_placeholder(GtkNativeSyncContext& ctx, std::string_view label) {
    GtkWidget* w = gtk_label_new(std::string(label).c_str());
    gtk_label_set_wrap(GTK_LABEL(w), TRUE);
    gtk_widget_add_css_class(w, kPlaceholderClass);
    ensure_placeholder_css(ctx.root_widget != nullptr ? ctx.root_widget : w);
    return w;
  }
  static void unmounted(GtkWidget*) noexcept {}  // the host unparents and unrefs it
  static void warn(std::string_view message) noexcept {
    g_warning("%.*s", static_cast<int>(message.size()), message.data());
  }
};

}  // namespace

std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_native_component() {
  return std::make_unique<nv::native_component::Component<GtkWidget*, GtkNativeSyncContext, GtkToolkit>>(registry());
}

}  // namespace nv::native_component_gtk
