#include <nv/host/scroll_snap.hpp>
#include <nv/host/stacking.hpp>
#include <nv/host/sticky.hpp>
#include <nv/host/testing/sticky_fixture.hpp>

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <vector>

#include "../check.h"

namespace {

using namespace nv::host;
using nv::host::testing::length_points_word;
using nv::host::testing::StickySceneFixture;

void assert_near(float actual, float expected) {
  CHECK(std::abs(actual - expected) <= 1e-4f);
}

}  // namespace

int main() {
  // 1. Canonical axis clamping: top, bottom, simultaneous, CSS §3.5 oversized reduction (opposing + one-sided), RTL.
  assert_near(clamp_sticky_axis(120.0f, 40.0f, 100.0f, 400.0f, 0.0f, 300.0f, 0.0f, 10.0f, kStickyAutoInset, true),
              0.0f);
  assert_near(clamp_sticky_axis(120.0f, 40.0f, 100.0f, 400.0f, 0.0f, 300.0f, 200.0f, 10.0f, kStickyAutoInset, true),
              90.0f);
  assert_near(clamp_sticky_axis(120.0f, 40.0f, 100.0f, 400.0f, 0.0f, 300.0f, 480.0f, 10.0f, kStickyAutoInset, true),
              340.0f);

  assert_near(clamp_sticky_axis(500.0f, 40.0f, 0.0f, 1000.0f, 0.0f, 200.0f, 0.0f, 10.0f, 10.0f, true), -350.0f);
  assert_near(clamp_sticky_axis(500.0f, 40.0f, 0.0f, 1000.0f, 0.0f, 200.0f, 400.0f, 10.0f, 10.0f, true), 0.0f);
  assert_near(clamp_sticky_axis(500.0f, 40.0f, 0.0f, 1000.0f, 0.0f, 200.0f, 600.0f, 10.0f, 10.0f, true), 110.0f);

  // CSS Position 3 §3.5 oversized-box inset reduction (opposing + one-sided LTR & RTL)
  assert_near(clamp_sticky_axis(500.0f, 300.0f, 0.0f, 1000.0f, 0.0f, 200.0f, 0.0f, 10.0f, 10.0f, true), -490.0f);
  assert_near(clamp_sticky_axis(500.0f, 300.0f, 0.0f, 1000.0f, 0.0f, 200.0f, 600.0f, 10.0f, 10.0f, true), 110.0f);
  assert_near(clamp_sticky_axis(500.0f, 300.0f, 0.0f, 1000.0f, 0.0f, 200.0f, 0.0f, 10.0f, 10.0f, false), -500.0f);
  assert_near(clamp_sticky_axis(500.0f, 300.0f, 0.0f, 1000.0f, 0.0f, 200.0f, 400.0f, kStickyAutoInset, 10.0f, true),
              -100.0f);
  assert_near(clamp_sticky_axis(0.0f, 300.0f, 0.0f, 1000.0f, 0.0f, 200.0f, 200.0f, 10.0f, kStickyAutoInset, false),
              100.0f);

  assert_near(clamp_sticky_axis(100.0f, 100.0f, -400.0f, 600.0f, 0.0f, 200.0f, -200.0f, kStickyAutoInset, 10.0f, false),
              -210.0f);
  assert_near(clamp_sticky_axis(100.0f, 40.0f, 0.0f, 500.0f, 0.0f, 300.0f, 120.0f, -10.0f, kStickyAutoInset, true),
              10.0f);
  assert_near(clamp_sticky_axis(kStickyAutoInset, 40.0f, 0.0f, 400.0f, 0.0f, 200.0f, 100.0f, kStickyAutoInset,
                                kStickyAutoInset, true),
              0.0f);

  // 2. Paint rank (`StackingNodeInfo::paint_rank()`): z<0 < static(0) < Step 8(1) < z>0
  {
    const StackingNodeInfo neg{.creates_sc = true, .is_positioned = true, .has_explicit_z = true, .effective_z = -1};
    const StackingNodeInfo stat{};
    const StackingNodeInfo step8_sticky{.creates_sc = true, .is_positioned = true};
    const StackingNodeInfo pos{.creates_sc = true, .is_positioned = true, .has_explicit_z = true, .effective_z = 1};
    CHECK(neg.paint_rank() < stat.paint_rank());
    CHECK(stat.paint_rank() == 0 && step8_sticky.paint_rank() == 1);
    CHECK(stat.paint_rank() < step8_sticky.paint_rank());
    CHECK(step8_sticky.paint_rank() < pos.paint_rank());
  }

  // 3. Scene resolution: overflow:hidden vs overflow:clip, all-auto intermediate ancestor,
  //    3-level nested sticky chain (A -> auto_mid -> B -> C), virtual_total_height direct child,
  //    and same-slot recycled-generation safety.
  StickySceneFixture f(14u);
  constexpr uint32_t kRoot = 1u, kScroll = 2u, kHidden = 3u, kHiddenSticky = 4u, kClip = 5u, kA = 6u,
                     kAutoMid = 7u, kB = 8u, kC = 9u, kVirtScroll = 10u, kVirtSticky = 11u;
  f.node(kRoot, 0u, {kScroll, kVirtScroll}, {0.0f, 0.0f, 300.0f, 200.0f});
  f.node(kScroll, kRoot, {kHidden, kClip}, {0.0f, 0.0f, 300.0f, 200.0f});
  f.set_scroll(kScroll, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  f.set_visual(kScroll, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);

  f.node(kHidden, kScroll, {kHiddenSticky}, {0.0f, 0.0f, 300.0f, 300.0f});
  f.set_visual(kHidden, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);
  f.node(kHiddenSticky, kHidden, {}, {0.0f, 0.0f, 300.0f, 40.0f});
  f.set_layout(kHiddenSticky, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  f.set_layout(kHiddenSticky, NV_TABLE_LAYOUT_INSET_TOP, length_points_word(0.0f));

  // 3-level nested chain with all-auto intermediate sticky wrapper: A(top:0) -> AutoMid(auto) -> B(top:20) -> C(top:45)
  f.node(kClip, kScroll, {kA}, {0.0f, 300.0f, 300.0f, 400.0f});
  f.set_visual(kClip, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_CLIP);
  f.node(kA, kClip, {kAutoMid}, {0.0f, 300.0f, 300.0f, 180.0f});
  f.set_layout(kA, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  f.set_layout(kA, NV_TABLE_LAYOUT_INSET_TOP, length_points_word(0.0f));

  f.node(kAutoMid, kA, {kB}, {0.0f, 300.0f, 300.0f, 160.0f});
  f.set_layout(kAutoMid, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);

  f.node(kB, kAutoMid, {kC}, {0.0f, 310.0f, 300.0f, 120.0f});
  f.set_layout(kB, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  f.set_layout(kB, NV_TABLE_LAYOUT_INSET_TOP, length_points_word(20.0f));

  f.node(kC, kB, {}, {0.0f, 320.0f, 300.0f, 30.0f});
  f.set_layout(kC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  f.set_layout(kC, NV_TABLE_LAYOUT_INSET_TOP, length_points_word(45.0f));

  // Direct child of virtualized scroller (`virtual_total_height = 2000`) sticks past viewport height!
  f.node(kVirtScroll, kRoot, {kVirtSticky}, {0.0f, 0.0f, 300.0f, 200.0f});
  f.set_scroll(kVirtScroll, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  f.set_scroll_f32(kVirtScroll, NV_TABLE_SCROLL_VIRTUAL_TOTAL_HEIGHT, 2000.0f);
  f.node(kVirtSticky, kVirtScroll, {}, {0.0f, 0.0f, 300.0f, 40.0f});
  f.set_layout(kVirtSticky, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  f.set_layout(kVirtSticky, NV_TABLE_LAYOUT_INSET_TOP, length_points_word(0.0f));

  f.add_scroll_offset(kScroll, 0.0f, 380.0f);
  f.add_scroll_offset(kVirtScroll, 0.0f, 500.0f);
  const NvSceneView view = f.view();
  const auto scene = SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene.has_value()) return 1;

  const StickyConstraint c_auto = resolve_sticky_constraint(*scene, kAutoMid);
  CHECK(c_auto.is_sticky && !c_auto.active());

  const StickyConstraint c_hidden = resolve_sticky_constraint(*scene, kHiddenSticky);
  CHECK(c_hidden.scroller_id == StickySceneFixture::nid(kHidden));
  assert_near(compute_scene_sticky_offset(*scene, kHiddenSticky).dy, 0.0f);

  const StickyConstraint c_a = resolve_sticky_constraint(*scene, kA);
  const StickyConstraint c_b = resolve_sticky_constraint(*scene, kB);
  const StickyConstraint c_c = resolve_sticky_constraint(*scene, kC);
  CHECK(c_a.scroller_id == StickySceneFixture::nid(kScroll) && c_a.sticky_depth == 0u);
  // B links across all-auto kAutoMid directly to active grandparent kA!
  CHECK(c_b.parent_sticky_id == StickySceneFixture::nid(kA) && c_b.sticky_depth == 1u);
  CHECK(c_c.parent_sticky_id == StickySceneFixture::nid(kB) && c_c.sticky_depth == 2u);
  assert_near(compute_scene_sticky_offset(*scene, kA).dy, 80.0f);
  assert_near(compute_scene_sticky_offset(*scene, kB).dy, 10.0f);
  assert_near(compute_scene_sticky_offset(*scene, kC).dy, 15.0f);
  assert_near(compute_scene_sticky_offset(*scene, kVirtSticky).dy, 500.0f);

  // Live 3-level scroll update inserted out-of-order (C, B, A) evaluates outermost-first in O(K)!
  StickyScrollIndex idx;
  const uint32_t id_a = StickySceneFixture::nid(kA), id_b = StickySceneFixture::nid(kB),
                 id_c = StickySceneFixture::nid(kC), scroll_id = StickySceneFixture::nid(kScroll);
  idx.set(id_c, c_c, 0.0f, 0.0f);
  idx.set(id_b, c_b, 0.0f, 0.0f);
  idx.set(id_a, c_a, 0.0f, 0.0f);
  std::vector<std::pair<uint32_t, float>> applied;
  idx.update_scroller(scroll_id, 0.0f, 420.0f, [&](uint32_t nid, float dx, float dy) {
    CHECK(dx == 0.0f);
    applied.emplace_back(nid, dy);
  });
  CHECK(applied.size() == 3u);
  if (applied.size() == 3u) {
    CHECK(applied[0].first == id_a); assert_near(applied[0].second, 120.0f);
    CHECK(applied[1].first == id_b); assert_near(applied[1].second, 10.0f);
    CHECK(applied[2].first == id_c); assert_near(applied[2].second, 15.0f);
  }

  // Same-slot recycled generation replaces old entry cleanly.
  const uint32_t a_gen2 = StickySceneFixture::nid(kA, 2u);
  idx.set(a_gen2, c_a, 0.0f, 0.0f);
  applied.clear();
  idx.update_scroller(scroll_id, 0.0f, 430.0f, [&](uint32_t nid, float, float dy) {
    if (node_index(nid) == kA) applied.emplace_back(nid, dy);
  });
  CHECK(applied.size() == 1u && applied[0].first == a_gen2);
  if (applied.size() == 1u) assert_near(applied[0].second, 130.0f);

  // 4. Parent-only dirty frame: shrink containing block `kClip` height without touching `kA`,
  //    verify `StickyScrollIndex::refresh_all` re-clamps `kA` immediately!
  idx.clear();
  idx.set(id_a, c_a, 0.0f, 120.0f);
  f.rects[kClip] = {0.0f, 300.0f, 300.0f, 220.0f};  // max_y = 520 - 180 = 340 -> max_dy = 40
  const NvSceneView view2 = f.view();
  const auto scene2 = SceneReader::open(&view2);
  CHECK(scene2.has_value());
  if (scene2.has_value()) {
    float refreshed_dy = -1.0f;
    idx.refresh_all(
        *scene2,
        [&](uint32_t) noexcept { return std::pair<float, float>{0.0f, 420.0f}; },
        [&](uint32_t nid, const StickyConstraint&, float, float dy) {
          if (nid == id_a) refreshed_dy = dy;
        });
    assert_near(refreshed_dy, 40.0f);
  }

  // 5. Wide `display: contents` (>64 siblings) must not drop the 80th wrapper's child extent!
  StickySceneFixture wf(170u);
  wf.node(1u, 0u, {2u}, {0.0f, 0.0f, 300.0f, 200.0f});
  std::vector<uint32_t> sc_kids{3u};
  for (uint32_t i = 0u; i < 80u; ++i) sc_kids.push_back(4u + i * 2u);
  wf.rows[2u].flags = static_cast<uint8_t>(NV_NODE_ROW_FLAG_LIVE);
  wf.rows[2u].generation = 1u;
  wf.rows[2u].parent = StickySceneFixture::nid(1u);
  wf.rows[2u].child_off = static_cast<uint32_t>(wf.children.size());
  wf.rows[2u].child_len = static_cast<uint32_t>(sc_kids.size());
  wf.rows[2u].primary_slot = NV_PRIMARY_SLOT_NONE;
  for (uint32_t k : sc_kids) wf.children.push_back(StickySceneFixture::nid(k));
  wf.rects[2u] = {0.0f, 0.0f, 300.0f, 200.0f};
  wf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  wf.node(3u, 2u, {}, {0.0f, 0.0f, 300.0f, 40.0f});
  wf.set_layout(3u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  wf.set_layout(3u, NV_TABLE_LAYOUT_INSET_TOP, length_points_word(0.0f));
  for (uint32_t i = 0u; i < 80u; ++i) {
    const uint32_t wrap = 4u + i * 2u, item = wrap + 1u;
    wf.node(wrap, 2u, {item}, {0.0f, 0.0f, 0.0f, 0.0f});
    wf.facts.box_kinds[wrap] = NV_BOX_KIND_CONTENTS;
    wf.node(item, wrap, {}, {0.0f, 40.0f + static_cast<float>(i) * 20.0f, 300.0f, 20.0f});
  }
  wf.add_scroll_offset(2u, 0.0f, 1500.0f);
  const NvSceneView wv = wf.view();
  const auto ws = SceneReader::open(&wv);
  CHECK(ws.has_value());
  if (ws.has_value()) {
    // 80th item reaches y = 40 + 80*20 = 1640 -> cb_max_y = 1600 -> dy = 1500!
    assert_near(compute_scene_sticky_offset(*ws, 3u).dy, 1500.0f);
  }

  // 6. RTL scroll container with negative X overflow (600-wide child at x = -400 in 200-wide viewport)
  //    plus bidirectional RTL scroll coordinate conversion roundtrip.
  StickySceneFixture rf(6u);
  rf.node(1u, 0u, {2u}, {0.0f, 0.0f, 200.0f, 100.0f});
  rf.node(2u, 1u, {3u}, {0.0f, 0.0f, 200.0f, 100.0f});
  rf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  rf.set_scroll(2u, NV_TABLE_SCROLL_PAGING, 1u);
  rf.set_layout(2u, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  rf.facts.layout_direction[2u] = NV_LAYOUT_DIR_RTL;
  rf.node(3u, 2u, {4u}, {-400.0f, 0.0f, 600.0f, 100.0f});
  rf.facts.layout_direction[3u] = NV_LAYOUT_DIR_RTL;
  rf.node(4u, 3u, {}, {100.0f, 0.0f, 100.0f, 100.0f});
  rf.set_layout(4u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  rf.set_layout(4u, NV_TABLE_LAYOUT_INSET_RIGHT, length_points_word(10.0f));
  rf.facts.layout_direction[4u] = NV_LAYOUT_DIR_RTL;
  rf.add_scroll_offset(2u, -200.0f, 0.0f);
  const NvSceneView rv = rf.view();
  const auto rs = SceneReader::open(&rv);
  CHECK(rs.has_value());
  if (rs.has_value()) {
    assert_near(compute_scene_sticky_offset(*rs, 4u).dx, -210.0f);
    // RTL paging snap preserves negative horizontal scroll range [-400, 0] (settles at -200, not 0).
    SceneTables rt;
    rt.bind(*rs);
    const SceneScrollSnapResult psnap = resolve_scene_scroll_snap(
        *rs, rt, 2u, -120.0f, 0.0f, -180.0f, 0.0f, -60.0f, 0.0f, 200.0f, 100.0f, 600.0f, 100.0f, false);
    CHECK(psnap.snapped_x);
    assert_near(psnap.x, -200.0f);
  }
  // RTL item snap: children at [0..200], [-200..0], [-400..-200] with ScrollSnapAlign::Start settle at -200.
  StickySceneFixture sf(6u);
  sf.node(1u, 0u, {2u}, {0.0f, 0.0f, 200.0f, 100.0f});
  sf.node(2u, 1u, {3u, 4u, 5u}, {0.0f, 0.0f, 200.0f, 100.0f});
  sf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  sf.set_scroll(2u, NV_TABLE_SCROLL_SCROLL_SNAP_AXIS, NV_SCROLL_SNAP_AXIS_X);
  sf.set_scroll(2u, NV_TABLE_SCROLL_SCROLL_SNAP_STRICTNESS, NV_SCROLL_SNAP_STRICTNESS_MANDATORY);
  sf.set_layout(2u, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  sf.facts.layout_direction[2u] = NV_LAYOUT_DIR_RTL;
  sf.node(3u, 2u, {}, {0.0f, 0.0f, 200.0f, 100.0f});
  sf.set_layout(3u, NV_TABLE_LAYOUT_SCROLL_SNAP_ALIGN, NV_SCROLL_SNAP_ALIGN_START);
  sf.node(4u, 2u, {}, {-200.0f, 0.0f, 200.0f, 100.0f});
  sf.set_layout(4u, NV_TABLE_LAYOUT_SCROLL_SNAP_ALIGN, NV_SCROLL_SNAP_ALIGN_START);
  sf.node(5u, 2u, {}, {-400.0f, 0.0f, 200.0f, 100.0f});
  sf.set_layout(5u, NV_TABLE_LAYOUT_SCROLL_SNAP_ALIGN, NV_SCROLL_SNAP_ALIGN_START);
  const NvSceneView sv = sf.view();
  const auto ss = SceneReader::open(&sv);
  CHECK(ss.has_value());
  if (ss.has_value()) {
    SceneTables st;
    st.bind(*ss);
    const SceneScrollSnapResult isnap = resolve_scene_scroll_snap(
        *ss, st, 2u, -50.0f, 0.0f, -190.0f, 0.0f, -140.0f, 0.0f, 200.0f, 100.0f, 600.0f, 100.0f, false);
    CHECK(isnap.snapped_x && isnap.item_index_plus_one == 2u);
    assert_near(isnap.x, -200.0f);
  }
  assert_near(core_scroll_x_to_native(0.0f, 400.0f, true), 400.0f);
  assert_near(core_scroll_x_to_native(-150.0f, 400.0f, true), 250.0f);
  assert_near(core_scroll_x_to_native(-400.0f, 400.0f, true), 0.0f);
  assert_near(native_scroll_x_to_core(400.0f, 400.0f, true), 0.0f);
  assert_near(native_scroll_x_to_core(250.0f, 400.0f, true), -150.0f);
  assert_near(native_scroll_x_to_core(0.0f, 400.0f, true), -400.0f);

  // 7. Cross-parent `z_index` stacking promotion (`nv/host/stacking.hpp`).
  StickySceneFixture zf(20u);
  // Root(1) -> TabBar(2, isolate) -> [Tab0(3) -> Label0(4, z=1), Tab1(5) -> [Pill(6, z=0), Label1(7, z=1)]]
  // Plus ScWrap(8, isolate)->Trapped(9), ClipWrap(10, overflow:hidden)->Clipped(11),
  // Preserve3D(12)->P3dChild(13), BackfaceHidden(14)->BfChild(15), ScrollWrap(16)->ScChild(17), GlassWrap(18)->GlChild(19).
  zf.node(1u, 0u, {2u, 8u, 10u, 12u, 14u, 16u, 18u}, {0.0f, 0.0f, 320.0f, 400.0f});
  zf.node(2u, 1u, {3u, 5u}, {10.0f, 10.0f, 300.0f, 40.0f});
  zf.set_visual(2u, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
  zf.node(3u, 2u, {4u}, {10.0f, 10.0f, 150.0f, 40.0f});
  zf.node(4u, 3u, {}, {20.0f, 15.0f, 80.0f, 24.0f});
  zf.set_visual(4u, NV_TABLE_VISUAL_Z_INDEX, 1u);
  zf.node(5u, 2u, {6u, 7u}, {160.0f, 10.0f, 150.0f, 40.0f});
  zf.node(6u, 5u, {}, {160.0f, 10.0f, 150.0f, 40.0f});
  zf.node(7u, 5u, {}, {170.0f, 15.0f, 80.0f, 24.0f});
  zf.set_visual(7u, NV_TABLE_VISUAL_Z_INDEX, 1u);
  zf.node(8u, 1u, {9u}, {0.0f, 60.0f, 100.0f, 40.0f});
  zf.set_visual(8u, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
  zf.node(9u, 8u, {}, {10.0f, 65.0f, 60.0f, 20.0f});
  zf.set_visual(9u, NV_TABLE_VISUAL_Z_INDEX, 2u);
  zf.node(10u, 1u, {11u}, {0.0f, 110.0f, 100.0f, 40.0f});
  zf.set_visual(10u, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  zf.node(11u, 10u, {}, {10.0f, 115.0f, 60.0f, 20.0f});
  zf.set_visual(11u, NV_TABLE_VISUAL_Z_INDEX, 3u);
  zf.node(12u, 1u, {13u}, {0.0f, 160.0f, 100.0f, 40.0f});
  zf.set_transform(12u, NV_TABLE_TRANSFORM_TRANSFORM_STYLE, NV_TRANSFORM_STYLE_PRESERVE3D);
  zf.node(13u, 12u, {}, {10.0f, 165.0f, 60.0f, 20.0f});
  zf.set_visual(13u, NV_TABLE_VISUAL_Z_INDEX, 4u);
  zf.node(14u, 1u, {15u}, {0.0f, 210.0f, 100.0f, 40.0f});
  zf.set_transform(14u, NV_TABLE_TRANSFORM_BACKFACE_VISIBILITY, NV_BACKFACE_VISIBILITY_HIDDEN);
  zf.node(15u, 14u, {}, {10.0f, 215.0f, 60.0f, 20.0f});
  zf.set_visual(15u, NV_TABLE_VISUAL_Z_INDEX, 4u);
  zf.node(16u, 1u, {17u}, {0.0f, 260.0f, 100.0f, 40.0f});
  zf.set_scroll(16u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  zf.node(17u, 16u, {}, {10.0f, 265.0f, 60.0f, 20.0f});
  zf.set_visual(17u, NV_TABLE_VISUAL_Z_INDEX, 4u);
  zf.node(18u, 1u, {19u}, {0.0f, 310.0f, 100.0f, 40.0f});
  zf.node(19u, 18u, {}, {10.0f, 315.0f, 60.0f, 20.0f});
  zf.set_visual(19u, NV_TABLE_VISUAL_Z_INDEX, 4u);
  std::vector<uint32_t> glass_words(20u, 0u);
  NvTableView glass_tv{};
  glass_tv.key_lo = static_cast<uint32_t>(kGlassStackingTableKey.value);
  glass_tv.key_hi = static_cast<uint32_t>(kGlassStackingTableKey.value >> 32u);
  glass_tv.slot = 4u; glass_tv.words = 1u; glass_tv.row_count = 20u; glass_tv.rows = glass_words.data();
  zf.extra_tables.push_back(glass_tv);
  zf.mark_table(18u, 4u);
  const NvSceneView zv = zf.view();
  const auto zs = SceneReader::open(&zv);
  CHECK(zs.has_value());
  if (zs.has_value()) {
    SceneTables zt;
    zt.bind(*zs);
    CHECK(resolve_stacking_host_parent(*zs, zt, 4u) == StickySceneFixture::nid(2u));
    CHECK(resolve_stacking_host_parent(*zs, zt, 7u) == StickySceneFixture::nid(2u));
    CHECK(resolve_stacking_host_parent(*zs, zt, 6u) == 0u);
    CHECK(resolve_stacking_host_parent(*zs, zt, 9u) == 0u);
    CHECK(resolve_stacking_host_parent(*zs, zt, 11u) == 0u);
    CHECK(classify_stacking_node(*zs, zt, 12u).creates_sc && resolve_stacking_host_parent(*zs, zt, 13u) == 0u);
    CHECK(classify_stacking_node(*zs, zt, 14u).creates_sc && resolve_stacking_host_parent(*zs, zt, 15u) == 0u);
    CHECK(classify_stacking_node(*zs, zt, 16u).clips_or_scrolls && resolve_stacking_host_parent(*zs, zt, 17u) == 0u);
    CHECK(classify_stacking_node(*zs, zt, 18u).creates_sc && resolve_stacking_host_parent(*zs, zt, 19u) == 0u);
    CHECK(compare_scene_tree_order(*zs, StickySceneFixture::nid(4u), StickySceneFixture::nid(7u)) < 0);
    CHECK(compare_scene_tree_order(*zs, StickySceneFixture::nid(3u), StickySceneFixture::nid(4u)) < 0);
    CHECK(compare_scene_tree_order(*zs, StickySceneFixture::nid(7u), StickySceneFixture::nid(4u)) > 0);
    // Unhostable ancestor (`Abort`) aborts promotion (`0`) instead of escaping to root or returning an unhostable SC.
    CHECK(resolve_stacking_host_parent_if(*zs, zt, 4u, [](uint32_t anc) noexcept {
      return anc == 2u ? StackingAncestorPolicy::Abort : StackingAncestorPolicy::PassThrough;
    }) == 0u);
    CHECK(resolve_stacking_host_parent_if(*zs, zt, 4u, [](uint32_t anc) noexcept {
      return anc == 3u ? StackingAncestorPolicy::Abort : StackingAncestorPolicy::PassThrough;
    }) == 0u);
    // Hostable boundary (`StopAtHost`) stops at that ancestor when it is above the immediate parent.
    CHECK(resolve_stacking_host_parent_if(*zs, zt, 4u, [](uint32_t anc) noexcept {
      return anc == 2u ? StackingAncestorPolicy::StopAtHost : StackingAncestorPolicy::PassThrough;
    }) == StickySceneFixture::nid(2u));
  }

  // 8. Full CSS 2.1 Appendix E `paint_rank()`, `z_applies` (block vs flex/grid), Step 8 promotion
  //    across static wrappers vs stopping at positioned/SC/clip/scroll ancestors, negative z_index,
  //    and flex/grid CSS `order` tie-breaking in `compare_scene_tree_order`.
  {
    StickySceneFixture ef(32u);
    // Root(1, block) ->
    //   BlockBox(2, block) -> StaticZ10(3, static, z=10)
    //   FlexBox(4, flex) -> [FlexZ10(5, static, z=10), FlexZ0(6, static, z=0), FlexOrder2(7, order=2)->F7Sub(8),
    //                        FlexOrder1a(9, order=1)->F9Sub(10), FlexOrder1b(11, order=1)->F11Sub(12)]
    //   GridBox(13, grid) -> [ContentsWrap(14, contents)->GridItemA(15, order=2), GridItemB(16, order=1)]
    //   StaticWrap(17, block) -> [RelChild(18, relative), OpacityChild(19, static, opacity=0.5), TfChild(20, translateX=4)]
    //   PosWrap(21, relative) -> [DirectRel(22, relative), InnerStatic(23)->NestedRel(24, relative), Z4Escape(25, relative, z=4)]
    //   IsoSc(26, isolate) -> NegWrap(27) -> NegChild(28, relative, z=-2)
    //   BlockOrd(29, block) -> [BOrd5(30, order=5), BOrdNeg(31, order=-1)]
    ef.node(1u, 0u, {2u, 4u, 13u, 17u, 21u, 26u, 29u}, {0.0f, 0.0f, 400.0f, 400.0f});
    ef.set_layout(1u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
    ef.node(2u, 1u, {3u}, {0.0f, 0.0f, 100.0f, 50.0f});
    ef.set_layout(2u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
    ef.node(3u, 2u, {}, {0.0f, 0.0f, 50.0f, 50.0f});
    ef.set_visual(3u, NV_TABLE_VISUAL_Z_INDEX, 10u);

    ef.node(4u, 1u, {5u, 6u, 7u, 9u, 11u}, {0.0f, 50.0f, 200.0f, 50.0f});
    ef.set_layout(4u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
    ef.node(5u, 4u, {}, {0.0f, 50.0f, 40.0f, 40.0f});
    ef.set_visual(5u, NV_TABLE_VISUAL_Z_INDEX, 10u);
    ef.node(6u, 4u, {}, {40.0f, 50.0f, 40.0f, 40.0f});
    ef.set_visual(6u, NV_TABLE_VISUAL_Z_INDEX, 0u);
    ef.node(7u, 4u, {8u}, {80.0f, 50.0f, 40.0f, 40.0f});
    ef.set_layout(7u, NV_TABLE_LAYOUT_ORDER, 2u);
    ef.node(8u, 7u, {}, {80.0f, 50.0f, 40.0f, 40.0f});
    ef.node(9u, 4u, {10u}, {120.0f, 50.0f, 40.0f, 40.0f});
    ef.set_layout(9u, NV_TABLE_LAYOUT_ORDER, 1u);
    ef.node(10u, 9u, {}, {120.0f, 50.0f, 40.0f, 40.0f});
    ef.node(11u, 4u, {12u}, {160.0f, 50.0f, 40.0f, 40.0f});
    ef.set_layout(11u, NV_TABLE_LAYOUT_ORDER, 1u);
    ef.node(12u, 11u, {}, {160.0f, 50.0f, 40.0f, 40.0f});

    ef.node(13u, 1u, {14u, 16u}, {0.0f, 100.0f, 200.0f, 50.0f});
    ef.set_layout(13u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_GRID);
    ef.node(14u, 13u, {15u}, {0.0f, 0.0f, 0.0f, 0.0f});
    ef.facts.box_kinds[14u] = NV_BOX_KIND_CONTENTS;
    ef.node(15u, 14u, {}, {0.0f, 100.0f, 50.0f, 50.0f});
    ef.set_layout(15u, NV_TABLE_LAYOUT_ORDER, 2u);
    ef.node(16u, 13u, {}, {50.0f, 100.0f, 50.0f, 50.0f});
    ef.set_layout(16u, NV_TABLE_LAYOUT_ORDER, 1u);

    ef.node(17u, 1u, {18u, 19u, 20u}, {0.0f, 150.0f, 200.0f, 50.0f});
    ef.set_layout(17u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
    ef.node(18u, 17u, {}, {0.0f, 150.0f, 50.0f, 50.0f});
    ef.set_layout(18u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
    ef.node(19u, 17u, {}, {50.0f, 150.0f, 50.0f, 50.0f});
    ef.visual.set_f32(19u, NV_TABLE_VISUAL_OPACITY, 0.5f); ef.mark_table(19u, ef.visual.slot);
    ef.node(20u, 17u, {}, {100.0f, 150.0f, 50.0f, 50.0f});
    ef.set_transform_f32(20u, NV_TABLE_TRANSFORM_TRANSLATE_X, 4.0f);

    ef.node(21u, 1u, {22u, 23u, 25u}, {0.0f, 200.0f, 200.0f, 50.0f});
    ef.set_layout(21u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
    ef.node(22u, 21u, {}, {0.0f, 200.0f, 40.0f, 40.0f});
    ef.set_layout(22u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
    ef.node(23u, 21u, {24u}, {40.0f, 200.0f, 40.0f, 40.0f});
    ef.node(24u, 23u, {}, {40.0f, 200.0f, 40.0f, 40.0f});
    ef.set_layout(24u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
    ef.node(25u, 21u, {}, {80.0f, 200.0f, 40.0f, 40.0f});
    ef.set_layout(25u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
    ef.set_visual(25u, NV_TABLE_VISUAL_Z_INDEX, 4u);

    ef.node(26u, 1u, {27u}, {0.0f, 250.0f, 200.0f, 50.0f});
    ef.set_visual(26u, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
    ef.node(27u, 26u, {28u}, {0.0f, 250.0f, 100.0f, 50.0f});
    ef.node(28u, 27u, {}, {0.0f, 250.0f, 50.0f, 50.0f});
    ef.set_layout(28u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
    ef.set_visual(28u, NV_TABLE_VISUAL_Z_INDEX, static_cast<uint32_t>(static_cast<int32_t>(-2)));

    ef.node(29u, 1u, {30u, 31u}, {0.0f, 300.0f, 200.0f, 50.0f});
    ef.set_layout(29u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
    ef.node(30u, 29u, {}, {0.0f, 300.0f, 50.0f, 50.0f});
    ef.set_layout(30u, NV_TABLE_LAYOUT_ORDER, 5u);
    ef.node(31u, 29u, {}, {50.0f, 300.0f, 50.0f, 50.0f});
    ef.set_layout(31u, NV_TABLE_LAYOUT_ORDER, static_cast<uint32_t>(static_cast<int32_t>(-1)));

    const NvSceneView ev = ef.view();
    const auto es = SceneReader::open(&ev);
    CHECK(es.has_value());
    if (es.has_value()) {
      SceneTables et;
      et.bind(*es);

      // `z_applies`: static inside block ignores z-index; flex items honor z-index (including z=0 -> Step 8 SC).
      const StackingNodeInfo blk_z = classify_stacking_node(*es, et, 3u);
      CHECK(!blk_z.has_explicit_z && blk_z.effective_z == 0 && !blk_z.is_step8() && blk_z.paint_rank() == 0);
      CHECK(resolve_stacking_host_parent(*es, et, 3u) == 0u);

      const StackingNodeInfo flx_z10 = classify_stacking_node(*es, et, 5u);
      CHECK(flx_z10.has_explicit_z && flx_z10.effective_z == 10 && flx_z10.creates_sc && !flx_z10.is_step8() && flx_z10.paint_rank() == 20);

      const StackingNodeInfo flx_z0 = classify_stacking_node(*es, et, 6u);
      CHECK(flx_z0.has_explicit_z && flx_z0.effective_z == 0 && flx_z0.creates_sc && flx_z0.is_step8() && flx_z0.paint_rank() == 1);

      // Step 8 (`position: relative`, `opacity < 1`, `transform`) promotes across static wrapper to Root.
      const StackingNodeInfo rel_i = classify_stacking_node(*es, et, 18u);
      const StackingNodeInfo op_i = classify_stacking_node(*es, et, 19u);
      const StackingNodeInfo tf_i = classify_stacking_node(*es, et, 20u);
      CHECK(rel_i.is_positioned && !rel_i.creates_sc && rel_i.is_step8() && rel_i.paint_rank() == 1);
      CHECK(!op_i.is_positioned && op_i.creates_sc && op_i.is_step8() && op_i.paint_rank() == 1);
      CHECK(!tf_i.is_positioned && tf_i.creates_sc && tf_i.is_step8() && tf_i.paint_rank() == 1);
      CHECK(resolve_stacking_host_parent(*es, et, 18u) == StickySceneFixture::nid(1u));
      CHECK(resolve_stacking_host_parent(*es, et, 19u) == StickySceneFixture::nid(1u));
      CHECK(resolve_stacking_host_parent(*es, et, 20u) == StickySceneFixture::nid(1u));

      // Step 8 stops at positioned ancestor (zero overhead when direct child); explicit z != 0 escapes positioned non-SC!
      CHECK(resolve_stacking_host_parent(*es, et, 22u) == 0u);
      CHECK(resolve_stacking_host_parent(*es, et, 24u) == StickySceneFixture::nid(21u));
      CHECK(resolve_stacking_host_parent(*es, et, 25u) == StickySceneFixture::nid(1u));

      // Negative z_index rank < 0 and promotes into enclosing SC.
      const StackingNodeInfo neg_i = classify_stacking_node(*es, et, 28u);
      CHECK(neg_i.effective_z == -2 && neg_i.paint_rank() == -4 && neg_i.paint_rank() < 0);
      CHECK(resolve_stacking_host_parent(*es, et, 28u) == StickySceneFixture::nid(26u));

      // Rank ordering: neg < static(0) < step8(1) < pos(>1)
      CHECK(neg_i.paint_rank() < blk_z.paint_rank());
      CHECK(blk_z.paint_rank() < rel_i.paint_rank());
      CHECK(rel_i.paint_rank() < flx_z10.paint_rank());

      // Flex/Grid CSS `order` (including `display: contents` flattening) vs Block ignoring `order`.
      CHECK(compare_scene_tree_order(*es, et, StickySceneFixture::nid(10u), StickySceneFixture::nid(8u)) < 0);
      CHECK(compare_scene_tree_order(*es, et, StickySceneFixture::nid(8u), StickySceneFixture::nid(10u)) > 0);
      CHECK(compare_scene_tree_order(*es, et, StickySceneFixture::nid(10u), StickySceneFixture::nid(12u)) < 0);
      CHECK(compare_scene_tree_order(*es, et, StickySceneFixture::nid(16u), StickySceneFixture::nid(15u)) < 0);
      CHECK(compare_scene_tree_order(*es, et, StickySceneFixture::nid(30u), StickySceneFixture::nid(31u)) < 0);
    }
  }

  // 9. Edge cases: `border_shape != 0` + `overflow: visible` (no clip trap), custom SC module table
  //    registration, active compositor animations (`opacity`/`transform` vs `background`), and
  //    `compare_scene_tree_order` with negative `order`, equal `order` under `display: contents`,
  //    and ancestor-vs-descendant under flex `order`.
  {
    StickySceneFixture cf(20u);
    cf.node(1u, 0u, {2u, 4u, 6u, 8u, 10u, 12u}, {0.0f, 0.0f, 400.0f, 400.0f});
    cf.set_layout(1u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
    // `border_shape != 0` with `overflow: visible` MUST NOT clip or trap promoted child (High #6).
    cf.node(2u, 1u, {3u}, {0.0f, 0.0f, 100.0f, 50.0f});
    cf.set_visual(2u, NV_TABLE_VISUAL_BORDER_SHAPE, 77u);
    cf.node(3u, 2u, {}, {10.0f, 10.0f, 50.0f, 30.0f});
    cf.set_layout(3u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
    cf.set_visual(3u, NV_TABLE_VISUAL_Z_INDEX, 5u);

    // Custom module SC table registered via `register_stacking_context_table` (Medium #10).
    constexpr Key64 kCustomScKey = Key64::of("nv.test_custom_sc");
    register_stacking_context_table(kCustomScKey);
    cf.node(4u, 1u, {5u}, {0.0f, 60.0f, 100.0f, 50.0f});
    cf.node(5u, 4u, {}, {10.0f, 70.0f, 50.0f, 30.0f});
    cf.set_layout(5u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
    cf.set_visual(5u, NV_TABLE_VISUAL_Z_INDEX, 3u);
    std::vector<uint32_t> custom_sc_words(20u, 0u);
    NvTableView custom_tv{};
    custom_tv.key_lo = static_cast<uint32_t>(kCustomScKey.value);
    custom_tv.key_hi = static_cast<uint32_t>(kCustomScKey.value >> 32u);
    custom_tv.slot = 5u; custom_tv.words = 1u; custom_tv.row_count = 20u; custom_tv.rows = custom_sc_words.data();
    cf.extra_tables.push_back(custom_tv);
    cf.mark_table(4u, 5u);

    // Active compositor animations: opacity & transform create SC / Step 8; background does not (Medium #12).
    cf.node(6u, 1u, {7u}, {0.0f, 120.0f, 100.0f, 50.0f});
    cf.node(7u, 6u, {}, {10.0f, 125.0f, 40.0f, 30.0f});
    cf.add_compositor_anim(7u, NV_COMP_ANIM_PROP_OPACITY);
    cf.node(8u, 1u, {9u}, {0.0f, 180.0f, 100.0f, 50.0f});
    cf.node(9u, 8u, {}, {10.0f, 185.0f, 40.0f, 30.0f});
    cf.add_compositor_anim(9u, NV_COMP_ANIM_PROP_TRANSLATE_X);
    cf.node(10u, 1u, {11u}, {0.0f, 240.0f, 100.0f, 50.0f});
    cf.node(11u, 10u, {}, {10.0f, 245.0f, 40.0f, 30.0f});
    cf.add_compositor_anim(11u, NV_COMP_ANIM_PROP_BACKGROUND);

    // Flex container with negative `order`, equal `order` under `display: contents`, ancestor vs descendant.
    cf.node(12u, 1u, {13u, 15u, 17u}, {0.0f, 300.0f, 200.0f, 50.0f});
    cf.set_layout(12u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
    cf.node(13u, 12u, {14u}, {0.0f, 0.0f, 0.0f, 0.0f});
    cf.facts.box_kinds[13u] = NV_BOX_KIND_CONTENTS;
    cf.node(14u, 13u, {}, {0.0f, 300.0f, 40.0f, 40.0f});
    cf.set_layout(14u, NV_TABLE_LAYOUT_ORDER, static_cast<uint32_t>(static_cast<int32_t>(-1)));
    cf.node(15u, 12u, {16u}, {0.0f, 0.0f, 0.0f, 0.0f});
    cf.facts.box_kinds[15u] = NV_BOX_KIND_CONTENTS;
    cf.node(16u, 15u, {}, {40.0f, 300.0f, 40.0f, 40.0f});
    cf.set_layout(16u, NV_TABLE_LAYOUT_ORDER, static_cast<uint32_t>(static_cast<int32_t>(-1)));
    cf.node(17u, 12u, {18u}, {80.0f, 300.0f, 40.0f, 40.0f});
    cf.set_layout(17u, NV_TABLE_LAYOUT_ORDER, static_cast<uint32_t>(static_cast<int32_t>(-5)));
    cf.node(18u, 17u, {}, {80.0f, 300.0f, 20.0f, 20.0f});

    const NvSceneView cv = cf.view();
    const auto cs = SceneReader::open(&cv);
    CHECK(cs.has_value());
    if (cs.has_value()) {
      SceneTables ct;
      ct.bind(*cs);
      const StackingNodeInfo bs = classify_stacking_node(*cs, ct, 2u);
      CHECK(!bs.clips_or_scrolls && !bs.creates_sc);
      CHECK(resolve_stacking_host_parent(*cs, ct, 3u) == StickySceneFixture::nid(1u));

      CHECK(classify_stacking_node(*cs, ct, 4u).creates_sc);
      CHECK(resolve_stacking_host_parent(*cs, ct, 5u) == 0u);

      const StackingNodeInfo ao = classify_stacking_node(*cs, ct, 7u);
      const StackingNodeInfo at = classify_stacking_node(*cs, ct, 9u);
      const StackingNodeInfo ab = classify_stacking_node(*cs, ct, 11u);
      CHECK(ao.creates_sc && !ao.has_transform && ao.is_step8() && ao.paint_rank() == 1);
      CHECK(resolve_stacking_host_parent(*cs, ct, 7u) == StickySceneFixture::nid(1u));
      CHECK(at.creates_sc && at.has_transform && at.is_step8() && at.paint_rank() == 1);
      CHECK(resolve_stacking_host_parent(*cs, ct, 9u) == StickySceneFixture::nid(1u));
      CHECK(!ab.creates_sc && !ab.has_transform && ab.paint_rank() == 0);
      CHECK(resolve_stacking_host_parent(*cs, ct, 11u) == 0u);

      // Negative `order` (-5 < -1), equal `order` under `display: contents` (DOM: 14 < 16), ancestor < descendant (17 < 18).
      CHECK(compare_scene_tree_order(*cs, ct, StickySceneFixture::nid(17u), StickySceneFixture::nid(14u)) < 0);
      CHECK(compare_scene_tree_order(*cs, ct, StickySceneFixture::nid(18u), StickySceneFixture::nid(14u)) < 0);
      CHECK(compare_scene_tree_order(*cs, ct, StickySceneFixture::nid(14u), StickySceneFixture::nid(16u)) < 0);
      CHECK(compare_scene_tree_order(*cs, ct, StickySceneFixture::nid(17u), StickySceneFixture::nid(18u)) < 0);
      CHECK(compare_scene_tree_order(*cs, ct, StickySceneFixture::nid(18u), StickySceneFixture::nid(17u)) > 0);
    }
  }

  // Second-pass regression tests: tri-state `effective_visibility_hidden` & `sync_compositor_anim_sc_nodes`.
  {
    StickySceneFixture vf(10u);
    vf.node(1u, 0u, {2u, 7u}, {0, 0, 200, 200});
    vf.node(2u, 1u, {3u, 5u}, {0, 0, 100, 100});  // Host(hidden)
    vf.set_visual(2u, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN);
    vf.node(3u, 2u, {4u}, {0, 0, 50, 50});        // Wrap(visible) overrides hidden Host
    vf.set_visual(3u, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_VISIBLE);
    vf.node(4u, 3u, {}, {0, 0, 20, 20});          // Child(inherit) -> visible!
    vf.node(5u, 2u, {6u}, {50, 0, 50, 50});       // Wrap2(inherit) -> hidden
    vf.node(6u, 5u, {}, {50, 0, 20, 20});         // Child2(inherit) -> hidden
    vf.node(7u, 1u, {8u}, {0, 100, 100, 100});    // Host2(visible)
    vf.node(8u, 7u, {9u}, {0, 100, 50, 50});      // Wrap3(hidden)
    vf.set_visual(8u, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN);
    vf.node(9u, 8u, {}, {0, 100, 20, 20});        // Child3(visible) overrides hidden Wrap3
    vf.set_visual(9u, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_VISIBLE);
    vf.add_compositor_anim(4u, NV_COMP_ANIM_PROP_OPACITY);
    vf.add_compositor_anim(6u, NV_COMP_ANIM_PROP_BACKGROUND);

    const NvSceneView vv = vf.view();
    const auto vs = SceneReader::open(&vv);
    CHECK(vs.has_value());
    if (vs.has_value()) {
      SceneTables vt;
      vt.bind(*vs);
      CHECK(effective_visibility_hidden(*vs, vt.visual, 2u));
      CHECK(!effective_visibility_hidden(*vs, vt.visual, 3u));
      CHECK(!effective_visibility_hidden(*vs, vt.visual, 4u));
      CHECK(effective_visibility_hidden(*vs, vt.visual, 5u));
      CHECK(effective_visibility_hidden(*vs, vt.visual, 6u));
      CHECK(effective_visibility_hidden(*vs, vt.visual, 8u));
      CHECK(!effective_visibility_hidden(*vs, vt.visual, 9u));

      std::unordered_set<uint32_t> tracked{999u};  // stale destroyed ID
      std::vector<uint32_t> changed;
      sync_compositor_anim_sc_nodes(*vs, tracked, [&](uint32_t id, uint32_t) { changed.push_back(id); });
      CHECK(tracked.size() == 1u && tracked.contains(StickySceneFixture::nid(4u)));
      CHECK(!tracked.contains(StickySceneFixture::nid(6u)) && !tracked.contains(999u));
      CHECK(changed.size() == 1u && changed[0] == StickySceneFixture::nid(4u));
      changed.clear();
      sync_compositor_anim_sc_nodes(*vs, tracked, [&](uint32_t id, uint32_t) { changed.push_back(id); });
      CHECK(changed.empty());
    }
    vf.set_visual(3u, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_INHERIT);
    const NvSceneView vv2 = vf.view();
    const auto vs2 = SceneReader::open(&vv2);
    CHECK(vs2.has_value());
    if (vs2.has_value()) {
      SceneTables vt2;
      vt2.bind(*vs2);
      CHECK(effective_visibility_hidden(*vs2, vt2.visual, 4u));
    }
  }

  if (g_failures != 0) {
    std::fprintf(stderr, "nv_host_sticky_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("nv_host_sticky_test: ok\n");
  return 0;
}
