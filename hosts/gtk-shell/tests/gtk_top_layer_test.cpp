// GTK top-layer contract over the shared `host::testing::TopLayerScene`: portal out of a clipped
// parent, modal inertness (not insensitive: can_target / can_focus off, hidden from a11y), focus
// trap and opener restore, scrim color from the item, keep-alive close / reopen, Escape forwarded
// as a plain key (the runtime's close request, never a host close), and pointer-down light
// dismiss (modal swallows, popover lets through, anchor excluded).
#include "gtk_test_helpers.hpp"
#include "nve_host_modules.generated.h"

#include <gdk/gdkkeysyms.h>

#include <nve/host/testing/top_layer_scene.hpp>

#include <cstdio>

namespace {

using namespace nve::gtk;
using namespace nve::gtk::test;
namespace h = nve::host;
using S = h::testing::TopLayerScene;

bool a11y_hidden(GtkWidget* w, bool hidden) {
  char* err = gtk_test_accessible_check_state(GTK_ACCESSIBLE(w), GTK_ACCESSIBLE_STATE_HIDDEN, hidden ? TRUE : FALSE);
  const bool ok = err == nullptr;
  g_free(err);
  return ok;
}

bool inert(GtkWidget* w) {
  return gtk_widget_get_sensitive(w) && !gtk_widget_get_can_target(w) && !gtk_widget_get_can_focus(w) &&
         a11y_hidden(w, true);
}

bool interactive(GtkWidget* w) {
  return gtk_widget_get_sensitive(w) && gtk_widget_get_can_target(w) && gtk_widget_get_can_focus(w) &&
         a11y_hidden(w, false);
}

size_t key_downs(const ScriptedApp& app, std::string_view key) {
  size_t n = 0u;
  for (const auto& e : app.events) n += e.ev.table == NVE_TABLE_INTERACTION && e.ev.event == NVE_INTERACTION_EVENT_KEY_DOWN && e.key() == key;
  return n;
}

void test_top_layer_contract() {
  ScriptedApp app;
  S::mount(app.w);
  NveGtkHost host;
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 640, 420);
  flush(host);

  // Closed: realized (keep-alive), nested in its scene parent and hidden.
  GtkWidget* modal_w = host.widget_for_node_id(S::kModal);
  GtkWidget* field_w = host.widget_for_node_id(S::kField);
  NVE_CHECK(modal_w != nullptr && field_w != nullptr && gtk_widget_get_parent(modal_w) != nullptr);
  NVE_CHECK(!gtk_widget_is_visible(modal_w) && !gtk_widget_is_visible(field_w));
  NVE_CHECK(!host.has_open_modal_overlay() && interactive(host.viewport_widget()));
  NVE_CHECK(host.set_focused_node(S::kTrigger));

  // Open the modal: portal into the top layer, scrim with the item's color, inert background,
  // focus trapped inside.
  S::set_modal(app.w, S::kModalOpen);
  flush(host);
  NVE_CHECK(host.widget_for_node_id(S::kModal) == modal_w && gtk_widget_get_parent(modal_w) == host.overlay_layer_widget());
  NVE_CHECK(host.has_open_modal_overlay() && host.is_background_inert() && inert(host.viewport_widget()));
  const auto scrim = host.scrim_color(0u);
  NVE_CHECK(scrim.has_value() && scrim->b == 0xFFu && scrim->a == 0x80u && scrim->r == 0u);
  NVE_CHECK(host.focused_node_id() == S::kModalBtn);
  // Tab cycles inside the modal (button -> field -> button), never into the inert content.
  NVE_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NVE_CHECK(host.focused_node_id() == S::kField);
  NVE_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NVE_CHECK(host.focused_node_id() == S::kModalBtn);

  // Escape is forwarded as a plain key; without CLOSE_ON_ESCAPE the modal owns and swallows it.
  app.events.clear();
  (void)host.handle_gdk_key(true, GDK_KEY_Escape, 0u, static_cast<GdkModifierType>(0));
  NVE_CHECK(key_downs(app, "Escape") == 1u && app.close_count() == 0u);
  // With CLOSE_ON_ESCAPE the runtime (not the host) closes it: exactly one close.
  S::set_modal(app.w, S::kModalOpen | NVE_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  flush(host);
  app.events.clear();
  (void)host.handle_gdk_key(true, GDK_KEY_Escape, 0u, static_cast<GdkModifierType>(0));
  NVE_CHECK(key_downs(app, "Escape") == 1u && app.close_count(S::kModal) == 1u && app.close_count() == 1u);

  // Pointer down on the backdrop: light-dismisses the modal and swallows the press.
  spin();
  app.events.clear();
  NVE_CHECK(host.press_top_layer(630.0f, 410.0f));  // the backdrop corner
  NVE_CHECK(app.close_count(S::kModal) == 1u && app.count(NVE_INTERACTION_EVENT_PRESS) == 0u);

  // Close: view kept alive, nested in its scene parent and hidden, background interactive again,
  // focus back to the opener.
  S::set_modal(app.w, 0u);
  flush(host);
  NVE_CHECK(host.widget_for_node_id(S::kModal) == modal_w && gtk_widget_get_parent(modal_w) != nullptr);
  NVE_CHECK(gtk_widget_get_parent(modal_w) != host.overlay_layer_widget() && !gtk_widget_is_visible(modal_w));
  NVE_CHECK(host.widget_for_node_id(S::kField) == field_w);
  NVE_CHECK(!host.has_open_modal_overlay() && !host.is_background_inert() && interactive(host.viewport_widget()));
  NVE_CHECK(host.focused_node_id() == S::kTrigger);
  NVE_CHECK(!host.scrim_color(0u).has_value());

  // Reopen: the very same widgets come back.
  S::set_modal(app.w, S::kModalOpen);
  flush(host);
  NVE_CHECK(host.widget_for_node_id(S::kField) == field_w && gtk_widget_get_parent(modal_w) == host.overlay_layer_widget());
  S::set_modal(app.w, 0u);
  flush(host);

  // Popover light dismiss: a press outside closes it and goes through; a press on its anchor does not.
  S::set_popover(app.w, NVE_OVERLAY_FLAGS_OPEN | NVE_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  NVE_CHECK(host.top_layer_count() == 1u && !host.is_background_inert() && !host.scrim_color(0u).has_value());
  NVE_CHECK(!inert(host.widget_for_node_id(S::kPopover)) && gtk_widget_get_can_target(host.widget_for_node_id(S::kPopover)));
  spin();
  app.events.clear();
  NVE_CHECK(!host.press_top_layer(10.0f, 10.0f));  // the trigger's box: its anchor
  NVE_CHECK(app.close_count() == 0u);
  NVE_CHECK(!host.press_top_layer(95.0f, 55.0f));  // inside the clip, off the trigger
  NVE_CHECK(app.close_count(S::kPopover) == 1u);
  gtk_window_destroy(GTK_WINDOW(window));
}

void test_modal_focus_contract() {
  ScriptedApp app;
  S::mount(app.w);
  S::mount_nested(app.w);
  NveGtkHost host;
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 640, 420);
  flush(host);
  const char* failed = S::modal_focus_contract(
      app.w, [&] { flush(host); }, [&] { return host.focused_node_id(); },
      [&](uint32_t node) { (void)host.set_focused_node(node); });
  if (failed != nullptr) std::fprintf(stderr, "gtk modal focus contract: %s\n", failed);
  NVE_CHECK(failed == nullptr);
  gtk_window_destroy(GTK_WINDOW(window));
}

}  // namespace

void nve_test_gtk_top_layer() {
  test_top_layer_contract();
  test_modal_focus_contract();
}
