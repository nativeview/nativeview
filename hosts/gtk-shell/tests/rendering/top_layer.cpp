// GTK top-layer contract over the shared `host::testing::TopLayerScene`: portal out of a clipped
// parent, modal inertness (not insensitive: can_target / can_focus off, hidden from a11y), focus
// trap and opener restore, scrim color from the item, keep-alive close / reopen, Escape forwarded
// as a plain key (the runtime's close request, never a host close), and pointer-down light
// dismiss (modal swallows, popover lets through, anchor excluded).
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <gdk/gdkkeysyms.h>

#include <nv/host/testing/top_layer_scene.hpp>

#include <cstdio>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;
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
  for (const auto& e : app.events) n += e.ev.table == NV_TABLE_INTERACTION && e.ev.event == NV_INTERACTION_EVENT_KEY_DOWN && e.key() == key;
  return n;
}

void test_top_layer_contract() {
  ScriptedApp app;
  S::mount(app.w);
  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 640, 420);
  flush(host);

  // Closed: realized (keep-alive), nested in its scene parent and hidden.
  GtkWidget* modal_w = host.widget_for_node_id(S::kModal);
  GtkWidget* field_w = host.widget_for_node_id(S::kField);
  NV_CHECK(modal_w != nullptr && field_w != nullptr && gtk_widget_get_parent(modal_w) != nullptr);
  NV_CHECK(!gtk_widget_is_visible(modal_w) && !gtk_widget_is_visible(field_w));
  NV_CHECK(!host.has_open_modal_overlay() && interactive(host.viewport_widget()));
  NV_CHECK(host.set_focused_node(S::kTrigger));

  // Open the modal: portal into the top layer, scrim with the item's color, inert background,
  // focus trapped inside.
  S::set_modal(app.w, S::kModalOpen);
  flush(host);
  NV_CHECK(host.widget_for_node_id(S::kModal) == modal_w && gtk_widget_get_parent(modal_w) == host.overlay_layer_widget());
  NV_CHECK(host.has_open_modal_overlay() && host.is_background_inert() && inert(host.viewport_widget()));
  const auto scrim = host.scrim_color(0u);
  NV_CHECK(scrim.has_value() && scrim->b == 0xFFu && scrim->a == 0x80u && scrim->r == 0u);
  NV_CHECK(host.focused_node_id() == S::kModalBtn);
  // Tab cycles inside the modal (button -> field -> button), never into the inert content.
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == S::kField);
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == S::kModalBtn);

  // Escape is forwarded as a plain key; without CLOSE_ON_ESCAPE the modal owns and swallows it.
  app.events.clear();
  (void)host.handle_gdk_key(true, GDK_KEY_Escape, 0u, static_cast<GdkModifierType>(0));
  NV_CHECK(key_downs(app, "Escape") == 1u && app.close_count() == 0u);
  // With CLOSE_ON_ESCAPE the runtime (not the host) closes it: exactly one close.
  S::set_modal(app.w, S::kModalOpen | NV_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  flush(host);
  app.events.clear();
  (void)host.handle_gdk_key(true, GDK_KEY_Escape, 0u, static_cast<GdkModifierType>(0));
  NV_CHECK(key_downs(app, "Escape") == 1u && app.close_count(S::kModal) == 1u && app.close_count() == 1u);

  // Pointer down on the backdrop: light-dismisses the modal and swallows the press.
  spin();
  app.events.clear();
  NV_CHECK(host.press_top_layer(630.0f, 410.0f));  // the backdrop corner
  NV_CHECK(app.close_count(S::kModal) == 1u && app.count(NV_INTERACTION_EVENT_PRESS) == 0u);

  // Close: view kept alive, nested in its scene parent and hidden, background interactive again,
  // focus back to the opener.
  S::set_modal(app.w, 0u);
  flush(host);
  NV_CHECK(host.widget_for_node_id(S::kModal) == modal_w && gtk_widget_get_parent(modal_w) != nullptr);
  NV_CHECK(gtk_widget_get_parent(modal_w) != host.overlay_layer_widget() && !gtk_widget_is_visible(modal_w));
  NV_CHECK(host.widget_for_node_id(S::kField) == field_w);
  NV_CHECK(!host.has_open_modal_overlay() && !host.is_background_inert() && interactive(host.viewport_widget()));
  NV_CHECK(host.focused_node_id() == S::kTrigger);
  NV_CHECK(!host.scrim_color(0u).has_value());

  // Reopen: the very same widgets come back.
  S::set_modal(app.w, S::kModalOpen);
  flush(host);
  NV_CHECK(host.widget_for_node_id(S::kField) == field_w && gtk_widget_get_parent(modal_w) == host.overlay_layer_widget());
  S::set_modal(app.w, 0u);
  flush(host);

  // Popover light dismiss: a press outside closes it and goes through; a press on its anchor does not.
  S::set_popover(app.w, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  NV_CHECK(host.top_layer_count() == 1u && !host.is_background_inert() && !host.scrim_color(0u).has_value());
  NV_CHECK(!inert(host.widget_for_node_id(S::kPopover)) && gtk_widget_get_can_target(host.widget_for_node_id(S::kPopover)));
  // Picking reads allocations, which the popover gets with the next frame.
  gtk_test_widget_wait_for_draw(host.host_widget());
  app.events.clear();
  if (host.press_top_layer(10.0f, 10.0f) || app.close_count() != 0u) {  // the trigger's box: its anchor
    GtkWidget* const picked = gtk_widget_pick(host.host_widget(), 10.0, 10.0, GTK_PICK_DEFAULT);
    for (GtkWidget* at : {picked, host.widget_for_node_id(S::kTrigger)}) {
      std::fprintf(stderr, "%s:\n", at == picked ? "picked at 10,10" : "trigger");
      for (; at != nullptr; at = gtk_widget_get_parent(at)) {
        graphene_point_t in = GRAPHENE_POINT_INIT_ZERO;
        const graphene_point_t press = GRAPHENE_POINT_INIT(10.0f, 10.0f);
        const bool mapped = gtk_widget_compute_point(host.host_widget(), at, &press, &in);
        std::fprintf(stderr, "  %s %p %dx%d target=%d visible=%d mapped=%d press=%s%g,%g contains=%d\n",
                     G_OBJECT_TYPE_NAME(at), static_cast<void*>(at), gtk_widget_get_width(at), gtk_widget_get_height(at),
                     gtk_widget_get_can_target(at), gtk_widget_get_visible(at), gtk_widget_get_mapped(at),
                     mapped ? "" : "unmapped ", double(in.x), double(in.y), gtk_widget_contains(at, in.x, in.y));
      }
    }
  }
  NV_CHECK(app.close_count() == 0u);
  NV_CHECK(!host.press_top_layer(95.0f, 55.0f));  // inside the clip, off the trigger
  NV_CHECK(app.close_count(S::kPopover) == 1u);
  gtk_window_destroy(GTK_WINDOW(window));
}

graphene_point_t fixed_map(GtkWidget* layer, GtkWidget* child, float x, float y) {
  const graphene_point_t in = GRAPHENE_POINT_INIT(x, y);
  graphene_point_t out = in;
  gsk_transform_transform_point(gtk_fixed_get_child_transform(GTK_FIXED(layer), child), &in, &out);
  return out;
}

// An already-open overlay root repaints a changed `nv.transform` at its viewport-space top-layer
// origin (the overlay list, and so `set_top_layers`, is unchanged).
void test_open_overlay_transform_updates() {
  ScriptedApp app;
  S::mount(app.w);
  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 640, 420);
  S::set_modal(app.w, S::kModalOpen);
  flush(host);
  GtkWidget* layer = host.overlay_layer_widget();
  GtkWidget* modal_w = host.widget_for_node_id(S::kModal);
  NV_CHECK(gtk_widget_get_parent(modal_w) == layer);
  const graphene_point_t at = fixed_map(layer, modal_w, 0.0f, 0.0f);
  float tx = -1.0f, ty = -1.0f;
  gsk_transform_to_translate(gtk_fixed_get_child_transform(GTK_FIXED(layer), modal_w), &tx, &ty);
  NV_CHECK(tx == at.x && ty == at.y);

  // rotate(180deg) about the 200x120 box's center: its top-left corner lands bottom-right.
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 180.0f);
  flush(host);
  const graphene_point_t corner = fixed_map(layer, modal_w, 0.0f, 0.0f);
  NV_CHECK(approx(corner.x, at.x + 200.0f, 0.01) && approx(corner.y, at.y + 120.0f, 0.01));
  const graphene_point_t center = fixed_map(layer, modal_w, 100.0f, 60.0f);
  NV_CHECK(approx(center.x, at.x + 100.0f, 0.01) && approx(center.y, at.y + 60.0f, 0.01));

  // translate + scale animate in place too, and identity restores the plain origin.
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f);
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_Y, 16.0f);
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 0.5f);
  flush(host);
  const graphene_point_t moved = fixed_map(layer, modal_w, 0.0f, 0.0f);
  NV_CHECK(approx(moved.x, at.x + 50.0f, 0.01) && approx(moved.y, at.y + 16.0f, 0.01));
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_Y, 0.0f);
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 1.0f);
  flush(host);
  const graphene_point_t back = fixed_map(layer, modal_w, 0.0f, 0.0f);
  NV_CHECK(back.x == at.x && back.y == at.y);
  gtk_window_destroy(GTK_WINDOW(window));
}

}  // namespace

void nv_test_gtk_top_layer() {
  test_top_layer_contract();
  test_open_overlay_transform_updates();
}
