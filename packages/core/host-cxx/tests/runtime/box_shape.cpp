// C++20 runtime-linked test for `nv/host/box_shape.hpp` (`nv_box_shape_resolve`,
// `nv_box_shape_contains_point`) and `Visual::border_shape` resource plumbing through
// `RuntimeSession`, `SceneReader`, `read_node`, and `RetainedTree` dirty-resource tracking.
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <span>
#include <vector>

#include "../check.h"
#include "nv/host/box_borders.hpp"
#include "nv/host/box_shape.hpp"
#include "nv/host/core_resources.hpp"
#include "nv/host/nv02_writer.hpp"
#include "nv/host/retained_tree.hpp"
#include "nv/host/scene_nodes.hpp"
#include "nv/host/testing/recorder.hpp"

namespace {

using namespace nv::host;

void push_u32(std::vector<uint8_t>& out, uint32_t w) {
  for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(w >> s));
}
void push_f32(std::vector<uint8_t>& out, float f) { push_u32(out, std::bit_cast<uint32_t>(f)); }
void push_coord(std::vector<uint8_t>& out, float pct, float px) { push_f32(out, pct); push_f32(out, px); }

std::vector<uint8_t> encode_none() {
  std::vector<uint8_t> b;
  push_u32(b, 0u);  // TAG_NONE
  return b;
}

std::vector<uint8_t> encode_capsule() {
  std::vector<uint8_t> b;
  push_u32(b, 3u);  // TAG_CAPSULE
  return b;
}

std::vector<uint8_t> encode_circle(float cx_pct, float cy_pct, float r_pct, float r_px) {
  std::vector<uint8_t> b;
  push_u32(b, 4u);  // TAG_CIRCLE
  push_coord(b, cx_pct, 0.0f);
  push_coord(b, cy_pct, 0.0f);
  push_coord(b, r_pct, r_px);
  return b;
}

std::vector<uint8_t> encode_rect_corners(float r_px, uint32_t kind_tag, float kind_param = 0.0f) {
  std::vector<uint8_t> b;
  push_u32(b, 1u);  // TAG_RECT
  for (int i = 0; i < 4; ++i) {
    push_coord(b, 0.0f, r_px);
    push_u32(b, kind_tag);
    push_f32(b, kind_param);
  }
  return b;
}

std::vector<uint8_t> encode_diamond_polygon(float corner_radius, float smoothing) {
  std::vector<uint8_t> b;
  push_u32(b, 2u);  // TAG_ROUNDED_POLYGON
  push_u32(b, 4u);
  const std::array<std::pair<float, float>, 4> verts{{{0.5f, 0.0f}, {1.0f, 0.5f}, {0.5f, 1.0f}, {0.0f, 0.5f}}};
  for (const auto& [x, y] : verts) {
    push_coord(b, x, 0.0f);
    push_coord(b, y, 0.0f);
    push_f32(b, corner_radius);
    push_f32(b, smoothing);
  }
  return b;
}

struct PathStats {
  uint32_t moves = 0u, lines = 0u, cubics = 0u, closes = 0u;
  float min_x = std::numeric_limits<float>::infinity();
  float max_x = -std::numeric_limits<float>::infinity();
  float min_y = std::numeric_limits<float>::infinity();
  float max_y = -std::numeric_limits<float>::infinity();

  void feed(uint8_t verb, const float* c) {
    auto pt = [&](float x, float y) {
      if (x < min_x) min_x = x;
      if (x > max_x) max_x = x;
      if (y < min_y) min_y = y;
      if (y > max_y) max_y = y;
    };
    switch (verb) {
      case NV_PATH_VERB_MOVE_TO: ++moves; pt(c[0], c[1]); break;
      case NV_PATH_VERB_LINE_TO: ++lines; pt(c[0], c[1]); break;
      case NV_PATH_VERB_CUBIC_TO: ++cubics; pt(c[0], c[1]); pt(c[2], c[3]); pt(c[4], c[5]); break;
      case NV_PATH_VERB_CLOSE: ++closes; break;
      default: break;
    }
  }
};

