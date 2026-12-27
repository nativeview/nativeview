// GTK4 `GtkShaderPaintComponent` unit tests:
//   - P0 regression: `clip_to_bounds == false` must NOT smear outside `content_rect` with `CAIRO_EXTEND_PAD`
//   - Rounded & G2 continuous squircle clipping when `clip_to_bounds == true`
//   - Surface cache hit, memory pressure trimming, and clear
#include <nv/shader/gtk/paint_component.hpp>
#include <nv/shader/gtk/shader_widget.hpp>
#include "../../cxx/tests/scene_helper.hpp"

#include <cairo.h>
#include <gtk/gtk.h>

#include <array>
#include <bit>
#include <cmath>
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
                    std::span<const uint32_t> dirty, bool full, std::span<const uint32_t> res_dirty = {}) {
  const auto reader = fx.open_scene();
  nv::host::SceneTables tables;
  tables.bind(reader);
  const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_SHADER_DESC.key});
  CHECK(tbl.has_value());
  if (!tbl) return;
  nv::host::ResourceUsers res_users;
  nv::host::ResourceBinder binder(res_users, static_cast<uint16_t>(tbl->slot()));
  const nv::host::PaintInvalidator invalidator{nullptr, nullptr};
  comp.prepare_batch(reader, tables, *tbl, dirty, {}, res_dirty, binder, fx.resource_lookup(), invalidator, full);
}

std::vector<uint8_t> make_glsl_spirv_source(std::string_view glsl, std::span<const uint32_t> spirv = {}) {
  auto push_u32 = [](std::vector<uint8_t>& out, uint32_t v) {
    const size_t off = out.size();
    out.resize(off + 4u);
    nv_store_u32_le(out.data() + off, v);
  };
  uint32_t mask = nv::shader_cxx::kLangBitGlslEs300;
  if (!spirv.empty()) mask |= nv::shader_cxx::kLangBitSpirv;
  std::vector<uint8_t> out;
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, mask);
  push_u32(out, static_cast<uint32_t>(spirv.size()));
  for (const uint32_t w : spirv) push_u32(out, w);
  push_u32(out, 0u);
  push_u32(out, static_cast<uint32_t>(glsl.size()));
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, 0u);
  out.insert(out.end(), glsl.begin(), glsl.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
  const uint64_t h = nv::host::xxh64(std::span<const uint8_t>(out).subspan(8u), nv::shader_cxx::kSourceKind.value);
  nv_store_u32_le(out.data() + 0u, static_cast<uint32_t>(h & 0xFFFFFFFFu));
  nv_store_u32_le(out.data() + 4u, static_cast<uint32_t>(h >> 32u));
  return out;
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

void test_custom_glsl_source_hash_invalidation_and_headless_fallback() {
  using namespace nv::shader_cxx;
  constexpr std::array<uint32_t, 7> kSpv = {kShaderSpirvMagic, 0x00010300u, 0x00080001u, 11u, 0u, 0x00020011u, 1u};
  const auto src_a = make_glsl_spirv_source(
      "#version 300 es\nprecision highp float;\nout vec4 fragColor;\nvoid main(){ fragColor = vec4(1,0,0,1); }", kSpv);
  const auto src_b = make_glsl_spirv_source(
      "#version 300 es\nprecision highp float;\nout vec4 fragColor;\nvoid main(){ fragColor = vec4(0,0,1,1); }");

  nv::shader_test::ShaderSceneFixture fx;
  fx.set_resource(7u, kSourceKind, src_a);
  const uint32_t nid = fx.add_shader_node({
      .preset = ShaderPreset::Custom,
      .source_id = 7u,
      .time_s = 0.0f,
      .flags = kShaderFlagClipToBounds,
      .border_radius = 0.0f,
  });

  nv::shader_gtk::GtkShaderPaintComponent comp;
  const std::array<uint32_t, 1> dirty = {nid};
  sync_component(comp, fx, dirty, true);

  const uint64_t hash_a = comp.tracked_source_hash(nid);
  CHECK(hash_a != 0u);
  const auto spv = comp.inspect_node_spirv(nid);
  CHECK(spv.has_value() && spv->version_major == 1u && spv->version_minor == 3u && spv->bound == 11u);

  cairo_surface_t* target = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32);
  cairo_t* cr = cairo_create(target);
  nv::gtk::GtkPaintContext ctx{cr};
  CHECK(comp.paint(ctx, nid, NvLayoutRect{0.0f, 0.0f, 16.0f, 16.0f}));
  CHECK(comp.cached_surface_count() == 1u);
  // Headless (no GdkDisplay) cleanly falls back to CUSTOM_FALLBACK RGB(15, 23, 42) -> ARGB32 0xFF0F172A.
  CHECK(pixel_at(target, 8, 8) == 0xFF0F172Au);

  // Switching custom source updates source_hash and creates a distinct cached surface entry.
  fx.set_resource(7u, kSourceKind, src_b);
  sync_component(comp, fx, {}, false, dirty);
  const uint64_t hash_b = comp.tracked_source_hash(nid);
  CHECK(hash_b != 0u && hash_b != hash_a);
  CHECK(!comp.inspect_node_spirv(nid).has_value());
  CHECK(comp.paint(ctx, nid, NvLayoutRect{0.0f, 0.0f, 16.0f, 16.0f}));
  CHECK(comp.cached_surface_count() == 2u);

  cairo_destroy(cr);
  cairo_surface_destroy(target);
}

