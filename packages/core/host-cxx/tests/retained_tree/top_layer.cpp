// Live `libnv_runtime` tests of `RetainedTree`'s top layer: only a hoisted top-layer root leaves
// its scene parent (a closed overlay, or an open one a `display: none` ancestor keeps out of the
// top layer, stays nested and hidden); open overlays reach `set_top_layers` back to front with
// their published item (rect, flags, scrim color); a closed overlay keeps its realized subtree
// (keep-alive: the same views, text and state survive close / reopen, never destroyed by a
// close); removing the node destroys it; and `SceneTopLayerTree` resolves scene containment, with
// the published `anchor_node_id`, for the shared pointer-down policy.
#include <cstdio>
#include <span>
#include <vector>

#include "../check.h"
#include "nv/host/testing/recorder.hpp"
#include "nv/host/testing/top_layer_scene.hpp"
#include "nv/host/top_layer_scene.hpp"

namespace {

using namespace nv::host;

struct TopLayerRecorder : testing::MovingRecorder {
  std::vector<TopLayerEntry<Handle>> layers;
  int top_layer_calls = 0;
  void set_top_layers(std::span<const TopLayerEntry<Handle>> entries) {
    layers.assign(entries.begin(), entries.end());
    ++top_layer_calls;
  }
};
using Harness = testing::TreeHarness<TopLayerRecorder>;

void set_options(Nv02Writer& w, uint32_t id, uint32_t options) {
  CHECK(w.set(id, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, options));
}

/// ROOT(1) -> card(2, 120x100) -> [btn(3, debug id "trigger"), ov(4, closed modal) -> [label(5)]]
void mount(Harness& h) {
  Nv02Writer& w = h.w;
  for (uint32_t id = 1u; id <= 5u; ++id) w.create(id);
  w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(120.0f));
  w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(100.0f));
  w.set(3u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(80.0f));
  w.set(3u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(30.0f));
  w.set_str(3u, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "trigger");
  w.set(4u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_percent(50.0f));  // 200px in 400x300 vp
  w.set(4u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(100.0f));
  w.set(4u, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, static_cast<uint32_t>(NV_OVERLAY_LAYER_MODAL));
  set_options(w, 4u, NV_OVERLAY_FLAGS_BACKDROP_SCRIM);
  w.set(5u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(120.0f));
  w.set(5u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(32.0f));
  w.set_str(5u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "hello");
  w.set_children(4u, std::vector<uint32_t>{5u});
  w.set_children(2u, std::vector<uint32_t>{3u, 4u});
  w.set_children(1u, std::vector<uint32_t>{2u});
}

