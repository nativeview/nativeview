// Qt Widgets `Visual::backdrop_filter` pixel tests: invert & blur over background siblings
// without sampling later siblings on top.
#include "../helpers.hpp"
#include <nv/qt/widget_internal.hpp>

#include <QApplication>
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
  w.create(id);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(width));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(height));
  if (bg != 0u) w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, bg);
}

void test_qt_widgets_backdrop_filter() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, 2u, 0.0f, 0.0f, 100.0f, 100.0f, h::rgba(255, 0, 0));
  place(w, 3u, 100.0f, 0.0f, 100.0f, 100.0f, h::rgba(0, 0, 255));
  place(w, 4u, 20.0f, 20.0f, 60.0f, 60.0f, 0u);  // backdrop invert
  place(w, 5u, 80.0f, 20.0f, 60.0f, 60.0f, 0u);  // backdrop blur across red/blue seam
  place(w, 6u, 20.0f, 20.0f, 10.0f, 10.0f, h::rgba(0, 255, 0));  // later sibling stays green

  StageSpec inv{};
  inv.kind = NV_FILTER_STAGE_MATRIX;
  const float m[20] = {-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0};
  std::memcpy(inv.f, m, sizeof(m));
  StageSpec blur{};
  blur.kind = NV_FILTER_STAGE_BLUR;
  blur.f[0] = 8.0f;

  w.define_resource(81u, h::kFilterListKind, encode_stages(std::span(&inv, 1u)));
  w.define_resource(82u, h::kFilterListKind, encode_stages(std::span(&blur, 1u)));
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKDROP_FILTER, 81u);
  w.set(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKDROP_FILTER, 82u);
  const uint32_t kids[] = {2u, 3u, 4u, 5u, 6u};
  w.set_children(1u, kids);

  QtHostConfig cfg{};
  cfg.width = 200.0f;
  cfg.height = 100.0f;
  NvQtWidget widget(cfg);
  widget.resize(200, 100);
  widget.show();
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  QApplication::processEvents();

  const QImage img = widget.grab().toImage().convertToFormat(QImage::Format_ARGB32);
  const QColor out_red = img.pixelColor(10, 50);
  const QColor inv_px = img.pixelColor(50, 50);
  const QColor seam_px = img.pixelColor(100, 50);
  const QColor top_green = img.pixelColor(25, 25);

  NV_CHECK(out_red.red() > 235 && out_red.green() < 20 && out_red.blue() < 20);
  NV_CHECK(inv_px.red() < 25 && inv_px.green() > 230 && inv_px.blue() > 230);
  NV_CHECK(seam_px.red() > 60 && seam_px.blue() > 60);
  NV_CHECK(top_green.green() > 235 && top_green.red() < 20);
}

}  // namespace

int main(int argc, char** argv) {
  qputenv("QT_QPA_PLATFORM", "offscreen");
  QApplication app(argc, argv);
  test_qt_widgets_backdrop_filter();
  std::printf("nv_qt_filters_test: all checks passed\n");
  return 0;
}