std::vector<uint8_t> make_single_color_uniform(std::string_view name, nv::shader_cxx::ColorRgba c) {
  auto push_u32 = [](std::vector<uint8_t>& out, uint32_t v) {
    const size_t off = out.size();
    out.resize(off + 4u);
    nv_store_u32_le(out.data() + off, v);
  };
  std::vector<uint8_t> out;
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, 1u);
  const auto h = nv::shader_cxx::uniform_name_hash(name);
  push_u32(out, h.lo());
  push_u32(out, h.hi());
  push_u32(out, static_cast<uint32_t>(nv::shader_cxx::UniformType::Color));
  push_u32(out, c.pack_le());
  push_u32(out, static_cast<uint32_t>(name.size()));
  out.insert(out.end(), name.begin(), name.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
  const uint64_t digest =
      nv::host::xxh64(std::span<const uint8_t>(out).subspan(8u), nv::shader_cxx::kUniformsKind.value);
  nv_store_u32_le(out.data() + 0u, static_cast<uint32_t>(digest & 0xFFFFFFFFu));
  nv_store_u32_le(out.data() + 4u, static_cast<uint32_t>(digest >> 32u));
  return out;
}

std::vector<uint8_t> make_single_float_uniform(std::string_view name, float value) {
  auto push_u32 = [](std::vector<uint8_t>& out, uint32_t v) {
    const size_t off = out.size();
    out.resize(off + 4u);
    nv_store_u32_le(out.data() + off, v);
  };
  std::vector<uint8_t> out;
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, 1u);
  const auto h = nv::shader_cxx::uniform_name_hash(name);
  push_u32(out, h.lo());
  push_u32(out, h.hi());
  push_u32(out, static_cast<uint32_t>(nv::shader_cxx::UniformType::Float));
  push_u32(out, std::bit_cast<uint32_t>(value));
  push_u32(out, static_cast<uint32_t>(name.size()));
  out.insert(out.end(), name.begin(), name.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
  const uint64_t digest =
      nv::host::xxh64(std::span<const uint8_t>(out).subspan(8u), nv::shader_cxx::kUniformsKind.value);
  nv_store_u32_le(out.data() + 0u, static_cast<uint32_t>(digest & 0xFFFFFFFFu));
  nv_store_u32_le(out.data() + 4u, static_cast<uint32_t>(digest >> 32u));
  return out;
}

