// Portable Windows `WinSelectComponent` and `WinDatePickerComponent` native-view plugin tests
// (`make_select_component()` / `make_date_picker_component()`):
//   - verifies `select_count` / `select_state` across `nv.res.select_options` decoding, in-place
//     resource mutations, disabled options, UIA `SetValue` guard + `NV_SELECT_EVENT_CHANGE`
//     dispatch, RTL, direct + ancestor `Interaction.disabled`, visual-child deferral, and detach
//   - verifies `date_picker_count` / `date_picker_state` across normalized inverted bounds,
//     clamped dates, UIA `SetValue` ISO parsing/clamping + `NV_DATE_PICKER_EVENT_CHANGE` dispatch,
//     RTL, direct + ancestor `Interaction.disabled`, visual-child deferral, and detach
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_SELECT
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#include <nv/select/windows/component.hpp>
#endif
#if NV_MOD_DATE_PICKER
#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#include <nv/date_picker/windows/component.hpp>
#endif

#include <array>

namespace {

#if NV_MOD_SELECT || NV_MOD_DATE_PICKER
using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
#endif

#if NV_MOD_SELECT
void test_win_select_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSel = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kOptsRes = 60u;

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
  sized(w, kParent, 260.0f, 80.0f);
  sized(w, kSel, 180.0f, 36.0f);
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_OPTIONS, kOptsRes);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(-1));
  (void)w.set_str(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_PLACEHOLDER, "Pick country");
  (void)w.set_str(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_LABEL, "Country");
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_TINT, h::rgba(37, 99, 235));
  w.set_events(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_EVENTS_WORD, NV_SELECT_EVENT_SET_CHANGE);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kSel};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 260.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::select_windows::select_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::select_windows::select_state(host.visual_tree(), kSel);
  NV_CHECK(s0 != nullptr && s0->options.size() == 3u && s0->is_option_disabled(1u));
  NV_CHECK(s0->display_text().first == "Pick country" && s0->display_text().second);
  NV_CHECK(s0->label == "Country" && s0->tint.has_value() && s0->tint->packed == h::rgba(37, 99, 235));

  // UIA `Expand` / `Collapse` route cleanly to `WinSelectComponent` without spurious `Change` events.
  const size_t before_exp = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kSel, WinNativeA11yAction{WinA11yActionKind::Expand, 0.0, 0u, 0u, {}}));
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kSel, WinNativeA11yAction{WinA11yActionKind::Collapse, 0.0, 0u, 0u, {}}));
  NV_CHECK(app.events.size() == before_exp);

  // UIA `SetValue` rejects disabled option "Germany" and dispatches `Change(2)` for "Japan".
  const size_t before_dis = app.events.size();
  const WinNativeA11yAction set_dis{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "Germany"};
  NV_CHECK(host.visual_tree().handle_native_a11y_action(kSel, set_dis));
  NV_CHECK(app.events.size() == before_dis);

  const size_t before_ok = app.events.size();
  const WinNativeA11yAction set_ok{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "Japan"};
  NV_CHECK(host.visual_tree().handle_native_a11y_action(kSel, set_ok));
  size_t sel_evs = 0u;
  for (size_t i = before_ok; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSel && app.events[i].ev.table == NV_TABLE_SELECT_KEY &&
        app.events[i].ev.event == NV_SELECT_EVENT_CHANGE) {
      NV_CHECK(nv::select::decode_select_index(app.events[i].ev.payload[0]) == 2u);
      ++sel_evs;
    }
  }
  NV_CHECK(sel_evs == 1u);

  // In-place resource mutation updates decoded options + RTL + ancestor disabled.
  const std::array<nv::select::SelectOptionView, 2> opts2{{{"us", "USA", false}, {"jp", "Nippon", false}}};
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts2));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 1u);
  w.set(kSel, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  const auto* s1 = nv::select_windows::select_state(host.visual_tree(), kSel);
  NV_CHECK(s1 != nullptr && s1->options.size() == 2u && s1->display_text().first == "Nippon");
  NV_CHECK(s1->rtl && s1->core_disabled && s1->effective_disabled());

  // Child deferral + detach.
  w.create(kChild);
  sized(w, kChild, 12.0f, 12.0f);
  const uint32_t sel_kids[] = {kChild};
  w.set_children(kSel, sel_kids);
  flush(host);
  NV_CHECK(nv::select_windows::select_state(host.visual_tree(), kSel)->defer_to_children());

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(!nv::select_windows::select_state(host.visual_tree(), kSel)->defer_to_children());

  w.detach(kSel, NV_TABLE_SELECT_DESC);
  flush(host);
  NV_CHECK(nv::select_windows::select_count(host.visual_tree()) == 0u);
  NV_CHECK(nv::select_windows::select_state(host.visual_tree(), kSel) == nullptr);
}
#endif

