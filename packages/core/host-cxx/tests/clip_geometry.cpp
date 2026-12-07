#include <nv/host/core_resources.hpp>
#include <nv/host/scene_nodes.hpp>

#include <cmath>
#include <cstdio>

#include "check.h"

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

  // Continuous corner curve emission.
  int moves = 0, lines = 0, cubics = 0, closes = 0;
  emit_continuous_rrect(
      0.0f, 0.0f, 200.0f, 120.0f, 20.0f,
      [&](float, float) { ++moves; },
      [&](float, float) { ++lines; },
      [&](float, float, float, float, float, float) { ++cubics; },
      [&]() { ++closes; });
  CHECK(moves == 1 && lines == 4 && cubics == 12 && closes == 1);

  if (g_failures != 0) return 1;
  std::puts("clip_geometry: ok");
  return 0;
}
