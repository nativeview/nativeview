// GTK4 `nv.select` (`GtkDropDown` + `GtkStringList`) and `nv.date_picker` (`GtkMenuButton` +
// `GtkPopover` + `GtkCalendar`) native-view runtime tests:
//   - real `GtkDropDown`, placeholder slot, disabled-option guard, `notify::selected` ->
//     `NV_SELECT_EVENT_CHANGE`, controlled snapback, in-place resource updates, RTL, sensitivity,
//     and `GtkFixed` child deferral
//   - real `GtkMenuButton` + `GtkPopover` + `GtkCalendar`, ISO date/placeholder label, bounds
//     clamping on `"day-selected"` -> `NV_DATE_PICKER_EVENT_CHANGE`, controlled snapback, RTL,
//     ancestor disabled, and `GtkFixed` child deferral
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>

#include <array>
#include <string>

namespace {

#if NV_MOD_SELECT || NV_MOD_DATE_PICKER
using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;
#endif

#if NV_MOD_SELECT
void test_gtk_select_native_dropdown() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSel = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kOptsRes = 50u;

  const std::array<nv::select::SelectOptionView, 3> opts{{
      {"us", "United States", false},
      {"de", "Germany", true},
      {"jp", "Japan", false},
  }};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kSel);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(260.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kSel, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(180.0f));
  w.set(kSel, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(36.0f));
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_OPTIONS, kOptsRes);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(-1));
  (void)w.set_str(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_PLACEHOLDER, "Pick country");
  (void)w.set_str(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_LABEL, "Country");
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_TINT, h::rgba(37, 99, 235));
  w.set_events(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_EVENTS_WORD, NV_SELECT_EVENT_SET_CHANGE);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kSel};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kSel);
  NV_CHECK(widget != nullptr && GTK_IS_DROP_DOWN(widget));
  GtkDropDown* dd = GTK_DROP_DOWN(widget);
  GListModel* model = gtk_drop_down_get_model(dd);
  // Placeholder prepended at slot 0 while unselected: 1 placeholder + 3 options = 4 items.
  NV_CHECK(model != nullptr && g_list_model_get_n_items(model) == 4u);
  NV_CHECK(gtk_drop_down_get_selected(dd) == 0u);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  const auto a11y0 = host.accessibility_info_for_node_id(kSel);
  NV_CHECK(a11y0.has_value() && a11y0->role == GTK_ACCESSIBLE_ROLE_COMBO_BOX && a11y0->label == "Country" &&
           a11y0->placeholder == "Pick country" && a11y0->value_text.empty());

  const auto count_select_ev = [&](size_t from, std::optional<size_t> expected) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kSel && app.events[i].ev.table == NV_TABLE_SELECT_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_SELECT_EVENT_CHANGE)) {
        NV_CHECK(nv::select::decode_select_index(app.events[i].ev.payload[0]) == expected);
        ++n;
      }
    }
    return n;
  };

  // Selecting disabled option (index 1 -> widget slot 2) is rejected and snaps back to placeholder slot 0.
  const size_t before_dis_opt = app.events.size();
  gtk_drop_down_set_selected(dd, 2u);
  NV_CHECK(app.events.size() == before_dis_opt);
  NV_CHECK(gtk_drop_down_get_selected(dd) == 0u);

  // Selecting enabled option (index 2 -> widget slot 3) emits Change(2) and snaps back to 0 (controlled).
  const size_t before_pick = app.events.size();
  gtk_drop_down_set_selected(dd, 3u);
  NV_CHECK(count_select_ev(before_pick, 2u) == 1u);
  NV_CHECK(gtk_drop_down_get_selected(dd) == 0u);

  // Programmatic selection sync removes placeholder slot, selects index 2, emits 0 spurious events.
  const size_t before_sync = app.events.size();
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 2u);
  flush(host);
  NV_CHECK(g_list_model_get_n_items(gtk_drop_down_get_model(dd)) == 3u);
  NV_CHECK(gtk_drop_down_get_selected(dd) == 2u);
  NV_CHECK(app.events.size() == before_sync);
  NV_CHECK(host.accessibility_info_for_node_id(kSel)->value_text == "Japan");

  // `G_SIGNAL_NO_RECURSE` (`notify::selected`) regression while `selected_index >= 0` (no placeholder):
  // 1) Selecting disabled option 1 snaps back to 2 with 0 spurious events (no `EMISSION_RESTART` leak).
  const size_t before_dis_sel = app.events.size();
  gtk_drop_down_set_selected(dd, 1u);
  NV_CHECK(app.events.size() == before_dis_sel);
  NV_CHECK(gtk_drop_down_get_selected(dd) == 2u);

  // 2) Controlled snapback from 2 -> 0 emits Change(0) ONCE (never 2x) and leaves next pick active.
  const size_t before_snap = app.events.size();
  gtk_drop_down_set_selected(dd, 0u);
  NV_CHECK(count_select_ev(before_snap, 0u) == 1u);
  NV_CHECK(gtk_drop_down_get_selected(dd) == 2u);
  const size_t before_snap2 = app.events.size();
  gtk_drop_down_set_selected(dd, 0u);
  NV_CHECK(count_select_ev(before_snap2, 0u) == 1u);
  NV_CHECK(gtk_drop_down_get_selected(dd) == 2u);

  // 3) Synchronous Rust acceptance from placeholder (`-1 -> 2` and `-1 -> 0`) emits Change ONCE.
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(-1));
  flush(host);
  NV_CHECK(g_list_model_get_n_items(gtk_drop_down_get_model(dd)) == 4u && gtk_drop_down_get_selected(dd) == 0u);
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kSel && e.ev.table == NV_TABLE_SELECT_KEY &&
        e.ev.event == static_cast<uint32_t>(NV_SELECT_EVENT_CHANGE)) {
      if (const auto idx = nv::select::decode_select_index(e.ev.payload[0])) {
        a.w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(*idx));
      }
    }
  };
  const size_t before_accept = app.events.size();
  gtk_drop_down_set_selected(dd, 3u);  // placeholder slot 3 -> option index 2
  NV_CHECK(count_select_ev(before_accept, 2u) == 1u);
  NV_CHECK(g_list_model_get_n_items(gtk_drop_down_get_model(dd)) == 3u && gtk_drop_down_get_selected(dd) == 2u);
  // Follow-up pick after synchronous acceptance must still dispatch once (not swallowed by stale restart_pending).
  const size_t before_accept0 = app.events.size();
  gtk_drop_down_set_selected(dd, 0u);
  NV_CHECK(count_select_ev(before_accept0, 0u) == 1u && gtk_drop_down_get_selected(dd) == 0u);
  app.on_event = {};
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 2u);
  flush(host);

  // Rust `KeyDown` ownership on focused `GtkDropDown`.
  w.set_bool(kSel, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_events(kSel, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_KEY_DOWN));
  flush(host);
  NV_CHECK(host.set_focused_node(kSel));
  const size_t before_kd = app.events.size();
  (void)host.handle_gdk_key(true, GDK_KEY_Down, 0u, static_cast<GdkModifierType>(0));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_DOWN, kSel) >= 1u);
  NV_CHECK(count_select_ev(before_kd, 0u) == 0u && gtk_drop_down_get_selected(dd) == 2u);

  // In-place resource update refreshes option strings via `ResourceUsers`.
  const std::array<nv::select::SelectOptionView, 3> opts2{{
      {"us", "USA", false},
      {"de", "Deutschland", true},
      {"jp", "Nippon", false},
  }};
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts2));
  flush(host);
  NV_CHECK(host.accessibility_info_for_node_id(kSel)->value_text == "Nippon");

  // RTL direction & ancestor/direct disabled + a11y-only mutation preserves sensitivity.
  w.set(kSel, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_direction(widget) == GTK_TEXT_DIR_RTL);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  (void)w.set_str(kSel, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Updated");
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_DISABLED, 0u);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  // Child deferral remounts to `GtkFixed`; `display: none` restores `GtkDropDown`.
  text_node(w, kChild, "Custom");
  const uint32_t sel_kids[] = {kChild};
  w.set_children(kSel, sel_kids);
  flush(host);
  NV_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kSel)));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(GTK_IS_DROP_DOWN(host.widget_for_node_id(kSel)));
}
#endif

