// Color, thickness and offset of lines of text on the Qt Widgets host, in the pixels of a label.
#include <nv/qt/widget_internal.hpp>
#include "../helpers.hpp"

#include <cstdlib>
#include <string_view>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

constexpr uint32_t kFrame = 2u;
constexpr uint32_t kText = 3u;
constexpr uint32_t kSpanA = 4u;
constexpr uint32_t kSpanB = 5u;

struct Line {
  uint32_t lines = NV_TEXT_DECORATION_UNDERLINE;
  uint32_t style = NV_TEXT_DECORATION_STYLE_SOLID;
  float thickness = -1.0f;  // < 0 means unset (auto); >= 0 sets explicit length (0 = hairline)
  bool set_offset = false;
  float offset = 0.0f;
  bool colored = true;
  uint32_t line_rgba = h::rgba(255, 0, 0);
  uint32_t text_rgba = h::rgba(0, 0, 0);
};

void write_scene(h::Nv02Writer& w, const Line& line, std::string_view text = "nnnn", float width = 160.0f) {
  w.create(1u);
  w.create(kFrame);
  size_node(w, kFrame, 200.0f, 120.0f);
  w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(20.0f));
  text_node(w, kText, text);
  w.set(kText, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(width));
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, line.text_rgba);
  w.set_f32(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 20.0f);
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION, line.lines);
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_STYLE, line.style);
  if (line.colored) w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_COLOR, line.line_rgba);
  if (line.thickness >= 0.0f) {
    w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_THICKNESS, h::length_points(line.thickness));
  }
  if (line.set_offset) {
    w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_UNDERLINE_OFFSET, h::length_points(line.offset));
  }
  const uint32_t frame_kids[] = {kText};
  w.set_children(kFrame, frame_kids);
  const uint32_t root_kids[] = {kFrame};
  w.set_children(1u, root_kids);
}

bool is_red(const QColor& c) { return c.red() > 200 && c.green() < 90 && c.blue() < 90 && c.alpha() > 200; }
bool is_blue(const QColor& c) { return c.blue() > 200 && c.green() < 90 && c.red() < 90 && c.alpha() > 200; }
bool is_dark(const QColor& c) { return c.red() < 60 && c.green() < 60 && c.blue() < 60 && c.alpha() > 200; }

QImage render_frame(ScriptedApp&) {
  NvQtWidget widget;
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  QWidget* frame = widget.nativeWidgetForNodeId(kFrame);
  NV_CHECK(frame != nullptr);
  return render(frame);
}

/// Rows with more than ten red pixels.
std::vector<int> red_rows(const Line& line, std::string_view text = "nnnn", float width = 160.0f) {
  ScriptedApp app;
  write_scene(app.w, line, text, width);
  const QImage image = render_frame(app);
  std::vector<int> rows;
  for (int y = 0; y < image.height(); ++y) {
    int red = 0;
    for (int x = 0; x < image.width(); ++x) red += is_red(image.pixelColor(x, y));
    if (red > 10) rows.push_back(y);
  }
  return rows;
}

void test_color_thickness_and_offset() {
  const std::vector<int> near = red_rows({.thickness = 4.0f, .set_offset = true, .offset = 3.0f});
  NV_CHECK(near.size() == 4u && near.back() - near.front() == 3);
  std::vector<int> far = red_rows({.thickness = 4.0f, .set_offset = true, .offset = 8.0f});
  for (int& y : far) y -= 5;
  NV_CHECK(far == near);
  // A thicker underline grows down.
  const std::vector<int> thin = red_rows({.thickness = 2.0f, .set_offset = true, .offset = 3.0f});
  NV_CHECK(thin.size() == 2u && thin.front() == near.front());
  // Without a color of its own a line has the color of its text.
  NV_CHECK(red_rows({.thickness = 4.0f, .set_offset = true, .offset = 3.0f, .colored = false}).empty());
  // Only a color: the line stays where the toolkit puts it, and is red.
  NV_CHECK(!red_rows({}).empty());
  // Zero thickness renders a 1-device-pixel hairline.
  const std::vector<int> hairline = red_rows({.thickness = 0.0f, .set_offset = true, .offset = 4.0f});
  NV_CHECK(hairline.size() == 1u);
  // Transparent decoration color draws nothing; transparent text with opaque line still draws.
  NV_CHECK(red_rows({.thickness = 3.0f, .set_offset = true, .offset = 3.0f, .line_rgba = h::rgba(255, 0, 0, 0)}).empty());
  NV_CHECK(red_rows({.thickness = 3.0f, .set_offset = true, .offset = 3.0f, .text_rgba = h::rgba(0, 0, 0, 0)}).size() == 3u);
}

