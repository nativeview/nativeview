#include <cassert>
#include <cmath>
#include <cstdio>
#include <fstream>
#include <limits>
#include <sstream>
#include <string>

#include <nv/media_fit/placement.hpp>

namespace {

void test_generated_value_sets() {
  static_assert(NV_IMAGE_FIT_COVER == 0u);
  static_assert(NV_IMAGE_FIT_CONTAIN == 1u);
  static_assert(NV_IMAGE_FIT_FILL == 2u);
  static_assert(NV_IMAGE_FIT_NONE == 3u);
  static_assert(NV_IMAGE_FIT_SCALE_DOWN == 4u);

  static_assert(NV_IMAGE_SAMPLING_AUTO == 0u);
  static_assert(NV_IMAGE_SAMPLING_NEAREST == 1u);
  static_assert(NV_IMAGE_SAMPLING_LINEAR == 2u);
  static_assert(NV_IMAGE_SAMPLING_HIGH == 3u);
}

bool near(float a, float b) { return std::fabs(a - b) <= 2e-3f * std::fmax(1.0f, std::fabs(b)); }

/// Replays the Rust-blessed `tests/golden/framing.txt` cases (cross-language parity).
void test_framing_fixture() {
  using namespace nv::media_fit;
  std::ifstream in(NV_MEDIA_FIT_FRAMING_FIXTURE);
  assert(in.good());
  std::string line;
  int cases = 0;
  while (std::getline(in, line)) {
    if (line.empty() || line[0] == '#') continue;
    std::istringstream row(line);
    float box[4], img[2], pos[2], vb[4];
    uint32_t fit = 0;
    for (float& v : box) row >> v;
    for (float& v : img) row >> v;
    row >> fit;
    for (float& v : pos) row >> v;
    for (float& v : vb) row >> v;
    std::string bar, first;
    row >> bar >> first;
    const Framing framing{fit, ObjectPosition{pos[0], pos[1]}, ViewBox{vb[0], vb[1], vb[2], vb[3]}};
    const auto p = compute_placement(box[0], box[1], box[2], box[3], img[0], img[1], framing);
    if (first == "none") {
      assert(!p.has_value());
    } else {
      assert(p.has_value());
      float want[12];
      want[0] = std::stof(first);
      for (int i = 1; i < 12; ++i) row >> want[i];
      const float got[12] = {p->src_x, p->src_y, p->src_w, p->src_h, p->dst_x, p->dst_y,
                             p->dst_w, p->dst_h, p->image_x, p->image_y, p->image_w, p->image_h};
      for (int i = 0; i < 12; ++i) {
        if (!near(got[i], want[i])) {
          std::fprintf(stderr, "framing mismatch [%d] %f != %f: %s\n", i, got[i], want[i], line.c_str());
          assert(false);
        }
      }
    }
    ++cases;
  }
  assert(cases >= 90);
}

void test_placement_and_overflow_guards() {
  using namespace nv::media_fit;

  const auto cover = compute_placement(10.0f, 20.0f, 100.0f, 100.0f, 200.0f, 100.0f, NV_IMAGE_FIT_COVER);
  assert(cover.has_value());
  assert(cover->src_x == 50.0f && cover->src_y == 0.0f && cover->src_w == 100.0f && cover->src_h == 100.0f);
  assert(cover->dst_x == 10.0f && cover->dst_y == 20.0f && cover->dst_w == 100.0f && cover->dst_h == 100.0f);
  assert(cover->image_x == -40.0f && cover->image_w == 200.0f);

  // A crop of the right half, aligned left: the whole image starts one crop-width left of the box.
  const Framing half{NV_IMAGE_FIT_COVER, ObjectPosition{0.0f, 0.5f}, ViewBox{0.5f, 0.0f, 0.5f, 1.0f}};
  const auto right = compute_placement(0.0f, 0.0f, 100.0f, 50.0f, 200.0f, 100.0f, half);
  assert(right.has_value() && right->src_x == 100.0f && right->src_w == 100.0f && right->image_x == -100.0f);
  assert(!half.is_plain() && Framing{NV_IMAGE_FIT_FILL}.is_plain());
  assert((ViewBox{0.0f, 0.0f, 0.25f, 0.5f}.decode_target(100.0f, 100.0f) == std::pair<float, float>{400.0f, 200.0f}));

  const auto scaled = compute_placement_scaled(0.0f, 0.0f, 100.0f, 100.0f, 400u, 200u, 200u, 100u, NV_IMAGE_FIT_COVER);
  assert(scaled.has_value());
  assert(scaled->src_x == 50.0f && scaled->src_w == 100.0f && scaled->src_h == 100.0f);
  assert(!compute_placement_scaled(0.0f, 0.0f, 100.0f, 100.0f, 400u, 200u, 0u, 100u, NV_IMAGE_FIT_COVER).has_value());

  // Overflow / NaN / Infinity guards.
  constexpr float kMax = std::numeric_limits<float>::max();
  constexpr float kNan = std::numeric_limits<float>::quiet_NaN();
  constexpr float kInf = std::numeric_limits<float>::infinity();
  assert(!compute_placement(kNan, 0.0f, 100.0f, 100.0f, 10.0f, 10.0f, NV_IMAGE_FIT_FILL).has_value());
  assert(!compute_placement(0.0f, kInf, 100.0f, 100.0f, 10.0f, 10.0f, NV_IMAGE_FIT_COVER).has_value());
  assert(!compute_placement(kMax, 0.0f, kMax, 100.0f, 100.0f, 100.0f, NV_IMAGE_FIT_NONE).has_value());
  assert(!compute_placement(kMax, 0.0f, kMax, 100.0f, 100.0f, 100.0f, NV_IMAGE_FIT_CONTAIN).has_value());
  assert(!compute_placement(0.0f, 0.0f, 10.0f, 10.0f, 0.0f, 1.5f, NV_IMAGE_FIT_FILL).has_value());
  assert(!compute_placement(0.0f, 0.0f, 10.0f, 10.0f, kInf, 1.5f, NV_IMAGE_FIT_FILL).has_value());
  const Framing nan_vb{NV_IMAGE_FIT_CONTAIN, ObjectPosition{kNan, 0.5f}, ViewBox{kNan, 0.0f, 0.5f, 0.5f}};
  const auto nan_p = compute_placement(0.0f, 0.0f, 100.0f, 100.0f, 200.0f, 100.0f, nan_vb);
  assert(nan_p.has_value() && nan_p->dst_y == 25.0f && nan_p->src_w == 200.0f);
  const Framing empty{NV_IMAGE_FIT_COVER, ObjectPosition{}, ViewBox{0.0f, 0.0f, 0.0f, 1.0f}};
  assert(!compute_placement(0.0f, 0.0f, 100.0f, 100.0f, 200.0f, 100.0f, empty).has_value());

  // Float natural dimensions (e.g. odd pixel sizes at dpr > 1: 3x3 @ 2x -> 1.5x1.5).
  const auto f_none = compute_placement(0.0f, 0.0f, 10.0f, 10.0f, 1.5f, 1.5f, NV_IMAGE_FIT_NONE);
  assert(f_none.has_value());
  assert(std::fabs(f_none->src_w - 1.5f) < 1e-5f && std::fabs(f_none->dst_x - 4.25f) < 1e-5f);
  const auto f_clip = compute_placement(0.0f, 0.0f, 1.0f, 1.0f, 1.5f, 1.5f, NV_IMAGE_FIT_NONE);
  assert(f_clip.has_value());
  assert(std::fabs(f_clip->src_x - 0.25f) < 1e-5f && std::fabs(f_clip->src_w - 1.0f) < 1e-5f);
}

void test_scaled_dimensions_and_sampling() {
  using namespace nv::media_fit;

  static_assert(compute_scaled_dimensions(4000u, 2000u, 512u) == std::pair<uint32_t, uint32_t>{512u, 256u});
  static_assert(compute_scaled_dimensions(2000u, 4000u, 512u) == std::pair<uint32_t, uint32_t>{256u, 512u});
  static_assert(compute_scaled_dimensions(100u, 50u, 512u) == std::pair<uint32_t, uint32_t>{100u, 50u});
  static_assert(compute_scaled_dimensions(10000u, 1u, 64u) == std::pair<uint32_t, uint32_t>{64u, 1u});

  static_assert(resolve_sampling_mode(NV_IMAGE_SAMPLING_NEAREST, false, true) == ResolvedSampling::Nearest);
  static_assert(resolve_sampling_mode(NV_IMAGE_SAMPLING_AUTO, true, false) == ResolvedSampling::Nearest);
  static_assert(resolve_sampling_mode(NV_IMAGE_SAMPLING_AUTO, false, true) == ResolvedSampling::Trilinear);
  static_assert(resolve_sampling_mode(NV_IMAGE_SAMPLING_AUTO, false, false) == ResolvedSampling::Linear);
  static_assert(resolve_sampling_mode(NV_IMAGE_SAMPLING_LINEAR, true, true) == ResolvedSampling::Linear);
  static_assert(resolve_sampling_mode(NV_IMAGE_SAMPLING_HIGH, false, false) == ResolvedSampling::Cubic);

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
  test_framing_fixture();
  test_placement_and_overflow_guards();
  test_scaled_dimensions_and_sampling();
  std::puts("nv_media_fit_cxx_test: ok");
  return 0;
}
