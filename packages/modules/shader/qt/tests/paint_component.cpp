// Qt 6 `QtShaderPaintComponent` unit tests:
//   - Unclipped bounds containment, rounded & continuous squircle clipping, cache hit, trim_memory
#include <nv/shader/qt/paint_component.hpp>
#include <nv/shader/qt/shader_widget.hpp>
#include "../../cxx/tests/scene_helper.hpp"

#include <QImage>
#include <QPainter>
#if defined(QT_OPENGL_LIB)
#include <nv/qt/motion.hpp>
#include <QApplication>
#include <QOffscreenSurface>
#include <QOpenGLContext>
#endif

#include <array>
#include <bit>
#include <cmath>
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

void test_qt_custom_glsl_spirv_and_source_hash_invalidation() {
  using namespace nv::shader_cxx;
  constexpr std::array<uint32_t, 7> kSpvA = {kShaderSpirvMagic, 0x00010300u, 0x00080001u, 7u, 0u, 0x00020011u, 1u};
  constexpr std::array<uint32_t, 7> kSpvB = {kShaderSpirvMagic, 0x00010500u, 0x00080001u, 9u, 0u, 0x00020011u, 1u};
  const auto src_a = make_glsl_spirv_source(
      "#version 300 es\nprecision highp float;\nout vec4 fragColor;\nvoid main(){ fragColor = vec4(1,0,0,1); }", kSpvA);
  const auto src_b = make_glsl_spirv_source(
      "#version 300 es\nprecision highp float;\nout vec4 fragColor;\nvoid main(){ fragColor = vec4(0,1,0,1); }", kSpvB);

  nv::shader_test::ShaderSceneFixture fx;
  fx.set_resource(5u, kSourceKind, src_a);
  const uint32_t nid = fx.add_shader_node({
      .preset = ShaderPreset::Custom,
      .source_id = 5u,
      .time_s = 0.0f,
      .flags = kShaderFlagClipToBounds,
      .border_radius = 0.0f,
  });

  nv::shader_qt::QtShaderPaintComponent comp;
  const std::array<uint32_t, 1> dirty = {nid};
  sync_component(comp, fx, dirty, true);

  const uint64_t hash_a = comp.tracked_source_hash(nid);
  CHECK(hash_a != 0u);
  const auto spv_hdr_a = comp.inspect_node_spirv(nid);
  CHECK(spv_hdr_a.has_value() && spv_hdr_a->version_major == 1u && spv_hdr_a->version_minor == 3u &&
        spv_hdr_a->bound == 7u);

  // Headless (no QGuiApplication) paints cleanly via CUSTOM_FALLBACK (15, 23, 42, 255).
  QImage img(32, 32, QImage::Format_RGBA8888_Premultiplied);
  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    CHECK(comp.paint(ctx, nid, NvLayoutRect{0.0f, 0.0f, 16.0f, 16.0f}));
  }
  const QColor fallback_px = img.pixelColor(8, 8);
  CHECK(fallback_px.red() == 15 && fallback_px.green() == 23 && fallback_px.blue() == 42 && fallback_px.alpha() == 255);
  CHECK(comp.cached_surface_count() == 1u);

  // Switching custom shader source updates source_hash and misses the surface cache cleanly.
  fx.set_resource(5u, kSourceKind, src_b);
  sync_component(comp, fx, {}, false, dirty);
  const uint64_t hash_b = comp.tracked_source_hash(nid);
  CHECK(hash_b != 0u && hash_b != hash_a);
  const auto spv_hdr_b = comp.inspect_node_spirv(nid);
  CHECK(spv_hdr_b.has_value() && spv_hdr_b->version_minor == 5u && spv_hdr_b->bound == 9u);

  // Verify SPIR-V hook seam clears cached surfaces, receives exact SPIR-V words, and overrides output.
  size_t hook_calls = 0u;
  uint32_t seen_bound = 0u;
  comp.set_spirv_render_hook([&](std::span<const uint32_t> words, const SpirvHeaderInfo& hdr, uint32_t w, uint32_t h,
                                 float, float, const ShaderUniformsView*) -> QImage {
    ++hook_calls;
    seen_bound = (words.size() >= 4u) ? words[3] : 0u;
    CHECK(hdr.bound == 9u);
    QImage custom(static_cast<int>(w), static_cast<int>(h), QImage::Format_RGBA8888_Premultiplied);
    custom.fill(QColor(10, 200, 30, 255));
    return custom;
  });
  CHECK(comp.cached_surface_count() == 0u);
  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    CHECK(comp.paint(ctx, nid, NvLayoutRect{0.0f, 0.0f, 16.0f, 16.0f}));
  }
  CHECK(hook_calls == 1u && seen_bound == 9u);
  CHECK(comp.cached_surface_count() == 1u);
  const QColor hook_px = img.pixelColor(8, 8);
  CHECK(hook_px.red() == 10 && hook_px.green() == 200 && hook_px.blue() == 30 && hook_px.alpha() == 255);
}

