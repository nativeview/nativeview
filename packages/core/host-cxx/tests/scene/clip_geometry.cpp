#include <nv/host/core_resources.hpp>
#include <nv/host/scene_nodes.hpp>

#include <cmath>
#include <cstdio>

#include "../check.h"

int main() {
  using namespace nv::host;

  // Overflow::Clip clips without being scrollable.
  static_assert(clips_overflow(NV_OVERFLOW_CLIP));
  static_assert(!is_scrollable_overflow(NV_OVERFLOW_CLIP));
  static_assert(is_scrollable_overflow(NV_OVERFLOW_SCROLL));
  static_assert(is_scrollable_overflow(NV_OVERFLOW_AUTO));
  NodeData clip_node;
  clip_node.visual.overflow_x = NV_OVERFLOW_CLIP;
  clip_node.visual.overflow_y = NV_OVERFLOW_CLIP;
  CHECK(!clip_node.scrollable());

  // Fading edges.
  const auto [s0, e0] = compute_fading_edge_extents(0.0f, 500.0f, 200.0f, 40.0f);
  CHECK(s0 == 0.0f && std::abs(e0 - 40.0f) < 1e-4f);
  const auto st0 = fading_edge_mask_stops(s0, e0, 200.0f);
  CHECK(st0.has_value() && st0->alphas[0] == 1.0f && st0->alphas[3] == 0.0f);
  const auto [sm, em] = compute_fading_edge_extents(100.0f, 500.0f, 200.0f, 40.0f);
  const auto stm = fading_edge_mask_stops(sm, em, 200.0f);
  CHECK(stm.has_value() && stm->alphas[0] == 0.0f && stm->alphas[3] == 0.0f);

  // Continuous corner curve emission + cross-language golden coordinates matching Rust `squircle.rs` within 1e-4.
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

  // `resolve_scroll_fading_stops`.
  const auto both = resolve_scroll_fading_stops(100.0f, 0.0f, 500.0f, 500.0f, 200.0f, 200.0f, 40.0f, true, true);
  CHECK(both.active() && both.x.has_value() && both.y.has_value());
  CHECK(both.x->alphas[0] == 0.0f && both.x->alphas[3] == 0.0f);
  CHECK(both.y->alphas[0] == 1.0f && both.y->alphas[3] == 0.0f);

  if (g_failures != 0) return 1;
  std::puts("clip_geometry: ok");
  return 0;
}