#if NV_MOD_DATE_PICKER
void test_gtk_date_picker_native_calendar() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kDp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kDp);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(260.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kDp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(160.0f));
  w.set(kDp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(36.0f));
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, 0u);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MIN, 20260101u);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MAX, 20261231u);
  (void)w.set_str(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_PLACEHOLDER, "Select date");
  (void)w.set_str(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_LABEL, "Start date");
  w.set_events(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_EVENTS_WORD, NV_DATE_PICKER_EVENT_SET_CHANGE);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kDp};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kDp);
  NV_CHECK(widget != nullptr && GTK_IS_MENU_BUTTON(widget));
  GtkMenuButton* btn = GTK_MENU_BUTTON(widget);
  NV_CHECK(std::string(gtk_menu_button_get_label(btn)) == "Select date");
  GtkPopover* pop = gtk_menu_button_get_popover(btn);
  NV_CHECK(pop != nullptr && GTK_IS_POPOVER(pop));
  GtkWidget* cal_w = gtk_popover_get_child(pop);
  NV_CHECK(cal_w != nullptr && GTK_IS_CALENDAR(cal_w));
  GtkCalendar* cal = GTK_CALENDAR(cal_w);

  // Programmatic date sync updates button label & calendar without spurious events.
  const size_t before_sync = app.events.size();
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, 20260615u);
  flush(host);
  NV_CHECK(std::string(gtk_menu_button_get_label(btn)) == "2026-06-15");
  NV_CHECK(app.events.size() == before_sync);
  NV_CHECK(host.accessibility_info_for_node_id(kDp)->value_text == "2026-06-15");

  // User day selection outside bounds (2025-05-01 < 2026-01-01) clamps to min `20260101`,
  // emits Change(20260101), and snaps calendar back to Rust's controlled `2026-06-15`.
  const size_t before_pick = app.events.size();
  GDateTime* out_of_range = g_date_time_new_utc(2025, 5, 1, 12, 0, 0.0);
