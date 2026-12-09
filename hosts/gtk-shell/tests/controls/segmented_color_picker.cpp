// GTK4 `nv.segmented_control` (`.linked` `GtkBox` of `GtkToggleButton`s) and `nv.color_picker`
// (`GtkColorDialogButton` / `GtkColorButton`) native-view runtime tests.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>

#include <array>
#include <string>
#include <vector>

namespace {

#if NV_MOD_SEGMENTED_CONTROL || NV_MOD_COLOR_PICKER
using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;
#endif

#if NV_MOD_SEGMENTED_CONTROL
std::vector<GtkToggleButton*> collect_toggle_buttons(GtkWidget* box) {
  std::vector<GtkToggleButton*> out;
  for (GtkWidget* ch = gtk_widget_get_first_child(box); ch != nullptr; ch = gtk_widget_get_next_sibling(ch)) {
    if (GTK_IS_TOGGLE_BUTTON(ch)) out.push_back(GTK_TOGGLE_BUTTON(ch));
  }
  return out;
}

void test_gtk_segmented_control_native_box() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSeg = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kOptsRes = 70u;

  const std::array<nv::segmented_control::SegmentOptionView, 3> opts{{
      {"d", "Day", false},
      {"w", "Week", true},
      {"m", "Month", false},
  }};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kSeg);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(280.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kSeg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(240.0f));
  w.set(kSeg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(32.0f));
  w.define_resource(kOptsRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(opts));
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, kOptsRes);
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 0u);
  (void)w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_LABEL, "Period");
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_TINT, h::rgba(37, 99, 235));
  w.set_events(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD,
               NV_SEGMENTED_CONTROL_EVENT_SET_CHANGE);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kSeg};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kSeg);
  NV_CHECK(widget != nullptr && GTK_IS_BOX(widget) && gtk_widget_has_css_class(widget, "linked"));
  auto btns = collect_toggle_buttons(widget);
  NV_CHECK(btns.size() == 3u);
  NV_CHECK(std::string(gtk_button_get_label(GTK_BUTTON(btns[0]))) == "Day");
  NV_CHECK(gtk_toggle_button_get_active(btns[0]) == TRUE && gtk_toggle_button_get_active(btns[2]) == FALSE);
  NV_CHECK(gtk_widget_get_sensitive(GTK_WIDGET(btns[0])) == TRUE);
  NV_CHECK(gtk_widget_get_sensitive(GTK_WIDGET(btns[1])) == FALSE);
  NV_CHECK(gtk_widget_get_sensitive(GTK_WIDGET(btns[2])) == TRUE);

  const auto a11y0 = host.accessibility_info_for_node_id(kSeg);
  NV_CHECK(a11y0.has_value() && a11y0->role == GTK_ACCESSIBLE_ROLE_RADIO_GROUP && a11y0->label == "Period" &&
           a11y0->value_text == "Day");

  const auto count_seg_ev = [&](size_t from, std::optional<size_t> expected) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kSeg && app.events[i].ev.table == NV_TABLE_SEGMENTED_CONTROL_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_EVENT_CHANGE)) {
        NV_CHECK(nv::segmented_control::decode_segment_index(app.events[i].ev.payload[0]) == expected);
        ++n;
      }
    }
    return n;
  };

  // Re-toggling already-selected segment 0 snaps back to active and emits 0 events.
  const size_t before_reclick = app.events.size();
  gtk_toggle_button_set_active(btns[0], FALSE);
  NV_CHECK(app.events.size() == before_reclick && gtk_toggle_button_get_active(btns[0]) == TRUE);

  // Disabled segment activation is rejected and snapped back with 0 events.
  const size_t before_dis = app.events.size();
  gtk_toggle_button_set_active(btns[1], TRUE);
  NV_CHECK(app.events.size() == before_dis && gtk_toggle_button_get_active(btns[1]) == FALSE);

  // Enabled segment activation emits Change(2) ONCE and snaps back to 0 (controlled, no `EMISSION_RESTART` leak).
  const size_t before_pick = app.events.size();
  gtk_toggle_button_set_active(btns[2], TRUE);
  NV_CHECK(count_seg_ev(before_pick, 2u) == 1u);
  NV_CHECK(gtk_toggle_button_get_active(btns[2]) == FALSE && gtk_toggle_button_get_active(btns[0]) == TRUE);
  const size_t before_pick2 = app.events.size();
  gtk_toggle_button_set_active(btns[2], TRUE);
  NV_CHECK(count_seg_ev(before_pick2, 2u) == 1u);
  NV_CHECK(gtk_toggle_button_get_active(btns[2]) == FALSE);

  // Synchronous Rust acceptance updates active button cleanly without stale `restart_pending`.
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kSeg && e.ev.table == NV_TABLE_SEGMENTED_CONTROL_KEY &&
        e.ev.event == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_EVENT_CHANGE)) {
      if (const auto idx = nv::segmented_control::decode_segment_index(e.ev.payload[0])) {
        a.w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX,
                static_cast<uint32_t>(*idx));
      }
    }
  };
  const size_t before_acc = app.events.size();
  gtk_toggle_button_set_active(btns[2], TRUE);
  NV_CHECK(count_seg_ev(before_acc, 2u) == 1u);
  NV_CHECK(gtk_toggle_button_get_active(btns[2]) == TRUE && gtk_toggle_button_get_active(btns[0]) == FALSE);
  const size_t before_acc0 = app.events.size();
  gtk_toggle_button_set_active(btns[0], TRUE);
  NV_CHECK(count_seg_ev(before_acc0, 0u) == 1u);
  NV_CHECK(gtk_toggle_button_get_active(btns[0]) == TRUE && gtk_toggle_button_get_active(btns[2]) == FALSE);
  app.on_event = {};

  // In-place resource mutation updates button labels via `ResourceUsers`.
  const std::array<nv::segmented_control::SegmentOptionView, 3> opts2{{
      {"d", "24h", false},
      {"w", "7d", false},
      {"m", "30d", false},
  }};
  w.define_resource(kOptsRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(opts2));
  flush(host);
  btns = collect_toggle_buttons(widget);
  NV_CHECK(std::string(gtk_button_get_label(GTK_BUTTON(btns[0]))) == "24h");
  NV_CHECK(gtk_widget_get_sensitive(GTK_WIDGET(btns[1])) == TRUE);

  // RTL + ancestor disabled + a11y-only mutation preserves sensitivity.
  w.set(kSeg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(gtk_widget_get_direction(widget) == GTK_TEXT_DIR_RTL);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  (void)w.set_str(kSeg, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Updated");
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == FALSE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(widget) == TRUE);

  // Child deferral remounts to `GtkFixed`; `display: none` restores `.linked` `GtkBox`.
  text_node(w, kChild, "Custom");
  const uint32_t seg_kids[] = {kChild};
  w.set_children(kSeg, seg_kids);
  flush(host);
  NV_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kSeg)));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(GTK_IS_BOX(host.widget_for_node_id(kSeg)));
}
#endif