#if defined(QT_OPENGL_LIB)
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

void test_qt_live_opengl_custom_glsl_if_available(int& argc, char** argv) {
  using namespace nv::shader_cxx;
  // Skip creating QGuiApplication on headless CI without a display server unless explicitly requested.
  const char* qpa = std::getenv("QT_QPA_PLATFORM");
  if (qpa != nullptr && std::string_view(qpa) == "offscreen") return;
#if defined(__unix__)  // X11/Wayland desktops (macOS and Windows do not define `__unix__`)
  if (std::getenv("DISPLAY") == nullptr && std::getenv("WAYLAND_DISPLAY") == nullptr) return;
#endif
  QApplication app(argc, argv);
  {
    nv::shader_qt::ShaderWidget widget;
    ShaderProps props;
    props.animate = true;
    widget.set_props(props);
    CHECK(widget.is_running() == !nv::qt::query_reduced_motion(QGuiApplication::styleHints()));
    props.paused = true;
    widget.set_props(props);
    CHECK(!widget.is_running());
  }
  QOpenGLContext probe;
  if (!probe.create()) return;

  // Top-left gradient using Naga's GLSL ES 3.00 coordinate convention + custom uniform `uTint`:
  // Top half (`_nv_fragCoord.y < iResolution.y * 0.5`) outputs `uTint`; bottom half outputs solid blue.
  constexpr std::string_view kCustomGlsl =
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
      "}\n";
  const auto glsl_src = make_glsl_spirv_source(kCustomGlsl);
  const auto bad_glsl = make_glsl_spirv_source(
      "#version 300 es\nprecision highp float;\nvoid main(){ syntax_error_here(); }");
  const auto ubytes = make_single_color_uniform("uTint", ColorRgba::rgb(240u, 80u, 20u));
  const auto clobber_time_ubytes = make_single_float_uniform("iTime", 1.0f);

  // P1 #1 regression: active caller QOpenGLContext must remain current after first & subsequent render_image()!
  {
    QOpenGLContext caller_ctx;
    CHECK(caller_ctx.create());
    QOffscreenSurface caller_surf;
    caller_surf.setFormat(caller_ctx.format());
    caller_surf.create();
    if (caller_surf.isValid() && caller_ctx.makeCurrent(&caller_surf)) {
      CHECK(QOpenGLContext::currentContext() == &caller_ctx);
      nv::shader_qt::QtGlShaderRenderer direct_renderer;
      const auto uview = ShaderUniformsView::decode(ubytes);
      CHECK(uview.has_value());
      const QImage first_img =
          direct_renderer.render_image(0x12345678ULL, kCustomGlsl, 16u, 16u, 0.5f, 1.0f, uview ? &*uview : nullptr);
      CHECK(!first_img.isNull());
      CHECK(QOpenGLContext::currentContext() == &caller_ctx);
      CHECK(caller_ctx.surface() == &caller_surf);

      const QImage second_img =
          direct_renderer.render_image(0x12345678ULL, kCustomGlsl, 16u, 16u, 0.5f, 1.0f, nullptr);
      CHECK(!second_img.isNull());
      CHECK(QOpenGLContext::currentContext() == &caller_ctx);
      direct_renderer.release_offscreen();
      CHECK(QOpenGLContext::currentContext() == &caller_ctx);
      direct_renderer.trim_programs();
      CHECK(QOpenGLContext::currentContext() == &caller_ctx);
      caller_ctx.doneCurrent();
    }
  }

  nv::shader_test::ShaderSceneFixture fx;
  fx.set_resource(1u, kSourceKind, glsl_src);
  fx.set_resource(2u, kUniformsKind, ubytes);
  fx.set_resource(3u, kSourceKind, bad_glsl);
  fx.set_resource(4u, kUniformsKind, clobber_time_ubytes);
  const uint32_t good_id = fx.add_shader_node({
      .preset = ShaderPreset::Custom,
      .source_id = 1u,
      .uniforms_id = 2u,
      .time_s = 0.5f,
      .flags = kShaderFlagClipToBounds,
  });
  // Shares `source_id = 1u`, omits `uTint`, and passes a user uniform named `iTime = 1.0` to verify
  // stale uniforms are zeroed AND built-in `iTime` (0.25f) cannot be clobbered!
  const uint32_t zeroed_id = fx.add_shader_node({
      .preset = ShaderPreset::Custom,
      .source_id = 1u,
      .uniforms_id = 4u,
      .time_s = 0.25f,
      .flags = kShaderFlagClipToBounds,
  });
  const uint32_t bad_id = fx.add_shader_node({
      .preset = ShaderPreset::Custom,
      .source_id = 3u,
      .time_s = 0.0f,
      .flags = kShaderFlagClipToBounds,
  });

  nv::shader_qt::QtShaderPaintComponent comp;
  const std::array<uint32_t, 3> dirty = {good_id, zeroed_id, bad_id};
  sync_component(comp, fx, dirty, true);

  QImage img(32, 32, QImage::Format_RGBA8888_Premultiplied);
  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    CHECK(comp.paint(ctx, good_id, NvLayoutRect{0.0f, 0.0f, 32.0f, 32.0f}));
  }
  const QColor top_px = img.pixelColor(16, 4);
  const QColor bot_px = img.pixelColor(16, 28);
  CHECK(std::abs(top_px.red() - 240) <= 2 && std::abs(top_px.green() - 80) <= 2 &&
        std::abs(top_px.blue() - 20) <= 2 && top_px.alpha() == 255);
  CHECK(bot_px.red() <= 2 && std::abs(bot_px.green() - 128) <= 3 && bot_px.blue() >= 253 && bot_px.alpha() == 255);

  // P1 #3 regression: second node sharing `source_hash` with omitted `uTint` must render (0,0,0) on top
  // (zeroed, NOT stale 240,80,20) and `iTime = 0.25` (~64 green) on bottom (user `iTime=1.0` ignored).
  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    CHECK(comp.paint(ctx, zeroed_id, NvLayoutRect{0.0f, 0.0f, 32.0f, 32.0f}));
  }
  const QColor zero_top = img.pixelColor(16, 4);
  const QColor zero_bot = img.pixelColor(16, 28);
  CHECK(zero_top.red() <= 1 && zero_top.green() <= 1 && zero_top.blue() <= 1 && zero_top.alpha() == 255);
  CHECK(zero_bot.red() <= 2 && std::abs(zero_bot.green() - 64) <= 3 && zero_bot.blue() >= 253 &&
        zero_bot.alpha() == 255);

  // Critical pressure & prune release offscreen targets cleanly and allow subsequent repaints.
  comp.on_memory_pressure(NV_MEMORY_PRESSURE_CRITICAL);
  comp.prune_resources();
  CHECK(comp.cached_surface_count() == 0u);

  // Invalid GLSL must negative-cache and fall back cleanly to CUSTOM_FALLBACK (15, 23, 42, 255).
  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    CHECK(comp.paint(ctx, bad_id, NvLayoutRect{0.0f, 0.0f, 16.0f, 16.0f}));
  }
  const QColor bad_px = img.pixelColor(8, 8);
  CHECK(bad_px.red() == 15 && bad_px.green() == 23 && bad_px.blue() == 42 && bad_px.alpha() == 255);
  std::printf("nv_shader_qt_test: verified LIVE Qt6 OpenGL GPU custom GLSL ES 3.00 execution!\n");
}
#endif

}  // namespace

int main(int argc, char** argv) {
  test_qt_paint_unclipped_and_continuous_clip();
  test_qt_custom_glsl_spirv_and_source_hash_invalidation();
#if defined(QT_OPENGL_LIB)
  test_qt_live_opengl_custom_glsl_if_available(argc, argv);
#else
  (void)argc;
  (void)argv;
#endif
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_shader_qt_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_shader_qt_test PASSED\n");
  return EXIT_SUCCESS;
}
