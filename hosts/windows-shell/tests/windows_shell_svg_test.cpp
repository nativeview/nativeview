// Windows host model (portable): `nve.svg` component plugin in the retained visual tree (zero-plugin
// plain-view fallback, picture bytes, tint, redraw only on new bytes or tint, republished resources,
// canvas precedence, table detach).
#include "windows_test_helpers.hpp"

#include "nve_host_modules.generated.h"

#include <nve/canvas/canvas.hpp>
#include <nve/svg/svg.hpp>
#include <nve_svg_native_fixture.hpp>

#include <vector>

namespace {

using namespace nve::win;
using namespace nve::win::test;
namespace fixture = nve::svg::fixture;
namespace h = nve::host;

void test_svg_zero_plugin_fallback() {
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
  NVE_CHECK(view != nullptr && !view->active_paint.any() && view->redraw_count == 0u);
}

#if NVE_MOD_SVG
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
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const WinNodeVisual* view = host.visual_tree().find(kSvg);
  NVE_CHECK(view != nullptr && view->active_paint.any() && view->redraw_count == 1u);
  const WinPaintComponent* active = host.visual_tree().components().paint_for_slot(view->primary_slot);
  NVE_CHECK(active != nullptr && active->table_key() == NVE_TABLE_SVG_DESC.key);

  // Unrelated change: no redraw.
  w.set(kSvg, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NVE_CHECK(host.visual_tree().find(kSvg) == view && view->redraw_count == 1u);
  // Tint: one redraw.
  const uint32_t tint = fixture::tint();
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_TINT, tint);
  flush(host);
  NVE_CHECK(view->redraw_count == 2u);
  // The same id republished with new bytes: one redraw via ResourceUsers routing.
  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nve::svg::kSvgPictureKind, broken);
  flush(host);
  NVE_CHECK(view->redraw_count == 3u);
#if NVE_MOD_CANVAS
  // A canvas row takes `primary_slot` precedence over the svg row (one realizing painter per node).
  w.set(kSvg, NVE_TABLE_CANVAS_DESC, NVE_TABLE_CANVAS_DRAW_LIST, 0u);
  flush(host);
  const WinNodeVisual* canvas = host.visual_tree().find(kSvg);
  NVE_CHECK(canvas != nullptr);
  const WinPaintComponent* canvas_comp = host.visual_tree().components().paint_for_slot(canvas->primary_slot);
  NVE_CHECK(canvas_comp != nullptr && canvas_comp->table_key() == NVE_TABLE_CANVAS_DESC.key);
  w.detach(kSvg, NVE_TABLE_CANVAS_DESC);
#endif
  w.detach(kSvg, NVE_TABLE_SVG_DESC);
  flush(host);
  const WinNodeVisual* plain = host.visual_tree().find(kSvg);
  NVE_CHECK(plain != nullptr && !plain->active_paint.any());
}
#endif

}  // namespace

void nve_test_win_svg() {
  test_svg_zero_plugin_fallback();
#if NVE_MOD_SVG
  test_svg_nodes();
#endif
}