void test_live_gtk_opengl_custom_glsl_if_available() {
  using namespace nv::shader_cxx;
#if defined(__unix__)  // X11/Wayland desktops (macOS and Windows do not define `__unix__`)
  if (std::getenv("DISPLAY") == nullptr && std::getenv("WAYLAND_DISPLAY") == nullptr) return;
#endif
  if (!gtk_init_check()) return;
  GdkDisplay* display = gdk_display_get_default();
  if (display == nullptr) return;
#if GTK_CHECK_VERSION(4, 6, 0)
  GError* err = nullptr;
  GdkGLContext* probe = gdk_display_create_gl_context(display, &err);
  if (err != nullptr) g_error_free(err);
  if (probe == nullptr) return;
  const gboolean realized = gdk_gl_context_realize(probe, &err);
  if (err != nullptr) g_error_free(err);
  g_object_unref(probe);
  if (!realized) return;

  const auto glsl_src = make_glsl_spirv_source(
      "#version 300 es\n"
      "precision highp float;\n"
      "out vec4 fragColor;\n"
      "uniform vec2 iResolution;\n"
      "uniform float iTime;\n"
      "uniform vec4 uTint;\n"
      "void main() {\n"
      "  vec2 _nv_fragCoord = vec2(gl_FragCoord.x, iResolution.y - gl_FragCoord.y);\n"
      "  if (_nv_fragCoord.y < iResolution.y * 0.5) {\n"
      "    fragColor = vec4(uTint.rgb, 1.0);\n"
      "  } else {\n"
      "    fragColor = vec4(0.0, clamp(iTime, 0.0, 1.0), 1.0, 1.0);\n"
      "  }\n"
      "}\n");
  const auto ubytes = make_single_color_uniform("uTint", ColorRgba::rgb(240u, 80u, 20u));
  const auto clobber_time_ubytes = make_single_float_uniform("iTime", 1.0f);

  nv::shader_test::ShaderSceneFixture fx;
  fx.set_resource(1u, kSourceKind, glsl_src);
  fx.set_resource(2u, kUniformsKind, ubytes);
  fx.set_resource(3u, kUniformsKind, clobber_time_ubytes);
  const uint32_t nid = fx.add_shader_node({
      .preset = ShaderPreset::Custom,
      .source_id = 1u,
      .uniforms_id = 2u,
      .time_s = 0.5f,
      .flags = kShaderFlagClipToBounds,
  });
  // Shares `source_id = 1u`, omits `uTint`, and passes user `iTime = 1.0` to verify
  // stale uniforms are zeroed AND built-in `iTime` (0.25f) cannot be clobbered!
  const uint32_t zeroed_id = fx.add_shader_node({
      .preset = ShaderPreset::Custom,
      .source_id = 1u,
      .uniforms_id = 3u,
      .time_s = 0.25f,
      .flags = kShaderFlagClipToBounds,
  });

  nv::shader_gtk::GtkShaderPaintComponent comp;
  const std::array<uint32_t, 2> dirty = {nid, zeroed_id};
  sync_component(comp, fx, dirty, true);

  cairo_surface_t* target = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32);
  cairo_t* cr = cairo_create(target);
  nv::gtk::GtkPaintContext ctx{cr};
  CHECK(comp.paint(ctx, nid, NvLayoutRect{0.0f, 0.0f, 32.0f, 32.0f}));

  // ARGB32 word: (a<<24) | (r<<16) | (g<<8) | b.
  const uint32_t top = pixel_at(target, 16, 4);
  const uint32_t bot = pixel_at(target, 16, 28);
  const int tr = static_cast<int>((top >> 16u) & 0xFFu);
  const int tg = static_cast<int>((top >> 8u) & 0xFFu);
  const int tb = static_cast<int>(top & 0xFFu);
  const int ta = static_cast<int>((top >> 24u) & 0xFFu);
  const int br = static_cast<int>((bot >> 16u) & 0xFFu);
  const int bg = static_cast<int>((bot >> 8u) & 0xFFu);
  const int bb = static_cast<int>(bot & 0xFFu);
  const int ba = static_cast<int>((bot >> 24u) & 0xFFu);
  CHECK(std::abs(tr - 240) <= 2 && std::abs(tg - 80) <= 2 && std::abs(tb - 20) <= 2 && ta == 255);
  CHECK(br <= 2 && std::abs(bg - 128) <= 3 && bb >= 253 && ba == 255);

  // P1 #3 regression: second node sharing `source_hash` with omitted `uTint` must render (0,0,0) on top
  // (zeroed, NOT stale 240,80,20) and `iTime = 0.25` (~64 green) on bottom (user `iTime=1.0` ignored).
  CHECK(comp.paint(ctx, zeroed_id, NvLayoutRect{0.0f, 0.0f, 32.0f, 32.0f}));
  const uint32_t ztop = pixel_at(target, 16, 4);
  const uint32_t zbot = pixel_at(target, 16, 28);
  CHECK(static_cast<int>((ztop >> 16u) & 0xFFu) <= 1 && static_cast<int>((ztop >> 8u) & 0xFFu) <= 1 &&
        static_cast<int>(ztop & 0xFFu) <= 1 && static_cast<int>((ztop >> 24u) & 0xFFu) == 255);
  CHECK(static_cast<int>((zbot >> 16u) & 0xFFu) <= 2 &&
        std::abs(static_cast<int>((zbot >> 8u) & 0xFFu) - 64) <= 3 &&
        static_cast<int>(zbot & 0xFFu) >= 253 && static_cast<int>((zbot >> 24u) & 0xFFu) == 255);

  // Critical pressure & prune release offscreen targets cleanly.
  comp.on_memory_pressure(NV_MEMORY_PRESSURE_CRITICAL);
  comp.prune_resources();
  CHECK(comp.cached_surface_count() == 0u);

  cairo_destroy(cr);
  cairo_surface_destroy(target);
  std::printf("nv_shader_gtk_test: verified LIVE GTK4 OpenGL GPU custom GLSL ES 3.00 execution!\n");
#endif
}

}  // namespace

int main() {
  // Exercise the no-display fallback before initializing the toolkit.
  test_unclipped_does_not_smear_outside_content_rect();
  test_continuous_clip_masks_corners();
  test_custom_glsl_source_hash_invalidation_and_headless_fallback();
  if (gtk_init_check()) {
    nv::shader_gtk::ShaderWidget widget;
    auto* settings = gtk_widget_get_settings(widget.widget());
    gboolean initial = TRUE;
    g_object_get(settings, "gtk-enable-animations", &initial, nullptr);
    g_object_set(settings, "gtk-enable-animations", FALSE, nullptr);
    nv::shader_cxx::ShaderProps props;
    props.animate = true;
    widget.set_props(props);
    CHECK(!widget.is_running());
    g_object_set(settings, "gtk-enable-animations", TRUE, nullptr);
    CHECK(widget.is_running());
    g_object_set(settings, "gtk-enable-animations", FALSE, nullptr);
    CHECK(!widget.is_running());
    props.paused = true;
    widget.set_props(props);
    g_object_set(settings, "gtk-enable-animations", TRUE, nullptr);
    CHECK(!widget.is_running());
    g_object_set(settings, "gtk-enable-animations", initial, nullptr);
  }
  test_live_gtk_opengl_custom_glsl_if_available();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_shader_gtk_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_shader_gtk_test PASSED\n");
  return EXIT_SUCCESS;
}
