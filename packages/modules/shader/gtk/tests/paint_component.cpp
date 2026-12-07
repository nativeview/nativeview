// GTK4 `GtkShaderPaintComponent` unit tests:
//   - P0 regression: `clip_to_bounds == false` must NOT smear outside `content_rect` with `CAIRO_EXTEND_PAD`
//   - Rounded & G2 continuous squircle clipping when `clip_to_bounds == true`
//   - Surface cache hit, memory pressure trimming, and clear
#include <nv/shader/gtk/paint_component.hpp>
#include "../../cxx/tests/scene_helper.hpp"

#include <cairo.h>

#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <vector>

namespace {

int g_failures = 0;

void check_impl(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL gtk/paint_component.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check_impl(static_cast<bool>(expr), #expr, __LINE__)

uint32_t pixel_at(cairo_surface_t* surf, int x, int y) {
  cairo_surface_flush(surf);
  const unsigned char* data = cairo_image_surface_get_data(surf);
  const int stride = cairo_image_surface_get_stride(surf);
  const auto* row = reinterpret_cast<const uint32_t*>(data + static_cast<size_t>(y) * static_cast<size_t>(stride));
  return row[x];
}

void sync_component(nv::shader_gtk::GtkShaderPaintComponent& comp, nv::shader_test::ShaderSceneFixture& fx,
                    std::span<const uint32_t> dirty, bool full) {
  const auto reader = fx.open_scene();
  nv::host::SceneTables tables;
  tables.bind(reader);
  const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_SHADER_DESC.key});
  CHECK(tbl.has_value());
  if (!tbl) return;
  nv::host::ResourceUsers res_users;
  nv::host::ResourceBinder binder(res_users, static_cast<uint16_t>(tbl->slot()));
  const nv::host::PaintInvalidator invalidator{nullptr, nullptr};
  comp.prepare_batch(reader, tables, *tbl, dirty, {}, {}, binder, fx.resource_lookup(), invalidator, full);
}

void test_unclipped_does_not_smear_outside_content_rect() {
  nv::shader_test::ShaderSceneFixture fx;
  const uint32_t nid = fx.add_shader_node({
      .preset = nv::shader_cxx::ShaderPreset::MeshGradient,
      .time_s = 0.0f,
      .flags = 0u,  // clip_to_bounds == false
      .border_radius = 0.0f,
  });

  nv::shader_gtk::GtkShaderPaintComponent comp;
  const std::array<uint32_t, 1> dirty = {nid};
  sync_component(comp, fx, dirty, true);

  cairo_surface_t* target = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 64, 64);
  CHECK(target != nullptr && cairo_surface_status(target) == CAIRO_STATUS_SUCCESS);
  cairo_t* cr = cairo_create(target);
  // Clear canvas to transparent black (0x00000000).
  cairo_set_operator(cr, CAIRO_OPERATOR_CLEAR);
  cairo_paint(cr);
  cairo_set_operator(cr, CAIRO_OPERATOR_OVER);

  nv::gtk::GtkPaintContext ctx{cr};
  const NvLayoutRect rect{16.0f, 16.0f, 24.0f, 24.0f};
  CHECK(comp.paint(ctx, nid, rect));

  // Interior pixels must be opaque shader output.
  const uint32_t center_px = pixel_at(target, 28, 28);
  CHECK((center_px >> 24u) == 0xFFu);

  // Every pixel strictly outside [16, 40) x [16, 40) must remain 0x00000000 (zero smear!).
  for (int y = 0; y < 64; ++y) {
    for (int x = 0; x < 64; ++x) {
      const bool inside = (x >= 16 && x < 40 && y >= 16 && y < 40);
      const uint32_t px = pixel_at(target, x, y);
      if (!inside) {
        if (px != 0u) {
          std::fprintf(stderr, "FAIL smear detected outside content_rect at (%d,%d): 0x%08X\n", x, y, px);
          ++g_failures;
          cairo_destroy(cr);
          cairo_surface_destroy(target);
          return;
        }
      }
    }
  }

  // Second paint reuses cached surface.
  CHECK(comp.cached_surface_count() == 1u);
  CHECK(comp.paint(ctx, nid, rect));
  CHECK(comp.cached_surface_count() == 1u);

  // Memory pressure trims cache.
  comp.on_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  CHECK(comp.cached_surface_count() == 0u);

  cairo_destroy(cr);
  cairo_surface_destroy(target);
}

void test_continuous_clip_masks_corners() {
  nv::shader_test::ShaderSceneFixture fx;
  const uint32_t nid = fx.add_shader_node({
      .preset = nv::shader_cxx::ShaderPreset::AuroraGlow,
      .time_s = 0.5f,
      .flags = nv::shader_cxx::kShaderFlagClipToBounds,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });

  nv::shader_gtk::GtkShaderPaintComponent comp;
  const std::array<uint32_t, 1> dirty = {nid};
  sync_component(comp, fx, dirty, true);

  cairo_surface_t* target = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 64, 64);
  cairo_t* cr = cairo_create(target);
  cairo_set_operator(cr, CAIRO_OPERATOR_CLEAR);
  cairo_paint(cr);
  cairo_set_operator(cr, CAIRO_OPERATOR_OVER);

  nv::gtk::GtkPaintContext ctx{cr};
  CHECK(comp.paint(ctx, nid, NvLayoutRect{16.0f, 16.0f, 32.0f, 32.0f}));

  // Corner (16, 16) is outside the rounded squircle clip; center (32, 32) is opaque.
  CHECK(pixel_at(target, 16, 16) == 0u);
  CHECK((pixel_at(target, 32, 32) >> 24u) == 0xFFu);

  comp.clear();
  CHECK(comp.cached_surface_count() == 0u);
  CHECK(!comp.paint(ctx, nid, NvLayoutRect{16.0f, 16.0f, 32.0f, 32.0f}));

  cairo_destroy(cr);
  cairo_surface_destroy(target);
}

}  // namespace

int main() {
  test_unclipped_does_not_smear_outside_content_rect();
  test_continuous_clip_masks_corners();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_shader_gtk_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_shader_gtk_test PASSED\n");
  return EXIT_SUCCESS;
}