void test_box_shape_c_api_and_helpers() {
  // None shape is inactive and resolves to 0 verbs; contains_point covers bounding box.
  const auto none = encode_none();
  CHECK(!box_shape_active(none));
  PathStats none_st;
  CHECK(resolve_box_shape(none, 0.0f, 0.0f, 100.0f, 50.0f, 0.0f,
                          [&](uint8_t v, const float* c) { none_st.feed(v, c); }));
  CHECK(none_st.moves == 0u && none_st.closes == 0u);
  CHECK(box_shape_contains_point(none, 50.0f, 25.0f, 100.0f, 50.0f));
  CHECK(!box_shape_contains_point(none, -1.0f, 25.0f, 100.0f, 50.0f));

  // Capsule (200x60 pill): center inside, extreme corner outside, positive inset shrinks, negative expands.
  const auto capsule = encode_capsule();
  CHECK(box_shape_active(capsule));
  PathStats cap_outer, cap_inner, cap_outline;
  CHECK(resolve_box_shape(capsule, 10.0f, 20.0f, 200.0f, 60.0f, 0.0f,
                          [&](uint8_t v, const float* c) { cap_outer.feed(v, c); }));
  CHECK(cap_outer.moves == 1u && cap_outer.cubics >= 4u && cap_outer.closes == 1u);
  CHECK(std::abs(cap_outer.min_x - 10.0f) < 0.01f && std::abs(cap_outer.max_x - 210.0f) < 0.01f);
  CHECK(std::abs(cap_outer.min_y - 20.0f) < 0.01f && std::abs(cap_outer.max_y - 80.0f) < 0.01f);

  CHECK(resolve_box_shape(capsule, 10.0f, 20.0f, 200.0f, 60.0f, 5.0f,
                          [&](uint8_t v, const float* c) { cap_inner.feed(v, c); }));
  CHECK(std::abs(cap_inner.min_x - 15.0f) < 0.01f && std::abs(cap_inner.max_x - 205.0f) < 0.01f);
  CHECK(std::abs(cap_inner.min_y - 25.0f) < 0.01f && std::abs(cap_inner.max_y - 75.0f) < 0.01f);

  CHECK(resolve_box_shape(capsule, 10.0f, 20.0f, 200.0f, 60.0f, -4.0f,
                          [&](uint8_t v, const float* c) { cap_outline.feed(v, c); }));
  CHECK(std::abs(cap_outline.min_x - 6.0f) < 0.01f && std::abs(cap_outline.max_x - 214.0f) < 0.01f);
  CHECK(std::abs(cap_outline.min_y - 16.0f) < 0.01f && std::abs(cap_outline.max_y - 84.0f) < 0.01f);

  CHECK(box_shape_contains_point(capsule, 100.0f, 30.0f, 200.0f, 60.0f));
  CHECK(box_shape_contains_point(capsule, 30.0f, 30.0f, 200.0f, 60.0f));
  CHECK(!box_shape_contains_point(capsule, 2.0f, 2.0f, 200.0f, 60.0f));

  // Circle (center 50%,50%, radius 50px in 100x100 box).
  const auto circle = encode_circle(0.5f, 0.5f, 0.0f, 50.0f);
  CHECK(box_shape_active(circle));
  CHECK(box_shape_contains_point(circle, 50.0f, 50.0f, 100.0f, 100.0f));
  CHECK(!box_shape_contains_point(circle, 5.0f, 5.0f, 100.0f, 100.0f));

  // Concave Scoop corners (tag 3, radius 30px in 100x100 box): corner square cut away concavely.
  const auto scoop = encode_rect_corners(30.0f, 3u);
  CHECK(box_shape_active(scoop));
  PathStats scoop_st;
  CHECK(resolve_box_shape(scoop, 0.0f, 0.0f, 100.0f, 100.0f, 0.0f,
                          [&](uint8_t v, const float* c) { scoop_st.feed(v, c); }));
  CHECK(scoop_st.moves == 1u && scoop_st.cubics >= 4u && scoop_st.closes == 1u);
  CHECK(box_shape_contains_point(scoop, 50.0f, 50.0f, 100.0f, 100.0f));
  // Point (18, 18) is inside a circular r=30 corner (dist to (30,30) = 17 < 30), but OUTSIDE a concave scoop!
  CHECK(!box_shape_contains_point(scoop, 18.0f, 18.0f, 100.0f, 100.0f));

  // Rounded diamond polygon with filleting & G2 smoothing.
  const auto diamond = encode_diamond_polygon(12.0f, 0.6f);
  CHECK(box_shape_active(diamond));
  PathStats dia_st;
  CHECK(resolve_box_shape(diamond, 0.0f, 0.0f, 100.0f, 100.0f, 0.0f,
                          [&](uint8_t v, const float* c) { dia_st.feed(v, c); }));
  CHECK(dia_st.moves == 1u && dia_st.cubics >= 4u && dia_st.closes == 1u);
  CHECK(box_shape_contains_point(diamond, 50.0f, 50.0f, 100.0f, 100.0f));
  CHECK(!box_shape_contains_point(diamond, 10.0f, 10.0f, 100.0f, 100.0f));

  // Hostile / malformed / empty inputs fail safely.
  const uint8_t bad_bytes[] = {99u, 0u, 0u, 0u};
  CHECK(!resolve_box_shape(std::span<const uint8_t>(bad_bytes), 0.0f, 0.0f, 100.0f, 100.0f, 0.0f,
                           [](uint8_t, const float*) {}));
  CHECK(!resolve_box_shape(capsule, 0.0f, 0.0f, 0.0f, 100.0f, 0.0f, [](uint8_t, const float*) {}));
  CHECK(!resolve_box_shape(capsule, 0.0f, 0.0f, 100.0f, NAN, 0.0f, [](uint8_t, const float*) {}));
  CHECK(!box_shape_contains_point(std::span<const uint8_t>(bad_bytes), 50.0f, 50.0f, 100.0f, 100.0f));
  CHECK(!box_shape_contains_point(capsule, NAN, 30.0f, 200.0f, 60.0f));
}

