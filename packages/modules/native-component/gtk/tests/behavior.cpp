// Live GTK4 host verification of `nv::native_component_gtk`: real `NvGtkHost`, `GtkWidget*`
// factories, `GtkFixed` child container, `GtkLabel` placeholder + CSS class, custom event
// dispatch back to `ScriptedApp`, rename remounting, late registration, and unmount release.
#include <nv/gtk/host.hpp>
#include <nv/native_component/gtk/core.hpp>
#include <nv/native_component/testing/host_suite.hpp>
#include <nv/native_component/testing/rating_card_codec.hpp>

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

class RatingCardGtkFactory final : public nc::Factory<GtkWidget*, GtkWidget*> {
 public:
  GtkWidget* create(GtkWidget*, std::span<const uint8_t> props, nc::Emit emit_fn) override {
    last_emit = std::move(emit_fn);
    GtkWidget* box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    const auto decoded = nct::decode_rating_card_props(props);
    GtkWidget* label = gtk_label_new(nct::format_rating_card_summary(decoded).c_str());
    GtkWidget* container = gtk_fixed_new();
    gtk_box_append(GTK_BOX(box), label);
    gtk_box_append(GTK_BOX(box), container);
    last_label = label;
    last_container = container;
    last_view = box;
    return box;
  }

  void update(GtkWidget* view, std::span<const uint8_t> props) override {
    if (view == last_view && last_label != nullptr) {
      const auto decoded = nct::decode_rating_card_props(props);
      gtk_label_set_text(GTK_LABEL(last_label), nct::format_rating_card_summary(decoded).c_str());
    }
  }

  GtkWidget* child_container(GtkWidget* view) const noexcept override {
    return view == last_view ? last_container : nullptr;
  }

  nc::Emit last_emit;
  GtkWidget* last_view = nullptr;
  GtkWidget* last_label = nullptr;
  GtkWidget* last_container = nullptr;
};

void test_rating_card_dogfood_factory() {
  GtkDriver driver;
  auto factory = std::make_shared<RatingCardGtkFactory>();
  driver.registry().add(std::string(nct::kRatingCardComponent), factory);

  constexpr uint32_t kCard = 20u;
  constexpr uint32_t kChild = 21u;
  const auto p1 = nc::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Release Readiness", 3, 5, true, "detailed", 0xFF0B9EF5u, 1.0}));
  const auto p2 = nc::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Audio Engine Latency", 4, 5, false, "compact", 0xFF81B910u, 0.55}));

  nv::host::testing::ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kCard);
  w.create(kChild);
  nct::size_box(w, 1u, 320.0f, 200.0f);
  nct::size_box(w, kCard, 280.0f, 120.0f);
  nct::size_box(w, kChild, 80.0f, 20.0f);
  w.define_resource(10u, nc::kPropsKind, p1);
  nct::set_component_row(w, kCard, nct::kRatingCardComponent, 10u);
  const uint32_t root_kids[] = {kCard};
  const uint32_t card_kids[] = {kChild};
  w.set_children(1u, root_kids);
  w.set_children(kCard, card_kids);

  NV_NC_CHECK(driver.attach(app));
  NV_NC_CHECK(factory->last_label != nullptr);
  NV_NC_CHECK(std::string_view(gtk_label_get_text(GTK_LABEL(factory->last_label))) ==
              "Release Readiness [3/5] detailed interactive accent=ff0b9ef5 opacity=1.00");
  NV_NC_CHECK(driver.child_is_in_container(kChild, factory->last_container));

  w.define_resource(11u, nc::kPropsKind, p2);
  nct::set_component_row(w, kCard, nct::kRatingCardComponent, 11u);
  driver.flush();
  NV_NC_CHECK(std::string_view(gtk_label_get_text(GTK_LABEL(factory->last_label))) ==
              "Audio Engine Latency [4/5] compact readonly accent=ff81b910 opacity=0.55");

  const size_t before = app.events.size();
  const auto ev_bytes = nct::encode_rate_event(5, 4, "gtk4");
  (void)factory->last_emit("onRate", ev_bytes);
  (void)factory->last_emit("onReset", {});
  NV_NC_CHECK(app.events.size() == before + 2u);
  NV_NC_CHECK(app.events[before].ev.node == kCard && app.events[before].custom_name() == "onRate");
  const auto decoded = nct::decode_rate_event(app.events[before].custom_data());
  NV_NC_CHECK(decoded.has_value() && decoded->rating == 5 && decoded->previous_rating == 4 &&
              decoded->source == "gtk4");
  NV_NC_CHECK(app.events[before + 1u].ev.node == kCard && app.events[before + 1u].custom_name() == "onReset" &&
              app.events[before + 1u].custom_data().empty());
}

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
  test_rating_card_dogfood_factory();
  for (int i = 0; i < 20; ++i) g_main_context_iteration(nullptr, FALSE);
  std::puts("gtk_native_component_test: ok");
  return 0;
}
