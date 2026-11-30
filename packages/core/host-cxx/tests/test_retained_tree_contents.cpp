// Live `libnve_runtime` tests of `RetainedTree`'s `display: contents` contract: a contents node
// gets no view; its children join the nearest box-generating ancestor in document order (nested
// chains flattened, siblings before / after interleaved) positioned relative to that ancestor;
// toggling contents <-> box creates / destroys the view and reparents and re-places the children;
// removing a contents node or editing inside it relinks the ancestor; typography still inherits
// through it; and the root and `display: none` nodes never count as contents.
#include <cstdio>
#include <vector>

#include "check.h"
#include "nve/host/testing/recorder.hpp"

namespace {

using namespace nve::host;
using testing::MovingRecorder;
using Harness = testing::TreeHarness<MovingRecorder>;
using Ids = std::vector<uint32_t>;

void set_height(Nve2Writer& w, uint32_t id, float h) {
  w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_HEIGHT, length_points(h));
}
void set_display(Nve2Writer& w, uint32_t id, uint32_t display) {
  CHECK(w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_DISPLAY, display));
}

/// ROOT(1) -> spacer(9) h=5, box(2) (padding 10) [a(3) h=10, c1(4) contents [b(5) h=20,
/// c2(6) contents [d(7) h=30]], e(8) h=40]. Column flow inside `box`: a y=10, b 20, d 40, e 70.
void mount(Harness& h) {
  Nve2Writer& w = h.w;
  for (uint32_t id = 1u; id <= 9u; ++id) w.create(id);
  w.set(2u, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_WIDTH, length_points(100.0f));
  for (const NveFieldSpec f : {NVE_TABLE_LAYOUT_PADDING_LEFT, NVE_TABLE_LAYOUT_PADDING_TOP}) {
    w.set(2u, NVE_TABLE_LAYOUT_DESC, f, length_points(10.0f));
  }
  set_height(w, 9u, 5.0f);
  set_height(w, 3u, 10.0f);
  set_height(w, 5u, 20.0f);
  set_height(w, 7u, 30.0f);
  set_height(w, 8u, 40.0f);
  set_display(w, 4u, NVE_DISPLAY_CONTENTS);
  set_display(w, 6u, NVE_DISPLAY_CONTENTS);
  w.set_children(6u, Ids{7u});
  w.set_children(4u, Ids{5u, 6u});
  w.set_children(2u, Ids{3u, 4u, 8u});
  w.set_children(1u, Ids{9u, 2u});
  CHECK(h.submit());
  (void)h.sync();
}

/// Every child of `box` sits in `box`'s view at `(10, y)` relative to it.
void check_flattened(Harness& h, const Ids& kids, const std::vector<float>& ys) {
  auto& v = h.rec.views;
  CHECK(v.count(2u) == 1u && v[2u].children == kids);
  for (size_t k = 0; k < kids.size() && k < ys.size(); ++k) {
    const auto it = v.find(kids[k]);
    CHECK(it != v.end());
    if (it == v.end()) continue;
    CHECK(it->second.attached_to == 2u);
    CHECK(it->second.local.x == 10.0f && it->second.local.y == ys[k]);
  }
}

void test_contents_nodes_get_no_view_and_flatten_in_document_order() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  CHECK(h.rec.views.count(4u) == 0u && h.rec.views.count(6u) == 0u);
  CHECK(h.tree.find(4u) == nullptr && h.tree.find(6u) == nullptr);
  CHECK(h.tree.size() == 6u && h.rec.creates == 6);  // box, spacer, a, b, d, e
  CHECK(h.rec.root_children == (Ids{9u, 2u}));
  check_flattened(h, Ids{3u, 5u, 7u, 8u}, {10.0f, 20.0f, 40.0f, 70.0f});
  CHECK(h.sync() == 0u);  // the same frame again: nothing to do
  // The layout invariant `RetainedTree` relies on: a contents node's zero rect sits at its box
  // ancestor's origin (so scene-parent-relative and box-relative frames agree).
  const auto guard = h.host->runtime().acquire_scene();
  CHECK(guard.has_value());
  if (!guard) return;
  const SceneReader& scene = guard->reader();
  const NveLayoutRect box = *scene.rect(2u);
  for (const uint32_t c : {4u, 6u}) {
    const NveLayoutRect r = *scene.rect(c);
    CHECK(r.x == box.x && r.y == box.y && r.width == 0.0f && r.height == 0.0f);
  }
  SceneTables tables;
  tables.bind(scene);
  const std::optional<NodeGeometry> d = read_geometry(scene, tables, 7u);
  CHECK(d && d->parent == 2u && d->local.x == 10.0f && d->local.y == 40.0f);
}