#if NV_MOD_COLOR_PICKER
void test_gtk_color_picker_native_dialog_button() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kCp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kCp);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(200.0f));
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(80.0f));
  w.set(kCp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(44.0f));
  w.set(kCp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(32.0f));
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(37, 99, 235, 128));
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, false);
  (void)w.set_str(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_LABEL, "Fill color");
  w.set_events(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_EVENTS_WORD,
               NV_COLOR_PICKER_EVENT_SET_CHANGE | NV_COLOR_PICKER_EVENT_SET_COMMIT);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kCp};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkWidget* widget = host.widget_for_node_id(kCp);
  NV_CHECK(widget != nullptr);
#if GTK_CHECK_VERSION(4, 10, 0)
  NV_CHECK(GTK_IS_COLOR_DIALOG_BUTTON(widget));
  GtkColorDialogButton* btn = GTK_COLOR_DIALOG_BUTTON(widget);
  GtkColorDialog* dlg = gtk_color_dialog_button_get_dialog(btn);
  NV_CHECK(dlg != nullptr && gtk_color_dialog_get_with_alpha(dlg) == FALSE);
#endif
  NV_CHECK(host.accessibility_info_for_node_id(kCp)->label == "Fill color");
  NV_CHECK(host.accessibility_info_for_node_id(kCp)->value_text == "#2563eb");

  // User RGBA change emits Change + Commit (alpha masked to 0xFF when `!supports_alpha`) and snaps back.
  const size_t before_pick = app.events.size();
  const GdkRGBA green_half{0.0f, 1.0f, 0.0f, 0.5f};
#if GTK_CHECK_VERSION(4, 10, 0)
  gtk_color_dialog_button_set_rgba(btn, &green_half);
