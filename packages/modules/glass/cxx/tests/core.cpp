#include <nv/glass/spec.hpp>

#include <cassert>
#include <cmath>
#include <cstdint>
#include <vector>

int main() {
  using namespace nv::glass_cxx;

  assert(decode_variant(NV_GLASS_VARIANT_REGULAR) == GlassVariant::Regular);
  assert(decode_variant(NV_GLASS_VARIANT_CLEAR) == GlassVariant::Clear);
  assert(decode_variant(NV_GLASS_VARIANT_TINTED) == GlassVariant::Tinted);
  assert(decode_variant(NV_GLASS_VARIANT_CONTAINER) == GlassVariant::Container);
  assert(decode_variant(99u) == GlassVariant::Regular);

  const GlassOptics clear_opt = resolve_optics(GlassVariant::Clear, -1.0f, -1.0f, false);
  const GlassOptics reg_opt = resolve_optics(GlassVariant::Regular, -1.0f, -1.0f, true);
  assert(clear_opt.blur_sigma < reg_opt.blur_sigma);
  assert(reg_opt.specular > 0.85f);

  std::vector<uint8_t> map(size_t(NV_GLASS_DISPLACEMENT_MAP_DIM) * size_t(NV_GLASS_DISPLACEMENT_MAP_DIM) * 4u, 0u);
  fill_lens_displacement_bgra(NV_GLASS_DISPLACEMENT_MAP_DIM, NV_GLASS_DISPLACEMENT_MAP_DIM, 200.0f, 100.0f, 24.0f, 0.75f,
                              map);
  // Center pixel is neutral (128, 128).
  const size_t mid = (size_t(NV_GLASS_DISPLACEMENT_MAP_DIM / 2) * NV_GLASS_DISPLACEMENT_MAP_DIM +
                      NV_GLASS_DISPLACEMENT_MAP_DIM / 2) *
                     4u;
  assert(std::abs(int(map[mid + 2]) - 128) <= 2);
  assert(std::abs(int(map[mid + 1]) - 128) <= 2);

  // Near left bevel refracts inward (+X => R > 128).
  const size_t left_edge = (size_t(NV_GLASS_DISPLACEMENT_MAP_DIM / 2) * NV_GLASS_DISPLACEMENT_MAP_DIM + 2u) * 4u;
  assert(map[left_edge + 2] > 140u);

  // Standalone GlassProps converts cleanly into GlassSurfaceState without SceneReader.
  GlassProps standalone{};
  standalone.variant = GlassVariant::Tinted;
  standalone.tint = nv::host::Rgba{0x54F8BD38u};
  standalone.corner_radius = 20.0f;
  standalone.interactive = true;
  standalone.merge_spacing = 999.0f;
  const GlassSurfaceState state = standalone.to_surface_state();
  assert(state.has_effect());
  assert(state.row.interactive());
  assert(state.is_continuous_corners());
  assert(state.clamped_radius(100.0f, 30.0f) == 15.0f);
  assert(state.row.merge_spacing == static_cast<float>(NV_GLASS_MAX_MERGE_SPACING_PX));
  return 0;
}
