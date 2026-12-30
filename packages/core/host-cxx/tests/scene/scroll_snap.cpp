// C++20 suite: scroll snap over a whole scene (`nv/host/scroll_snap.hpp`): the generated vectors of the
// Rust reference ([INV:scroll-snap-conformance]) and viewport paging.
#include <nv/host/scroll_snap.hpp>
#include <nv/host/testing/sticky_fixture.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <string_view>
#include <vector>

#include "../check.h"
#include "../scroll_snap_vectors.generated.hpp"

using namespace nv::host;
using nv::host::testing::StickySceneFixture;
namespace vectors = nv::host::scroll_snap_vectors;

namespace {

StickySceneFixture scene_of(const vectors::Vector& c) {
  StickySceneFixture f(static_cast<uint32_t>(c.nodes.size()) + 1u);
  for (uint32_t slot = 1u; slot <= c.nodes.size(); ++slot) {
    const vectors::Node& n = c.nodes[slot - 1u];
    std::vector<uint32_t> kids;
    for (uint32_t kid = slot + 1u; kid <= c.nodes.size(); ++kid) {
      if (c.nodes[kid - 1u].parent == slot) kids.push_back(kid);
    }
    f.node(slot, n.parent, kids, n.rect);
    f.facts.box_kinds[slot] = n.box_kind;
    f.facts.top_layer_states[slot] = n.is_top_layer ? NV_TOP_LAYER_STATE_HOISTED : NV_TOP_LAYER_STATE_NONE;
    f.set_layout(slot, NV_TABLE_LAYOUT_POSITION, n.position);
    f.set_layout(slot, NV_TABLE_LAYOUT_SCROLL_SNAP_ALIGN, n.align);
    f.set_layout(slot, NV_TABLE_LAYOUT_SCROLL_SNAP_STOP, n.stop);
    f.set_visual(slot, NV_TABLE_VISUAL_OVERFLOW_X, n.overflow);
    f.set_visual(slot, NV_TABLE_VISUAL_OVERFLOW_Y, n.overflow);
    if (n.axes >= 0) f.set_scroll(slot, NV_TABLE_SCROLL_AXES, static_cast<uint32_t>(n.axes));
  }
  f.set_scroll(c.container, NV_TABLE_SCROLL_SCROLL_SNAP_AXIS, c.axis);
  f.set_scroll(c.container, NV_TABLE_SCROLL_SCROLL_SNAP_STRICTNESS, c.strictness);
  f.set_scroll(c.container, NV_TABLE_SCROLL_SCROLL_PADDING_TOP, c.padding[0]);
  f.set_scroll(c.container, NV_TABLE_SCROLL_SCROLL_PADDING_RIGHT, c.padding[1]);
  f.set_scroll(c.container, NV_TABLE_SCROLL_SCROLL_PADDING_BOTTOM, c.padding[2]);
  f.set_scroll(c.container, NV_TABLE_SCROLL_SCROLL_PADDING_LEFT, c.padding[3]);
  if (c.is_rtl) {
    f.set_layout(c.container, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
    f.facts.layout_direction.assign(f.cap, NV_LAYOUT_DIR_RTL);
  }
  return f;
}

void answers_as_the_reference(const vectors::Vector& c) {
  const int before = g_failures;
  const StickySceneFixture f = scene_of(c);
  const NvSceneView view = f.view();
  const auto scene = SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene.has_value()) return;
  SceneTables tables;
  tables.bind(*scene);

  std::vector<uint32_t> items;
  bool always = false;
  detail::for_each_snap_item(*scene, tables, c.container,
                             [&](uint32_t index, uint8_t align, uint8_t stop, uint32_t number) {
                               CHECK(number == items.size());
                               CHECK(align == c.nodes[index - 1u].align && stop == c.nodes[index - 1u].stop);
                               always = always || stop == NV_SCROLL_SNAP_STOP_ALWAYS;
                               items.push_back(index);
                             });
  CHECK(std::equal(items.begin(), items.end(), c.items.begin(), c.items.end()));
  CHECK(scene_scroll_has_always_stop(*scene, tables, c.container) == always);

  const NvLayoutRect port = c.nodes[c.container - 1u].rect;
  for (const vectors::Fling& fling : c.flings) {
    const auto along = [&](bool horizontal, float v) { return fling.is_horizontal == horizontal ? v : 0.0f; };
    const float velocity = fling.projected - fling.current;
    const SceneScrollSnapResult rest = resolve_scene_scroll_snap(
        *scene, tables, c.container, along(true, fling.current), along(false, fling.current),
        along(true, fling.projected), along(false, fling.projected), along(true, velocity), along(false, velocity),
        port.width, port.height, c.content_width, c.content_height);
    const float offset = fling.is_horizontal ? rest.x : rest.y;
    CHECK(std::fabs(offset - fling.offset) < 0.01f);
    CHECK((fling.is_horizontal ? rest.snapped_x : rest.snapped_y) == (fling.item >= 0));
    CHECK(rest.item_index_plus_one == static_cast<uint32_t>(fling.item + 1));
    if (g_failures != before) {
      std::fprintf(stderr, "  %.1f -> %.1f rests at %.1f on item %d, not at %.1f on item %d\n",
                   static_cast<double>(fling.current), static_cast<double>(fling.projected),
                   static_cast<double>(offset), static_cast<int>(rest.item_index_plus_one) - 1,
                   static_cast<double>(fling.offset), fling.item);
      break;
    }
  }
  if (g_failures != before) std::fprintf(stderr, "in scroll-snap vector `%s`\n", c.name);
}

/// Paging keeps the negative offsets of a right-to-left container: `[-400, 0]` settles at -200, not 0.
void pages_right_to_left() {
  StickySceneFixture f(3u);
  f.node(1u, 0u, {2u}, {0.0f, 0.0f, 200.0f, 100.0f});
  f.node(2u, 1u, {}, {0.0f, 0.0f, 200.0f, 100.0f});
  f.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  f.set_scroll(2u, NV_TABLE_SCROLL_PAGING, 1u);
  f.set_layout(2u, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  f.facts.layout_direction[2u] = NV_LAYOUT_DIR_RTL;
  const NvSceneView view = f.view();
  const auto scene = SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene.has_value()) return;
  SceneTables tables;
  tables.bind(*scene);
  const SceneScrollSnapResult rest = resolve_scene_scroll_snap(*scene, tables, 2u, -120.0f, 0.0f, -180.0f, 0.0f,
                                                               -60.0f, 0.0f, 200.0f, 100.0f, 600.0f, 100.0f);
  CHECK(rest.snapped_x && rest.item_index_plus_one == 0u);
  CHECK(std::fabs(rest.x + 200.0f) < 0.01f);
}

}  // namespace

int main() {
  for (const vectors::Vector& c : vectors::kVectors) answers_as_the_reference(c);
  pages_right_to_left();
  return g_failures == 0 ? 0 : 1;
}
