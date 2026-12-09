// Portable Windows `WinSegmentedControlComponent` and `WinColorPickerComponent` native-view
// plugin tests (`make_segmented_control_component()` / `make_color_picker_component()`).
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_SEGMENTED_CONTROL
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>
#include <nv/segmented_control/windows/component.hpp>
#endif
#if NV_MOD_COLOR_PICKER
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#include <nv/color_picker/windows/component.hpp>
#endif

#include <array>

namespace {

#if NV_MOD_SEGMENTED_CONTROL || NV_MOD_COLOR_PICKER
using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
#endif

#if NV_MOD_SEGMENTED_CONTROL
void test_win_segmented_control_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSeg = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kOptsRes = 72u;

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
  sized(w, kParent, 280.0f, 80.0f);
  sized(w, kSeg, 240.0f, 32.0f);
  w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
  w.define_resource(kOptsRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(opts));
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, kOptsRes);
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 0u);
  (void)w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_LABEL, "Period");
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_TINT, h::rgba(37, 99, 235));
  w.set_events(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD,
               NV_SEGMENTED_CONTROL_EVENT_SET_CHANGE);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kSeg};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 280.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::segmented_control_windows::segmented_control_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::segmented_control_windows::segmented_control_state(host.visual_tree(), kSeg);
  NV_CHECK(s0 != nullptr && s0->options.size() == 3u && s0->is_option_disabled(1u) && s0->style.is_dark);
  NV_CHECK(s0->selected_label() == "Day" && s0->label == "Period");

  // UIA `SetValue` rejects already-selected "Day" (no-op) and disabled "Week", dispatches `Change(2)` for `Increment`.
  const size_t before_noop = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kSeg, WinNativeA11yAction{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "Day"}));
  NV_CHECK(app.events.size() == before_noop);

  const size_t before_dis = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kSeg, WinNativeA11yAction{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "Week"}));
  NV_CHECK(app.events.size() == before_dis);

  const size_t before_inc = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kSeg, WinNativeA11yAction{WinA11yActionKind::Increment, 0.0, 0u, 0u, {}}));
  size_t seg_evs = 0u;
  for (size_t i = before_inc; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSeg && app.events[i].ev.table == NV_TABLE_SEGMENTED_CONTROL_KEY &&
        app.events[i].ev.event == NV_SEGMENTED_CONTROL_EVENT_CHANGE) {
      NV_CHECK(nv::segmented_control::decode_segment_index(app.events[i].ev.payload[0]) == 2u);
      ++seg_evs;
    }
  }
  NV_CHECK(seg_evs == 1u);

  // In-place resource mutation + RTL + ancestor disabled + child deferral + detach.
  const std::array<nv::segmented_control::SegmentOptionView, 2> opts2{{{"a", "24h", false}, {"b", "7d", false}}};
  w.define_resource(kOptsRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(opts2));
  w.set(kSeg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  const auto* s1 = nv::segmented_control_windows::segmented_control_state(host.visual_tree(), kSeg);
  NV_CHECK(s1 != nullptr && s1->options.size() == 2u && s1->selected_label() == "24h" && s1->rtl &&
           s1->effective_disabled());

  w.create(kChild);
  sized(w, kChild, 12.0f, 12.0f);
  const uint32_t seg_kids[] = {kChild};
  w.set_children(kSeg, seg_kids);
  flush(host);
  NV_CHECK(nv::segmented_control_windows::segmented_control_state(host.visual_tree(), kSeg)->defer_to_children());

  w.detach(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC);
  flush(host);
  NV_CHECK(nv::segmented_control_windows::segmented_control_count(host.visual_tree()) == 0u);
}
#endif