#if GTK_CHECK_VERSION(4, 20, 0)
  gtk_calendar_set_date(cal, out_of_range);
#else
  gtk_calendar_select_day(cal, out_of_range);
#endif
  g_date_time_unref(out_of_range);
  size_t dp_events = 0u;
  for (size_t i = before_pick; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kDp && app.events[i].ev.table == NV_TABLE_DATE_PICKER_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_DATE_PICKER_EVENT_CHANGE)) {
      NV_CHECK(nv::date_picker::decode_date_payload(app.events[i].ev.payload[0]) == 20260101);
      ++dp_events;
    }
  }
  NV_CHECK(dp_events == 1u);
  GDateTime* after_dt = gtk_calendar_get_date(cal);
  NV_CHECK(after_dt != nullptr && g_date_time_get_year(after_dt) == 2026 && g_date_time_get_month(after_dt) == 6 &&
           g_date_time_get_day_of_month(after_dt) == 15);
  g_date_time_unref(after_dt);

  // RTL direction & ancestor disabled.
  w.set(kDp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_direction(widget) == GTK_TEXT_DIR_RTL);
  NV_CHECK(gtk_widget_get_direction(cal_w) == GTK_TEXT_DIR_RTL);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  // Child deferral remounts to `GtkFixed`; `display: none` restores `GtkMenuButton`.
  text_node(w, kChild, "Custom");
  const uint32_t dp_kids[] = {kChild};
  w.set_children(kDp, dp_kids);
  flush(host);
  NV_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kDp)));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(GTK_IS_MENU_BUTTON(host.widget_for_node_id(kDp)));
}
#endif

}  // namespace

void nv_test_gtk_select_date_picker() {
#if NV_MOD_SELECT
  test_gtk_select_native_dropdown();
#endif
#if NV_MOD_DATE_PICKER
  test_gtk_date_picker_native_calendar();
#endif
}