void test_keep_alive_close_and_reopen() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  CHECK(h.submit());
  (void)h.sync();
  // Closed: realized (keep-alive), nested in its parent and hidden, not in the top layer.
  CHECK(h.rec.views.count(4u) == 1u && h.rec.views.count(5u) == 1u);
  CHECK((h.rec.views[2u].children == std::vector<uint32_t>{3u, 4u}) && h.rec.views[4u].hidden);
  CHECK(h.rec.views[4u].children == std::vector<uint32_t>{5u});
  CHECK(h.rec.layers.empty() && h.tree.top_layer().empty());
  const int creates = h.rec.creates;

  // Open: handed to `set_top_layers` with its viewport-CB rect (200x100 centered at (100, 100)).
  set_options(h.w, 4u, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_BACKDROP_SCRIM | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.creates == creates);  // the same views, mounted
  CHECK(h.rec.views[2u].children == std::vector<uint32_t>{3u} && !h.rec.views[4u].hidden);
  CHECK(h.rec.layers.size() == 1u);
  if (h.rec.layers.size() == 1u) {
    const NvOverlayItem& it = h.rec.layers[0].item;
    CHECK(it.node_id == 4u && *h.rec.layers[0].handle == &h.rec.views[4u]);
    CHECK(overlay_is_modal(it) && overlay_has_scrim(it) && overlay_light_dismiss(it) && (it.flags & NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE) == 0u);
    CHECK(it.backdrop_color == 0x8C2A170Fu);  // the table default, rgba(15, 23, 42, 140)
    CHECK(it.width == 200.0f && it.x == 100.0f && it.y == 100.0f);
    CHECK(h.rec.views[4u].local.x == 100.0f && h.rec.views[4u].local.width == 200.0f);
  }
  CHECK(h.tree.top_layer().topmost_modal() == 4u && h.tree.top_layer().close_target() == 0u);

  // Escape policy and the scene's scrim color flow from the overlay table into the item.
  set_options(h.w, 4u, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_BACKDROP_SCRIM | NV_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  h.w.set(4u, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_BACKDROP_COLOR, 0x80FF0000u);
  CHECK(h.submit());
  const int calls = h.rec.top_layer_calls;
  (void)h.sync();
  CHECK(h.rec.top_layer_calls == calls + 1 && h.rec.layers.size() == 1u);
  if (h.rec.layers.size() == 1u) {
    CHECK((h.rec.layers[0].item.flags & NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE) != 0u && !overlay_light_dismiss(h.rec.layers[0].item));
    CHECK(h.rec.layers[0].item.backdrop_color == 0x80FF0000u);
  }
  CHECK(h.tree.top_layer().close_target() == 4u);  // the published fact, mirrored by the sync

  // An unrelated change leaves the top layer alone.
  h.w.set(3u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(31.0f));
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.top_layer_calls == calls + 1);

  // Close: unmounted from the top layer, the subtree and its text state stay alive.
  set_options(h.w, 4u, 0u);
  CHECK(h.submit());
  const int destroys = h.rec.destroys;
  (void)h.sync();
  CHECK(h.rec.layers.empty() && h.tree.top_layer().empty());
  CHECK(h.rec.destroys == destroys && h.rec.creates == creates);
  CHECK(h.rec.views.count(4u) == 1u && h.rec.views[5u].text == "hello");
  CHECK((h.rec.views[2u].children == std::vector<uint32_t>{3u, 4u}) && h.rec.views[4u].hidden);

  // Edits while closed still reach the kept-alive views.
  h.w.set_str(5u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "edited");
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.views[5u].text == "edited");

  // Reopen: the same views come back.
  set_options(h.w, 4u, NV_OVERLAY_FLAGS_OPEN);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.creates == creates && h.rec.layers.size() == 1u && h.rec.views[5u].text == "edited");
  CHECK(h.rec.views[2u].children == std::vector<uint32_t>{3u});

  // Unmounting the overlay in the store destroys it.
  h.w.remove(4u);
  h.w.remove(5u);
  h.w.set_children(2u, std::vector<uint32_t>{3u});
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.views.count(4u) == 0u && h.rec.views.count(5u) == 0u && h.rec.layers.empty());
}

/// An open overlay under a `display: none` ancestor is not hoisted: it nests in its scene parent
/// (hidden with it) instead of being attached nowhere, and returns to the top layer when the
/// ancestor shows again, although the overlay itself never changed.
void test_unhoisted_open_overlay_nests_in_its_parent() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  set_options(h.w, 4u, NV_OVERLAY_FLAGS_OPEN);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.layers.size() == 1u && h.rec.views[2u].children == std::vector<uint32_t>{3u});
  const int creates = h.rec.creates;

  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.layers.empty() && h.tree.top_layer().empty());
  CHECK((h.rec.views[2u].children == std::vector<uint32_t>{3u, 4u}) && h.rec.views[2u].hidden);
  CHECK(h.rec.views[4u].children == std::vector<uint32_t>{5u});

  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.layers.size() == 1u && h.rec.views[2u].children == std::vector<uint32_t>{3u});
  CHECK(h.rec.creates == creates);  // the same views throughout
}

