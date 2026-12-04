// Windows host model (portable): `nv.svg` component plugin in the retained visual tree (zero-plugin
// plain-view fallback, picture bytes, tint, redraw only on new bytes or tint, republished resources,
// canvas precedence, table detach).
#include "windows_test_helpers.hpp"

#include "nv_host_modules.generated.h"

#include <nv/canvas/canvas.hpp>
#include <nv/svg/svg.hpp>
#include <nv_svg_native_fixture.hpp>

#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace fixture = nv::svg::fixture;
namespace h = nv::host;

void test_svg_zero_plugin_fallback() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  sized(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nv::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const WinNodeVisual* view = host.visual_tree().find(kSvg);
  NV_CHECK(view != nullptr && !view->active_paint.any() && view->redraw_count == 0u);
}

#if NV_MOD_SVG
void test_svg_nodes() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  sized(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nv::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const WinNodeVisual* view = host.visual_tree().find(kSvg);
  NV_CHECK(view != nullptr && view->active_paint.any() && view->redraw_count == 1u);
  const WinPaintComponent* active = host.visual_tree().components().paint_for_slot(view->primary_slot);
  NV_CHECK(active != nullptr && active->table_key() == NV_TABLE_SVG_DESC.key);

  // Unrelated change: no redraw.
  w.set(kSvg, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NV_CHECK(host.visual_tree().find(kSvg) == view && view->redraw_count == 1u);
  // Tint: one redraw.
  const uint32_t tint = fixture::tint();
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_TINT, tint);
  flush(host);
  NV_CHECK(view->redraw_count == 2u);
  // The same id republished with new bytes: one redraw via ResourceUsers routing.
  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nv::svg::kSvgPictureKind, broken);
  flush(host);
  NV_CHECK(view->redraw_count == 3u);
#if NV_MOD_CANVAS
  // A canvas row takes `primary_slot` precedence over the svg row (one realizing painter per node).
  w.set(kSvg, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 0u);
  flush(host);
  const WinNodeVisual* canvas = host.visual_tree().find(kSvg);
  NV_CHECK(canvas != nullptr);
  const WinPaintComponent* canvas_comp = host.visual_tree().components().paint_for_slot(canvas->primary_slot);
  NV_CHECK(canvas_comp != nullptr && canvas_comp->table_key() == NV_TABLE_CANVAS_DESC.key);
  w.detach(kSvg, NV_TABLE_CANVAS_DESC);
#endif
  w.detach(kSvg, NV_TABLE_SVG_DESC);
  flush(host);
  const WinNodeVisual* plain = host.visual_tree().find(kSvg);
  NV_CHECK(plain != nullptr && !plain->active_paint.any());
}
#endif

}  // namespace

void nv_test_win_svg() {
  test_svg_zero_plugin_fallback();
#if NV_MOD_SVG
  test_svg_nodes();
#endif
}
