// Windows host model (portable): `nve.svg` nodes in the retained visual tree (picture bytes, tint,
// redraw only on new bytes or tint, republished resources, canvas precedence, table detach).
#include "windows_test_helpers.hpp"

#include <nve_svg_native_fixture.hpp>

#include <vector>

namespace {

using namespace nve::win;
using namespace nve::win::test;
namespace fixture = nve::svg::fixture;
namespace h = nve::host;

void test_svg_nodes() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  sized(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nve::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  const auto host_owner = make_host();
  NveWinHost& host = *host_owner;
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const WinNodeVisual* view = host.visual_tree().find(kSvg);
  NVE_CHECK(view != nullptr && view->svg && !view->canvas && view->svg_picture == bytes && !view->svg_tint);
  NVE_CHECK(view->redraw_count == 1u);

  // Unrelated change: no redraw.
  w.set(kSvg, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NVE_CHECK(host.visual_tree().find(kSvg) == view && view->redraw_count == 1u);
  // Tint: one redraw with the tint.
  const uint32_t tint = fixture::pack_tint({200u, 30u, 90u, 255u});
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_TINT, tint);
  flush(host);
  NVE_CHECK(view->redraw_count == 2u && view->svg_tint == tint);
  // The same id republished with new bytes: one redraw with them.
  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nve::svg::kSvgPictureKind, broken);
  flush(host);
  NVE_CHECK(view->redraw_count == 3u && view->svg_picture == broken);
  // A canvas row takes precedence over the svg row (one content per node).
  w.set(kSvg, NVE_TABLE_CANVAS_DESC, NVE_TABLE_CANVAS_DRAW_LIST, 0u);
  flush(host);
  const WinNodeVisual* canvas = host.visual_tree().find(kSvg);
  NVE_CHECK(canvas != nullptr && canvas->canvas && !canvas->svg);
  w.detach(kSvg, NVE_TABLE_CANVAS_DESC);
  w.detach(kSvg, NVE_TABLE_SVG_DESC);
  flush(host);
  const WinNodeVisual* plain = host.visual_tree().find(kSvg);
  NVE_CHECK(plain != nullptr && !plain->svg && plain->svg_picture.empty());
}

}  // namespace

void nve_test_win_svg() { test_svg_nodes(); }
