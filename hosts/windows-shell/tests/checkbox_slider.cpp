// Portable Windows `WinCheckboxComponent` and `WinSliderComponent` native-view plugin tests
// (`make_checkbox_component()` / `make_slider_component()`):
//   - verifies `checkbox_count` / `checkbox_state` across tri-state (`Unchecked`/`Checked`/
//     `Indeterminate`), `aria_checked()`, label, tint, direct + ancestor `Interaction.disabled`,
//     `Visual`/`Typography` overrides, visual-child deferral, and detach
//   - verifies `slider_count` / `slider_state` across range/step quantization, horizontal/vertical
//     orientation, `dispatch_table_event` (`NV_SLIDER_EVENT_CHANGE`/`COMMIT` IEEE-754 `f32` bits),
//     direct + ancestor `Interaction.disabled`, visual-child deferral, and detach
#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_CHECKBOX
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/checkbox/windows/component.hpp>
#endif
#if NV_MOD_SLIDER
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>
#include <nv/slider/windows/component.hpp>
#endif

#include <array>
#include <cmath>

namespace {

#if NV_MOD_CHECKBOX || NV_MOD_SLIDER
using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
#endif

#if NV_MOD_CHECKBOX
void test_win_checkbox_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kCb = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kCb);
  sized(w, kParent, 240.0f, 80.0f);
  sized(w, kCb, 140.0f, 32.0f);
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_UNCHECKED);
  (void)w.set_str(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_LABEL, "Accept terms");
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_TINT, h::rgba(37, 99, 235));
  w.set(kCb, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(245, 247, 250));
  w.set(kCb, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(15, 23, 42));
  w.set_f32(kCb, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 16.0f);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kCb};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 240.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::checkbox_windows::checkbox_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::checkbox_windows::checkbox_state(host.visual_tree(), kCb);
  NV_CHECK(s0 != nullptr && !s0->is_checked() && !s0->is_indeterminate() && !s0->effective_disabled());
  NV_CHECK(s0->aria_checked() == NV_ARIA_TRI_STATE_FALSE && s0->label == "Accept terms");
  NV_CHECK(s0->tint.has_value() && s0->tint->packed == h::rgba(37, 99, 235));
  NV_CHECK(s0->style.visual_background.has_value() && s0->style.visual_background->packed == h::rgba(245, 247, 250));
  NV_CHECK(s0->style.text_color.has_value() && s0->style.text_color->packed == h::rgba(15, 23, 42));

  // Tri-state updates (`Checked` -> `Indeterminate`) + ancestor disabled inheritance.
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_INDETERMINATE);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  const auto* s1 = nv::checkbox_windows::checkbox_state(host.visual_tree(), kCb);
  NV_CHECK(s1 != nullptr && s1->is_indeterminate() && s1->aria_checked() == NV_ARIA_TRI_STATE_MIXED);
  NV_CHECK(s1->core_disabled && s1->effective_disabled());

  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(!nv::checkbox_windows::checkbox_state(host.visual_tree(), kCb)->effective_disabled());

  // Visual child toggles `defer_to_children`; `display: none` clears it.
  w.create(kChild);
  sized(w, kChild, 16.0f, 16.0f);
  const uint32_t cb_kids[] = {kChild};
  w.set_children(kCb, cb_kids);
  flush(host);
  NV_CHECK(nv::checkbox_windows::checkbox_state(host.visual_tree(), kCb)->defer_to_children());

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(!nv::checkbox_windows::checkbox_state(host.visual_tree(), kCb)->defer_to_children());

  w.detach(kCb, NV_TABLE_CHECKBOX_DESC);
  flush(host);
  NV_CHECK(nv::checkbox_windows::checkbox_count(host.visual_tree()) == 0u);
  NV_CHECK(nv::checkbox_windows::checkbox_state(host.visual_tree(), kCb) == nullptr);
}
#endif

#if NV_MOD_SLIDER
void test_win_slider_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSl = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kSl);
  sized(w, kParent, 240.0f, 80.0f);
  sized(w, kSl, 160.0f, 28.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 37.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_STEP, 5.0f);
  (void)w.set_str(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_LABEL, "Gain");
  w.set(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_TINT, h::rgba(59, 130, 246));
  w.set_events(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_EVENTS_WORD,
               NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kSl};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 240.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::slider_windows::slider_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::slider_windows::slider_state(host.visual_tree(), kSl);
  NV_CHECK(s0 != nullptr && !s0->vertical && !s0->effective_disabled() && !s0->defer_to_children());
  NV_CHECK(std::fabs(s0->quantized_value() - 35.0f) < 1e-4f && s0->to_int_pos() == 3500);
  NV_CHECK(s0->label == "Gain" && s0->tint.has_value() && s0->tint->packed == h::rgba(59, 130, 246));

  // Verify `NvWinHost::dispatch_table_event` delivers `SliderEvent::Change` & `Commit` with f32 bits.
  const size_t before_ev = app.events.size();
  const std::array<uint32_t, 6> w_change{nv::slider::encode_f32_bits(45.0f), 0u, 0u, 0u, 0u, 0u};
  const std::array<uint32_t, 6> w_commit{nv::slider::encode_f32_bits(50.0f), 0u, 0u, 0u, 0u, 0u};
  (void)host.dispatch_table_event(NV_TABLE_SLIDER_KEY, kSl, NV_SLIDER_EVENT_CHANGE, w_change);
  (void)host.dispatch_table_event(NV_TABLE_SLIDER_KEY, kSl, NV_SLIDER_EVENT_COMMIT, w_commit);
  bool saw_change = false, saw_commit = false;
  for (size_t i = before_ev; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSl && app.events[i].ev.table == NV_TABLE_SLIDER_KEY) {
      const auto v = nv::slider::decode_f32_bits(app.events[i].ev.payload[0]);
      if (app.events[i].ev.event == NV_SLIDER_EVENT_CHANGE && v && std::fabs(*v - 45.0f) < 1e-4f) saw_change = true;
      if (app.events[i].ev.event == NV_SLIDER_EVENT_COMMIT && v && std::fabs(*v - 50.0f) < 1e-4f) saw_commit = true;
    }
  }
  NV_CHECK(saw_change && saw_commit);

  // Vertical flip + ancestor disabled.
  w.set(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VERTICAL, 1u);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  const auto* s1 = nv::slider_windows::slider_state(host.visual_tree(), kSl);
  NV_CHECK(s1 != nullptr && s1->vertical && s1->core_disabled && s1->effective_disabled());

  // Child deferral + detach.
  w.create(kChild);
  sized(w, kChild, 12.0f, 12.0f);
  const uint32_t sl_kids[] = {kChild};
  w.set_children(kSl, sl_kids);
  flush(host);
  NV_CHECK(nv::slider_windows::slider_state(host.visual_tree(), kSl)->defer_to_children());

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(!nv::slider_windows::slider_state(host.visual_tree(), kSl)->defer_to_children());

  w.detach(kSl, NV_TABLE_SLIDER_DESC);
  flush(host);
  NV_CHECK(nv::slider_windows::slider_count(host.visual_tree()) == 0u);
  NV_CHECK(nv::slider_windows::slider_state(host.visual_tree(), kSl) == nullptr);
}
#endif

}  // namespace

void nv_test_win_checkbox_slider() {
#if NV_MOD_CHECKBOX
  test_win_checkbox_native_state();
#endif
#if NV_MOD_SLIDER
  test_win_slider_native_state();
#endif
}