void test_styles_and_line_through() {
  const int first = red_rows({.thickness = 2.0f, .set_offset = true, .offset = 3.0f}).front();
  const std::vector<int> two = red_rows({.style = NV_TEXT_DECORATION_STYLE_DOUBLE, .thickness = 2.0f, .set_offset = true, .offset = 3.0f});
  NV_CHECK((two == std::vector<int>{first, first + 1, first + 3, first + 4}));
  for (uint32_t st : {NV_TEXT_DECORATION_STYLE_DOTTED, NV_TEXT_DECORATION_STYLE_DASHED, NV_TEXT_DECORATION_STYLE_WAVY}) {
    NV_CHECK(!red_rows({.style = st, .thickness = 2.0f, .set_offset = true, .offset = 3.0f}).empty());
  }
  const std::vector<int> thin = red_rows({.lines = NV_TEXT_DECORATION_LINE_THROUGH, .thickness = 2.0f, .set_offset = true, .offset = 9.0f});
  const std::vector<int> thick = red_rows({.lines = NV_TEXT_DECORATION_LINE_THROUGH, .thickness = 6.0f});
  NV_CHECK(thin.size() == 2u && thick.size() == 6u);
  NV_CHECK(std::abs((thin.front() + thin.back()) - (thick.front() + thick.back())) <= 1);
  // Double line-through is unaffected by underline offset.
  const std::vector<int> dbl_a = red_rows({.lines = NV_TEXT_DECORATION_LINE_THROUGH, .style = NV_TEXT_DECORATION_STYLE_DOUBLE});
  const std::vector<int> dbl_b = red_rows({.lines = NV_TEXT_DECORATION_LINE_THROUGH, .style = NV_TEXT_DECORATION_STYLE_DOUBLE, .set_offset = true, .offset = 6.0f});
  NV_CHECK(!dbl_a.empty() && dbl_a == dbl_b);
}

void test_negative_offset_behind_glyphs_and_line_through_above() {
  auto render_case = [](const Line& line) {
    ScriptedApp app;
    write_scene(app.w, line, "MMMM");
    return render_frame(app);
  };
  const QImage ul = render_case({.lines = NV_TEXT_DECORATION_UNDERLINE, .thickness = 4.0f, .set_offset = true, .offset = -9.0f});
  const QImage lt = render_case({.lines = NV_TEXT_DECORATION_LINE_THROUGH, .thickness = 4.0f});
  auto band_counts = [](const QImage& img) {
    int best_y = -1, best_red = 0;
    for (int y = 0; y < img.height(); ++y) {
      int r = 0;
      for (int x = 0; x < img.width(); ++x) r += is_red(img.pixelColor(x, y));
      if (r > best_red) { best_red = r; best_y = y; }
    }
    int dark = 0;
    if (best_y >= 0) {
      for (int x = 0; x < img.width(); ++x) dark += is_dark(img.pixelColor(x, best_y));
    }
    return std::pair{best_red, dark};
  };
  const auto [ul_red, ul_dark] = band_counts(ul);
  const auto [lt_red, lt_dark] = band_counts(lt);
  NV_CHECK(ul_red > 10 && ul_dark > 10);
  NV_CHECK(lt_red > ul_red && lt_dark == 0);
}

void test_nested_link_and_wrapped_lines() {
  const std::vector<int> rows = red_rows({.thickness = 2.0f, .set_offset = true, .offset = 3.0f}, "nnnn nnnn", 60.0f);
  NV_CHECK(rows.size() == 4u && rows[2] - rows[1] > 10);

  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kFrame);
  size_node(w, kFrame, 200.0f, 120.0f);
  w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(20.0f));
  w.create(kText);
  w.set(kText, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(180.0f));
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(0, 0, 0));
  w.set_f32(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 20.0f);
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION, NV_TEXT_DECORATION_UNDERLINE);
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_COLOR, h::rgba(255, 0, 0));
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_THICKNESS, h::length_points(3.0f));
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_UNDERLINE_OFFSET, h::length_points(3.0f));
  text_node(w, kSpanA, "outer ");
  text_node(w, kSpanB, "link");
  w.set(kSpanB, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_COLOR, h::rgba(0, 0, 255));
  const uint32_t spans[] = {kSpanA, kSpanB};
  w.set_children(kText, spans);
  const uint32_t frame_kids[] = {kText};
  w.set_children(kFrame, frame_kids);
  const uint32_t root_kids[] = {kFrame};
  w.set_children(1u, root_kids);
  const QImage img = render_frame(app);
  int red = 0, blue = 0;
  for (int y = 0; y < img.height(); ++y) {
    for (int x = 0; x < img.width(); ++x) {
      const QColor c = img.pixelColor(x, y);
      red += is_red(c);
      blue += is_blue(c);
    }
  }
  NV_CHECK(red > 30 && blue > 20);
}

}  // namespace

void nv_test_qt_text_lines() {
  test_color_thickness_and_offset();
  test_styles_and_line_through();
  test_negative_offset_behind_glyphs_and_line_through_above();
  test_nested_link_and_wrapped_lines();
}