void test_visual_border_shape_retained_tree_resource_tracking() {
  testing::TreeHarness<testing::MovingRecorder> h;
  CHECK(h.host != nullptr);
  if (!h.host) return;

  constexpr uint32_t kShapeRes = 55u;
  const auto capsule = encode_capsule();
  const auto circle = encode_circle(0.5f, 0.5f, 0.0f, 40.0f);

  h.w.create(1u);
  h.w.create(2u);
  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(120.0f));
  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(80.0f));
  h.w.define_resource(kShapeRes, kBoxShapeKind, capsule);
  h.w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, kShapeRes);
  h.w.set_children(1u, std::vector<uint32_t>{2u});
  CHECK(h.submit());
  CHECK(h.sync() == 2u);

  {
    auto guard = h.host->runtime().acquire_scene();
    CHECK(guard.has_value());
    if (!guard) return;
    SceneTables t;
    t.bind(guard->reader());
    const NodeData n = read_node(guard->reader(), t, 2u, TextStyle{});
    CHECK(n.visual.border_shape == kShapeRes);
    const auto bytes = scene_resource_bytes(&*guard, n.visual.border_shape, kBoxShapeKind);
    CHECK(bytes.size() == capsule.size());
    CHECK(box_shape_active(bytes));
    CHECK(box_shape_contains_point(bytes, 60.0f, 40.0f, 120.0f, 80.0f));
    CHECK(!box_shape_contains_point(bytes, 2.0f, 2.0f, 120.0f, 80.0f));
  }

  // Republishing the same resource ID with new bytes must dirty node 2 in `RetainedTree`.
  const int before = h.rec.views[2u].updates;
  h.w.define_resource(kShapeRes, kBoxShapeKind, circle);
  CHECK(h.submit());
  CHECK(h.sync() == 1u);
  CHECK(h.rec.views[2u].updates == before + 1);
}

// `Visual::clip_path` is an `nv.res.box_shape` resource: hosts read it with `kBoxShapeKind` and
// hit-test it with the same `nv_box_shape_contains_point` kernel as `border_shape`.
void test_visual_clip_path_reads_box_shape_resource() {
  testing::TreeHarness<testing::MovingRecorder> h;
  CHECK(h.host != nullptr);
  if (!h.host) return;

  constexpr uint32_t kClipRes = 56u;
  const auto circle = encode_circle(0.5f, 0.5f, 0.5f, 0.0f);  // `circle(50% at 50% 50%)`

  h.w.create(1u);
  h.w.create(2u);
  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(100.0f));
  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(100.0f));
  h.w.define_resource(kClipRes, kBoxShapeKind, circle);
  h.w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_CLIP_PATH, kClipRes);
  h.w.set_children(1u, std::vector<uint32_t>{2u});
  CHECK(h.submit());
  CHECK(h.sync() == 2u);

  auto guard = h.host->runtime().acquire_scene();
  CHECK(guard.has_value());
  if (!guard) return;
  SceneTables t;
  t.bind(guard->reader());
  const NodeData n = read_node(guard->reader(), t, 2u, TextStyle{});
  CHECK(n.visual.clip_path == kClipRes && n.visual.border_shape == 0u);
  const auto bytes = scene_resource_bytes(&*guard, n.visual.clip_path, kBoxShapeKind);
  CHECK(bytes.size() == circle.size());
  CHECK(box_shape_active(bytes));
  CHECK(box_shape_contains_point(bytes, 50.0f, 50.0f, 100.0f, 100.0f));
  CHECK(box_shape_contains_point(bytes, 99.0f, 50.0f, 100.0f, 100.0f));
  CHECK(!box_shape_contains_point(bytes, 5.0f, 5.0f, 100.0f, 100.0f));
}

