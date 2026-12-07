// Qt 6 `QtShaderPaintComponent` unit tests:
//   - Unclipped bounds containment, rounded & continuous squircle clipping, cache hit, trim_memory
#include <nv/shader/qt/paint_component.hpp>
#include "../../cxx/tests/scene_helper.hpp"

#include <QImage>
#include <QPainter>

#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>

namespace {

int g_failures = 0;

void check_impl(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL qt/paint_component.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check_impl(static_cast<bool>(expr), #expr, __LINE__)

void sync_component(nv::shader_qt::QtShaderPaintComponent& comp, nv::shader_test::ShaderSceneFixture& fx,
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

void test_qt_paint_unclipped_and_continuous_clip() {
  nv::shader_test::ShaderSceneFixture fx;
  const uint32_t unclipped_id = fx.add_shader_node({
      .preset = nv::shader_cxx::ShaderPreset::MeshGradient,
      .time_s = 0.0f,
      .flags = 0u,
      .border_radius = 0.0f,
  });
  const uint32_t clipped_id = fx.add_shader_node({
      .preset = nv::shader_cxx::ShaderPreset::AuroraGlow,
      .time_s = 0.5f,
      .flags = nv::shader_cxx::kShaderFlagClipToBounds,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });

  nv::shader_qt::QtShaderPaintComponent comp;
  const std::array<uint32_t, 2> dirty = {unclipped_id, clipped_id};
  sync_component(comp, fx, dirty, true);

  QImage img(64, 64, QImage::Format_RGBA8888_Premultiplied);
  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    CHECK(comp.paint(ctx, unclipped_id, NvLayoutRect{16.0f, 16.0f, 24.0f, 24.0f}));
  }
  CHECK(img.pixelColor(28, 28).alpha() == 255);
  CHECK(img.pixelColor(0, 0).alpha() == 0);
  CHECK(img.pixelColor(15, 20).alpha() == 0);
  CHECK(img.pixelColor(40, 20).alpha() == 0);
  CHECK(comp.cached_surface_count() == 1u);

  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    CHECK(comp.paint(ctx, clipped_id, NvLayoutRect{16.0f, 16.0f, 32.0f, 32.0f}));
  }
  CHECK(img.pixelColor(16, 16).alpha() == 0);
  CHECK(img.pixelColor(32, 32).alpha() == 255);
  CHECK(comp.cached_surface_count() == 2u);

  comp.on_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  CHECK(comp.cached_surface_count() == 0u);
  comp.clear();
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    CHECK(!comp.paint(ctx, unclipped_id, NvLayoutRect{16.0f, 16.0f, 24.0f, 24.0f}));
  }
}

}  // namespace

int main() {
  test_qt_paint_unclipped_and_continuous_clip();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_shader_qt_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_shader_qt_test PASSED\n");
  return EXIT_SUCCESS;
}
