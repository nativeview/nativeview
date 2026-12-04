// Windows top-layer contract over the shared `host::testing::TopLayerScene`: portal out of a
// clipped parent, modal inertness (background hit-test, wheel and Tab blocked; never disabled),
// focus into the modal and back to the opener, the scrim color the renderer paints is the item's,
// keep-alive close / reopen, Escape forwarded as a plain key (the runtime's close request, never a
// host close; `handled` iff an open overlay would close), and pointer-down light dismiss (modal
// swallows, popover lets the press through, anchor excluded).
#include "nve_host_modules.generated.h"
#include "windows_test_helpers.hpp"

#include <nve/host/testing/top_layer_scene.hpp>

#include <cstdio>

namespace {

using namespace nve::win;
using namespace nve::win::test;
namespace h = nve::host;
using S = h::testing::TopLayerScene;

size_t key_downs(const ScriptedApp& app, std::string_view key) {
  size_t n = 0u;
  for (const auto& e : app.events) {
    n += e.ev.table == NVE_TABLE_INTERACTION && e.ev.event == NVE_INTERACTION_EVENT_KEY_DOWN && e.key() == key;
  }
  return n;
}

void test_top_layer_contract() {
  ScriptedApp app;
  S::mount(app.w);
  const auto owner = make_host(WinHostConfig{.width = 640.0f, .height = 420.0f});
  NveWinHost& host = *owner;
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  // Closed: realized (keep-alive), not painted or hit-testable.
  NVE_CHECK(host.visual_tree().find(S::kModal) != nullptr && host.visual_tree().find(S::kField) != nullptr);
  NVE_CHECK(!host.has_open_modal_overlay() && host.visual_tree().top_layer().empty());
  const uint64_t created = host.visual_tree().created_count();
  (void)host.set_focused_node(S::kTrigger);
  NVE_CHECK(host.focused_node() == S::kTrigger);

  // Open: portal (centered, outside the clip), scrim color from the item, focus moved inside.
  S::set_modal(app.w, S::kModalOpen);
  flush(host);
  NVE_CHECK(host.has_open_modal_overlay() && host.visual_tree().created_count() == created);
  const auto overlays = host.visual_tree().top_layer().overlays();
  NVE_CHECK(overlays.size() == 1u && overlays[0].node_id == S::kModal && overlays[0].backdrop_color == S::kScrimColor);
  NVE_CHECK(h::overlay_has_scrim(overlays[0]) && h::overlay_is_modal(overlays[0]));
  const auto modal_frame = host.visual_tree().frame_of(S::kModal);
  NVE_CHECK(modal_frame.has_value() && modal_frame->rect.x > 100.0f && modal_frame->rect.y > 60.0f);
  NVE_CHECK(host.focused_node() == S::kModalBtn);
  NVE_CHECK(host.step_tab_focus(false) == S::kField && host.step_tab_focus(false) == S::kModalBtn);
  // Inert background: no hit, no wheel, nothing pressed below.
  NVE_CHECK(host.visual_tree().hit_test(10.0f, 10.0f) == nullptr && !host.wheel_at(10.0f, 10.0f, 0.0f, 40.0f));
  NVE_CHECK(!host.visual_tree().find(S::kTrigger)->interaction.disabled);

  // Escape: a plain key; a non-escapable modal swallows the request (not handled, no close).
  app.events.clear();
  KeyResult esc = host.handle_key(true, "Escape", "Escape", 0u, 27u);
  NVE_CHECK(esc.dispatched && !esc.handled && key_downs(app, "Escape") == 1u && app.close_count() == 0u);
  S::set_modal(app.w, S::kModalOpen | NVE_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  flush(host);
  app.events.clear();
  esc = host.handle_key(true, "Escape", "Escape", 0u, 27u);
  NVE_CHECK(esc.handled && key_downs(app, "Escape") == 1u && app.close_count(S::kModal) == 1u &&
            app.close_count() == 1u);

  // Backdrop press: light dismiss, swallowed.
  app.events.clear();
  NVE_CHECK(host.pointer_down(630.0f, 410.0f) == 0u);
  NVE_CHECK(app.close_count(S::kModal) == 1u && app.count(NVE_INTERACTION_EVENT_PRESS) == 0u);

  // Close: kept alive, background live again, focus back to the opener.
  S::set_modal(app.w, 0u);
  flush(host);
  NVE_CHECK(!host.has_open_modal_overlay() && host.visual_tree().created_count() == created);
  NVE_CHECK(host.visual_tree().find(S::kField) != nullptr && host.focused_node() == S::kTrigger);
  NVE_CHECK(!host.visual_tree().frame_of(S::kModalBtn).has_value() || !host.visual_tree().frame_of(S::kModalBtn)->visible);
  NVE_CHECK(host.visual_tree().hit_test(10.0f, 10.0f) != nullptr);

  // Popover: a press on its anchor keeps it, one elsewhere closes it and still presses below.
  S::set_popover(app.w, NVE_OVERLAY_FLAGS_OPEN | NVE_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  NVE_CHECK(host.visual_tree().top_layer().overlays().size() == 1u && !host.has_open_modal_overlay());
  app.events.clear();
  NVE_CHECK(host.press_at(10.0f, 10.0f).node_id == S::kTrigger);  // its anchor
  NVE_CHECK(app.close_count() == 0u && app.count(NVE_INTERACTION_EVENT_PRESS, S::kTrigger) == 1u);
  (void)host.press_at(95.0f, 55.0f);
  NVE_CHECK(app.close_count(S::kPopover) == 1u);
}

void test_modal_focus_contract() {
  ScriptedApp app;
  S::mount(app.w);
  S::mount_nested(app.w);
  const auto owner = make_host(WinHostConfig{.width = 640.0f, .height = 420.0f});
  NveWinHost& host = *owner;
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const char* failed = S::modal_focus_contract(
      app.w, [&] { flush(host); }, [&] { return host.focused_node(); },
      [&](uint32_t node) { (void)host.set_focused_node(node); });
  if (failed != nullptr) std::fprintf(stderr, "windows modal focus contract: %s\n", failed);
  NVE_CHECK(failed == nullptr);
}

}  // namespace

void nve_test_win_top_layer() {
  test_top_layer_contract();
  test_modal_focus_contract();
}