#if NV_MOD_DATE_PICKER
void test_win_date_picker_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kDp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kDp);
  sized(w, kParent, 260.0f, 80.0f);
  sized(w, kDp, 160.0f, 36.0f);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, 20250101u);  // clamped to 20260101
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MIN, 20261231u);    // inverted
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MAX, 20260101u);
  (void)w.set_str(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_PLACEHOLDER, "Select date");
  (void)w.set_str(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_LABEL, "Start date");
  w.set_events(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_EVENTS_WORD, NV_DATE_PICKER_EVENT_SET_CHANGE);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kDp};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 260.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::date_picker_windows::date_picker_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::date_picker_windows::date_picker_state(host.visual_tree(), kDp);
  NV_CHECK(s0 != nullptr && s0->min == 20260101 && s0->max == 20261231 && s0->clamped_value() == 20260101);
  NV_CHECK(s0->label == "Start date" && !s0->effective_disabled());

  // UIA `SetValue` clamps `"2027-05-01"` -> `20261231` and dispatches `DatePickerEvent::Change`.
  const size_t before_uia = app.events.size();
  const WinNativeA11yAction set_hi{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "2027-05-01"};
  NV_CHECK(host.visual_tree().handle_native_a11y_action(kDp, set_hi));
  size_t dp_evs = 0u;
  for (size_t i = before_uia; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kDp && app.events[i].ev.table == NV_TABLE_DATE_PICKER_KEY &&
        app.events[i].ev.event == NV_DATE_PICKER_EVENT_CHANGE) {
      NV_CHECK(nv::date_picker::decode_date_payload(app.events[i].ev.payload[0]) == 20261231);
      ++dp_evs;
    }
  }
  NV_CHECK(dp_evs == 1u);

  // RTL + ancestor disabled suppresses UIA `SetValue`.
  w.set(kDp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  const auto* s1 = nv::date_picker_windows::date_picker_state(host.visual_tree(), kDp);
  NV_CHECK(s1 != nullptr && s1->rtl && s1->core_disabled && s1->effective_disabled());
  const size_t before_dis = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(kDp, set_hi));
  NV_CHECK(app.events.size() == before_dis);

  // Child deferral + detach.
  w.create(kChild);
  sized(w, kChild, 12.0f, 12.0f);
  const uint32_t dp_kids[] = {kChild};
  w.set_children(kDp, dp_kids);
  flush(host);
  NV_CHECK(nv::date_picker_windows::date_picker_state(host.visual_tree(), kDp)->defer_to_children());

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(!nv::date_picker_windows::date_picker_state(host.visual_tree(), kDp)->defer_to_children());

  w.detach(kDp, NV_TABLE_DATE_PICKER_DESC);
  flush(host);
  NV_CHECK(nv::date_picker_windows::date_picker_count(host.visual_tree()) == 0u);
  NV_CHECK(nv::date_picker_windows::date_picker_state(host.visual_tree(), kDp) == nullptr);
}
#endif

}  // namespace

void nv_test_win_select_date_picker() {
#if NV_MOD_SELECT
  test_win_select_native_state();
#endif
#if NV_MOD_DATE_PICKER
  test_win_date_picker_native_state();
#endif
}
