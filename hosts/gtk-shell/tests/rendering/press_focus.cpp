// A press outside of a GTK field ends the edit, as in a browser ([INV:press-focus-conformance]). GTK itself leaves the focus
// where it is until another widget takes it.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_TEXT_INPUT
#include <nv/host/testing/press_focus_scene.hpp>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
using nv::host::testing::PressFocusScene;
using nv::host::testing::RecordedEvent;

struct Form {
  static constexpr bool kFocusesReadOnly = true;
  ScriptedApp app;
  NvGtkHost host{GtkHostConfig{.width = PressFocusScene::kWidth, .height = PressFocusScene::kHeight}};
  GtkWidget* window = nullptr;
  uint8_t pointer_type = NV_POINTER_TYPE_MOUSE;
  uint64_t now_us = 1'000'000u;

  Form() {
    PressFocusScene::build(app.w);
    nv::host_modules::register_component_plugins(host);
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    window = present(host, static_cast<int>(PressFocusScene::kWidth), static_cast<int>(PressFocusScene::kHeight));
    flush();
  }
  ~Form() { gtk_window_destroy(GTK_WINDOW(window)); }

  void flush() {
    ScriptedApp::flush(host);
    spin();
  }
  void focus(uint32_t node) {
    (void)host.set_focused_node(node);
    spin();
    NV_CHECK(host.focused_node_id() == node);
  }
  [[nodiscard]] uint32_t focused() const { return host.focused_node_id(); }
  /// The widget that gets the keys is in the field.
  [[nodiscard]] bool is_editing(uint32_t node) const {
    GtkWidget* field = host.widget_for_node_id(node);
    GtkWidget* keys = gtk_root_get_focus(GTK_ROOT(window));
    return field != nullptr && keys != nullptr && (keys == field || gtk_widget_is_ancestor(keys, field) != FALSE);
  }
  [[nodiscard]] bool has_overlay() const { return host.top_layer_count() > 0u; }
  void sample(NvInteractionEvent event, uint32_t id, uint8_t type, float x, float y, uint64_t ts_us, uint8_t button = 0u) {
    const bool is_down = event == NV_INTERACTION_EVENT_POINTER_DOWN || event == NV_INTERACTION_EVENT_POINTER_MOVE;
    (void)host.dispatch_raw_pointer(event, x, y, id, type, button, is_down ? 1u << (button == 2u ? 1u : 0u) : 0u, nullptr, ts_us);
    spin();
  }
  void press(float x, float y, uint8_t button = 0u) {
    now_us += 1'000'000u;
    sample(NV_INTERACTION_EVENT_POINTER_DOWN, 1u, pointer_type, x, y, now_us, button);
    sample(NV_INTERACTION_EVENT_POINTER_UP, 1u, pointer_type, x, y, now_us + 50'000u, button);
  }
  void touch(NvInteractionEvent event, uint32_t id, float x, float y, uint64_t ms) {
    sample(event, id, NV_POINTER_TYPE_TOUCH, x, y, ms * 1'000u);
  }
};

void expect(bool is_true, const std::string& what) {
  if (!is_true) std::cerr << "press focus: " << what << "\n";
  NV_CHECK(is_true);
}

void test_every_press_on_a_form() {
  for (const uint8_t type : {NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN}) {
    Form form;
    form.pointer_type = type;
    PressFocusScene::check(form.app, form, expect);
    PressFocusScene::check_touch(form, expect);
    PressFocusScene::check_popover(form.app, form, expect);
    PressFocusScene::check_removal(form.app, form, expect);
  }
}

void test_only_the_primary_button_ends_the_edit() {
  Form form;
  const auto empty = PressFocusScene::box(PressFocusScene::kEmpty);
  form.focus(PressFocusScene::kField);
  form.press(empty.mid_x(), empty.mid_y(), 2u);
  NV_CHECK(form.is_editing(PressFocusScene::kField));
}

/// Without a focused element, keys still reach the app: the page gets them.
void test_the_page_has_the_keys_after_an_edit() {
  Form form;
  form.focus(PressFocusScene::kField);
  form.press(PressFocusScene::box(PressFocusScene::kEmpty).mid_x(), PressFocusScene::box(PressFocusScene::kEmpty).mid_y());
  GtkWidget* keys = gtk_root_get_focus(GTK_ROOT(form.window));
  NV_CHECK(keys != nullptr && gtk_widget_is_ancestor(keys, form.host.host_widget()) != FALSE);
  NV_CHECK(form.focused() == 0u);
}

/// The app takes the field away while GTK itself moves the focus, for example with a click on another entry.
void test_a_field_goes_away_while_gtk_moves_the_focus() {
  Form form;
  form.app.on_event = [](ScriptedApp& self, const RecordedEvent& e) {
    if (e.ev.table != NV_TABLE_INTERACTION || e.ev.event != NV_INTERACTION_EVENT_BLUR) return;
    self.w.set_children(PressFocusScene::kRoot, std::vector<uint32_t>{PressFocusScene::kOther});
    self.w.remove(PressFocusScene::kField);
  };
  form.focus(PressFocusScene::kField);
  GtkWidget* other = form.host.widget_for_node_id(PressFocusScene::kOther);
  NV_CHECK(gtk_widget_grab_focus(other) != FALSE);
  NV_CHECK(form.host.widget_for_node_id(PressFocusScene::kField) != nullptr);
  spin();
  NV_CHECK(form.host.widget_for_node_id(PressFocusScene::kField) == nullptr);
  NV_CHECK(form.focused() == PressFocusScene::kOther && form.is_editing(PressFocusScene::kOther));
}

/// The focus of the app around the surface is not ours.
void test_a_field_outside_of_the_surface_keeps_its_focus() {
  Form form;
  GtkWidget* outside = gtk_entry_new();
  GtkWidget* box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
  g_object_ref(form.host.host_widget());
  gtk_window_set_child(GTK_WINDOW(form.window), box);
  gtk_box_append(GTK_BOX(box), outside);
  gtk_box_append(GTK_BOX(box), form.host.host_widget());
  g_object_unref(form.host.host_widget());
  spin();
  NV_CHECK(gtk_widget_grab_focus(outside) != FALSE);
  spin();
  form.press(PressFocusScene::box(PressFocusScene::kEmpty).mid_x(), PressFocusScene::box(PressFocusScene::kEmpty).mid_y());
  GtkWidget* keys = gtk_root_get_focus(GTK_ROOT(form.window));
  NV_CHECK(keys != nullptr && gtk_widget_is_ancestor(keys, outside) != FALSE);
}

}  // namespace
#endif

void nv_test_gtk_press_focus() {
#if NV_MOD_TEXT_INPUT
  test_every_press_on_a_form();
  test_only_the_primary_button_ends_the_edit();
  test_the_page_has_the_keys_after_an_edit();
  test_a_field_goes_away_while_gtk_moves_the_focus();
  test_a_field_outside_of_the_surface_keeps_its_focus();
#endif
}
