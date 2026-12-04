// Qt Quick `nve.svg`: an `nve.svg` node rasterized through the shared `QPainterPath` painter into
// the scene graph, its tint and republish repaints, against the shared cross-host fixture.
#include "nve_host_modules.generated.h"
#include "qt_quick_helpers.hpp"

#include <nve/svg/svg.hpp>
#include <nve_svg_native_fixture.hpp>

#include <vector>

namespace {

using namespace nve::qt;
using namespace nve::qt::test;
namespace fixture = nve::svg::fixture;
namespace h = nve::host;

void test_quick_foreground_paint_layer_above_children() {
  constexpr uint32_t kParent = 2u, kChild = 3u;
  static constexpr uint32_t kFgDefaults[1] = {0u};
  static constexpr uint8_t kFgEffects[1] = {0x02u};
  static constexpr char kFgName[] = "nve.test.qt_quick_fg_overlay";
  static constexpr NveTableDesc kFgDesc = {
      h::xxh64(kFgName), h::xxh64("schema:nve.test.qt_quick_fg_overlay:v1"), kFgName,
      static_cast<uint32_t>(sizeof(kFgName) - 1u), 1u, 1u << 1u, 1u, 0u, 0u, 0u,
      kFgDefaults, kFgEffects,
  };
  static constexpr h::FieldSpec kFgFlag = h::field(0u, 0u, 32u, NVE_FIELD_U32);
  struct GreenFgComp final : QtPaintComponent {
    uint64_t table_key() const noexcept override { return kFgDesc.key; }
    h::PaintLayer paint_layer() const noexcept override { return h::PaintLayer::Foreground; }
    bool is_modifier() const noexcept override { return true; }
    void prepare_batch(const h::SceneReader&, const h::SceneTables&, const h::TableReader&,
                       std::span<const uint32_t> dirty, std::span<const uint32_t>, std::span<const uint32_t>,
                       h::ResourceBinder&, h::ResourceLookup, h::PaintInvalidator inv, bool) override {
      for (uint32_t nid : dirty) inv.invalidate(nid);
    }
    bool paint(QtPaintContext& ctx, uint32_t, const NveLayoutRect& r) override {
      if (ctx.painter == nullptr) return false;
      ctx.painter->fillRect(QRectF(0.0, 0.0, r.width, r.height), QColor(0, 255, 0));
      return true;
    }
  };
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  size_node(w, kParent, 80.0f, 80.0f);
  w.set(kParent, kFgDesc, kFgFlag, 1u);
  w.create(kChild);
  size_node(w, kChild, 80.0f, 80.0f);
  w.set(kChild, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  const uint32_t p_kids[] = {kChild};
  w.set_children(kParent, p_kids);
  const uint32_t r_kids[] = {kParent};
  w.set_children(1u, r_kids);

  QuickHarness q(QSize(100, 100));
  ProbeItem& item = *q.item;
  NVE_CHECK(item.host().register_paint_component(std::make_unique<GreenFgComp>()));
  NVE_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();
  const QColor px = img.pixelColor(40, 40);
  NVE_CHECK(px.red() == 0 && px.green() == 255 && px.blue() == 0);  // green Foreground over red child
}

void test_svg_zero_plugin_noop() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  size_node(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nve::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  QuickHarness q(QSize(120, 120));
  ProbeItem& item = *q.item;
  NVE_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();
  NVE_CHECK(item.sceneGraphStats().componentRasterizations == 0u);
  NVE_CHECK(img.pixelColor(15, 15) == img.pixelColor(119, 119));
}

#if NVE_MOD_SVG
/// Fixture pixels composited over the window's clear color (untouched pixels must keep it).
int check(const QImage& img, bool tinted, const char* label) {
  const auto rgba8 = [](const QColor& c) {
    return fixture::Rgba8{static_cast<uint8_t>(c.red()), static_cast<uint8_t>(c.green()),
                          static_cast<uint8_t>(c.blue()), static_cast<uint8_t>(c.alpha())};
  };
  const fixture::Rgba8 clear = rgba8(img.pixelColor(img.width() - 1, img.height() - 1));
  return fixture::check_pixels([&](int x, int y) { return rgba8(img.pixelColor(x, y)); }, 0, tinted, label, clear);
}

void test_svg_node() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  size_node(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nve::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  QuickHarness q(QSize(120, 120));
  ProbeItem& item = *q.item;
  nve::host_modules::register_component_plugins(item.host());
  NVE_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  NVE_CHECK(check(q.grab(), false, "quick") == 0);
  NVE_CHECK(item.sceneGraphStats().componentRasterizations == 1u);

  const uint32_t tint = fixture::tint();
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_TINT, tint);
  flush(item.host());
  NVE_CHECK(check(q.grab(), true, "quick tint") == 0);

  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nve::svg::kSvgPictureKind, broken);
  flush(item.host());
  const QImage cleared = q.grab();
  NVE_CHECK(cleared.pixelColor(15, 15) == cleared.pixelColor(119, 119));
}
#endif

}  // namespace

void nve_test_qt_quick_svg() {
  test_quick_foreground_paint_layer_above_children();
  test_svg_zero_plugin_noop();
#if NVE_MOD_SVG
  test_svg_node();
#endif
}
