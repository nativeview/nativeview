// Color, thickness and offset of lines of text on the Qt Widgets host, in the pixels of a label.
#include <nv/qt/widget_internal.hpp>
#include "../helpers.hpp"

#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <sstream>
#include <string>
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
bool is_white(const QColor& c) { return c.red() > 200 && c.green() > 200 && c.blue() > 200 && c.alpha() > 200; }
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
  text_node(w, kText, "");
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

void test_shared_cases_bidi_bg_hairline_and_offset() {
  std::string path = __FILE__;
  const size_t cut = path.find("/hosts/qt-shell/");
  NV_CHECK(cut != std::string::npos);
  std::ifstream in(path.substr(0u, cut) + "/packages/core/text/fixtures/text_lines_cases.tsv");
  NV_CHECK(in.is_open());
  std::vector<std::vector<std::string>> cases;
  std::string row;
  while (std::getline(in, row)) {
    if (row.empty() || row[0] == '#') continue;
    std::vector<std::string> cols;
    std::stringstream ss(row);
    std::string cell;
    while (std::getline(ss, cell, '\t')) cols.push_back(cell);
    if (cols.size() >= 13u) cases.push_back(std::move(cols));
  }
  NV_CHECK(cases.size() >= 9u);

  auto x_spans = [](const QImage& img, int y0, int y1) {
    std::vector<bool> col(static_cast<size_t>(img.width()), false);
    for (int x = 0; x < img.width(); ++x)
      for (int y = y0; y <= y1; ++y)
        if (is_red(img.pixelColor(x, y))) { col[static_cast<size_t>(x)] = true; break; }
    std::vector<std::pair<int, int>> out;
    for (int x = 0; x < img.width(); ++x) {
      if (!col[static_cast<size_t>(x)]) continue;
      int e = x + 1;
      while (e < img.width() && col[static_cast<size_t>(e)]) ++e;
      if (e - x >= 2) out.emplace_back(x, e);
      x = e - 1;
    }
    return out;
  };
  auto render_runs = [](const std::string& before, const std::string& decorated, const std::string& after,
                        const Line& line, uint32_t bg_rgba = 0u) {
    ScriptedApp app;
    auto& w = app.w;
    w.create(1u);
    w.create(kFrame);
    size_node(w, kFrame, 260.0f, 120.0f);
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
    w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(20.0f));
    text_node(w, kText, "");
    w.set(kText, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(240.0f));
    w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, line.text_rgba);
    w.set_f32(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 20.0f);
    std::vector<uint32_t> kids;
    uint32_t next_id = kSpanA;
    if (!before.empty()) { text_node(w, next_id, before); kids.push_back(next_id++); }
    const uint32_t mid = next_id++;
    text_node(w, mid, decorated);
    if ((bg_rgba >> 24u) != 0u) w.set(mid, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, bg_rgba);
    w.set(mid, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION, line.lines);
    w.set(mid, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_STYLE, line.style);
    if (line.colored) w.set(mid, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_COLOR, line.line_rgba);
    if (line.thickness >= 0.0f) w.set(mid, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_THICKNESS, h::length_points(line.thickness));
    if (line.set_offset) w.set(mid, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_UNDERLINE_OFFSET, h::length_points(line.offset));
    kids.push_back(mid);
    if (!after.empty()) { text_node(w, next_id, after); kids.push_back(next_id++); }
    w.set_children(kText, kids);
    const uint32_t fk[] = {kText};
    w.set_children(kFrame, fk);
    const uint32_t rk[] = {kFrame};
    w.set_children(1u, rk);
    return render_frame(app);
  };

  for (const auto& c : cases) {
    if (c[0] == "bidi_single_rtl" || c[0] == "bidi_split_prefix") {
      const QImage img = render_runs(c[1], c[2], c[3], {.thickness = 3.0f, .set_offset = true, .offset = 3.0f});
      std::vector<int> ys;
      for (int y = 0; y < img.height(); ++y) {
        int r = 0;
        for (int x = 0; x < img.width(); ++x) r += is_red(img.pixelColor(x, y));
        if (r >= 2) ys.push_back(y);
      }
      NV_CHECK(!ys.empty());
      const auto xs = x_spans(img, ys.front(), ys.back());
      if (static_cast<int>(xs.size()) != std::stoi(c[11])) {
        std::fprintf(stderr, "qt %s: got %zu intervals (expected %s):", c[0].c_str(), xs.size(), c[11].c_str());
        for (const auto& sp : xs) std::fprintf(stderr, " [%d,%d)", sp.first, sp.second);
        std::fprintf(stderr, " ys=[%d..%d]\n", ys.front(), ys.back());
      }
      NV_CHECK(static_cast<int>(xs.size()) == std::stoi(c[11]));
      if (c[0] == "bidi_single_rtl" && xs.size() == 1u) NV_CHECK(xs[0].first >= 30);
      if (c[0] == "bidi_split_prefix" && xs.size() == 2u) NV_CHECK(xs[1].first - xs[0].second >= 6);
    } else if (c[0] == "bg_z_order") {
      const QImage img = render_runs("", "MMMM", "",
          {.lines = NV_TEXT_DECORATION_UNDERLINE, .thickness = 4.0f, .set_offset = true, .offset = -6.0f,
           .text_rgba = h::rgba(255, 255, 255)}, h::rgba(0, 0, 255));
      std::vector<int> ys;
      for (int y = 0; y < img.height(); ++y) {
        int r = 0;
        for (int x = 0; x < img.width(); ++x) r += is_red(img.pixelColor(x, y));
        if (r > 6) ys.push_back(y);
      }
      NV_CHECK(ys.size() == 4u);
      const int mid = ys[ys.size() / 2u];
      int white = 0, blue = 0;
      for (int x = 0; x < img.width(); ++x) white += is_white(img.pixelColor(x, mid));
      for (int y = 0; y < img.height(); ++y)
        for (int x = 0; x < img.width(); ++x) blue += is_blue(img.pixelColor(x, y));
      NV_CHECK(blue > 20 && white > 8);
    } else if (c[0] == "double_zero_hairline") {
      const std::vector<int> ys = red_rows({.style = NV_TEXT_DECORATION_STYLE_DOUBLE, .thickness = 0.0f, .set_offset = true, .offset = 4.0f});
      NV_CHECK(ys.size() == 2u && ys[1] - ys[0] >= 2);
    } else if (c[0] == "offset_keeps_strike_solid") {
      const uint32_t both = NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_LINE_THROUGH;
      const QImage a = render_runs("", "MMMM", "", {.lines = both, .colored = false, .text_rgba = h::rgba(0, 0, 0)});
      const QImage b = render_runs("", "MMMM", "", {.lines = both, .set_offset = true, .offset = 8.0f, .colored = false, .text_rgba = h::rgba(0, 0, 0)});
      // Strike band sits in the middle of the glyphs (above baseline) and stays identical when only underline offset changes.
      int diff_strike = 0;
      for (int y = 20; y < 38; ++y)
        for (int x = 0; x < a.width(); ++x) diff_strike += (a.pixelColor(x, y) != b.pixelColor(x, y));
      NV_CHECK(diff_strike == 0);
    }
  }
}

