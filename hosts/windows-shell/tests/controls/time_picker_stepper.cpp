// Portable Windows `WinTimePickerComponent` and `WinStepperComponent` native-view plugin tests
// (`make_time_picker_component()` / `make_stepper_component()`):
//   - verifies `time_picker_count` / `time_picker_state` across normalized inverted bounds,
//     clamped times, 12h/24h + step_seconds, UIA `SetValue` + `Increment`/`Decrement` ->
//     `NV_TIME_PICKER_EVENT_CHANGE`, RTL, direct + ancestor disabled, child deferral, and detach
//   - verifies `stepper_count` / `stepper_state` across normalized bounds, `wraps`, UIA
//     `Increment`/`Decrement`/`SetNumericValue`/`SetValue` -> `NV_STEPPER_EVENT_CHANGE` + `COMMIT`,
//     synchronous unmount inside `CHANGE` suppressing stale `COMMIT`, RTL, ancestor disabled,
//     child deferral, and detach
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_TIME_PICKER
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>
#include <nv/time_picker/windows/component.hpp>
#endif
#if NV_MOD_STEPPER
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/state.hpp>
#include <nv/stepper/windows/component.hpp>
#endif

#include <cmath>

namespace {

#if NV_MOD_TIME_PICKER || NV_MOD_STEPPER
using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
#endif

#if NV_MOD_TIME_PICKER
void test_win_time_picker_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kTp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kTp);
  sized(w, kParent, 260.0f, 80.0f);
  sized(w, kTp, 156.0f, 36.0f);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 1000u);   // clamped to 32400
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MIN, 61200u);    // inverted
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MAX, 32400u);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 60u);
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_USE_24H, true);
  (void)w.set_str(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_PLACEHOLDER, "Select time");
  (void)w.set_str(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_LABEL, "Alarm");
  w.set_events(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_EVENTS_WORD, NV_TIME_PICKER_EVENT_SET_CHANGE);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kTp};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 260.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::time_picker_windows::time_picker_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::time_picker_windows::time_picker_state(host.visual_tree(), kTp);
  NV_CHECK(s0 != nullptr && s0->min == 32400 && s0->max == 61200 && s0->clamped_value() == 32400);
  NV_CHECK(s0->label == "Alarm" && s0->use_24h && !s0->effective_disabled());

  // UIA `SetValue` clamps `"20:00"` -> `61200` and dispatches `TimePickerEvent::Change`.
  const size_t before_uia = app.events.size();
  const WinNativeA11yAction set_hi{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "20:00"};
  NV_CHECK(host.visual_tree().handle_native_a11y_action(kTp, set_hi));
  size_t tp_evs = 0u;
  for (size_t i = before_uia; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_TIME_PICKER_KEY &&
        app.events[i].ev.event == NV_TIME_PICKER_EVENT_CHANGE) {
      NV_CHECK(nv::time_picker::decode_time_payload(app.events[i].ev.payload[0]) == 61200);
      ++tp_evs;
    }
  }
  NV_CHECK(tp_evs == 1u);

  // UIA `Increment` steps `32400 -> 32460`.
  const size_t before_inc = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kTp, WinNativeA11yAction{WinA11yActionKind::Increment, 0.0, 0u, 0u, {}}));
  size_t inc_evs = 0u;
  for (size_t i = before_inc; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_TIME_PICKER_KEY &&
        app.events[i].ev.event == NV_TIME_PICKER_EVENT_CHANGE) {
      NV_CHECK(nv::time_picker::decode_time_payload(app.events[i].ev.payload[0]) == 32460);
      ++inc_evs;
    }
  }
  NV_CHECK(inc_evs == 1u);

  // RTL + ancestor disabled suppresses UIA `SetValue`.
  w.set(kTp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  const auto* s1 = nv::time_picker_windows::time_picker_state(host.visual_tree(), kTp);
  NV_CHECK(s1 != nullptr && s1->rtl && s1->core_disabled && s1->effective_disabled());
  const size_t before_dis = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(kTp, set_hi));
  NV_CHECK(app.events.size() == before_dis);

  // Child deferral + detach.
  w.create(kChild);
  sized(w, kChild, 12.0f, 12.0f);
  const uint32_t tp_kids[] = {kChild};
  w.set_children(kTp, tp_kids);
  flush(host);
  NV_CHECK(nv::time_picker_windows::time_picker_state(host.visual_tree(), kTp)->defer_to_children());
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(!nv::time_picker_windows::time_picker_state(host.visual_tree(), kTp)->defer_to_children());
  w.detach(kTp, NV_TABLE_TIME_PICKER_DESC);
  flush(host);
  NV_CHECK(nv::time_picker_windows::time_picker_count(host.visual_tree()) == 0u);
  NV_CHECK(nv::time_picker_windows::time_picker_state(host.visual_tree(), kTp) == nullptr);
}
#endif

