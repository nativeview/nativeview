// Portable Windows `WinToggleComponent` and `WinProgressComponent` native-view plugin tests
// (`make_toggle_component()` / `make_progress_component()`):
//   - verifies `toggle_count` / `toggle_state` across checked, label, tint, direct + ancestor
//     `Interaction.disabled`, `Visual`/`Typography` overrides, visual-child deferral, and detach
//   - verifies `progress_count` / `progress_state` across determinate fraction/step, indeterminate,
//     active vs completed timer intervals (`is_timer_active_at`), inherited typography color,
//     tint/visual overrides, visual-child deferral, and detach
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_TOGGLE
#include <nv/toggle/nv_toggle_tables.generated.h>
#include <nv/toggle/windows/component.hpp>
#endif
#if NV_MOD_PROGRESS
#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/progress/windows/component.hpp>
#endif

#include <cmath>

namespace {

#if NV_MOD_TOGGLE || NV_MOD_PROGRESS
using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
#endif

#if NV_MOD_TOGGLE
void test_win_toggle_native_state() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kToggle = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kToggle);
  sized(w, kParent, 240.0f, 80.0f);
  sized(w, kToggle, 120.0f, 32.0f);
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 0u);
  (void)w.set_str(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_LABEL, "Wi-Fi");
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_TINT, h::rgba(34, 197, 94));
  w.set(kToggle, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(245, 247, 250));
  w.set(kToggle, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(15, 23, 42));
  w.set_f32(kToggle, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 16.0f);
  const uint32_t r_kids[] = {kParent};
  const uint32_t p_kids[] = {kToggle};
  w.set_children(1u, r_kids);
  w.set_children(kParent, p_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 240.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::toggle_windows::toggle_count(host.visual_tree()) == 1u);
  const auto* s0 = nv::toggle_windows::toggle_state(host.visual_tree(), kToggle);
  NV_CHECK(s0 != nullptr && !s0->checked && !s0->effective_disabled() && !s0->defer_to_children());
  NV_CHECK(s0->label == "Wi-Fi");
  NV_CHECK(s0->tint.has_value() && s0->tint->packed == h::rgba(34, 197, 94));
  NV_CHECK(s0->visual_background.has_value() && s0->visual_background->packed == h::rgba(245, 247, 250));
  NV_CHECK(s0->text_color.has_value() && s0->text_color->packed == h::rgba(15, 23, 42));
  NV_CHECK(s0->font_size.has_value() && std::fabs(*s0->font_size - 16.0f) < 1e-4f);

  // Checked + incremental ancestor Interaction.disabled update without touching nv.toggle.
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  const auto* s1 = nv::toggle_windows::toggle_state(host.visual_tree(), kToggle);
  NV_CHECK(s1 != nullptr && s1->checked && s1->core_disabled && s1->effective_disabled());

  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(!nv::toggle_windows::toggle_state(host.visual_tree(), kToggle)->effective_disabled());

  // Visual child toggles `defer_to_children`; `display: none` clears it.
  w.create(kChild);
  sized(w, kChild, 16.0f, 16.0f);
  const uint32_t t_kids[] = {kChild};
  w.set_children(kToggle, t_kids);
  flush(host);
  NV_CHECK(nv::toggle_windows::toggle_state(host.visual_tree(), kToggle)->defer_to_children());

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(!nv::toggle_windows::toggle_state(host.visual_tree(), kToggle)->defer_to_children());

  // Detaching `nv.toggle` unmounts the native component entry cleanly.
  w.detach(kToggle, NV_TABLE_TOGGLE_DESC);
  flush(host);
  NV_CHECK(nv::toggle_windows::toggle_count(host.visual_tree()) == 0u);
  NV_CHECK(nv::toggle_windows::toggle_state(host.visual_tree(), kToggle) == nullptr);
}
#endif

#if NV_MOD_PROGRESS
void test_win_progress_native_state() {
  constexpr uint32_t kProg = 2u;
  constexpr uint32_t kChild = 3u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(16, 185, 129));
  w.create(kProg);
  sized(w, kProg, 160.0f, 16.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 35.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TOTAL, 100.0f);
  const uint32_t kids[] = {kProg};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 60.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  NV_CHECK(nv::progress_windows::progress_count(host.visual_tree()) == 1u);
  const auto* p0 = nv::progress_windows::progress_state(host.visual_tree(), kProg);
  NV_CHECK(p0 != nullptr && !p0->indeterminate() && !p0->defer_to_children());
  NV_CHECK(p0->step_1000_at(0) == 350);
  NV_CHECK(p0->active_color().packed == h::rgba(16, 185, 129));

  // Explicit tint overrides inherited typography fallback color; indeterminate clears fraction.
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TINT, h::rgba(59, 130, 246));
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 1u);
  flush(host);
  const auto* p1 = nv::progress_windows::progress_state(host.visual_tree(), kProg);
  NV_CHECK(p1 != nullptr && p1->indeterminate() && !p1->fraction_at(0).has_value());
  NV_CHECK(p1->active_color().packed == h::rgba(59, 130, 246));

  // Timer interval: `is_timer_active_at` is true before end and false once completed.
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 0u);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_START_S, 1000);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_END_S, 1100);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_COUNTS_DOWN, 1u);
  flush(host);
  const auto* p2 = nv::progress_windows::progress_state(host.visual_tree(), kProg);
  NV_CHECK(p2 != nullptr && p2->has_timer_interval());
  NV_CHECK(p2->is_timer_active_at(1025) && !p2->is_timer_active_at(1100));
  NV_CHECK(p2->step_1000_at(1025) == 750 && p2->step_1000_at(1100) == 0);

  // Visual child toggles `defer_to_children`; `display: none` clears it.
  w.create(kChild);
  sized(w, kChild, 12.0f, 12.0f);
  const uint32_t p_kids[] = {kChild};
  w.set_children(kProg, p_kids);
  flush(host);
  NV_CHECK(nv::progress_windows::progress_state(host.visual_tree(), kProg)->defer_to_children());

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(!nv::progress_windows::progress_state(host.visual_tree(), kProg)->defer_to_children());

  w.detach(kProg, NV_TABLE_PROGRESS_DESC);
  flush(host);
  NV_CHECK(nv::progress_windows::progress_count(host.visual_tree()) == 0u);
  NV_CHECK(nv::progress_windows::progress_state(host.visual_tree(), kProg) == nullptr);
}
#endif

}  // namespace

void nv_test_win_toggle_progress() {
#if NV_MOD_TOGGLE
  test_win_toggle_native_state();
#endif
#if NV_MOD_PROGRESS
  test_win_progress_native_state();
#endif
}
