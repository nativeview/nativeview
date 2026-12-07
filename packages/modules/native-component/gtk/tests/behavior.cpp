// Live GTK4 host verification of `nv::native_component_gtk`: real `NvGtkHost`, `GtkWidget*`
// factories, `GtkFixed` child container, `GtkLabel` placeholder + CSS class, custom event
// dispatch back to `ScriptedApp`, rename remounting, late registration, and unmount release.
#include <nv/gtk/host.hpp>
#include <nv/native_component/gtk/core.hpp>
#include <nv/native_component/testing/host_suite.hpp>

#include <cstdio>
#include <memory>
#include <string>
#include <string_view>

namespace {

using nv::gtk::NvGtkHost;
namespace nc = nv::native_component;
namespace nct = nv::native_component::testing;

struct GtkFactoryOps {
  bool with_container = false;

  GtkWidget* create_view(GtkWidget*, GtkWidget*& out_container) const {
    GtkWidget* box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    if (with_container) {
      GtkWidget* fixed = gtk_fixed_new();
      gtk_box_append(GTK_BOX(box), fixed);
      out_container = fixed;
    }
    return box;
  }
};

struct GtkDriver {
  using Handle = GtkWidget*;
  using Parent = GtkWidget*;

  NvGtkHost host;

  GtkDriver() { NV_NC_CHECK(host.register_component(nv::native_component_gtk::make_native_component())); }

  nc::Registry<GtkWidget*, GtkWidget*>& registry() { return nv::native_component_gtk::registry(); }

  std::shared_ptr<nct::SpyFactory<GtkWidget*, GtkWidget*, GtkFactoryOps>> make_factory(bool with_child_container) {
    return std::make_shared<nct::SpyFactory<GtkWidget*, GtkWidget*, GtkFactoryOps>>(
        GtkFactoryOps{with_child_container});
  }

  bool attach(nv::host::testing::ScriptedApp&) {
    return host.attach_interface(&nv::host::testing::ScriptedApp::get_interface);
  }

  void flush() {
    (void)host.session().dispatch(nv::host::testing::ScriptedApp::flush_event(host.surface_id()));
    (void)host.pump();
  }

  GtkWidget* view_of(uint32_t node_id) const { return host.widget_for_node_id(node_id); }

  bool supports_child_container() const noexcept { return true; }

  bool child_is_in_container(uint32_t child_id, GtkWidget* container) const {
    GtkWidget* child = host.widget_for_node_id(child_id);
    return child != nullptr && container != nullptr && gtk_widget_get_parent(child) == container;
  }

  bool is_placeholder(uint32_t node_id, std::string_view expected_label) const {
    GtkWidget* w = host.widget_for_node_id(node_id);
    if (w == nullptr || !GTK_IS_LABEL(w)) return false;
    if (!gtk_widget_has_css_class(w, "nv-native-component-placeholder")) return false;
    const char* txt = gtk_label_get_text(GTK_LABEL(w));
    return txt != nullptr && std::string_view(txt) == expected_label;
  }
};

}  // namespace

int main() {
  if (!gtk_init_check()) {
    std::fprintf(stderr, "gtk_native_component_test: no display available; skipping\n");
    return 0;
  }
  {
    GtkDriver driver;
    nct::run_host_suite(driver, "gtk4");
  }
  for (int i = 0; i < 20; ++i) g_main_context_iteration(nullptr, FALSE);
  std::puts("gtk_native_component_test: ok");
  return 0;
}