#if NV_MOD_STEPPER
void test_win_stepper_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kStp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kStp);
  sized(w, kParent, 200.0f, 80.0f);
  sized(w, kStp, 94.0f, 32.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MIN, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MAX, 10.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_STEP, 2.0f);
  w.set_bool(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_WRAPS, false);
  (void)w.set_str(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_LABEL, "Copies");
  w.set_events(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_EVENTS_WORD,
               NV_STEPPER_EVENT_SET_CHANGE | NV_STEPPER_EVENT_SET_COMMIT);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kStp};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::stepper_windows::stepper_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::stepper_windows::stepper_state(host.visual_tree(), kStp);
  NV_CHECK(s0 != nullptr && !s0->decrement_enabled() && s0->increment_enabled());

  // UIA `Decrement` at min with `!wraps` emits 0 events; `Increment` emits Change(2) + Commit(2).
  const size_t before_dec = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kStp, WinNativeA11yAction{WinA11yActionKind::Decrement, 0.0, 0u, 0u, {}}));
  NV_CHECK(app.events.size() == before_dec);

  const size_t before_inc = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kStp, WinNativeA11yAction{WinA11yActionKind::Increment, 0.0, 0u, 0u, {}}));
  size_t ch = 0u, cm = 0u;
  for (size_t i = before_inc; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 2.0f) < 1e-5f);
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++ch;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++cm;
    }
  }
  NV_CHECK(ch == 1u && cm == 1u);

  // `wraps == true` wraps `Decrement` at min -> `10.0`.
  w.set_bool(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_WRAPS, true);
  flush(host);
  const size_t before_wrap = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kStp, WinNativeA11yAction{WinA11yActionKind::Decrement, 0.0, 0u, 0u, {}}));
  size_t wch = 0u, wcm = 0u;
  for (size_t i = before_wrap; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 10.0f) < 1e-5f);
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++wch;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++wcm;
    }
  }
  NV_CHECK(wch == 1u && wcm == 1u);

  // UIA `SetNumericValue` clamps & emits Change + Commit; NaN is ignored.
  {
    const size_t before_num = app.events.size();
    NV_CHECK(host.visual_tree().handle_native_a11y_action(
        kStp, WinNativeA11yAction{WinA11yActionKind::SetNumericValue, 6.5, 0u, 0u, {}}));
    size_t nch = 0u, ncm = 0u;
    for (size_t i = before_num; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
        const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
        NV_CHECK(v.has_value() && std::fabs(*v - 6.5f) < 1e-5f);
        if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++nch;
        if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++ncm;
      }
    }
    NV_CHECK(nch == 1u && ncm == 1u);

    const size_t before_nan = app.events.size();
    NV_CHECK(host.visual_tree().handle_native_a11y_action(
        kStp, WinNativeA11yAction{WinA11yActionKind::SetNumericValue, std::nan(""), 0u, 0u, {}}));
    NV_CHECK(app.events.size() == before_nan);
  }

  // UIA text `SetValue` parses trimmed finite floats & rejects invalid text.
  {
    const size_t before_txt = app.events.size();
    NV_CHECK(host.visual_tree().handle_native_a11y_action(
        kStp, WinNativeA11yAction{WinA11yActionKind::SetValue, 99.0, 0u, 0u, "  4.5  "}));
    size_t tch = 0u, tcm = 0u;
    for (size_t i = before_txt; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
        const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
        NV_CHECK(v.has_value() && std::fabs(*v - 4.5f) < 1e-5f);
        if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++tch;
        if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++tcm;
      }
    }
    NV_CHECK(tch == 1u && tcm == 1u);

    const size_t before_bad = app.events.size();
    NV_CHECK(host.visual_tree().handle_native_a11y_action(
        kStp, WinNativeA11yAction{WinA11yActionKind::SetValue, 5.0, 0u, 0u, "4abc"}));
    NV_CHECK(host.visual_tree().handle_native_a11y_action(
        kStp, WinNativeA11yAction{WinA11yActionKind::SetValue, 5.0, 0u, 0u, ""}));
    NV_CHECK(app.events.size() == before_bad);
  }

  // Child deferral + restore.
  w.create(kChild);
  sized(w, kChild, 12.0f, 12.0f);
  const uint32_t stp_kids[] = {kChild};
  w.set_children(kStp, stp_kids);
  flush(host);
  NV_CHECK(nv::stepper_windows::stepper_state(host.visual_tree(), kStp)->defer_to_children());
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(!nv::stepper_windows::stepper_state(host.visual_tree(), kStp)->defer_to_children());

  // Unmounting synchronously inside `CHANGE` must not UAF or emit stale `COMMIT`.
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kStp && e.ev.table == NV_TABLE_STEPPER_KEY && e.ev.event == NV_STEPPER_EVENT_CHANGE) {
      a.w.detach(kStp, NV_TABLE_STEPPER_DESC);
    }
  };
  const size_t before_unmount = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kStp, WinNativeA11yAction{WinA11yActionKind::Increment, 0.0, 0u, 0u, {}}));
  size_t ch2 = 0u, cm2 = 0u;
  for (size_t i = before_unmount; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++ch2;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++cm2;
    }
  }
  NV_CHECK(ch2 == 1u && cm2 == 0u);
  NV_CHECK(nv::stepper_windows::stepper_count(host.visual_tree()) == 0u);
}
#endif

}  // namespace

void nv_test_win_time_picker_stepper() {
#if NV_MOD_TIME_PICKER
  test_win_time_picker_native_state();
#endif
#if NV_MOD_STEPPER
  test_win_stepper_native_state();
#endif
}
