// GTK4 `nv.button` native-view component runtime tests (`GtkButton`):
//   - real `GtkButton` mount, label / loading text, variant classes (`suggested-action`,
//     `destructive-action`, `flat`), and sensitivity (`disabled` / `loading`)
//   - single-dispatch press via `"clicked"` (`owns_press` prevents duplicate `GtkGestureClick`)
//   - incremental sync on `Visual`, ancestor `Interaction.disabled`, and `nv.button.label` updates
//     (including accessible name freshness)
//   - visual-child deferral (`GtkFixed` child container, stripped variant classes and label)
#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/button/nv_button_tables.generated.h>

#include <string>

namespace {

#if NV_MOD_BUTTON
using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

void test_gtk_button_lifecycle_and_single_press() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kBtn = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kBtn);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(240.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kBtn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(120.0f));
  w.set(kBtn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(38.0f));
  (void)w.set_str(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LABEL, "Save");
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_PRIMARY);
  w.set_events(kBtn, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_PRESS));
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kBtn};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kBtn);
  NV_CHECK(widget != nullptr && GTK_IS_BUTTON(widget));
  NV_CHECK(std::string(gtk_button_get_label(GTK_BUTTON(widget))) == "Save");
  NV_CHECK(gtk_widget_has_css_class(widget, "suggested-action"));
  NV_CHECK(!gtk_widget_has_css_class(widget, "destructive-action"));
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  const auto a11y_initial = host.accessibility_info_for_node_id(kBtn);
  NV_CHECK(a11y_initial.has_value() && a11y_initial->role == GTK_ACCESSIBLE_ROLE_BUTTON &&
           a11y_initial->label == "Save");

  // Single press on `"clicked"` signal (no duplicate gesture dispatch).
  const size_t before_press = app.events.size();
  g_signal_emit_by_name(widget, "clicked");
  size_t press_count = 0u;
  for (size_t i = before_press; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kBtn && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
      ++press_count;
    }
  }
  NV_CHECK(press_count == 1u);

  // Dynamic label & variant update refreshes widget text, CSS class, and accessible label.
  (void)w.set_str(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LABEL, "Delete");
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_DESTRUCTIVE);
  flush(host);
  NV_CHECK(std::string(gtk_button_get_label(GTK_BUTTON(widget))) == "Delete");
  NV_CHECK(gtk_widget_has_css_class(widget, "destructive-action"));
  NV_CHECK(!gtk_widget_has_css_class(widget, "suggested-action"));
  const auto a11y_updated = host.accessibility_info_for_node_id(kBtn);
  NV_CHECK(a11y_updated.has_value() && a11y_updated->label == "Delete");

  // Incremental ancestor `Interaction.disabled` propagates without mutating `nv.button`.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  // Loading state disables sensitivity and updates display text.
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LOADING, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  NV_CHECK(std::string(gtk_button_get_label(GTK_BUTTON(widget))) == "Delete...");
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LOADING, 0u);
  flush(host);

  // Visual child triggers `GtkFixed` child container and strips variant classes.
  text_node(w, kChild, "Custom");
  const uint32_t btn_kids[] = {kChild};
  w.set_children(kBtn, btn_kids);
  flush(host);
  GtkWidget* remounted = host.widget_for_node_id(kBtn);
  NV_CHECK(remounted != nullptr && GTK_IS_BUTTON(remounted));
  GtkWidget* inner = gtk_button_get_child(GTK_BUTTON(remounted));
  NV_CHECK(inner != nullptr && GTK_IS_FIXED(inner));
  NV_CHECK(!gtk_widget_has_css_class(remounted, "destructive-action"));
}
#endif

}  // namespace

void nv_test_gtk_button() {
#if NV_MOD_BUTTON
  test_gtk_button_lifecycle_and_single_press();
#endif
}
