// Qt Quick `nve.svg`: an `nve.svg` node rasterized through the shared `QPainterPath` painter into
// the scene graph, its tint and republish repaints, against the shared cross-host fixture.
#include "qt_quick_helpers.hpp"

#include <nve_svg_native_fixture.hpp>

#include <vector>

namespace {

using namespace nve::qt;
using namespace nve::qt::test;
namespace fixture = nve::svg::fixture;
namespace h = nve::host;

/// Fixture pixels over the window's clear color (untouched pixels must keep it).
int check(const QImage& img, std::optional<fixture::Rgba8> tint, const char* label) {
  const QColor clear = img.pixelColor(img.width() - 1, img.height() - 1);
  return fixture::check_pixels(
      [&](int x, int y) {
        const QColor c = img.pixelColor(x, y);
        if (c == clear) return fixture::Rgba8{};
        return fixture::Rgba8{static_cast<uint8_t>(c.red()), static_cast<uint8_t>(c.green()),
                              static_cast<uint8_t>(c.blue()), static_cast<uint8_t>(c.alpha())};
      },
      0, tint, label);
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
  NVE_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  NVE_CHECK(check(q.grab(), std::nullopt, "quick") == 0);
  NVE_CHECK(item.sceneGraphStats().svgRasterizations == 1u);

  const fixture::Rgba8 tint{200u, 30u, 90u, 255u};
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_TINT, fixture::pack_tint(tint));
  flush(item.host());
  NVE_CHECK(check(q.grab(), tint, "quick tint") == 0);

  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nve::svg::kSvgPictureKind, broken);
  flush(item.host());
  const QImage cleared = q.grab();
  NVE_CHECK(cleared.pixelColor(15, 15) == cleared.pixelColor(119, 119));
}

}  // namespace

void nve_test_qt_quick_svg() { test_svg_node(); }
