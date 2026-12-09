// GTK4 `nv.toggle` (`GtkSwitch`) and `nv.progress` (`GtkProgressBar`) native-view runtime tests:
//   - real `GtkSwitch` mount, programmatic checked/disabled sync (0 spurious presses), single-press
//     dedup on `"state-set"`, accessible role/label/checked freshness, ancestor `Interaction.disabled`,
//     and `GtkFixed` child-deferral remounting
//   - real `GtkProgressBar` mount, determinate fraction & timer-interval fraction, indeterminate
//     mode, tint CSS, accessible role/value, and `GtkFixed` child-deferral remounting
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/toggle/nv_toggle_tables.generated.h>

#include <cmath>
#include <string>

namespace {

#if NV_MOD_TOGGLE || NV_MOD_PROGRESS
using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

void size_widget_node(h::Nv02Writer& w, uint32_t id, float width, float height) {
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(width));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(height));
}
#endif

#if NV_MOD_TOGGLE
void test_gtk_toggle_native_switch() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kToggle = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kToggle);
  size_widget_node(w, kParent, 240.0f, 80.0f);
  size_widget_node(w, kToggle, 72.0f, 36.0f);
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 0u);
  (void)w.set_str(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_LABEL, "Wi-Fi");
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_TINT, h::rgba(34, 197, 94));
  w.set_events(kToggle, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_PRESS));
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kToggle};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kToggle);
  NV_CHECK(widget != nullptr && GTK_IS_SWITCH(widget));
  NV_CHECK(gtk_switch_get_active(GTK_SWITCH(widget)) == FALSE);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  const auto a11y_initial = host.accessibility_info_for_node_id(kToggle);
  NV_CHECK(a11y_initial.has_value() && a11y_initial->role == GTK_ACCESSIBLE_ROLE_SWITCH &&
           a11y_initial->label == "Wi-Fi" &&
           a11y_initial->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_FALSE));

  // Programmatic checked sync updates GtkSwitch without firing Press events.
  const size_t before_sync = app.events.size();
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  flush(host);
  NV_CHECK(gtk_switch_get_active(GTK_SWITCH(widget)) == TRUE);
  NV_CHECK(gtk_switch_get_state(GTK_SWITCH(widget)) == TRUE);
  NV_CHECK(app.events.size() == before_sync);
  const auto a11y_checked = host.accessibility_info_for_node_id(kToggle);
  NV_CHECK(a11y_checked.has_value() && a11y_checked->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE));

  // Single-press dedup and controlled snapback on rejected `"state-set"` signal.
  const auto count_presses = [&](size_t from) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kToggle && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
        ++n;
      }
    }
    return n;
  };
  const size_t before_press = app.events.size();
  gboolean handled = FALSE;
  g_signal_emit_by_name(widget, "state-set", FALSE, &handled);
  NV_CHECK(handled == TRUE);
  NV_CHECK(count_presses(before_press) == 1u);
  // Rust did not flip `checked`, so both `active` and `state` snap back to TRUE.
  NV_CHECK(gtk_switch_get_active(GTK_SWITCH(widget)) == TRUE);
  NV_CHECK(gtk_switch_get_state(GTK_SWITCH(widget)) == TRUE);

  // Raw pointer-release dedup roundtrip: raw pointer down+up dispatches Press once, and the
  // subsequent `"state-set"` consumes the dedup flag without double-firing or inverting state.
  const size_t before_raw = app.events.size();
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 20.0f, 18.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u,
                                  nullptr, 1000u);
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, 20.0f, 18.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u,
                                  nullptr, 2000u);
  handled = FALSE;
  g_signal_emit_by_name(widget, "state-set", FALSE, &handled);
  NV_CHECK(handled == TRUE);
  NV_CHECK(count_presses(before_raw) == 1u);
  NV_CHECK(gtk_switch_get_active(GTK_SWITCH(widget)) == TRUE);
  NV_CHECK(gtk_switch_get_state(GTK_SWITCH(widget)) == TRUE);

  // Label update refreshes accessible label when explicit a11y label is absent.
  (void)w.set_str(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_LABEL, "Bluetooth");
  flush(host);
  const auto a11y_renamed = host.accessibility_info_for_node_id(kToggle);
  NV_CHECK(a11y_renamed.has_value() && a11y_renamed->label == "Bluetooth");

  // Incremental ancestor `Interaction.disabled` updates GtkSwitch sensitivity.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  // Direct `nv.toggle.disabled` disables widget and blocks press dispatch.
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  const size_t before_disabled_press = app.events.size();
  g_signal_emit_by_name(widget, "state-set", TRUE, &handled);
  NV_CHECK(app.events.size() == before_disabled_press);
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_DISABLED, 0u);
  flush(host);

  // Visual child triggers `GtkFixed` child-deferral container; `display: none` flips back to `GtkSwitch`.
  text_node(w, kChild, "Custom");
  const uint32_t tog_kids[] = {kChild};
  w.set_children(kToggle, tog_kids);
  flush(host);
  GtkWidget* deferred = host.widget_for_node_id(kToggle);
  NV_CHECK(deferred != nullptr && GTK_IS_FIXED(deferred));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  GtkWidget* restored = host.widget_for_node_id(kToggle);
  NV_CHECK(restored != nullptr && GTK_IS_SWITCH(restored));
}
#endif