#endif
  size_t ch_cnt = 0u, cm_cnt = 0u;
  for (size_t i = before_pick; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kCp && app.events[i].ev.table == NV_TABLE_COLOR_PICKER_KEY) {
      NV_CHECK(app.events[i].ev.payload[0] == h::rgba(0, 255, 0, 255));
      if (app.events[i].ev.event == static_cast<uint32_t>(NV_COLOR_PICKER_EVENT_CHANGE)) ++ch_cnt;
      if (app.events[i].ev.event == static_cast<uint32_t>(NV_COLOR_PICKER_EVENT_COMMIT)) ++cm_cnt;
    }
  }
#if GTK_CHECK_VERSION(4, 10, 0)
  NV_CHECK(ch_cnt == 1u && cm_cnt == 1u);
  const GdkRGBA* snapped = gtk_color_dialog_button_get_rgba(btn);
  NV_CHECK(snapped != nullptr && snapped->blue > 0.8f && snapped->alpha > 0.99f);
#endif

  // Enable `supports_alpha`: dialog updates `with-alpha` and preserves alpha in a11y + emitted events.
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, true);
  flush(host);
  NV_CHECK(host.accessibility_info_for_node_id(kCp)->value_text == "#2563eb80");
#if GTK_CHECK_VERSION(4, 10, 0)
  NV_CHECK(gtk_color_dialog_get_with_alpha(dlg) == TRUE);
  const size_t before_alpha = app.events.size();
  gtk_color_dialog_button_set_rgba(btn, &green_half);
  size_t alpha_evs = 0u;
  for (size_t i = before_alpha; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kCp && app.events[i].ev.table == NV_TABLE_COLOR_PICKER_KEY) {
      const auto decoded = nv::color_picker::decode_color_payload(app.events[i].ev.payload[0]);
      NV_CHECK(decoded.g() == 255u && decoded.a() >= 127u && decoded.a() <= 128u);
      ++alpha_evs;
    }
  }
  NV_CHECK(alpha_evs == 2u);
#endif

  // Child deferral remounts to `GtkFixed`; `display: none` restores native color button.
  text_node(w, kChild, "Custom");
  const uint32_t cp_kids[] = {kChild};
  w.set_children(kCp, cp_kids);
  flush(host);
  NV_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kCp)));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
#if GTK_CHECK_VERSION(4, 10, 0)
  NV_CHECK(GTK_IS_COLOR_DIALOG_BUTTON(host.widget_for_node_id(kCp)));

  // Unmounting `nv.color_picker` synchronously inside `CHANGE` must not UAF or emit stale `COMMIT`.
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kCp && e.ev.table == NV_TABLE_COLOR_PICKER_KEY &&
        e.ev.event == static_cast<uint32_t>(NV_COLOR_PICKER_EVENT_CHANGE)) {
      a.w.detach(kCp, NV_TABLE_COLOR_PICKER_DESC);
      a.w.remove(kCp);
      const uint32_t empty_kids[1] = {0u};
      a.w.set_children(kParent, std::span<const uint32_t>(empty_kids, 0u));
    }
  };
  GtkColorDialogButton* live_btn = GTK_COLOR_DIALOG_BUTTON(host.widget_for_node_id(kCp));
  const size_t before_unmount = app.events.size();
  const GdkRGBA red_pick{1.0f, 0.0f, 0.0f, 1.0f};
  gtk_color_dialog_button_set_rgba(live_btn, &red_pick);
  app.on_event = {};
  size_t ch_after = 0u, cm_after = 0u;
  for (size_t i = before_unmount; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kCp && app.events[i].ev.table == NV_TABLE_COLOR_PICKER_KEY) {
      if (app.events[i].ev.event == static_cast<uint32_t>(NV_COLOR_PICKER_EVENT_CHANGE)) ++ch_after;
      if (app.events[i].ev.event == static_cast<uint32_t>(NV_COLOR_PICKER_EVENT_COMMIT)) ++cm_after;
    }
  }
  NV_CHECK(ch_after == 1u && cm_after == 0u && host.widget_for_node_id(kCp) == nullptr);
#endif
}
#endif

}  // namespace

void nv_test_gtk_segmented_color_picker() {
#if NV_MOD_SEGMENTED_CONTROL
  test_gtk_segmented_control_native_box();
#endif
#if NV_MOD_COLOR_PICKER
  test_gtk_color_picker_native_dialog_button();
#endif
}
