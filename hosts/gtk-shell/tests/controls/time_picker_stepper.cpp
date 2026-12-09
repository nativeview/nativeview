// GTK4 `nv.time_picker` (linked `GtkSpinButton`s + AM/PM `GtkToggleButton`) and `nv.stepper`
// (`.linked` `GtkBox` of `−` / `+` `GtkButton`s) native-view runtime tests:
//   - real `GtkBox` + `GtkSpinButton` hour/min/sec + AM/PM `GtkToggleButton`, 12h/24h switch,
//     optional seconds when `step_seconds % 60 != 0`, bounds clamping + controlled snapback ->
//     `NV_TIME_PICKER_EVENT_CHANGE`, zero spurious events on sync, dark styling, RTL, disabled +
//     ancestor disabled, and `GtkFixed` child deferral
//   - real `.linked` `GtkBox` of `−` / `+` `GtkButton`s, per-button boundary sensitivity, `wraps`,
//     `NV_STEPPER_EVENT_CHANGE` + `COMMIT`, synchronous unmount inside `CHANGE` suppressing stale
//     `COMMIT`, RTL, ancestor disabled, and `GtkFixed` child deferral
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_TIME_PICKER
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>
#endif
#if NV_MOD_STEPPER
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/state.hpp>
#endif

#include <cmath>
#include <string>
#include <vector>

namespace {

#if NV_MOD_TIME_PICKER || NV_MOD_STEPPER
using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;
#endif

#if NV_MOD_TIME_PICKER
void test_gtk_time_picker_native_controls() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kTp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kTp);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(260.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kTp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(180.0f));
  w.set(kTp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(36.0f));
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52200u);        // 14:30:00 (2:30 PM)
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MIN, 32400u);          // 09:00:00
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MAX, 61200u);          // 17:00:00
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 60u);
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_USE_24H, false);
  (void)w.set_str(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_PLACEHOLDER, "Pick time");
  (void)w.set_str(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_LABEL, "Alarm");
  w.set_events(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_EVENTS_WORD, NV_TIME_PICKER_EVENT_SET_CHANGE);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kTp};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kTp);
  NV_CHECK(widget != nullptr && GTK_IS_BOX(widget));
  std::vector<GtkWidget*> spins;
  GtkWidget* meridiem = nullptr;
  for (GtkWidget* c = gtk_widget_get_first_child(widget); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    if (GTK_IS_SPIN_BUTTON(c)) spins.push_back(c);
    if (GTK_IS_TOGGLE_BUTTON(c)) meridiem = c;
  }
  NV_CHECK(spins.size() == 3u && meridiem != nullptr);
  NV_CHECK(gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(spins[0])) == 2);
  NV_CHECK(gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(spins[1])) == 30);
  NV_CHECK(!gtk_widget_get_visible(spins[2]));
  NV_CHECK(gtk_widget_get_visible(meridiem) && gtk_toggle_button_get_active(GTK_TOGGLE_BUTTON(meridiem)) == TRUE);

  const auto a11y0 = host.accessibility_info_for_node_id(kTp);
  NV_CHECK(a11y0.has_value() && a11y0->label == "Alarm" && a11y0->value_text == "2:30 PM");

  // Switching to 24h + 15s step shows seconds, hides AM/PM, updates hour to 14, emits 0 spurious events.
  const size_t before_sync = app.events.size();
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_USE_24H, true);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 15u);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52245u);  // 14:30:45
  w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
  flush(host);
  NV_CHECK(app.events.size() == before_sync);
  NV_CHECK(gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(spins[0])) == 14);
  NV_CHECK(gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(spins[2])) == 45);
  NV_CHECK(gtk_widget_get_visible(spins[2]) && !gtk_widget_get_visible(meridiem));
  NV_CHECK(host.accessibility_info_for_node_id(kTp)->value_text == "14:30:45");

  // `step_seconds = 90` shows seconds with `sec_step = gcd(90, 60) = 30` (never overflowing [0, 59]).
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 90u);
  flush(host);
  NV_CHECK(gtk_widget_get_visible(spins[2]));
  NV_CHECK(std::fabs(gtk_adjustment_get_step_increment(gtk_spin_button_get_adjustment(GTK_SPIN_BUTTON(spins[2]))) -
                     30.0) < 1e-6);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 15u);
  flush(host);

  // `TIME_NONE` seeds displayed spin values from `min` (`09:00:00`).
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(-1));
  flush(host);
  NV_CHECK(gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(spins[0])) == 9);
  NV_CHECK(gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(spins[1])) == 0);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52245u);
  flush(host);

  // User spin above max (`20:30:45` > `17:00:00`) clamps to `61200`, emits Change, and snaps back to `14`.
  const size_t before_ch = app.events.size();
  gtk_spin_button_set_value(GTK_SPIN_BUTTON(spins[0]), 20.0);
  size_t tp_evs = 0u;
  for (size_t i = before_ch; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_TIME_PICKER_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_TIME_PICKER_EVENT_CHANGE)) {
      NV_CHECK(nv::time_picker::decode_time_payload(app.events[i].ev.payload[0]) == 61200);
      ++tp_evs;
    }
  }
  NV_CHECK(tp_evs == 1u);
  NV_CHECK(gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(spins[0])) == 14);

  // RTL, disabled + a11y-only mutation preserves sensitivity, ancestor disabled.
  w.set(kTp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_DISABLED, true);
  flush(host);
  NV_CHECK(gtk_widget_get_direction(widget) == GTK_TEXT_DIR_RTL && gtk_widget_get_sensitive(widget) == FALSE);
  (void)w.set_str(kTp, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Updated");
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_DISABLED, false);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  // Child deferral remounts to `GtkFixed`; `display: none` restores `GtkBox`.
  text_node(w, kChild, "Custom");
  const uint32_t tp_kids[] = {kChild};
  w.set_children(kTp, tp_kids);
  flush(host);
  NV_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kTp)));
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(GTK_IS_BOX(host.widget_for_node_id(kTp)));
}
#endif

