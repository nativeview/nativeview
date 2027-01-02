// Color, thickness and offset of lines of text on the GTK host, in the pixels of a label's snapshot.
#include "../helpers.hpp"
#include <nv/gtk/internal.hpp>

#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <memory>
#include <sstream>
#include <string>
#include <string_view>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

constexpr uint32_t kFrame = 2u;
constexpr uint32_t kText = 3u;
constexpr uint32_t kSpanA = 4u;
constexpr uint32_t kSpanB = 5u;

void size_node(h::Nv02Writer& w, uint32_t id, float width, float height) {
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(width));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(height));
}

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

struct Pixels {
  int w = 0, h = 0;
  std::vector<uint32_t> argb;
  uint32_t at(int x, int y) const { return argb[static_cast<size_t>(y * w + x)]; }
};

Pixels snapshot_frame(ScriptedApp&) {
  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 300, 200);
  spin();
  GtkWidget* frame = host.widget_for_node_id(kFrame);
  NV_CHECK(frame != nullptr);
  const int fw = gtk_widget_get_width(frame), fh = gtk_widget_get_height(frame);
  GdkPaintable* paintable = gtk_widget_paintable_new(frame);
  GtkSnapshot* snapshot = gtk_snapshot_new();
  gdk_paintable_snapshot(paintable, snapshot, fw, fh);
  GskRenderNode* node = gtk_snapshot_free_to_node(snapshot);
  NV_CHECK(node != nullptr);
  cairo_surface_t* surface = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, fw, fh);
  cairo_t* cr = cairo_create(surface);
  gsk_render_node_draw(node, cr);
  cairo_destroy(cr);
  cairo_surface_flush(surface);
  const unsigned char* data = cairo_image_surface_get_data(surface);
  const int stride = cairo_image_surface_get_stride(surface);
  Pixels px{fw, fh, std::vector<uint32_t>(static_cast<size_t>(fw * fh))};
  for (int y = 0; y < fh; ++y) {
    const auto* row = reinterpret_cast<const uint32_t*>(data + y * stride);
    for (int x = 0; x < fw; ++x) px.argb[static_cast<size_t>(y * fw + x)] = row[x];
  }
  cairo_surface_destroy(surface);
  gsk_render_node_unref(node);
  g_object_unref(paintable);
  gtk_window_destroy(GTK_WINDOW(window));
  spin();
  return px;
}

bool is_red(uint32_t c) { return ((c >> 16u) & 0xFFu) > 200u && ((c >> 8u) & 0xFFu) < 90u && (c & 0xFFu) < 90u; }
bool is_blue(uint32_t c) { return (c & 0xFFu) > 200u && ((c >> 8u) & 0xFFu) < 90u && ((c >> 16u) & 0xFFu) < 90u; }
bool is_white(uint32_t c) { return ((c >> 16u) & 0xFFu) > 200u && ((c >> 8u) & 0xFFu) > 200u && (c & 0xFFu) > 200u; }
bool is_dark(uint32_t c) { return ((c >> 16u) & 0xFFu) < 60u && ((c >> 8u) & 0xFFu) < 60u && (c & 0xFFu) < 60u; }