void test_scene_tree_anchor_and_press() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  // A light-dismiss popover anchored to the button.
  h.w.set(4u, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, static_cast<uint32_t>(NV_OVERLAY_LAYER_POPOVER));
  h.w.set_str(4u, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_ANCHOR_ID, "trigger");
  set_options(h.w, 4u, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  CHECK(h.submit());
  (void)h.sync();
  auto guard = h.host->runtime().acquire_scene();
  CHECK(guard.has_value());
  if (!guard) return;
  const SceneReader& scene = guard->reader();
  const SceneTopLayerTree tree{scene};
  CHECK(tree.is_within(5u, 4u) && tree.is_within(4u, 4u) && !tree.is_within(3u, 4u) && tree.is_within(5u, 1u));
  CHECK(!tree.is_within(make_node_id(5u, 7u), 4u));  // stale generation
  const TopLayerPolicy policy = scene.top_layer();
  CHECK(policy.overlays().size() == 1u);
  if (policy.overlays().size() != 1u) return;
  const NvOverlayItem& ov = policy.overlays()[0];
  CHECK(ov.anchor_node_id == 3u);  // the runtime resolved `anchor_id = "trigger"`
  const float out_x = ov.x + ov.width + 20.0f;
  CHECK(policy.press_outcome(out_x, ov.y, 3u, tree) == (PressResult{PressOutcome::Inside, 0u, false}));  // anchor
  CHECK(policy.press_outcome(out_x, ov.y, 2u, tree) == (PressResult{PressOutcome::LightDismiss, 4u, false}));
  CHECK(policy.press_outcome(out_x, ov.y, 5u, tree).outcome == PressOutcome::Inside);
  CHECK(policy.press_outcome(ov.x + 1.0f, ov.y + 1.0f, 0u, tree).outcome == PressOutcome::Inside);

  // Changing only `anchor_node_id` (via `anchor_id`) must re-deliver `set_top_layers`.
  guard.reset();
  const int calls_before = h.rec.top_layer_calls;
  h.w.set_str(2u, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "card_anchor");
  h.w.set_str(4u, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_ANCHOR_ID, "card_anchor");
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.top_layer_calls == calls_before + 1);
  CHECK(h.rec.layers.size() == 1u && h.rec.layers[0].item.anchor_node_id == 2u);
}

void test_modal_focus_contract() {
  using S = testing::TopLayerScene;
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  S::mount(h.w);
  S::mount_nested(h.w);
  OverlayFocusRestore modal_focus;
  uint32_t focused = 0u;
  auto flush = [&] {
    CHECK(h.submit());
    const uint32_t before = focused;
    (void)h.sync();
    modal_focus.update(h.tree.top_layer(), before);
    settle_overlay_focus(
        nullptr, h.host->runtime(), modal_focus, [&] { return focused; }, [&](uint32_t node) { focused = node; },
        [&] {
          uint32_t target = 0u, out_flags = 0u;
          if (h.host->runtime().focus_traverse(0u, NV_FOCUS_DIR_FIRST, NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW, &target,
                                               &out_flags) == NV_RUNTIME_OK &&
              target != 0u) {
            focused = target;
          }
        });
  };
  const char* failed = S::modal_focus_contract(
      h.w, flush, [&] { return focused; }, [&](uint32_t node) { focused = node; });
  CHECK(failed == nullptr);
  if (failed != nullptr) fprintf(stderr, "retained_tree modal_focus_contract failed: %s\n", failed);
}

/// A touch screen: only a text field takes the native focus. When a modal opens with a button before a field, the engine names
/// the button, and the field does not get the focus instead, not in that frame and not in the next one.
void test_refused_focus_goes_to_nobody() {
  using S = testing::TopLayerScene;
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  S::mount(h.w);
  S::mount_nested(h.w);
  OverlayFocusRestore modal_focus;
  uint32_t focused = 0u;
  int asked = 0, traps = 0;
  auto flush = [&] {
    CHECK(h.submit());
    const uint32_t before = focused;
    (void)h.sync();
    modal_focus.update(h.tree.top_layer(), before);
    settle_overlay_focus(
        nullptr, h.host->runtime(), modal_focus, [&] { return focused; },
        [&](uint32_t node) {
          asked += node == S::kModalBtn ? 1 : 0;
          if (node == 0u || node == S::kField) focused = node;
        },
        [&] {
          ++traps;
          focused = S::kField;
        });
  };
  flush();
  S::set_modal(h.w, S::kModalOpen);
  flush();
  CHECK(asked == 1);
  CHECK(focused == 0u && traps == 0);
  S::size(h.w, S::kModal, 210.0f, 120.0f);
  flush();
  CHECK(focused == 0u && traps == 0);
  // Somebody writes in the field: it keeps the focus.
  focused = S::kField;
  flush();
  CHECK(focused == S::kField);
}

}  // namespace

int main() {
  test_keep_alive_close_and_reopen();
  test_unhoisted_open_overlay_nests_in_its_parent();
  test_scene_tree_anchor_and_press();
  test_modal_focus_contract();
  test_refused_focus_goes_to_nobody();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_retained_tree_top_layer_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_retained_tree_top_layer_test: ok\n");
  return 0;
}
