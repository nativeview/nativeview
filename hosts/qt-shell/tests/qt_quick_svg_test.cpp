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
  test_svg_zero_plugin_noop();
#if NVE_MOD_SVG
  test_svg_node();
#endif
}
