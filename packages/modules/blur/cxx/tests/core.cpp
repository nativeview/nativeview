// C++20 unit tests for `nv_blur_cxx`: generated `nv.blur_surface` constants, clamping/sanitization
// parity with Rust `nativeview-blur`, Visual corner/opacity decoding, and `BlurPaintState`.
#include <nv/blur/spec.hpp>
#include "scene_helper.hpp"

#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <vector>

namespace {

int g_failures = 0;

void check_impl(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL cxx/tests/core.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check_impl(static_cast<bool>(expr), #expr, __LINE__)

bool approx(float a, float b, float eps = 1e-4f) { return std::fabs(a - b) <= eps; }

void test_material_radius_and_clamping() {
  using namespace nv::blur_cxx;
  CHECK(approx(base_blur_radius_px(BlurMaterial::UltraThin), 6.0f));
  CHECK(approx(base_blur_radius_px(BlurMaterial::Thin), 10.0f));
  CHECK(approx(base_blur_radius_px(BlurMaterial::Regular), 16.0f));
  CHECK(approx(base_blur_radius_px(BlurMaterial::Thick), 24.0f));
  CHECK(approx(base_blur_radius_px(BlurMaterial::Chrome), 20.0f));
  CHECK(approx(base_blur_radius_px(BlurMaterial::SystemMaterial), 18.0f));

  // Out-of-range wire discriminant falls back to Regular (16px).
  CHECK(decode_material(99u) == BlurMaterial::Regular);
  CHECK(approx(resolve_blur_radius_px(decode_material(99u), 1.0f), 16.0f));

  // Intensity sanitization matches Rust `sanitize_blur_intensity`.
  CHECK(approx(sanitize_intensity(0.0f), 0.0f));
  CHECK(approx(sanitize_intensity(0.5f), 0.5f));
  CHECK(approx(sanitize_intensity(1.0f), 1.0f));
  CHECK(approx(sanitize_intensity(-0.25f), 0.0f));
  CHECK(approx(sanitize_intensity(2.5f), 1.0f));
  CHECK(approx(sanitize_intensity(std::numeric_limits<float>::quiet_NaN()), 1.0f));
  CHECK(approx(sanitize_intensity(std::numeric_limits<float>::infinity()), 1.0f));
  CHECK(approx(sanitize_intensity(-std::numeric_limits<float>::infinity()), 1.0f));

  CHECK(approx(resolve_blur_radius_px(BlurMaterial::Thick, 0.5f), 12.0f));
  CHECK(approx(resolve_blur_radius_px(BlurMaterial::Regular, 0.0f), 0.0f));
  CHECK(approx(resolve_blur_radius_px(BlurMaterial::UltraThin, std::numeric_limits<float>::quiet_NaN()), 6.0f));

  // Corner radius clamping.
  CHECK(approx(clamp_corner_radius(12.0f, 100.0f, 40.0f), 12.0f));
  CHECK(approx(clamp_corner_radius(30.0f, 100.0f, 40.0f), 20.0f));
  CHECK(approx(clamp_corner_radius(-4.0f, 100.0f, 40.0f), 0.0f));
  CHECK(approx(clamp_corner_radius(10.0f, 0.0f, 40.0f), 0.0f));
  CHECK(approx(clamp_corner_radius(std::numeric_limits<float>::quiet_NaN(), 100.0f, 40.0f), 0.0f));

  // Material frost fallback scales with material & intensity.
  CHECK(material_frost_tint(BlurMaterial::Regular, 0.0f).a() == 0u);
  CHECK(material_frost_tint(BlurMaterial::Thick, 1.0f).a() > material_frost_tint(BlurMaterial::UltraThin, 1.0f).a());
}

void test_scene_decode_and_paint_state() {
  using namespace nv::blur_cxx;
  nv::blur_test::BlurSceneFixture fx;
  const uint32_t tint_packed = pack_rgba(30u, 60u, 120u, 96u).packed;
  const uint32_t zero_alpha_tint = pack_rgba(255u, 255u, 255u, 0u).packed;

  const uint32_t n1 = fx.add_blur_node({
      .material_raw = NV_BLUR_MATERIAL_THICK,
      .intensity = 0.5f,
      .tint_rgba = tint_packed,
      .border_radius = 16.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
      .opacity = 0.85f,
      .visible = true,
  });
  const uint32_t n2 = fx.add_blur_node({
      .material_raw = NV_BLUR_MATERIAL_REGULAR,
      .intensity = 0.0f,
      .tint_rgba = zero_alpha_tint,
      .border_radius = 8.0f,
      .corner_curve = NV_CORNER_CURVE_CIRCULAR,
      .opacity = 1.0f,
      .visible = true,
  });

  BlurPaintState state;
  std::vector<uint32_t> invalidated;
  const nv::host::PaintInvalidator inv{
      [](void* p, uint32_t nid) noexcept { static_cast<std::vector<uint32_t>*>(p)->push_back(nid); },
      &invalidated,
  };

  auto run_batch = [&](std::span<const uint32_t> dirty, std::span<const uint32_t> detached, bool full) {
    const auto reader = fx.open_scene();
    nv::host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
    CHECK(tbl.has_value());
    if (!tbl) return;
    state.prepare_batch(reader, tables, *tbl, dirty, detached, {}, inv, full);
  };

  const std::array<uint32_t, 2> both = {n1, n2};
  run_batch(both, {}, true);
  CHECK(state.size() == 2u);
  CHECK(invalidated.size() == 2u);

  const BlurSurfaceState* s1 = state.find(n1);
  CHECK(s1 != nullptr);
  if (s1 != nullptr) {
    CHECK(s1->row.material == BlurMaterial::Thick);
    CHECK(approx(s1->row.intensity, 0.5f));
    CHECK(approx(s1->blur_radius_px(), 12.0f));
    CHECK(s1->effective_tint().has_value());
    CHECK(s1->effective_tint()->packed == tint_packed);
    CHECK(approx(s1->border_radius, 16.0f));
    CHECK(s1->is_continuous_corners());
    CHECK(approx(s1->opacity, 0.85f));
    CHECK(s1->has_effect());
  }

  const BlurSurfaceState* s2 = state.find(n2);
  CHECK(s2 != nullptr);
  if (s2 != nullptr) {
    CHECK(approx(s2->blur_radius_px(), 0.0f));
    // Zero-alpha tint does not count as an effective tint.
    CHECK(!s2->effective_tint().has_value());
    CHECK(!s2->has_effect());
  }

  // Unchanged re-sync triggers zero spurious invalidations.
  invalidated.clear();
  run_batch(both, {}, false);
  CHECK(invalidated.empty());

  // Updating corner_curve / border_radius invalidates n1.
  fx.set_blur_node(n1, {
      .material_raw = NV_BLUR_MATERIAL_CHROME,
      .intensity = 1.0f,
      .tint_rgba = tint_packed,
      .border_radius = 20.0f,
      .corner_curve = NV_CORNER_CURVE_CIRCULAR,
      .opacity = 1.0f,
      .visible = true,
  });
  const std::array<uint32_t, 1> dirty1 = {n1};
  run_batch(dirty1, {}, false);
  CHECK(invalidated.size() == 1u && invalidated[0] == n1);
  CHECK(approx(state.find(n1)->blur_radius_px(), 20.0f));
  CHECK(!state.find(n1)->is_continuous_corners());

  // Detaching n2 removes it and invalidates it once.
  invalidated.clear();
  fx.detach_blur_node(n2);
  const std::array<uint32_t, 1> det2 = {n2};
  run_batch({}, det2, false);
  CHECK(state.size() == 1u);
  CHECK(state.find(n2) == nullptr);
  CHECK(invalidated.size() == 1u && invalidated[0] == n2);

  state.clear();
  CHECK(state.size() == 0u);
}

}  // namespace

int main() {
  test_material_radius_and_clamping();
  test_scene_decode_and_paint_state();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_blur_core_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_blur_core_test PASSED\n");
  return EXIT_SUCCESS;
}