void test_box_ancestor_move_leaves_flattened_children_alone() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  auto& v = h.rec.views;
  const int b_updates = v[5u].updates, d_updates = v[7u].updates;
  set_height(h.w, 9u, 25.0f);  // `box` moves down by 20; everything inside it keeps its local frame
  CHECK(h.submit());
  CHECK(h.sync() == 1u);
  CHECK(v[2u].moves == 1 && v[2u].local.y == 25.0f);
  CHECK(v[5u].updates == b_updates && v[5u].moves == 0 && v[7u].updates == d_updates && v[7u].moves == 0);
  check_flattened(h, Ids{3u, 5u, 7u, 8u}, {10.0f, 20.0f, 40.0f, 70.0f});
}

void test_toggling_contents_and_box_reparents_and_replaces_children() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  auto& v = h.rec.views;
  // contents -> box: c1 gets a view at b's old spot (y=20); b keeps its absolute rect but now sits
  // at c1's origin, and the still-contents c2's child d follows into c1.
  set_display(h.w, 4u, NVE_DISPLAY_FLEX);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(v.count(4u) == 1u && v[4u].attached_to == 2u && v[4u].local.x == 10.0f && v[4u].local.y == 20.0f);
  CHECK(v[2u].children == (Ids{3u, 4u, 8u}));
  CHECK(v[4u].children == (Ids{5u, 7u}));
  CHECK(v[5u].attached_to == 4u && v[5u].local.x == 0.0f && v[5u].local.y == 0.0f);
  CHECK(v[7u].attached_to == 4u && v[7u].local.x == 0.0f && v[7u].local.y == 20.0f);
  CHECK(v[8u].local.y == 70.0f);

  // The nested contents node gains its box too: d moves under it.
  set_display(h.w, 6u, NVE_DISPLAY_FLEX);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(v.count(6u) == 1u && v[6u].attached_to == 4u && v[6u].local.y == 20.0f);
  CHECK(v[4u].children == (Ids{5u, 6u}) && v[6u].children == (Ids{7u}));
  CHECK(v[7u].attached_to == 6u && v[7u].local.y == 0.0f);

  // box -> contents for the outer node only: b and c2 return to `box`.
  set_display(h.w, 4u, NVE_DISPLAY_CONTENTS);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(v.count(4u) == 0u && h.tree.find(4u) == nullptr);
  CHECK(v[2u].children == (Ids{3u, 5u, 6u, 8u}));
  CHECK(v[6u].attached_to == 2u && v[6u].local.x == 10.0f && v[6u].local.y == 40.0f);
  CHECK(v[7u].attached_to == 6u && v[7u].local.y == 0.0f);

  // Both back to contents: the original flattened tree, no stale views.
  set_display(h.w, 6u, NVE_DISPLAY_CONTENTS);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(v.count(6u) == 0u && h.tree.size() == 6u);
  check_flattened(h, Ids{3u, 5u, 7u, 8u}, {10.0f, 20.0f, 40.0f, 70.0f});
}

void test_edits_inside_contents_relink_the_box_ancestor() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  auto& v = h.rec.views;
  // Insert into the nested contents node, before d.
  h.w.create(10u);
  set_height(h.w, 10u, 5.0f);
  h.w.set_children(6u, Ids{10u, 7u});
  CHECK(h.submit());
  (void)h.sync();
  check_flattened(h, Ids{3u, 5u, 10u, 7u, 8u}, {10.0f, 20.0f, 40.0f, 45.0f, 75.0f});
  // Reorder inside the outer contents node: c2's run moves before b.
  h.w.set_children(4u, Ids{6u, 5u});
  CHECK(h.submit());
  (void)h.sync();
  check_flattened(h, Ids{3u, 10u, 7u, 5u, 8u}, {10.0f, 20.0f, 25.0f, 55.0f, 75.0f});
  // Move b out of the contents node to the front of `box`, then remove the whole contents subtree.
  h.w.set_children(4u, Ids{6u});
  h.w.set_children(2u, Ids{5u, 3u, 4u, 8u});
  CHECK(h.submit());
  (void)h.sync();
  check_flattened(h, Ids{5u, 3u, 10u, 7u, 8u}, {10.0f, 30.0f, 40.0f, 45.0f, 75.0f});
  const int destroys = h.rec.destroys;
  h.w.remove(4u);
  h.w.set_children(2u, Ids{5u, 3u, 8u});
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.destroys == destroys + 2);  // d and the inserted node; c1 / c2 had no views
  CHECK(v.count(7u) == 0u && v.count(10u) == 0u && h.tree.size() == 5u);
  check_flattened(h, Ids{5u, 3u, 8u}, {10.0f, 30.0f, 40.0f});
}

