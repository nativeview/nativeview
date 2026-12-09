// GTK4 `nv.checkbox` (`GtkCheckButton`) and `nv.slider` (`GtkScale`) native-view runtime tests:
//   - real `GtkCheckButton` mount, tri-state (`Unchecked`/`Checked`/`Indeterminate`) sync with 0
//     spurious presses, controlled snapback on `"toggled"`, raw pointer-release dedup, a11y
//     role/label/checked freshness, ancestor `Interaction.disabled`, and `GtkFixed` child deferral
//   - real `GtkScale` mount, horizontal/vertical orientation & inversion, programmatic range/value
//     sync (0 spurious events), `value-changed` -> `NV_SLIDER_EVENT_CHANGE` (`f32` bits in payload[0]),
//     drag release -> `NV_SLIDER_EVENT_COMMIT`, a11y range/orientation, disabled, and child deferral
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>

#include <cmath>
#include <string>

namespace {

#if NV_MOD_CHECKBOX || NV_MOD_SLIDER
using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;
#endif

#if NV_MOD_CHECKBOX
void test_gtk_checkbox_native_widget() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kCb = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kCb);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(240.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kCb, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(140.0f));
  w.set(kCb, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(32.0f));
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_UNCHECKED);
  (void)w.set_str(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_LABEL, "Accept terms");
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_TINT, h::rgba(37, 99, 235));
  w.set_events(kCb, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_PRESS));
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kCb};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kCb);
  NV_CHECK(widget != nullptr && GTK_IS_CHECK_BUTTON(widget));
  GtkCheckButton* cb = GTK_CHECK_BUTTON(widget);
  NV_CHECK(gtk_check_button_get_active(cb) == FALSE);
  NV_CHECK(gtk_check_button_get_inconsistent(cb) == FALSE);
  NV_CHECK(std::string(gtk_check_button_get_label(cb)) == "Accept terms");
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  const auto a11y0 = host.accessibility_info_for_node_id(kCb);
  NV_CHECK(a11y0.has_value() && a11y0->role == GTK_ACCESSIBLE_ROLE_CHECKBOX && a11y0->label == "Accept terms" &&
           a11y0->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_FALSE));

  // Programmatic tri-state sync (`Checked` then `Indeterminate`) without spurious presses.
  const size_t before_sync = app.events.size();
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED);
  flush(host);
  NV_CHECK(gtk_check_button_get_active(cb) == TRUE && gtk_check_button_get_inconsistent(cb) == FALSE);
  NV_CHECK(app.events.size() == before_sync);
  NV_CHECK(host.accessibility_info_for_node_id(kCb)->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE));

  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_INDETERMINATE);
  flush(host);
  NV_CHECK(gtk_check_button_get_active(cb) == FALSE && gtk_check_button_get_inconsistent(cb) == TRUE);
  NV_CHECK(app.events.size() == before_sync);
  NV_CHECK(host.accessibility_info_for_node_id(kCb)->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_MIXED));

  const auto count_presses = [&](size_t from) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kCb && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
        ++n;
      }
    }
    return n;
  };

  // Controlled snapback: toggling in GTK dispatches 1 Press and reconciles active/inconsistent back to Rust state.
  const size_t before_toggle = app.events.size();
  gtk_check_button_set_active(cb, TRUE);
  NV_CHECK(count_presses(before_toggle) == 1u);
  NV_CHECK(gtk_check_button_get_active(cb) == FALSE && gtk_check_button_get_inconsistent(cb) == TRUE);

  // Raw pointer-release dedup: raw press+release dispatches Press once, subsequent toggled consumes dedup flag.
  const size_t before_raw = app.events.size();
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 20.0f, 14.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u,
                                  nullptr, 1000u);
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, 20.0f, 14.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u,
                                  nullptr, 2000u);
  gtk_check_button_set_active(cb, TRUE);
  NV_CHECK(count_presses(before_raw) == 1u);
  NV_CHECK(gtk_check_button_get_active(cb) == FALSE && gtk_check_button_get_inconsistent(cb) == TRUE);

  // Ancestor & direct disabled propagation.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  const size_t before_dis = app.events.size();
  gtk_check_button_set_active(cb, TRUE);
  NV_CHECK(count_presses(before_dis) == 0u);
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_DISABLED, 0u);
  flush(host);

  // RTL layout direction propagates to `GtkCheckButton`.
  w.set(kCb, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  flush(host);
  NV_CHECK(gtk_widget_get_direction(widget) == GTK_TEXT_DIR_RTL);
  w.set(kCb, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_LTR);
  flush(host);
  NV_CHECK(gtk_widget_get_direction(widget) == GTK_TEXT_DIR_LTR);

  // Child deferral remounts to `GtkFixed`; `display: none` restores `GtkCheckButton`.
  text_node(w, kChild, "Custom");
  const uint32_t cb_kids[] = {kChild};
  w.set_children(kCb, cb_kids);
  flush(host);
  NV_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kCb)));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(GTK_IS_CHECK_BUTTON(host.widget_for_node_id(kCb)));
}
#endif

