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

  // ClipShape wire round-trip + hostile input rejection.
  const ClipShape shapes[] = {
      ClipShape{ClipShape::Kind::None, 0, 0, 0, 0, 0, {}},
      ClipShape{ClipShape::Kind::Inset, 0.1f, 0.2f, 0.15f, 0.05f, 10.0f, {}},
      ClipShape{ClipShape::Kind::Circle, 0.5f, 0.5f, 0.4f, 0.0f, 0.0f, {}},
      ClipShape{ClipShape::Kind::Ellipse, 0.5f, 0.5f, 0.45f, 0.25f, 0.0f, {}},
      ClipShape{ClipShape::Kind::Polygon, 0, 0, 0, 0, 0, {{0.5f, 0.0f}, {1.0f, 1.0f}, {0.0f, 1.0f}}},
  };
  for (const ClipShape& s : shapes) {
    const auto enc = encode_clip_path(s);
    const auto dec = decode_clip_path(enc);
    CHECK(dec.has_value() && *dec == s);
  }
  const uint8_t bad_unaligned[] = {1, 0, 0};
  CHECK(!decode_clip_path(bad_unaligned).has_value());
  const auto neg_circle = encode_clip_path(ClipShape{ClipShape::Kind::Circle, 0.5f, 0.5f, -1.0f, 0, 0, {}});
  CHECK(!decode_clip_path(neg_circle).has_value());
  CHECK(std::abs(resolve_circle_radius_px(0.5f, 100.0f, 100.0f) - 50.0f) < 0.01f);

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

  // `resolve_inset_rect`, `clip_shape_contains_point` (EvenOdd star + inset + circle + ellipse), and `resolve_scroll_fading_stops`.
  const ClipShape inset_px{ClipShape::Kind::Inset, 10.0f, 20.0f, 10.0f, 20.0f, 12.0f, {}};
  const auto ir = resolve_inset_rect(inset_px, 100.0f, 100.0f);
  CHECK(ir.has_value() && ir->x == 20.0f && ir->y == 10.0f && ir->w == 60.0f && ir->h == 80.0f && ir->radius == 12.0f);
  CHECK(!resolve_inset_rect(inset_px, 30.0f, 100.0f).has_value());
  CHECK(clip_shape_contains_point(inset_px, 50.0f, 50.0f, 100.0f, 100.0f));
  CHECK(!clip_shape_contains_point(inset_px, 10.0f, 50.0f, 100.0f, 100.0f));
  CHECK(!clip_shape_contains_point(inset_px, 21.0f, 11.0f, 100.0f, 100.0f));

  const ClipShape star{ClipShape::Kind::Polygon, 0, 0, 0, 0, 0,
                       {{0.5f, 0.0f}, {0.8f, 1.0f}, {0.0f, 0.38f}, {1.0f, 0.38f}, {0.2f, 1.0f}}};
  CHECK(!clip_shape_contains_point(star, 50.0f, 52.0f, 100.0f, 100.0f));
  CHECK(clip_shape_contains_point(star, 50.0f, 20.0f, 100.0f, 100.0f));

  const auto both = resolve_scroll_fading_stops(100.0f, 0.0f, 500.0f, 500.0f, 200.0f, 200.0f, 40.0f, true, true);
  CHECK(both.active() && both.x.has_value() && both.y.has_value());
  CHECK(both.x->alphas[0] == 0.0f && both.x->alphas[3] == 0.0f);
  CHECK(both.y->alphas[0] == 1.0f && both.y->alphas[3] == 0.0f);

  if (g_failures != 0) return 1;
  std::puts("clip_geometry: ok");
  return 0;
}