void test_typography_inherits_through_contents() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  auto& v = h.rec.views;
  h.w.set_f32(4u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, 22.0f);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(v[5u].style.font_size == 22.0f && v[7u].style.font_size == 22.0f && v[3u].style.font_size == 16.0f);
  h.w.set_f32(6u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, 30.0f);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(v[5u].style.font_size == 22.0f && v[7u].style.font_size == 30.0f);
}

void test_root_and_display_none_are_never_contents() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  mount(h);
  auto& v = h.rec.views;
  // The root always generates the viewport box: its children stay attached to it.
  set_display(h.w, 1u, NVE_DISPLAY_CONTENTS);
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.root_children == (Ids{9u, 2u}) && v[2u].attached_to == 1u);
  // A hidden text input with `display: contents` is `display: none`: it keeps a (hidden) view
  // that hides its subtree natively.
  CHECK(h.w.set(4u, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_INPUT_KIND, NVE_INPUT_KIND_HIDDEN));
  CHECK(h.submit());
  (void)h.sync();
  CHECK(v.count(4u) == 1u && v[2u].children == (Ids{3u, 4u, 8u}) && v[4u].hidden);
  CHECK(v[4u].children == (Ids{5u, 7u}) && v[7u].attached_to == 4u);
}

/// A top-layer overlay whose content sits inside a `display: contents` wrapper: the content is
/// realized under the overlay's view (the walk passes through the view-less wrapper) and kept
/// alive across close / reopen; the overlay leaves its scene parent only while hoisted (closed, it
/// nests there hidden).
void test_overlay_content_inside_contents_opens_and_closes_cleanly() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  Nve2Writer& w = h.w;  // ROOT(1) -> card(2) -> overlay(3) -> wrapper(4, contents) -> [x(5), y(6)]
  for (uint32_t id = 1u; id <= 6u; ++id) w.create(id);
  w.set(3u, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_WIDTH, length_points(200.0f));
  set_height(w, 3u, 100.0f);
  set_height(w, 5u, 10.0f);
  set_height(w, 6u, 20.0f);
  set_display(w, 4u, NVE_DISPLAY_CONTENTS);
  w.set(3u, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, 0u);
  w.set_children(4u, Ids{5u, 6u});
  w.set_children(3u, Ids{4u});
  w.set_children(2u, Ids{3u});
  w.set_children(1u, Ids{2u});
  CHECK(h.submit());
  (void)h.sync();
  auto& v = h.rec.views;
  CHECK(v.count(3u) == 1u && v.count(4u) == 0u && v[3u].children == (Ids{5u, 6u}));
  CHECK(v[2u].children == (Ids{3u}) && v[3u].hidden && h.tree.size() == 4u);
  const int creates = h.rec.creates;
  for (int round = 0; round < 2; ++round) {
    w.set(3u, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, NVE_OVERLAY_FLAGS_OPEN);
    CHECK(h.submit());
    (void)h.sync();
    CHECK(v.count(3u) == 1u && v.count(4u) == 0u && v[3u].children == (Ids{5u, 6u}));
    CHECK(v[5u].attached_to == 3u && v[6u].attached_to == 3u && v[6u].local.y == 10.0f);
    CHECK(v[2u].children.empty());  // hoisted into the top layer
    w.set(3u, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, 0u);
    CHECK(h.submit());
    (void)h.sync();
    CHECK(v.count(3u) == 1u && v[3u].children == (Ids{5u, 6u}) && v[2u].children == (Ids{3u}) && v[3u].hidden);
    CHECK(h.tree.size() == 4u && h.rec.creates == creates && h.rec.destroys == 0);  // kept alive
  }
}

}  // namespace

int main() {
  test_contents_nodes_get_no_view_and_flatten_in_document_order();
  test_box_ancestor_move_leaves_flattened_children_alone();
  test_toggling_contents_and_box_reparents_and_replaces_children();
  test_edits_inside_contents_relink_the_box_ancestor();
  test_typography_inherits_through_contents();
  test_root_and_display_none_are_never_contents();
  test_overlay_content_inside_contents_opens_and_closes_cleanly();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_retained_tree_contents_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_retained_tree_contents_test: ok\n");
  return 0;
}
