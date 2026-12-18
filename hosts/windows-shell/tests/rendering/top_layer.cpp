// Windows top-layer contract over the shared `host::testing::TopLayerScene`: portal out of a
// clipped parent, modal inertness (background hit-test, wheel and Tab blocked; never disabled),
// focus into the modal and back to the opener, the scrim color the renderer paints is the item's,
// keep-alive close / reopen, Escape forwarded as a plain key (the runtime's close request, never a
// host close; `handled` iff an open overlay would close), and pointer-down light dismiss (modal
// swallows, popover lets the press through, anchor excluded).
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/host/testing/top_layer_scene.hpp>

#include <cstdio>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
using S = h::testing::TopLayerScene;

size_t key_downs(const ScriptedApp& app, std::string_view key) {
  size_t n = 0u;
  for (const auto& e : app.events) {
    n += e.ev.table == NV_TABLE_INTERACTION && e.ev.event == NV_INTERACTION_EVENT_KEY_DOWN && e.key() == key;
  }
  return n;
}

void test_top_layer_contract() {
  ScriptedApp app;
  S::mount(app.w);
  const auto owner = make_host(WinHostConfig{.width = 640.0f, .height = 420.0f});
  NvWinHost& host = *owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  // Closed: realized (keep-alive), not painted or hit-testable.
  NV_CHECK(host.visual_tree().find(S::kModal) != nullptr && host.visual_tree().find(S::kField) != nullptr);
  NV_CHECK(!host.has_open_modal_overlay() && host.visual_tree().top_layer().empty());
  const uint64_t created = host.visual_tree().created_count();
  (void)host.set_focused_node(S::kTrigger);
  NV_CHECK(host.focused_node() == S::kTrigger);

  // Open: portal (centered, outside the clip), scrim color from the item, focus moved inside.
  S::set_modal(app.w, S::kModalOpen);
  flush(host);
  NV_CHECK(host.has_open_modal_overlay() && host.visual_tree().created_count() == created);
  const auto overlays = host.visual_tree().top_layer().overlays();
  NV_CHECK(overlays.size() == 1u && overlays[0].node_id == S::kModal && overlays[0].backdrop_color == S::kScrimColor);
  NV_CHECK(h::overlay_has_scrim(overlays[0]) && h::overlay_is_modal(overlays[0]));
  const auto modal_frame = host.visual_tree().frame_of(S::kModal);
  NV_CHECK(modal_frame.has_value() && modal_frame->rect.x > 100.0f && modal_frame->rect.y > 60.0f);
  NV_CHECK(host.focused_node() == S::kModalBtn);
  NV_CHECK(host.step_tab_focus(false) == S::kField && host.step_tab_focus(false) == S::kModalBtn);
  // Inert background: no hit, no wheel, nothing pressed below.
  NV_CHECK(host.visual_tree().hit_test(10.0f, 10.0f) == nullptr && !host.wheel_at(10.0f, 10.0f, 0.0f, 40.0f));
  NV_CHECK(!host.visual_tree().find(S::kTrigger)->interaction.disabled);

  // Escape: a plain key; a non-escapable modal swallows the request (not handled, no close).
  app.events.clear();
  KeyResult esc = host.handle_key(true, "Escape", "Escape", 0u, 27u);
  NV_CHECK(esc.dispatched && !esc.handled && key_downs(app, "Escape") == 1u && app.close_count() == 0u);
  S::set_modal(app.w, S::kModalOpen | NV_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  flush(host);
  app.events.clear();
  esc = host.handle_key(true, "Escape", "Escape", 0u, 27u);
  NV_CHECK(esc.handled && key_downs(app, "Escape") == 1u && app.close_count(S::kModal) == 1u &&
            app.close_count() == 1u);

  // Backdrop press: light dismiss, swallowed.
  app.events.clear();
  NV_CHECK((click(host, 630.0f, 410.0f) & NV_POINTER_OUTCOME_MODAL_BARRIER) != 0u);
  NV_CHECK(app.close_count(S::kModal) == 1u && app.count(NV_INTERACTION_EVENT_PRESS) == 0u);

  // Close: kept alive, background live again, focus back to the opener.
  S::set_modal(app.w, 0u);
  flush(host);
  NV_CHECK(!host.has_open_modal_overlay() && host.visual_tree().created_count() == created);
  NV_CHECK(host.visual_tree().find(S::kField) != nullptr && host.focused_node() == S::kTrigger);
  NV_CHECK(!host.visual_tree().frame_of(S::kModalBtn).has_value() || !host.visual_tree().frame_of(S::kModalBtn)->visible);
  NV_CHECK(host.visual_tree().hit_test(10.0f, 10.0f) != nullptr);

  // Popover: a press on its anchor keeps it, one elsewhere closes it and still presses below.
  S::set_popover(app.w, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  NV_CHECK(host.visual_tree().top_layer().overlays().size() == 1u && !host.has_open_modal_overlay());
  app.events.clear();
  (void)click(host, 10.0f, 10.0f);  // its anchor
  NV_CHECK(app.close_count() == 0u && app.count(NV_INTERACTION_EVENT_PRESS, S::kTrigger) == 1u);
  (void)click(host, 95.0f, 55.0f);
  NV_CHECK(app.close_count(S::kPopover) == 1u);
}

void test_modal_focus_contract() {
  ScriptedApp app;
  S::mount(app.w);
  S::mount_nested(app.w);
  const auto owner = make_host(WinHostConfig{.width = 640.0f, .height = 420.0f});
  NvWinHost& host = *owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const char* failed = S::modal_focus_contract(
      app.w, [&] { flush(host); }, [&] { return host.focused_node(); },
      [&](uint32_t node) { (void)host.set_focused_node(node); });
  if (failed != nullptr) std::fprintf(stderr, "windows modal focus contract: %s\n", failed);
  NV_CHECK(failed == nullptr);
}

// A non-modal overlay root covers where its `nv.transform` paints it, not its layout rect: a
// point in the rect but off the rotated box reaches the content below.
void test_transformed_popover_hit_test() {
  ScriptedApp app;
  S::mount(app.w);
  const auto owner = make_host(WinHostConfig{.width = 640.0f, .height = 420.0f});
  NvWinHost& host = *owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  S::set_popover(app.w, NV_OVERLAY_FLAGS_OPEN);
  flush(host);
  const auto frame = host.visual_tree().frame_of(S::kPopover);
  NV_CHECK(frame.has_value() && frame->rect.width == 120.0f && frame->rect.height == 32.0f);
  const float cx = frame->rect.x + 60.0f, cy = frame->rect.y + 16.0f;
  const WinNodeVisual* pop = host.visual_tree().find(S::kPopover);
  NV_CHECK(host.visual_tree().hit_test(cx + 50.0f, cy) == pop);
  S::set_popover(app.w, 0u);
  flush(host);
  const WinNodeVisual* below = host.visual_tree().hit_test(cx + 50.0f, cy);

  // rotate(90deg) about its center: 32 wide, 120 tall.
  app.w.set_f32(S::kPopover, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 90.0f);
  S::set_popover(app.w, NV_OVERLAY_FLAGS_OPEN);
  flush(host);
  NV_CHECK(host.visual_tree().hit_test(cx, cy - 40.0f) == pop && host.visual_tree().hit_test(cx, cy + 55.0f) == pop);
  NV_CHECK(host.visual_tree().hit_test(cx + 50.0f, cy) == below);
  NV_CHECK(host.visual_tree().hit_test(cx - 50.0f, cy) != pop);

  // A zero-scale modal paints nothing to hit, yet its barrier still swallows.
  S::set_popover(app.w, 0u);
  S::set_modal(app.w, S::kModalOpen);
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_Y, 0.0f);
  flush(host);
  const auto modal = host.visual_tree().frame_of(S::kModal);
  NV_CHECK(modal.has_value());
  NV_CHECK(host.visual_tree().hit_test(modal->rect.x + 10.0f, modal->rect.y + 10.0f) == nullptr);
  NV_CHECK(host.visual_tree().hit_test(10.0f, 10.0f) == nullptr);
}

void test_hit_outset_priority_cursor_and_clipping() {
  constexpr uint32_t kCard = 2u, kSib = 3u, kBtn = 4u, kClip = 5u, kClipped = 6u;
  ScriptedApp app;
  auto& w = app.w;
  const auto place = [&](uint32_t id, float x, float y, float width, float height) {
    w.create(id);
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(width));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(height));
  };
  const auto outset = [&](uint32_t id, uint8_t px) {
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_TOP, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_RIGHT, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_BOTTOM, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_LEFT, px);
  };
  w.create(1u);
  place(kCard, 20.0f, 20.0f, 200.0f, 120.0f);
  place(kSib, 40.0f, 40.0f, 16.0f, 16.0f);
  w.set(kSib, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_TEXT);
  place(kBtn, 60.0f, 40.0f, 16.0f, 16.0f);
  w.set(kBtn, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_POINTER);
  w.set_bool(kBtn, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  outset(kBtn, 12u);
  place(kClip, 240.0f, 20.0f, 40.0f, 40.0f);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);
  place(kClipped, 0.0f, 0.0f, 12.0f, 12.0f);
  outset(kClipped, 10u);
  const uint32_t root_kids[] = {kCard, kClip};
  const uint32_t card_kids[] = {kSib, kBtn};
  const uint32_t clip_kids[] = {kClipped};
  w.set_children(1u, root_kids);
  w.set_children(kCard, card_kids);
  w.set_children(kClip, clip_kids);

  const auto owner = make_host(WinHostConfig{.width = 400.0f, .height = 300.0f});
  NvWinHost& host = *owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  flush(host);
  const auto& tree = host.visual_tree();
  const WinNodeVisual* card = tree.find(kCard);
  const WinNodeVisual* sib = tree.find(kSib);
  const WinNodeVisual* btn = tree.find(kBtn);
  const WinNodeVisual* clipped = tree.find(kClipped);
  NV_CHECK(tree.hit_test(104.0f, 68.0f) == btn);
  NV_CHECK(host.cursor_at(104.0f, 68.0f) == NV_CURSOR_KIND_POINTER);
  NV_CHECK(host.focus_target(104.0f, 68.0f) == std::optional<uint32_t>{kBtn});
  NV_CHECK(tree.hit_test(78.0f, 68.0f) == btn);
  NV_CHECK(tree.hit_test(72.0f, 68.0f) == sib);  // sibling real box beats btn's ring
  NV_CHECK(host.cursor_at(72.0f, 68.0f) == NV_CURSOR_KIND_TEXT);
  NV_CHECK(tree.hit_test(110.0f, 68.0f) == card);
  NV_CHECK(tree.hit_test(258.0f, 26.0f) == clipped);
  NV_CHECK(tree.hit_test(235.0f, 26.0f) == nullptr);  // clipped by overflow: hidden
}

}  // namespace

void nv_test_win_top_layer() {
  test_top_layer_contract();
  test_modal_focus_contract();
  test_transformed_popover_hit_test();
  test_hit_outset_priority_cursor_and_clipping();
}