std::vector<uint8_t> encode_star_path(bool non_zero) {
  std::vector<uint8_t> b;
  push_u32(b, non_zero ? NV_BOX_SHAPE_TAG_PATH_NONZERO : 7u);
  push_u32(b, 6u);
  const std::array<std::pair<float, float>, 5> pts{{{50.0f, 0.0f}, {80.0f, 100.0f}, {0.0f, 38.0f}, {100.0f, 38.0f}, {20.0f, 100.0f}}};
  for (size_t i = 0; i < pts.size(); ++i) {
    push_u32(b, i == 0u ? 0u : 1u);
    push_coord(b, 0.0f, pts[i].first);
    push_coord(b, 0.0f, pts[i].second);
  }
  push_u32(b, 4u);  // CMD_CLOSE
  return b;
}

void test_svg_path_fill_rule_nonzero_vs_evenodd() {
  const auto nz = encode_star_path(true);
  const auto eo = encode_star_path(false);
  CHECK(box_shape_active(nz) && box_shape_is_nonzero(nz));
  CHECK(box_shape_active(eo) && !box_shape_is_nonzero(eo));
  CHECK(!box_shape_offsets_exactly(nz) && !box_shape_offsets_exactly(eo));

  PathStats st;
  CHECK(resolve_box_shape(nz, 0.0f, 0.0f, 100.0f, 100.0f, 0.0f,
                          [&](uint8_t v, const float* c) { st.feed(v, c); }));
  CHECK(st.moves == 1u && st.lines == 4u && st.closes == 1u);

  // Center (50, 52) has winding 2: inside NonZero, outside EvenOdd; top arm (50, 20) inside both.
  CHECK(box_shape_contains_point(nz, 50.0f, 52.0f, 100.0f, 100.0f));
  CHECK(!box_shape_contains_point(eo, 50.0f, 52.0f, 100.0f, 100.0f));
  CHECK(box_shape_contains_point(nz, 50.0f, 20.0f, 100.0f, 100.0f));
  CHECK(box_shape_contains_point(eo, 50.0f, 20.0f, 100.0f, 100.0f));
  CHECK(!box_shape_contains_point(nz, 5.0f, 5.0f, 100.0f, 100.0f));
}