/// Rows with more than ten red pixels.
std::vector<int> red_rows(const Line& line, std::string_view text = "nnnn", float width = 160.0f) {
  ScriptedApp app;
  write_scene(app.w, line, text, width);
  const Pixels px = snapshot_frame(app);
  std::vector<int> rows;
  for (int y = 0; y < px.h; ++y) {
    int red = 0;
    for (int x = 0; x < px.w; ++x) red += is_red(px.at(x, y));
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
  // Negative offset moves underline up into the glyphs and paints BEHIND them; line-through paints ABOVE them.
  auto render_case = [](const Line& line) {
    ScriptedApp app;
    write_scene(app.w, line, "MMMM");
    return snapshot_frame(app);
  };
  const Pixels ul = render_case({.lines = NV_TEXT_DECORATION_UNDERLINE, .thickness = 4.0f, .set_offset = true, .offset = -9.0f});
  const Pixels lt = render_case({.lines = NV_TEXT_DECORATION_LINE_THROUGH, .thickness = 4.0f});
  auto band_counts = [](const Pixels& px) {
    int best_y = -1, best_red = 0;
    for (int y = 0; y < px.h; ++y) {
      int r = 0;
      for (int x = 0; x < px.w; ++x) r += is_red(px.at(x, y));
      if (r > best_red) { best_red = r; best_y = y; }
    }
    int dark = 0;
    if (best_y >= 0) {
      for (int x = 0; x < px.w; ++x) dark += is_dark(px.at(x, best_y));
    }
    return std::pair{best_red, dark};
  };
  const auto [ul_red, ul_dark] = band_counts(ul);
  const auto [lt_red, lt_dark] = band_counts(lt);
  NV_CHECK(ul_red > 10 && ul_dark > 10);  // underline visible in gaps, glyphs stay black in front
  NV_CHECK(lt_red > ul_red && lt_dark == 0);  // line-through paints solid red across every glyph
}

void test_nested_link_and_wrapped_lines() {
  const std::vector<int> rows = red_rows({.thickness = 2.0f, .set_offset = true, .offset = 3.0f}, "nnnn nnnn", 60.0f);
  NV_CHECK(rows.size() == 4u && rows[2] - rows[1] > 10);

  // Nested span with its own blue underline inside red-underlined text.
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
  const Pixels px = snapshot_frame(app);
  int red = 0, blue = 0;
  for (uint32_t c : px.argb) { red += is_red(c); blue += is_blue(c); }
  NV_CHECK(red > 30 && blue > 20);
}

void test_shared_cases_bidi_bg_hairline_and_offset() {
  std::string path = __FILE__;
  const size_t cut = path.find("/hosts/gtk-shell/");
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

  auto x_spans = [](const Pixels& px, int y0, int y1) {
    std::vector<bool> col(static_cast<size_t>(px.w), false);
    for (int x = 0; x < px.w; ++x)
      for (int y = y0; y <= y1; ++y)
        if (is_red(px.at(x, y))) { col[static_cast<size_t>(x)] = true; break; }
    std::vector<std::pair<int, int>> out;
    for (int x = 0; x < px.w; ++x) {
      if (!col[static_cast<size_t>(x)]) continue;
      int e = x + 1;
      while (e < px.w && col[static_cast<size_t>(e)]) ++e;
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
    return snapshot_frame(app);
  };

  for (const auto& c : cases) {
    if (c[0] == "bidi_single_rtl" || c[0] == "bidi_split_prefix") {
      const Pixels px = render_runs(c[1], c[2], c[3], {.thickness = 3.0f, .set_offset = true, .offset = 3.0f});
      std::vector<int> ys;
      for (int y = 0; y < px.h; ++y) {
        int r = 0;
        for (int x = 0; x < px.w; ++x) r += is_red(px.at(x, y));
        if (r >= 2) ys.push_back(y);
      }
      NV_CHECK(!ys.empty());
      const auto xs = x_spans(px, ys.front(), ys.back());
      if (static_cast<int>(xs.size()) != std::stoi(c[11])) {
        std::fprintf(stderr, "gtk %s: got %zu intervals (expected %s):", c[0].c_str(), xs.size(), c[11].c_str());
        for (const auto& sp : xs) std::fprintf(stderr, " [%d,%d)", sp.first, sp.second);
        std::fprintf(stderr, " ys=[%d..%d]\n", ys.front(), ys.back());
      }
      NV_CHECK(static_cast<int>(xs.size()) == std::stoi(c[11]));
      if (c[0] == "bidi_single_rtl" && xs.size() == 1u) NV_CHECK(xs[0].first >= 30);
      if (c[0] == "bidi_split_prefix" && xs.size() == 2u) NV_CHECK(xs[1].first - xs[0].second >= 6);
    } else if (c[0] == "bg_z_order") {
      const Pixels px = render_runs("", "MMMM", "",
          {.lines = NV_TEXT_DECORATION_UNDERLINE, .thickness = 4.0f, .set_offset = true, .offset = -6.0f,
           .text_rgba = h::rgba(255, 255, 255)}, h::rgba(0, 0, 255));
      std::vector<int> ys;
      for (int y = 0; y < px.h; ++y) {
        int r = 0;
        for (int x = 0; x < px.w; ++x) r += is_red(px.at(x, y));
        if (r > 6) ys.push_back(y);
      }
      NV_CHECK(ys.size() == 4u);
      const int mid = ys[ys.size() / 2u];
      int white = 0, blue = 0;
      for (int x = 0; x < px.w; ++x) white += is_white(px.at(x, mid));
      for (uint32_t p : px.argb) blue += is_blue(p);
      NV_CHECK(blue > 20 && white > 8);
    } else if (c[0] == "double_zero_hairline") {
      const std::vector<int> ys = red_rows({.style = NV_TEXT_DECORATION_STYLE_DOUBLE, .thickness = 0.0f, .set_offset = true, .offset = 4.0f});
      NV_CHECK(ys.size() == 2u && ys[1] - ys[0] >= 2);
    } else if (c[0] == "offset_keeps_strike_solid") {
      NvTextRun r{};
      r.text_decoration = NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_LINE_THROUGH;
      r.text_decoration_style = NV_TEXT_DECORATION_STYLE_SOLID;
      r.text_decoration_set = NV_TEXT_DECORATION_SET_OFFSET;
      r.text_underline_offset = 3.0f;
      NV_CHECK(gtk_internal::custom_lines_for(r) == NV_TEXT_DECORATION_UNDERLINE);
    }
  }
}

void test_cached_intervals_no_duplicate_pango_ranges() {
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kFrame);
  size_node(w, kFrame, 240.0f, 120.0f);
  w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(20.0f));
  text_node(w, kText, "");
  w.set(kText, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(200.0f));
  w.set(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(255, 255, 255));
  w.set_f32(kText, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 20.0f);
  text_node(w, kSpanA, "MMMM");
  w.set(kSpanA, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  w.set(kSpanA, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION,
        NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_LINE_THROUGH);
  w.set(kSpanA, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_STYLE, NV_TEXT_DECORATION_STYLE_SOLID);
  w.set(kSpanA, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_COLOR, h::rgba(255, 0, 0));
  w.set(kSpanA, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_THICKNESS, h::length_points(3.0f));
  w.set(kSpanA, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_UNDERLINE_OFFSET, h::length_points(-12.0f));
  const uint32_t spans[] = {kSpanA};
  w.set_children(kText, spans);
  const uint32_t fk[] = {kText};
  w.set_children(kFrame, fk);
  const uint32_t rk[] = {kFrame};
  w.set_children(1u, rk);

  gtk_internal::reset_text_lines_pango_range_calls();
  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 300, 200);
  spin();
  GtkWidget* frame = host.widget_for_node_id(kFrame);
  GtkWidget* label = host.widget_for_node_id(kText);
  NV_CHECK(frame != nullptr && label != nullptr);
  const int fw = gtk_widget_get_width(frame), fh = gtk_widget_get_height(frame);
  auto capture = [&]() {
    GtkSnapshot* snapshot = gtk_snapshot_new();
    GTK_WIDGET_GET_CLASS(frame)->snapshot(frame, snapshot);
    GskRenderNode* node = gtk_snapshot_free_to_node(snapshot);
    NV_CHECK(node != nullptr);
    cairo_surface_t* surface = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, fw, fh);
    cairo_t* cr = cairo_create(surface);
    gsk_render_node_draw(node, cr);
    cairo_destroy(cr);
    cairo_surface_flush(surface);
    const unsigned char* data = cairo_image_surface_get_data(surface);
    const int stride = cairo_image_surface_get_stride(surface);
    Pixels px{fw, fh, std::vector<uint32_t>(static_cast<size_t>(fw * fh))};
    for (int y = 0; y < fh; ++y) {
      const auto* row = reinterpret_cast<const uint32_t*>(data + y * stride);
      for (int x = 0; x < fw; ++x) px.argb[static_cast<size_t>(y * fw + x)] = row[x];
    }
    cairo_surface_destroy(surface);
    gsk_render_node_unref(node);
    return px;
  };
  // Initial layout + snapshot builds cached visual intervals in a single Pango range fetch (not 3).
  const Pixels px1 = capture();
  const uint64_t cold_calls = gtk_internal::text_lines_pango_range_calls();
  // Steady-state repaint with unchanged layout must fetch zero Pango ranges.
  gtk_internal::reset_text_lines_pango_range_calls();
  const Pixels px2 = capture();
  const uint64_t steady_calls = gtk_internal::text_lines_pango_range_calls();
  gtk_window_destroy(GTK_WINDOW(window));
  spin();
  NV_CHECK(px1.argb == px2.argb);
  NV_CHECK(cold_calls == 1u);
  NV_CHECK(steady_calls == 0u);
}

}  // namespace

void nv_test_gtk_text_lines() {
  test_color_thickness_and_offset();
  test_styles_and_line_through();
  test_negative_offset_behind_glyphs_and_line_through_above();
  test_nested_link_and_wrapped_lines();
  test_shared_cases_bidi_bg_hairline_and_offset();
  test_cached_intervals_no_duplicate_pango_ranges();
}
