// Qt Quick `Visual::filter` (blur, matrix, morphology, directional blur, drop-shadow spread)
// and `Visual::backdrop_filter` (invert & blur behind glass) pixel tests.
#include "helpers.hpp"

#include <QGuiApplication>
#include <QImage>

#include <bit>
#include <cstdio>
#include <cstring>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

struct StageSpec {
  uint32_t kind = 0u;
  float f[20]{};
  uint32_t color = 0u;
};

std::vector<uint8_t> encode_stages(std::span<const StageSpec> stages) {
  std::vector<uint32_t> words;
  words.reserve(4u + stages.size() * 22u);
  words.push_back(0u);
  words.push_back(static_cast<uint32_t>(stages.size()));
  words.push_back(4u);
  words.push_back(0u);
  for (const StageSpec& s : stages) {
    words.push_back(s.kind);
    for (int k = 0; k < 20; ++k) words.push_back(std::bit_cast<uint32_t>(s.f[k]));
    words.push_back(s.color);
  }
  std::vector<uint8_t> bytes(words.size() * 4u);
  std::memcpy(bytes.data(), words.data(), bytes.size());
  return bytes;
}

void place(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height, uint32_t bg) {
  size_node(w, id, width, height);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  if (bg != 0u) w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, bg);
}

void test_qt_quick_content_filters_and_backdrop_filter() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));

  // Top row: content filters (invert, morphology dilate, drop-shadow spread +6).
  w.create(2u); place(w, 2u, 20.0f, 20.0f, 40.0f, 40.0f, h::rgba(0, 255, 0));   // invert -> magenta
  w.create(3u); place(w, 3u, 100.0f, 20.0f, 40.0f, 40.0f, h::rgba(255, 0, 0));  // dilate rx=6
  w.create(4u); place(w, 4u, 180.0f, 20.0f, 40.0f, 40.0f, h::rgba(255, 0, 0));  // spread +6 blue shadow

  // Bottom row: red/blue split behind backdrop-filter invert & blur glass panels.
  w.create(5u); place(w, 5u, 0.0f, 100.0f, 120.0f, 100.0f, h::rgba(255, 0, 0));
  w.create(6u); place(w, 6u, 120.0f, 100.0f, 120.0f, 100.0f, h::rgba(0, 0, 255));
  w.create(7u); place(w, 7u, 20.0f, 120.0f, 60.0f, 60.0f, 0u);   // backdrop invert
  w.create(8u); place(w, 8u, 90.0f, 120.0f, 60.0f, 60.0f, 0u);   // backdrop blur across x=120 seam

  StageSpec inv{};
  inv.kind = NV_FILTER_STAGE_MATRIX;
  const float m[20] = {-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0};
  std::memcpy(inv.f, m, sizeof(m));
  StageSpec dil{};
  dil.kind = NV_FILTER_STAGE_MORPHOLOGY;
  dil.f[0] = 0.0f; dil.f[1] = 6.0f; dil.f[2] = 0.0f;
  StageSpec sh{};
  sh.kind = NV_FILTER_STAGE_DROP_SHADOW;
  sh.f[0] = 0.0f; sh.f[1] = 0.0f; sh.f[2] = 0.0f; sh.f[3] = 6.0f;
  sh.color = h::rgba(0, 0, 255);
  StageSpec blur{};
  blur.kind = NV_FILTER_STAGE_BLUR;
  blur.f[0] = 8.0f;

  w.define_resource(91u, h::kFilterListKind, encode_stages(std::span(&inv, 1u)));
  w.define_resource(92u, h::kFilterListKind, encode_stages(std::span(&dil, 1u)));
  w.define_resource(93u, h::kFilterListKind, encode_stages(std::span(&sh, 1u)));
  w.define_resource(94u, h::kFilterListKind, encode_stages(std::span(&blur, 1u)));
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_FILTER, 91u);
  w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_FILTER, 92u);
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_FILTER, 93u);
  w.set(7u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKDROP_FILTER, 91u);
  w.set(8u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKDROP_FILTER, 94u);
  const uint32_t kids[] = {2u, 3u, 4u, 5u, 6u, 7u, 8u};
  w.set_children(1u, kids);

  QuickHarness q(QSize(240, 200));
  NV_CHECK(q.item->host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();

  // Content invert: green (0,255,0) -> magenta (255,0,255).
  const QColor c_inv = img.pixelColor(40, 40);
  NV_CHECK(c_inv.red() > 230 && c_inv.green() < 25 && c_inv.blue() > 230);

  // Content dilate rx=6: expands red horizontally at x=96, y=40; leaves y=16 white.
  const QColor c_dil_x = img.pixelColor(96, 40);
  const QColor c_dil_y = img.pixelColor(120, 16);
  NV_CHECK(c_dil_x.red() > 220 && c_dil_x.green() < 30);
  NV_CHECK(c_dil_y.red() > 235 && c_dil_y.green() > 235 && c_dil_y.blue() > 235);

  // Content drop-shadow spread +6: blue halo at x=176, y=40; foreground stays red.
  const QColor c_sh_halo = img.pixelColor(176, 40);
  const QColor c_sh_fg = img.pixelColor(200, 40);
  NV_CHECK(c_sh_halo.blue() > 200 && c_sh_halo.red() < 30);
  NV_CHECK(c_sh_fg.red() > 220 && c_sh_fg.blue() < 30);

  // Backdrop invert: outside stays red; inside turns red -> cyan (0, 255, 255).
  const QColor bd_out = img.pixelColor(10, 150);
  const QColor bd_inv = img.pixelColor(50, 150);
  NV_CHECK(bd_out.red() > 235 && bd_out.green() < 20 && bd_out.blue() < 20);
  NV_CHECK(bd_inv.red() < 25 && bd_inv.green() > 230 && bd_inv.blue() > 230);

  // Backdrop blur across red/blue seam at x=120 blends both channels.
  const QColor bd_seam = img.pixelColor(120, 150);
  NV_CHECK(bd_seam.red() > 60 && bd_seam.blue() > 60);
}