void test_elided_line_keeps_strike_and_background() {
  auto render_elided = [](uint32_t lines) {
    const std::string_view phrase = "I I I I I I I I I I";
    NvTextRun run = h::make_text_run(0u, static_cast<uint32_t>(phrase.size()), 20.0f, 400u);
    run.color = h::rgba(0, 0, 0);
    run.background = h::rgba(0, 0, 255);
    run.text_decoration = static_cast<uint8_t>(lines);
    run.text_decoration_style = NV_TEXT_DECORATION_STYLE_SOLID;
    run.text_decoration_set = NV_TEXT_DECORATION_SET_OFFSET;
    run.text_underline_offset = 4.0f;
    NvTextParagraphView para = h::make_single_run_paragraph(phrase, &run);
    para.max_lines = 1u;

    QString text;
    QList<QTextLayout::FormatRange> formats;
    build_paragraph_formats(para, true, text, formats);
    QtTextStyle style = text_style(para, run);
    style.color = QColor(0, 0, 0);

    QImage img(180, 90, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::white);
    QPainter p(&img);
    TextLayoutCache cache;
    cache.paint(text, style, 65.0, &p, QPointF(10.0, 20.0), formats);
    p.end();
    return img;
  };
  const QImage both = render_elided(NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_LINE_THROUGH);
  const QImage ul_only = render_elided(NV_TEXT_DECORATION_UNDERLINE);
  int blue = 0, past_width = 0, ul_dark = 0;
  int peak_mid_both = 0, peak_mid_ul = 0;
  for (int y = 0; y < both.height(); ++y) {
    int row_both = 0, row_ul = 0;
    for (int x = 0; x < both.width(); ++x) {
      const QColor c = both.pixelColor(x, y);
      blue += is_blue(c);
      if (x >= 90 && (is_blue(c) || is_dark(c))) ++past_width;
      if (y >= 22 && y <= 38) {
        row_both += is_dark(c);
        row_ul += is_dark(ul_only.pixelColor(x, y));
      } else if (y >= 40 && y <= 58) {
        ul_dark += is_dark(c);
      }
    }
    if (row_both > peak_mid_both) peak_mid_both = row_both;
    if (row_ul > peak_mid_ul) peak_mid_ul = row_ul;
  }
  NV_CHECK(past_width == 0);
  NV_CHECK(blue > 200);
  NV_CHECK(ul_dark > 20);
  NV_CHECK(peak_mid_both >= peak_mid_ul + 15);
}

