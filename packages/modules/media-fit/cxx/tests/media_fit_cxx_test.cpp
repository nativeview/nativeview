#include <cassert>
#include <cmath>
#include <cstdio>
#include <limits>

#include <nve/media_fit/placement.hpp>

namespace {

void test_generated_value_sets() {
  static_assert(NVE_IMAGE_FIT_COVER == 0u);
  static_assert(NVE_IMAGE_FIT_CONTAIN == 1u);
  static_assert(NVE_IMAGE_FIT_FILL == 2u);
  static_assert(NVE_IMAGE_FIT_NONE == 3u);
  static_assert(NVE_IMAGE_FIT_SCALE_DOWN == 4u);

  static_assert(NVE_IMAGE_SAMPLING_AUTO == 0u);
  static_assert(NVE_IMAGE_SAMPLING_NEAREST == 1u);
  static_assert(NVE_IMAGE_SAMPLING_LINEAR == 2u);
  static_assert(NVE_IMAGE_SAMPLING_HIGH == 3u);
}

void test_placement_and_overflow_guards() {
  using namespace nve::media_fit;

  const auto cover = compute_placement(10.0f, 20.0f, 100.0f, 100.0f, 200u, 100u, NVE_IMAGE_FIT_COVER);
  assert(cover.has_value());
  assert(cover->src_x == 50.0f && cover->src_y == 0.0f && cover->src_w == 100.0f && cover->src_h == 100.0f);
  assert(cover->dst_x == 10.0f && cover->dst_y == 20.0f && cover->dst_w == 100.0f && cover->dst_h == 100.0f);

  const auto contain = compute_placement(10.0f, 20.0f, 100.0f, 100.0f, 200u, 100u, NVE_IMAGE_FIT_CONTAIN);
  assert(contain.has_value());
  assert(contain->dst_x == 10.0f && contain->dst_y == 45.0f && contain->dst_w == 100.0f && contain->dst_h == 50.0f);

  const auto fill = compute_placement(10.0f, 20.0f, 100.0f, 60.0f, 200u, 100u, NVE_IMAGE_FIT_FILL);
  assert(fill.has_value() && fill->src_w == 200.0f && fill->dst_h == 60.0f);

  const auto none_clip = compute_placement(0.0f, 0.0f, 100.0f, 100.0f, 300u, 200u, NVE_IMAGE_FIT_NONE);
  assert(none_clip.has_value());
  assert(none_clip->src_x == 100.0f && none_clip->src_y == 50.0f && none_clip->src_w == 100.0f && none_clip->src_h == 100.0f);

  const auto scale_down_small = compute_placement(0.0f, 0.0f, 100.0f, 100.0f, 40u, 20u, NVE_IMAGE_FIT_SCALE_DOWN);
  assert(scale_down_small.has_value());
  assert(scale_down_small->dst_x == 30.0f && scale_down_small->dst_y == 40.0f && scale_down_small->dst_w == 40.0f && scale_down_small->dst_h == 20.0f);

  const auto scaled = compute_placement_scaled(0.0f, 0.0f, 100.0f, 100.0f, 400u, 200u, 200u, 100u, NVE_IMAGE_FIT_COVER);
  assert(scaled.has_value());
  assert(scaled->src_x == 50.0f && scaled->src_w == 100.0f && scaled->src_h == 100.0f);
  assert(!compute_placement_scaled(0.0f, 0.0f, 100.0f, 100.0f, 400u, 200u, 0u, 100u, NVE_IMAGE_FIT_COVER).has_value());

  // Overflow / NaN / Infinity guards.
  constexpr float kMax = std::numeric_limits<float>::max();
  constexpr float kNan = std::numeric_limits<float>::quiet_NaN();
  constexpr float kInf = std::numeric_limits<float>::infinity();
  assert(!compute_placement(kNan, 0.0f, 100.0f, 100.0f, 10u, 10u, NVE_IMAGE_FIT_FILL).has_value());
  assert(!compute_placement(0.0f, kInf, 100.0f, 100.0f, 10u, 10u, NVE_IMAGE_FIT_COVER).has_value());
  assert(!compute_placement(kMax, 0.0f, kMax, 100.0f, 100u, 100u, NVE_IMAGE_FIT_NONE).has_value());
  assert(!compute_placement(kMax, 0.0f, kMax, 100.0f, 100u, 100u, NVE_IMAGE_FIT_CONTAIN).has_value());
  assert(!unclipped_image_dest_rect(kMax, 100.0f, 1e-30f, 50.0f, NVE_IMAGE_FIT_COVER).has_value());

  // Float natural dimensions (e.g. odd pixel sizes at dpr > 1: 3x3 @ 2x -> 1.5x1.5, 1x1 @ 2x -> 0.5x0.5).
  const auto f_none = compute_placement_f(0.0f, 0.0f, 10.0f, 10.0f, 1.5f, 1.5f, NVE_IMAGE_FIT_NONE);
  assert(f_none.has_value());
  assert(std::fabs(f_none->src_w - 1.5f) < 1e-5f && std::fabs(f_none->src_h - 1.5f) < 1e-5f);
  assert(std::fabs(f_none->dst_x - 4.25f) < 1e-5f && std::fabs(f_none->dst_w - 1.5f) < 1e-5f);

  const auto f_clip = compute_placement_f(0.0f, 0.0f, 1.0f, 1.0f, 1.5f, 1.5f, NVE_IMAGE_FIT_NONE);
  assert(f_clip.has_value());
  assert(std::fabs(f_clip->src_x - 0.25f) < 1e-5f && std::fabs(f_clip->src_w - 1.0f) < 1e-5f);
  assert(f_clip->src_x + f_clip->src_w <= 1.5f + 1e-5f);

  const auto f_cover = compute_placement_f(0.0f, 0.0f, 10.0f, 10.0f, 1.5f, 1.0f, NVE_IMAGE_FIT_COVER);
  assert(f_cover.has_value());
  assert(std::fabs(f_cover->src_x - 0.25f) < 1e-5f && std::fabs(f_cover->src_w - 1.0f) < 1e-5f);
  assert(std::fabs(f_cover->src_h - 1.0f) < 1e-5f);

  assert(!compute_placement_f(0.0f, 0.0f, 10.0f, 10.0f, 0.0f, 1.5f, NVE_IMAGE_FIT_FILL).has_value());
  assert(!compute_placement_f(0.0f, 0.0f, 10.0f, 10.0f, -1.0f, 1.5f, NVE_IMAGE_FIT_FILL).has_value());
  assert(!compute_placement_f(0.0f, 0.0f, 10.0f, 10.0f, kNan, 1.5f, NVE_IMAGE_FIT_FILL).has_value());
  assert(!compute_placement_f(0.0f, 0.0f, 10.0f, 10.0f, kInf, 1.5f, NVE_IMAGE_FIT_FILL).has_value());
}

void test_scaled_dimensions_and_sampling() {
  using namespace nve::media_fit;

  static_assert(compute_scaled_dimensions(4000u, 2000u, 512u) == std::pair<uint32_t, uint32_t>{512u, 256u});
  static_assert(compute_scaled_dimensions(2000u, 4000u, 512u) == std::pair<uint32_t, uint32_t>{256u, 512u});
  static_assert(compute_scaled_dimensions(100u, 50u, 512u) == std::pair<uint32_t, uint32_t>{100u, 50u});
  static_assert(compute_scaled_dimensions(10000u, 1u, 64u) == std::pair<uint32_t, uint32_t>{64u, 1u});

  static_assert(resolve_sampling_mode(NVE_IMAGE_SAMPLING_NEAREST, false, true) == ResolvedSampling::Nearest);
  static_assert(resolve_sampling_mode(NVE_IMAGE_SAMPLING_AUTO, true, false) == ResolvedSampling::Nearest);
  static_assert(resolve_sampling_mode(NVE_IMAGE_SAMPLING_AUTO, false, true) == ResolvedSampling::Trilinear);
  static_assert(resolve_sampling_mode(NVE_IMAGE_SAMPLING_AUTO, false, false) == ResolvedSampling::Linear);
  static_assert(resolve_sampling_mode(NVE_IMAGE_SAMPLING_LINEAR, true, true) == ResolvedSampling::Linear);
  static_assert(resolve_sampling_mode(NVE_IMAGE_SAMPLING_HIGH, false, false) == ResolvedSampling::Cubic);

  assert((compute_matrix_sampling_flags(1.0f, 0.0f, 0.0f, 1.0f, 0.0f, 0.0f, 1.0f, 64.0f, 64.0f, 64.0f, 64.0f, true) ==
          std::pair<bool, bool>{true, false}));
  assert((compute_matrix_sampling_flags(0.5f, 0.0f, 0.0f, 0.5f, 0.0f, 0.0f, 1.0f, 64.0f, 64.0f, 64.0f, 64.0f, true) ==
          std::pair<bool, bool>{false, true}));
  assert((compute_matrix_sampling_flags(2.0f, 0.0f, 0.0f, 2.0f, 0.0f, 0.0f, 1.0f, 64.0f, 64.0f, 64.0f, 64.0f, true) ==
          std::pair<bool, bool>{false, false}));
  assert((compute_matrix_sampling_flags(1.0f, 0.0f, 0.0f, 1.0f, 0.01f, 0.0f, 1.0f, 64.0f, 64.0f, 64.0f, 64.0f, true) ==
          std::pair<bool, bool>{false, false}));
}

}  // namespace

int main() {
  test_generated_value_sets();
  test_placement_and_overflow_guards();
  test_scaled_dimensions_and_sampling();
  std::puts("nve_media_fit_cxx_test: ok");
  return 0;
}
