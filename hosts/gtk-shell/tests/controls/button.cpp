// GTK4 `nv.button` native-view component runtime tests (`GtkButton`):
//   - real `GtkButton` mount, label / loading text, variant classes (`suggested-action`,
//     `destructive-action`, `flat`), and sensitivity (`disabled` / `loading`)
//   - single-dispatch press via `"clicked"` (`owns_press` prevents duplicate `GtkGestureClick`)
//   - incremental sync on `Visual`, ancestor `Interaction.disabled`, and `nv.button.label` updates
//     (including accessible name freshness)
//   - visual-child deferral (`GtkFixed` child container, stripped variant classes and label)
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/button/nv_button_tables.generated.h>

#include <gdk/gdkkeysyms.h>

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
  NV_CHECK(std::string(gtk_button_get_label(GTK_BUTTON(widget))) == "\xE2\x80\xA6");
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

void test_gtk_pressable_semantics_input_and_disabled() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kPress = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kTabPress = 5u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kPress);
  w.create(kTabPress);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(280.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(120.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

  w.set(kPress, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(140.0f));
  w.set(kPress, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(40.0f));
  w.set(kPress, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(37, 99, 235));
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_ROLE, NV_BUTTON_ROLE_BUTTON);
  w.set_events(kPress, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_PRESS));
  text_node(w, kChild, "Press Me");
  const uint32_t press_kids[] = {kChild};
  w.set_children(kPress, press_kids);

  // Pressable with explicit ARIA role (Tab) must preserve its explicit role instead of Button.
  w.set(kTabPress, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(100.0f));
  w.set(kTabPress, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(32.0f));
  w.set(kTabPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_ROLE, NV_BUTTON_ROLE_BUTTON);
  w.set(kTabPress, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_TAB);
  (void)w.set_str(kTabPress, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Overview");
  w.set_events(kTabPress, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_PRESS));

  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kPress, kTabPress};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto count_presses = [&](size_t from, uint32_t node_id) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == node_id && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
        ++n;
      }
    }
    return n;
  };

  // Unstyled child-hosting GtkFixed (not GtkButton), preserves child widget & default Button role.
  GtkWidget* pw = host.widget_for_node_id(kPress);
  NV_CHECK(pw != nullptr && GTK_IS_FIXED(pw) && !GTK_IS_BUTTON(pw));
  NV_CHECK(gtk_widget_get_sensitive(pw) == TRUE);
  NV_CHECK(gtk_widget_get_focusable(pw) == TRUE);
  GtkWidget* cw = host.widget_for_node_id(kChild);
  NV_CHECK(cw != nullptr && gtk_widget_get_parent(cw) == pw);

  const auto a11y_press = host.accessibility_info_for_node_id(kPress);
  NV_CHECK(a11y_press.has_value() && a11y_press->role == GTK_ACCESSIBLE_ROLE_BUTTON &&
           !a11y_press->disabled && !a11y_press->busy);
  const auto a11y_tab = host.accessibility_info_for_node_id(kTabPress);
  NV_CHECK(a11y_tab.has_value() && a11y_tab->role == GTK_ACCESSIBLE_ROLE_TAB && a11y_tab->label == "Overview");

  // Pointer activation (raw pointer DOWN + UP) dispatches Press once.
  size_t ev0 = app.events.size();
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u,
                                  nullptr, 1000u);
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u,
                                  nullptr, 2000u);
  NV_CHECK(count_presses(ev0, kPress) == 1u);

  // Focus + Enter and Space keyboard activation.
  NV_CHECK(host.set_focused_node(kPress));
  ev0 = app.events.size();
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Return, 0u, GdkModifierType(0)));
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_space, 0u, GdkModifierType(0)));
  NV_CHECK(count_presses(ev0, kPress) == 2u);

  // Pressable.disabled (without Interaction.disabled) blocks focus, pointer, and keyboard activation.
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(pw) == FALSE);
  NV_CHECK(gtk_widget_get_focusable(pw) == FALSE);
  const auto a11y_dis = host.accessibility_info_for_node_id(kPress);
  NV_CHECK(a11y_dis.has_value() && a11y_dis->disabled && !a11y_dis->busy);
  NV_CHECK(!host.set_focused_node(kPress));
  ev0 = app.events.size();
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u,
                                  nullptr, 3000u);
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u,
                                  nullptr, 4000u);
  (void)host.handle_gdk_key(true, GDK_KEY_Return, 0u, GdkModifierType(0));
  NV_CHECK(count_presses(ev0, kPress) == 0u);

  // Loading sets busy + disabled and blocks presses; clearing restores focus + activation.
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_DISABLED, 0u);
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_LOADING, 1u);
  flush(host);
  const auto a11y_load = host.accessibility_info_for_node_id(kPress);
  NV_CHECK(a11y_load.has_value() && a11y_load->disabled && a11y_load->busy);
  NV_CHECK(gtk_widget_get_sensitive(pw) == FALSE);
  ev0 = app.events.size();
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u,
                                  nullptr, 5000u);
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u,
                                  nullptr, 6000u);
  NV_CHECK(count_presses(ev0, kPress) == 0u);

  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_LOADING, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(pw) == TRUE);

  // Ancestor Interaction.disabled propagates without mutating nv.pressable.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(pw) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(pw) == TRUE);
}
#endif

}  // namespace

void nv_test_gtk_button() {
#if NV_MOD_BUTTON
  test_gtk_button_lifecycle_and_single_press();
  test_gtk_pressable_semantics_input_and_disabled();
#endif
}