void test_automatic_styled_decorations_paint_behind_glyphs() {
  auto render_emoji = [](uint32_t lines, uint32_t style, bool multi_run_bg, float font_sz = 48.0f,
                         float shift = 0.0f) {
    const std::string_view emoji = "\xF0\x9F\x9F\xA6\xF0\x9F\x9F\xA6";  // "🟦🟦"
    QImage img(180, 110, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::white);
    QPainter p(&img);
    TextLayoutCache cache;
    if (!multi_run_bg && shift == 0.0f) {
      h::TextStyle st;
      st.font_size = font_sz;
      st.color = h::rgba(255, 0, 0);
      st.text_decoration = static_cast<uint8_t>(lines);
      st.text_decoration_style = static_cast<uint8_t>(style);
      const QtTextStyle qst = text_style(st);
      cache.paint(display_text(emoji), qst, 160.0, &p, QPointF(10.0, 16.0));
    } else {
      NvTextRun run = h::make_text_run(0u, static_cast<uint32_t>(emoji.size()), font_sz, 400u);
      run.color = h::rgba(255, 0, 0);
      run.background = multi_run_bg ? h::rgba(0, 200, 0) : 0u;
      run.baseline_shift = shift;
      run.text_decoration = static_cast<uint8_t>(lines);
      run.text_decoration_style = static_cast<uint8_t>(style);
      NvTextParagraphView para = h::make_single_run_paragraph(emoji, &run);
      QString text;
      QList<QTextLayout::FormatRange> formats;
      build_paragraph_formats(para, true, text, formats);
      QtTextStyle qst = text_style(para, run);
      qst.color = QColor(255, 0, 0);
      cache.paint(text, qst, 160.0, &p, QPointF(10.0, 16.0), formats);
    }
    p.end();
    return img;
  };
  auto count_px = [](const QImage& img) {
    struct C { int blue = 0, red = 0, green = 0; } c;
    for (int y = 0; y < img.height(); ++y) {
      for (int x = 0; x < img.width(); ++x) {
        const QColor px = img.pixelColor(x, y);
        if (px.blue() > 150 && px.red() < 120 && px.alpha() > 200) ++c.blue;
        if (is_red(px)) ++c.red;
        if (px.green() > 150 && px.red() < 90 && px.blue() < 90 && px.alpha() > 200) ++c.green;
      }
    }
    return c;
  };
  const auto plain = count_px(render_emoji(0u, NV_TEXT_DECORATION_STYLE_SOLID, false));
  NV_CHECK(plain.blue > 2000 && plain.red == 0);
  // Automatic wavy overline (no custom color/thickness/offset) overlaps top of 48px emoji and must paint BEHIND glyphs.
  const auto wavy_ol = count_px(render_emoji(NV_TEXT_DECORATION_OVERLINE, NV_TEXT_DECORATION_STYLE_WAVY, false));
  NV_CHECK(wavy_ol.red > 10);
  NV_CHECK(wavy_ol.blue >= plain.blue - 4);
  // Multi-run with inline background + automatic wavy overline: bg -> overline -> glyphs.
  const auto bg_ol = count_px(render_emoji(NV_TEXT_DECORATION_OVERLINE, NV_TEXT_DECORATION_STYLE_WAVY, true));
  NV_CHECK(bg_ol.green > 50 && bg_ol.red > 10 && bg_ol.blue >= plain.blue - 4);
  // Automatic wavy line-through MUST paint ABOVE the emoji glyphs, reducing blue glyph pixels.
  const auto wavy_lt = count_px(render_emoji(NV_TEXT_DECORATION_LINE_THROUGH, NV_TEXT_DECORATION_STYLE_WAVY, false));
  NV_CHECK(wavy_lt.blue < plain.blue - 100);
  // Baseline-shifted run (`draw_line_with_shifts`) with automatic wavy overline must also paint BEHIND glyphs.
  const auto shift_plain = count_px(render_emoji(0u, NV_TEXT_DECORATION_STYLE_SOLID, false, 48.0f, 4.0f));
  const auto shift_ol = count_px(render_emoji(NV_TEXT_DECORATION_OVERLINE, NV_TEXT_DECORATION_STYLE_WAVY, false, 48.0f, 4.0f));
  NV_CHECK(shift_ol.red > 10 && shift_ol.blue >= shift_plain.blue - 4);
}

}  // namespace

void nv_test_qt_text_lines() {
  test_color_thickness_and_offset();
  test_styles_and_line_through();
  test_negative_offset_behind_glyphs_and_line_through_above();
  test_nested_link_and_wrapped_lines();
  test_shared_cases_bidi_bg_hairline_and_offset();
  test_elided_line_keeps_strike_and_background();
  test_automatic_styled_decorations_paint_behind_glyphs();
}