#if NV_MOD_COLOR_PICKER
void test_win_color_picker_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kCp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kCp);
  sized(w, kParent, 200.0f, 80.0f);
  sized(w, kCp, 120.0f, 32.0f);
  w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(37, 99, 235, 128));
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, true);
  (void)w.set_str(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_LABEL, "Fill");
  w.set_events(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_EVENTS_WORD,
               NV_COLOR_PICKER_EVENT_SET_CHANGE | NV_COLOR_PICKER_EVENT_SET_COMMIT);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kCp};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::color_picker_windows::color_picker_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::color_picker_windows::color_picker_state(host.visual_tree(), kCp);
  NV_CHECK(s0 != nullptr && s0->supports_alpha && s0->hex_string() == "#2563eb80" && s0->style.is_dark);

  // UIA `SetValue` parses `#10b98160` and emits Change + Commit.
  const size_t before_uia = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kCp, WinNativeA11yAction{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "#10b98160"}));
  size_t ch = 0u, cm = 0u;
  for (size_t i = before_uia; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kCp && app.events[i].ev.table == NV_TABLE_COLOR_PICKER_KEY) {
      NV_CHECK(app.events[i].ev.payload[0] == h::rgba(0x10, 0xB9, 0x81, 0x60));
      if (app.events[i].ev.event == NV_COLOR_PICKER_EVENT_CHANGE) ++ch;
      if (app.events[i].ev.event == NV_COLOR_PICKER_EVENT_COMMIT) ++cm;
    }
  }
  NV_CHECK(ch == 1u && cm == 1u);

  // Disabling `supports_alpha` masks alpha to `0xFF`; ancestor disabled suppresses UIA actions.
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, false);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  const auto* s1 = nv::color_picker_windows::color_picker_state(host.visual_tree(), kCp);
  NV_CHECK(s1 != nullptr && !s1->supports_alpha && s1->hex_string() == "#2563eb" && s1->effective_disabled());
  const size_t before_dis = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kCp, WinNativeA11yAction{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "#ff0000"}));
  NV_CHECK(app.events.size() == before_dis);

  // Child deferral + detach.
  w.create(kChild);
  sized(w, kChild, 12.0f, 12.0f);
  const uint32_t cp_kids[] = {kChild};
  w.set_children(kCp, cp_kids);
  flush(host);
  NV_CHECK(nv::color_picker_windows::color_picker_state(host.visual_tree(), kCp)->defer_to_children());

  // Unmounting `nv.color_picker` synchronously inside `CHANGE` must not UAF or emit stale `COMMIT`.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  const uint32_t no_kids[1] = {0u};
  w.set_children(kCp, std::span<const uint32_t>(no_kids, 0u));
  flush(host);
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kCp && e.ev.table == NV_TABLE_COLOR_PICKER_KEY &&
        e.ev.event == NV_COLOR_PICKER_EVENT_CHANGE) {
      a.w.detach(kCp, NV_TABLE_COLOR_PICKER_DESC);
      a.w.remove(kCp);
      const uint32_t empty_kids[1] = {0u};
      a.w.set_children(kParent, std::span<const uint32_t>(empty_kids, 0u));
    }
  };
  const size_t before_unmount = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(
      kCp, WinNativeA11yAction{WinA11yActionKind::SetValue, 0.0, 0u, 0u, "#ff0000"}));
  app.on_event = {};
  size_t ch_after = 0u, cm_after = 0u;
  for (size_t i = before_unmount; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kCp && app.events[i].ev.table == NV_TABLE_COLOR_PICKER_KEY) {
      if (app.events[i].ev.event == NV_COLOR_PICKER_EVENT_CHANGE) ++ch_after;
      if (app.events[i].ev.event == NV_COLOR_PICKER_EVENT_COMMIT) ++cm_after;
    }
  }
  NV_CHECK(ch_after == 1u && cm_after == 0u);
  NV_CHECK(nv::color_picker_windows::color_picker_count(host.visual_tree()) == 0u);
}
#endif

}  // namespace

void nv_test_win_segmented_color_picker() {
#if NV_MOD_SEGMENTED_CONTROL
  test_win_segmented_control_native_state();
#endif
#if NV_MOD_COLOR_PICKER
  test_win_color_picker_native_state();
#endif
}