#if NV_MOD_PROGRESS
void test_gtk_progress_native_bar() {
  constexpr uint32_t kProg = 2u;
  constexpr uint32_t kChild = 3u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kProg);
  size_widget_node(w, kProg, 160.0f, 16.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 40.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TOTAL, 100.0f);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TINT, h::rgba(59, 130, 246));
  const uint32_t kids[] = {kProg};
  w.set_children(1u, kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kProg);
  NV_CHECK(widget != nullptr && GTK_IS_PROGRESS_BAR(widget));
  NV_CHECK(std::fabs(gtk_progress_bar_get_fraction(GTK_PROGRESS_BAR(widget)) - 0.40) < 1e-4);

  const auto a11y_det = host.accessibility_info_for_node_id(kProg);
  NV_CHECK(a11y_det.has_value() && a11y_det->role == GTK_ACCESSIBLE_ROLE_PROGRESS_BAR &&
           std::fabs(a11y_det->value_now - 0.40f) < 1e-4f && !a11y_det->busy);

  // Determinate update + Visual background/border update.
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 75.0f);
  w.set(kProg, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(226, 232, 240));
  flush(host);
  NV_CHECK(std::fabs(gtk_progress_bar_get_fraction(GTK_PROGRESS_BAR(widget)) - 0.75) < 1e-4);

  // Indeterminate mode marks accessible busy and clears numeric value_now.
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 1u);
  flush(host);
  const auto a11y_ind = host.accessibility_info_for_node_id(kProg);
  NV_CHECK(a11y_ind.has_value() && a11y_ind->busy && std::isnan(a11y_ind->value_now));

  // Timer interval computes determinate fraction cleanly.
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 0u);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_START_S, 1000);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_END_S, 2000000000LL);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_COUNTS_DOWN, 1u);
  flush(host);
  const double timer_frac = gtk_progress_bar_get_fraction(GTK_PROGRESS_BAR(widget));
  NV_CHECK(timer_frac > 0.0 && timer_frac < 1.0);

  // Visual child remounts to `GtkFixed` child-deferral container; `display: none` restores `GtkProgressBar`.
  text_node(w, kChild, "Label");
  const uint32_t prog_kids[] = {kChild};
  w.set_children(kProg, prog_kids);
  flush(host);
  GtkWidget* deferred = host.widget_for_node_id(kProg);
  NV_CHECK(deferred != nullptr && GTK_IS_FIXED(deferred));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  GtkWidget* restored = host.widget_for_node_id(kProg);
  NV_CHECK(restored != nullptr && GTK_IS_PROGRESS_BAR(restored));
}
#endif

}  // namespace

void nv_test_gtk_toggle_progress() {
#if NV_MOD_TOGGLE
  test_gtk_toggle_native_switch();
#endif
#if NV_MOD_PROGRESS
  test_gtk_progress_native_bar();
#endif
}