void test_continuous_rrect_single_source() {
  // Single-sourced `emit_continuous_rrect` delegates to `nv_box_shape_resolve` and matches Rust
  // `squircle.rs` golden coordinates within 1e-4.
  int moves = 0, lines = 0, cubics = 0, closes = 0;
  std::vector<std::array<float, 6>> cubic_pts;
  float move_x = 0.0f, move_y = 0.0f, first_line_x = 0.0f, first_line_y = 0.0f;
  emit_continuous_rrect(
      10.0f, 20.0f, 200.0f, 120.0f, 20.0f,
      [&](float x, float y) { ++moves; move_x = x; move_y = y; },
      [&](float x, float y) { if (lines == 0) { first_line_x = x; first_line_y = y; } ++lines; },
      [&](float c1x, float c1y, float c2x, float c2y, float x, float y) {
        ++cubics;
        cubic_pts.push_back({c1x, c1y, c2x, c2y, x, y});
      },
      [&]() { ++closes; });
  CHECK(moves == 1 && lines == 4 && cubics == 12 && closes == 1);
  CHECK(std::abs(move_x - 40.57330f) < 1e-4f && std::abs(move_y - 20.0f) < 1e-4f);
  CHECK(std::abs(first_line_x - 179.42670f) < 1e-4f && std::abs(first_line_y - 20.0f) < 1e-4f);
  CHECK(std::abs(cubic_pts[0][0] - 190.99283f) < 1e-4f && std::abs(cubic_pts[0][1] - 20.0f) < 1e-4f);
  CHECK(std::abs(cubic_pts[0][2] - 194.80157f) < 1e-4f && std::abs(cubic_pts[0][4] - 199.07981f) < 1e-4f);
  CHECK(std::abs(cubic_pts[0][5] - 22.17987f) < 1e-4f);
  CHECK(std::abs(cubic_pts[1][0] - 202.84305f) < 1e-4f && std::abs(cubic_pts[1][1] - 24.09734f) < 1e-4f);
  CHECK(std::abs(cubic_pts[1][2] - 205.90266f) < 1e-4f && std::abs(cubic_pts[1][3] - 27.15695f) < 1e-4f);
  CHECK(std::abs(cubic_pts[1][4] - 207.82013f) < 1e-4f && std::abs(cubic_pts[1][5] - 30.92019f) < 1e-4f);
  CHECK(std::abs(cubic_pts[2][0] - 210.0f) < 1e-4f && std::abs(cubic_pts[2][1] - 35.19842f) < 1e-4f);
  CHECK(std::abs(cubic_pts[2][3] - 39.00717f) < 1e-4f && std::abs(cubic_pts[2][5] - 50.57330f) < 1e-4f);

  // Sharp-rect fast path (`radius <= 0`) emits 1 move, 3 lines, 0 cubics, 1 close.
  int sharp_m = 0, sharp_l = 0, sharp_c = 0, sharp_z = 0;
  emit_continuous_rrect(
      10.0f, 20.0f, 200.0f, 120.0f, 0.0f,
      [&](float, float) { ++sharp_m; },
      [&](float, float) { ++sharp_l; },
      [&](float, float, float, float, float, float) { ++sharp_c; },
      [&]() { ++sharp_z; });
  CHECK(sharp_m == 1 && sharp_l == 3 && sharp_c == 0 && sharp_z == 1);

  // Pill clamping (`radius >= min(w, h) / 2`) collapses cleanly to 4 circular corner cubics.
  int pill_cubics = 0;
  emit_continuous_rrect(
      0.0f, 0.0f, 200.0f, 120.0f, 60.0f,
      [](float, float) {}, [](float, float) {},
      [&](float, float, float, float, float, float) { ++pill_cubics; }, []() {});
  CHECK(pill_cubics == 4);

  // Huge-radius overflow regression (`FLT_MAX` & `+inf` clamp cleanly to capsule without NaN).
  for (float huge : {std::numeric_limits<float>::max(), std::numeric_limits<float>::infinity()}) {
    int huge_cubics = 0;
    emit_continuous_rrect(
        0.0f, 0.0f, 200.0f, 120.0f, huge,
        [](float, float) {}, [](float, float) {},
        [&](float, float, float, float, float, float) { ++huge_cubics; }, []() {});
    CHECK(huge_cubics == 4);
    CHECK(continuous_rrect_contains_point(0.0f, 0.0f, 200.0f, 120.0f, huge, 100.0f, 60.0f));
    CHECK(!continuous_rrect_contains_point(0.0f, 0.0f, 200.0f, 120.0f, huge, 2.0f, 2.0f));
  }

  // Single-sourced hit-testing & continuous perimeter via `nv_box_shape_resolve`.
  CHECK(continuous_rrect_contains_point(10.0f, 20.0f, 200.0f, 120.0f, 20.0f, 110.0f, 80.0f));
  CHECK(!continuous_rrect_contains_point(10.0f, 20.0f, 200.0f, 120.0f, 20.0f, 11.0f, 21.0f));

  const float cont_p = rrect_perimeter(120.0f, 80.0f, 16.0f, NV_CORNER_CURVE_CONTINUOUS);
  const float circ_p = rrect_perimeter(120.0f, 80.0f, 16.0f, NV_CORNER_CURVE_CIRCULAR);
  CHECK(cont_p > circ_p - 5.0f && cont_p < 400.0f);
  CHECK(rrect_perimeter(0.0f, 50.0f, 10.0f, NV_CORNER_CURVE_CONTINUOUS) == 0.0f);
}

}  // namespace

int main() {
  test_box_shape_c_api_and_helpers();
  test_continuous_rrect_single_source();
  test_visual_border_shape_retained_tree_resource_tracking();
  test_visual_clip_path_reads_box_shape_resource();
  test_svg_path_fill_rule_nonzero_vs_evenodd();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_host_box_shape_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nv_host_box_shape_test: ok");
  return 0;
}
