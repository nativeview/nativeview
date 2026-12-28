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

  // Continuous corner encoder emits canonical 68-byte `BoxShape::Rect` (`TAG_RECT = 1`, 4 `Squircle` corners).
  const auto sq_bytes = encode_continuous_rrect_box_shape(20.0f);
  CHECK(sq_bytes.size() == kContinuousRRectBoxShapeBytes);
  CHECK(box_shape_active(sq_bytes));
  CHECK(nv_load_u32_le(sq_bytes.data()) == 1u);
  for (size_t i = 0u; i < 4u; ++i) {
    const size_t base = (1u + i * 4u) * 4u;
    CHECK(std::bit_cast<float>(nv_load_u32_le(sq_bytes.data() + base + 0u)) == 0.0f);
    CHECK(std::bit_cast<float>(nv_load_u32_le(sq_bytes.data() + base + 4u)) == 20.0f);
    CHECK(nv_load_u32_le(sq_bytes.data() + base + 8u) == 1u);
    CHECK(std::bit_cast<float>(nv_load_u32_le(sq_bytes.data() + base + 12u)) == 0.0f);
  }
  // Live `emit_continuous_rrect` & `continuous_rrect_contains_point` verified in `tests/runtime/box_shape.cpp`.

  // `resolve_scroll_fading_stops` (LTR).
  const auto both = resolve_scroll_fading_stops(100.0f, 0.0f, 500.0f, 500.0f, 200.0f, 200.0f, 40.0f, true, true);
  CHECK(both.active() && both.x.has_value() && both.y.has_value());
  CHECK(both.x->alphas[0] == 0.0f && both.x->alphas[3] == 0.0f);
  CHECK(both.y->alphas[0] == 1.0f && both.y->alphas[3] == 0.0f);

  // Direction-aware RTL fading edges (`scroll_x ∈ [-max_scroll, 0.0]`).
  // At RTL start (`scroll_x = 0`): left fades, right is crisp.
  const auto [rtl_l0, rtl_r0] = compute_fading_edge_extents_rtl(0.0f, 500.0f, 200.0f, 40.0f, true);
  CHECK(std::abs(rtl_l0 - 40.0f) < 1e-4f && rtl_r0 == 0.0f);
  // At RTL mid (`scroll_x = -150`): both left and right fade.
  const auto [rtl_lm, rtl_rm] = compute_fading_edge_extents_rtl(-150.0f, 500.0f, 200.0f, 40.0f, true);
  CHECK(std::abs(rtl_lm - 40.0f) < 1e-4f && std::abs(rtl_rm - 40.0f) < 1e-4f);
  // At RTL end (`scroll_x = -300`): left is crisp, right fades.
  const auto [rtl_le, rtl_re] = compute_fading_edge_extents_rtl(-300.0f, 500.0f, 200.0f, 40.0f, true);
  CHECK(rtl_le == 0.0f && std::abs(rtl_re - 40.0f) < 1e-4f);
  // Overscroll past RTL bounds clamps cleanly.
  const auto [rtl_lo, rtl_ro] = compute_fading_edge_extents_rtl(25.0f, 500.0f, 200.0f, 40.0f, true);
  CHECK(std::abs(rtl_lo - 40.0f) < 1e-4f && rtl_ro == 0.0f);
  const auto rtl_stops =
      resolve_scroll_fading_stops_rtl(0.0f, 0.0f, 500.0f, 500.0f, 200.0f, 200.0f, 40.0f, true, true, true);
  CHECK(rtl_stops.active() && rtl_stops.x.has_value() && rtl_stops.y.has_value());
  CHECK(rtl_stops.x->alphas[0] == 0.0f && rtl_stops.x->alphas[3] == 1.0f);
  CHECK(rtl_stops.y->alphas[0] == 1.0f && rtl_stops.y->alphas[3] == 0.0f);

  if (g_failures != 0) return 1;
  std::puts("clip_geometry: ok");
  return 0;
}