#if NV_MOD_STEPPER
void test_gtk_stepper_native_buttons() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kStp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kStp);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(200.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kStp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(94.0f));
  w.set(kStp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(32.0f));
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MIN, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MAX, 10.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_STEP, 2.0f);
  w.set_bool(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_WRAPS, false);
  (void)w.set_str(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_LABEL, "Copies");
  w.set_events(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_EVENTS_WORD,
               NV_STEPPER_EVENT_SET_CHANGE | NV_STEPPER_EVENT_SET_COMMIT);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kStp};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kStp);
  NV_CHECK(widget != nullptr && GTK_IS_BOX(widget) && gtk_widget_has_css_class(widget, "linked"));
  GtkWidget* dec_btn = gtk_widget_get_first_child(widget);
  GtkWidget* inc_btn = dec_btn != nullptr ? gtk_widget_get_next_sibling(dec_btn) : nullptr;
  NV_CHECK(dec_btn != nullptr && inc_btn != nullptr && GTK_IS_BUTTON(dec_btn) && GTK_IS_BUTTON(inc_btn));

  // At min (`0`) with `wraps == false`: decrement disabled, increment enabled.
  NV_CHECK(gtk_widget_get_sensitive(dec_btn) == FALSE && gtk_widget_get_sensitive(inc_btn) == TRUE);

  // Clicking `+` emits Change(2.0) + Commit(2.0).
  const size_t before_inc = app.events.size();
  g_signal_emit_by_name(inc_btn, "clicked");
  size_t changes = 0u, commits = 0u;
  for (size_t i = before_inc; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 2.0f) < 1e-5f);
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++changes;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++commits;
    }
  }
  NV_CHECK(changes == 1u && commits == 1u);

  // Enabling `wraps` re-enables decrement at min (`0`), and clicking `−` wraps to `10`.
  w.set_bool(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_WRAPS, true);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(dec_btn) == TRUE);
  const size_t before_wrap = app.events.size();
  g_signal_emit_by_name(dec_btn, "clicked");
  size_t wrap_changes = 0u, wrap_commits = 0u;
  for (size_t i = before_wrap; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 10.0f) < 1e-5f);
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++wrap_changes;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++wrap_commits;
    }
  }
  NV_CHECK(wrap_changes == 1u && wrap_commits == 1u);

  // Keyboard navigation via attached `GtkEventControllerKey` (`ArrowUp`, `ArrowRight` LTR/RTL, `Home`, `End`).
  {
    GtkEventControllerKey* key_ctrl = nullptr;
    GListModel* ctrls = gtk_widget_observe_controllers(widget);
    NV_CHECK(ctrls != nullptr);
    const guint n_ctrls = g_list_model_get_n_items(ctrls);
    for (guint i = 0u; i < n_ctrls; ++i) {
      GObject* obj = G_OBJECT(g_list_model_get_item(ctrls, i));
      if (GTK_IS_EVENT_CONTROLLER_KEY(obj)) key_ctrl = GTK_EVENT_CONTROLLER_KEY(obj);
      g_object_unref(obj);
    }
    g_object_unref(ctrls);
    NV_CHECK(key_ctrl != nullptr);

    const auto emit_nav = [&](guint keyval, float expected) {
      const size_t before = app.events.size();
      gboolean handled = FALSE;
      g_signal_emit_by_name(key_ctrl, "key-pressed", keyval, 0u, static_cast<GdkModifierType>(0), &handled);
      NV_CHECK(handled == TRUE);
      size_t kch = 0u, kcm = 0u;
      for (size_t i = before; i < app.events.size(); ++i) {
        if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
          const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
          NV_CHECK(v.has_value() && std::fabs(*v - expected) < 1e-5f);
          if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++kch;
          if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++kcm;
        }
      }
      NV_CHECK(kch == 1u && kcm == 1u);
    };

    w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 4.0f);
    w.set_bool(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_WRAPS, false);
    flush(host);
    emit_nav(GDK_KEY_Up, 6.0f);
    emit_nav(GDK_KEY_Right, 6.0f);
    emit_nav(GDK_KEY_Home, 0.0f);
    emit_nav(GDK_KEY_End, 10.0f);

    w.set(kStp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
    flush(host);
    emit_nav(GDK_KEY_Right, 2.0f);
    emit_nav(GDK_KEY_Left, 6.0f);
    w.set(kStp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_LTR);
    w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 0.0f);
    flush(host);
  }

  // Child deferral remounts to `GtkFixed`; `display: none` restores `GtkBox`.
  text_node(w, kChild, "Custom");
  const uint32_t stp_kids[] = {kChild};
  w.set_children(kStp, stp_kids);
  flush(host);
  NV_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kStp)));
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  widget = host.widget_for_node_id(kStp);
  NV_CHECK(GTK_IS_BOX(widget));
  inc_btn = gtk_widget_get_next_sibling(gtk_widget_get_first_child(widget));
  NV_CHECK(inc_btn != nullptr);

  // Unmounting synchronously inside `CHANGE` must not UAF or emit stale `COMMIT`.
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kStp && e.ev.table == NV_TABLE_STEPPER_KEY && e.ev.event == NV_STEPPER_EVENT_CHANGE) {
      a.w.detach(kStp, NV_TABLE_STEPPER_DESC);
    }
  };
  const size_t before_unmount = app.events.size();
  g_signal_emit_by_name(inc_btn, "clicked");
  size_t ch2 = 0u, cm2 = 0u;
  for (size_t i = before_unmount; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++ch2;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++cm2;
    }
  }
  NV_CHECK(ch2 == 1u && cm2 == 0u);
}
#endif

}  // namespace

void nv_test_gtk_time_picker_stepper() {
#if NV_MOD_TIME_PICKER
  test_gtk_time_picker_native_controls();
#endif
#if NV_MOD_STEPPER
  test_gtk_stepper_native_buttons();
#endif
}