#if NV_MOD_SLIDER
void test_gtk_slider_native_scale() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSl = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kSl);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(240.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kSl, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(160.0f));
  w.set(kSl, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(28.0f));
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 20.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_STEP, 5.0f);
  (void)w.set_str(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_LABEL, "Volume");
  w.set(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_TINT, h::rgba(37, 99, 235));
  w.set_events(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_EVENTS_WORD,
               NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kSl};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kSl);
  NV_CHECK(widget != nullptr && GTK_IS_SCALE(widget));
  NV_CHECK(gtk_scale_get_draw_value(GTK_SCALE(widget)) == FALSE);
  NV_CHECK(gtk_orientable_get_orientation(GTK_ORIENTABLE(widget)) == GTK_ORIENTATION_HORIZONTAL);
  NV_CHECK(std::fabs(gtk_range_get_value(GTK_RANGE(widget)) - 20.0) < 1e-4);

  const auto a11y0 = host.accessibility_info_for_node_id(kSl);
  NV_CHECK(a11y0.has_value() && a11y0->role == GTK_ACCESSIBLE_ROLE_SLIDER && a11y0->label == "Volume" &&
           std::fabs(a11y0->value_min - 0.0f) < 1e-4f && std::fabs(a11y0->value_max - 100.0f) < 1e-4f &&
           std::fabs(a11y0->value_now - 20.0f) < 1e-4f &&
           a11y0->orientation == static_cast<uint8_t>(NV_ARIA_ORIENTATION_HORIZONTAL));

  // Programmatic value sync updates GtkScale without emitting Change/Commit.
  const size_t before_sync = app.events.size();
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 50.0f);
  flush(host);
  NV_CHECK(std::fabs(gtk_range_get_value(GTK_RANGE(widget)) - 50.0) < 1e-4);
  NV_CHECK(app.events.size() == before_sync);

  // User range update quantizes `63.0` -> `65.0` (step 5), emits exactly 1 `NV_SLIDER_EVENT_CHANGE` with IEEE-754 bits,
  // and snaps `GtkScale` back to Rust's controlled `50.0` without re-emitting a spurious `CHANGE` on `EMISSION_RESTART`.
  const size_t before_change = app.events.size();
  gtk_range_set_value(GTK_RANGE(widget), 63.0);
  size_t change_count = 0u;
  for (size_t i = before_change; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSl && app.events[i].ev.table == NV_TABLE_SLIDER_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_SLIDER_EVENT_CHANGE)) {
      const auto v = nv::slider::decode_f32_bits(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 65.0f) < 1e-4f);
      ++change_count;
    }
  }
  NV_CHECK(change_count == 1u);
  NV_CHECK(std::fabs(gtk_range_get_value(GTK_RANGE(widget)) - 50.0) < 1e-4);

  // Drag release via attached `GtkGestureClick` emits `NV_SLIDER_EVENT_COMMIT` with `65.0f`;
  // a second release without moving emits zero spurious `Commit`.
  const auto emit_click_release = [&]() {
    GListModel* ctrls = gtk_widget_observe_controllers(widget);
    const guint n_ctrls = g_list_model_get_n_items(ctrls);
    for (guint i = 0u; i < n_ctrls; ++i) {
      gpointer obj = g_list_model_get_item(ctrls, i);
      if (GTK_IS_GESTURE_CLICK(obj)) {
        g_signal_emit_by_name(obj, "released", 1, 10.0, 10.0);
      }
      g_object_unref(obj);
    }
    g_object_unref(ctrls);
  };
  const auto count_commits = [&](size_t from, float expected) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kSl && app.events[i].ev.table == NV_TABLE_SLIDER_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_SLIDER_EVENT_COMMIT)) {
        const auto v = nv::slider::decode_f32_bits(app.events[i].ev.payload[0]);
        NV_CHECK(v.has_value() && std::fabs(*v - expected) < 1e-4f);
        ++n;
      }
    }
    return n;
  };
  const size_t before_commit = app.events.size();
  emit_click_release();
  NV_CHECK(count_commits(before_commit, 65.0f) == 1u);
  const size_t before_noop_commit = app.events.size();
  emit_click_release();
  NV_CHECK(count_commits(before_noop_commit, 65.0f) == 0u);

  // Focus loss (`GtkEventControllerFocus` `"leave"`) flushes a pending dirty value as `Commit`.
  gtk_range_set_value(GTK_RANGE(widget), 72.0);
  const size_t before_focus_leave = app.events.size();
  GListModel* fctrls = gtk_widget_observe_controllers(widget);
  const guint n_fctrls = g_list_model_get_n_items(fctrls);
  for (guint i = 0u; i < n_fctrls; ++i) {
    gpointer obj = g_list_model_get_item(fctrls, i);
    if (GTK_IS_EVENT_CONTROLLER_FOCUS(obj)) {
      g_signal_emit_by_name(obj, "leave");
    }
    g_object_unref(obj);
  }
  g_object_unref(fctrls);
  NV_CHECK(count_commits(before_focus_leave, 70.0f) == 1u);

  // RTL horizontal direction propagates cleanly; vertical keeps inverted bottom=min / top=max regardless of RTL.
  w.set(kSl, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  flush(host);
  NV_CHECK(gtk_widget_get_direction(widget) == GTK_TEXT_DIR_RTL);
  NV_CHECK(gtk_range_get_inverted(GTK_RANGE(widget)) == FALSE);

  // Vertical orientation flips `GtkOrientable`, inversion, and a11y orientation.
  w.set(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VERTICAL, 1u);
  flush(host);
  NV_CHECK(gtk_orientable_get_orientation(GTK_ORIENTABLE(widget)) == GTK_ORIENTATION_VERTICAL);
  NV_CHECK(gtk_range_get_inverted(GTK_RANGE(widget)) == TRUE);
  NV_CHECK(host.accessibility_info_for_node_id(kSl)->orientation == static_cast<uint8_t>(NV_ARIA_ORIENTATION_VERTICAL));

  // Degenerate `min == max` makes `GtkScale` insensitive and blocks event dispatch.
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 40.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 40.0f);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  const size_t before_degen = app.events.size();
  gtk_range_set_value(GTK_RANGE(widget), 40.5);
  NV_CHECK(app.events.size() == before_degen);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  // Ancestor disabled propagates cleanly.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  // Visual child remounts to `GtkFixed`; `display: none` restores `GtkScale`.
  text_node(w, kChild, "Thumb");
  const uint32_t sl_kids[] = {kChild};
  w.set_children(kSl, sl_kids);
  flush(host);
  NV_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kSl)));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(GTK_IS_SCALE(host.widget_for_node_id(kSl)));
}
#endif

}  // namespace

void nv_test_gtk_checkbox_slider() {
#if NV_MOD_CHECKBOX
  test_gtk_checkbox_native_widget();
#endif
#if NV_MOD_SLIDER
  test_gtk_slider_native_scale();
#endif
}
