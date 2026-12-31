// C++20 suite: the press that moves the focus (`nv/host/focus_press.hpp`) over the generated vectors of the Rust reference
// ([INV:press-focus-conformance]).
#include <nv/host/focus_press.hpp>
#include <nv/host/testing/sticky_fixture.hpp>

#include <cstdint>
#include <cstdio>
#include <vector>

#include "../check.h"
#include "../press_focus_vectors.generated.hpp"

using namespace nv::host;
using nv::host::testing::DenseTableBuf;
using nv::host::testing::StickySceneFixture;
namespace vectors = nv::host::press_focus_vectors;

namespace {

/// The node in `slot` (0: nothing).
uint32_t id_of(uint32_t slot) { return slot != 0u ? StickySceneFixture::nid(slot) : 0u; }

void goes_where_the_reference_says(const vectors::TargetVector& c) {
  const int before = g_failures;
  const uint32_t capacity = static_cast<uint32_t>(c.nodes.size()) + 1u;
  constexpr uint32_t kSlot = 4u;  // the fixture has four tables of its own
  StickySceneFixture f(capacity);
  DenseTableBuf interaction(NV_TABLE_INTERACTION_DESC, kSlot, capacity);
  f.facts.focusable.assign(capacity, 0u);
  for (uint32_t slot = 1u; slot <= c.nodes.size(); ++slot) {
    const vectors::Node& n = c.nodes[slot - 1u];
    std::vector<uint32_t> kids;
    for (uint32_t kid = slot + 1u; kid <= c.nodes.size(); ++kid) {
      if (c.nodes[kid - 1u].parent == slot) kids.push_back(kid);
    }
    f.node(slot, n.parent, kids, {0.0f, 0.0f, 10.0f, 10.0f});
    f.facts.focusable[slot] = n.is_focusable ? 1u : 0u;
    // Only some nodes have a row, as in an app.
    if (n.keeps_focus) {
      interaction.set(slot, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, 1u);
      f.mark_table(slot, kSlot);
    }
  }
  f.extra_tables.push_back(interaction.view());
  const NvSceneView view = f.view();
  const auto scene = SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene.has_value()) return;
  for (const vectors::Press& p : c.presses) {
    const uint32_t target = node_index(press_focus_target(*scene, id_of(p.hit), id_of(p.focused)));
    CHECK(target == p.target);
    if (target != p.target) {
      std::fprintf(stderr, "  a press on %u while %u has the focus gives it to %u, not to %u\n", p.hit, p.focused, target, p.target);
    }
  }
  if (g_failures != before) std::fprintf(stderr, "in press-focus vector `%s`\n", c.name);
}

void finds_the_press_of_the_reference(const vectors::PressVector& c) {
  const int before = g_failures;
  FocusPress press;
  NvGestureSettings limits{};
  limits.touch_slop_dp = c.slop;
  limits.long_press_ms = c.long_press_ms;
  press.set_limits(limits);
  for (const vectors::Sample& s : c.samples) {
    const FocusPress::Sample sample{s.event, s.id, s.pointer_type, s.button, s.x, s.y, s.timestamp_us};
    CHECK(press.before(sample) == s.before);
    CHECK(press.after(sample, s.outcome) == s.after);
  }
  if (g_failures != before) std::fprintf(stderr, "in press-focus vector `%s`\n", c.name);
}

/// Without limits of the OS, those of the engine hold, and nothing is left of contacts that were cleared.
void has_defaults_and_forgets() {
  const auto finger = [](uint8_t event, float x, uint64_t ms) {
    return FocusPress::Sample{event, 7u, NV_POINTER_TYPE_TOUCH, 0u, x, 0.0f, ms * 1'000u};
  };
  FocusPress press;
  press.set_limits({});
  CHECK(!press.before(finger(NV_INTERACTION_EVENT_POINTER_DOWN, 0.0f, 0u)));
  CHECK(press.before(finger(NV_INTERACTION_EVENT_POINTER_UP, static_cast<float>(NV_TOUCH_SLOP_DP), NV_LONG_PRESS_MS - 1u)));
  CHECK(!press.before(finger(NV_INTERACTION_EVENT_POINTER_DOWN, 0.0f, 0u)));
  press.clear();
  CHECK(!press.before(finger(NV_INTERACTION_EVENT_POINTER_UP, 0.0f, 10u)));
  CHECK(!press.before(finger(NV_INTERACTION_EVENT_POINTER_DOWN, 0.0f, 20u)));
  CHECK(press.before(finger(NV_INTERACTION_EVENT_POINTER_UP, 0.0f, 30u)));
}

}  // namespace

int main() {
  for (const vectors::TargetVector& c : vectors::kTargets) goes_where_the_reference_says(c);
  for (const vectors::PressVector& c : vectors::kGestures) finds_the_press_of_the_reference(c);
  has_defaults_and_forgets();
  return g_failures == 0 ? 0 : 1;
}