void test_qt_quick_true_alpha_fading_edges_over_split_backdrop_and_rtl() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));

  // Two-tone red/blue backdrop behind a transparent fading-edge scroll container:
  // true alpha fading reveals RED on the left half and BLUE on the right half (never a solid color overlay).
  w.create(2u); place(w, 2u, 0.0f, 0.0f, 120.0f, 120.0f, h::rgba(255, 0, 0));
  w.create(3u); place(w, 3u, 120.0f, 0.0f, 120.0f, 120.0f, h::rgba(0, 0, 255));

  // Transparent vertical scroller over the red/blue split backdrop with white tall content.
  w.create(4u); place(w, 4u, 0.0f, 0.0f, 240.0f, 120.0f, 0u);
  w.set(4u, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  w.set_f32(4u, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_FADING_EDGE_LENGTH, 40.0f);
  w.create(5u);
  size_node(w, 5u, 240.0f, 360.0f);
  w.set(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  const uint32_t sc_kids[] = {5u};
  w.set_children(4u, sc_kids);

  // Bottom half: RTL horizontal fading-edge scroller over green backdrop with white wide content.
  w.create(6u); place(w, 6u, 0.0f, 120.0f, 240.0f, 80.0f, h::rgba(0, 200, 0));
  w.create(7u); place(w, 7u, 0.0f, 120.0f, 240.0f, 80.0f, 0u);
  w.set(7u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(7u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW);
  w.set(7u, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  w.set_f32(7u, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_FADING_EDGE_LENGTH, 40.0f);
  w.create(8u);
  size_node(w, 8u, 500.0f, 80.0f);
  w.set_f32(8u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
  w.set(8u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  const uint32_t rtl_kids[] = {8u};
  w.set_children(7u, rtl_kids);

  const uint32_t root_kids[] = {2u, 3u, 4u, 6u, 7u};
  w.set_children(1u, root_kids);

  QuickHarness q(QSize(240, 200));
  NV_CHECK(q.item->host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();

  // At scroll_y=0: top (y=4) stays solid white; bottom fade (y=118) reveals red on left (x=40) and blue on right (x=200)!
  const QColor top_mid = img.pixelColor(120, 4);
  const QColor bot_left = img.pixelColor(40, 118);
  const QColor bot_right = img.pixelColor(200, 118);
  NV_CHECK(top_mid.red() > 240 && top_mid.green() > 240 && top_mid.blue() > 240);
  NV_CHECK(bot_left.red() > 220 && bot_left.green() < 50 && bot_left.blue() < 50);
  NV_CHECK(bot_right.blue() > 220 && bot_right.red() < 50 && bot_right.green() < 50);

  // RTL horizontal scroller at scroll_x=0 (right start): right edge (x=236) stays solid white,
  // left edge (x=2) fades to reveal green backdrop!
  const QColor rtl_right = img.pixelColor(236, 160);
  const QColor rtl_left = img.pixelColor(2, 160);
  NV_CHECK(rtl_right.red() > 240 && rtl_right.green() > 240 && rtl_right.blue() > 240);
  NV_CHECK(rtl_left.green() > 170 && rtl_left.red() < 50 && rtl_left.blue() < 50);

  // Dynamic child opacity update (without resize) inside active fading-edge scroller must re-rasterize.
  w.set_f32(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.0f);
  flush(q.item->host());
  const QImage img_hidden = q.grab();
  const QColor top_left_hidden = img_hidden.pixelColor(40, 20);
  const QColor top_right_hidden = img_hidden.pixelColor(200, 20);
  NV_CHECK(top_left_hidden.red() > 220 && top_left_hidden.green() < 40 && top_left_hidden.blue() < 40);
  NV_CHECK(top_right_hidden.blue() > 220 && top_right_hidden.red() < 40 && top_right_hidden.green() < 40);

  // Dynamic child position update (without resize) inside active fading-edge scroller must re-rasterize.
  w.set_f32(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 1.0f);
  place(w, 5u, 0.0f, 40.0f, 240.0f, 360.0f, 0u);
  flush(q.item->host());
  const QImage img_moved = q.grab();
  const QColor above_moved = img_moved.pixelColor(40, 10);
  const QColor on_moved = img_moved.pixelColor(40, 50);
  NV_CHECK(above_moved.red() > 220 && above_moved.green() < 40 && above_moved.blue() < 40);
  NV_CHECK(on_moved.red() > 240 && on_moved.green() > 240 && on_moved.blue() > 240);

  // Dynamic child removal (destroy) inside active fading-edge scroller must re-rasterize.
  w.set_children(4u, {});
  w.remove(5u);
  flush(q.item->host());
  const QImage img_removed = q.grab();
  const QColor after_remove = img_removed.pixelColor(40, 50);
  NV_CHECK(after_remove.red() > 220 && after_remove.green() < 40 && after_remove.blue() < 40);
}

}  // namespace

int main(int argc, char** argv) {
  qputenv("QT_QPA_PLATFORM", "offscreen");
  qputenv("QT_QUICK_BACKEND", "software");
  QGuiApplication app(argc, argv);
  test_qt_quick_content_filters_and_backdrop_filter();
  test_qt_quick_true_alpha_fading_edges_over_split_backdrop_and_rtl();
  std::printf("nv_qt_quick_filters_test: all checks passed\n");
  return 0;
}
