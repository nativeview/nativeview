// `nv/host/text_lines.hpp`: where a host draws the lines of `text-decoration` itself.
#include <cmath>
#include <vector>

#include "../check.h"
#include "nv/host/text_lines.hpp"
#include "nv/host/text_style.hpp"

namespace {

using namespace nv::host;

constexpr uint8_t kAll = NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_OVERLINE | NV_TEXT_DECORATION_LINE_THROUGH;
constexpr uint8_t kThick = NV_TEXT_DECORATION_SET_THICKNESS, kOffset = NV_TEXT_DECORATION_SET_OFFSET;

bool near(float a, float b) { return std::fabs(a - b) < 1e-3f; }

TextLines lines(uint8_t which, uint8_t set, float thickness, float offset, uint8_t style = NV_TEXT_DECORATION_STYLE_SOLID) {
  return TextLines{which, style, set, 0xFF0000FFu, thickness, offset, 18.0f};
}

void test_values_of_a_run() {
  NvTextRun r{};
  r.color = 0xFF112233u;
  r.font_size = 18.0f;
  r.text_decoration = NV_TEXT_DECORATION_UNDERLINE;
  CHECK(!TextLines::of(r).own() && TextLines::of(r).rgba == 0xFF112233u);  // the color of the text
  r.text_decoration_set = NV_TEXT_DECORATION_SET_COLOR;
  r.text_decoration_color = 0x80FF0000u;
  CHECK(TextLines::of(r).own() && TextLines::of(r).rgba == 0x80FF0000u);
  // An underline offset alone claims only underline, never line-through or overline.
  r.text_decoration = NV_TEXT_DECORATION_LINE_THROUGH;
  r.text_decoration_set = NV_TEXT_DECORATION_SET_OFFSET;
  r.text_underline_offset = 4.0f;
  CHECK(!TextLines::of(r).own() && TextLines::of(r).custom_lines() == 0u);
  r.text_decoration = NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_LINE_THROUGH;
  CHECK(TextLines::of(r).custom_lines() == NV_TEXT_DECORATION_UNDERLINE);
  r.text_decoration = NV_TEXT_DECORATION_UNDERLINE;
  CHECK(TextLines::of(r).own() && TextLines::of(r).custom_lines() == NV_TEXT_DECORATION_UNDERLINE);
  r.text_decoration = 0u;
  CHECK(!TextLines::of(r).own() && TextLines::of(r).custom_lines() == 0u);  // no line, nothing to draw

  // Double line of zero thickness keeps a >= 1px gap at 1x and 2x.
  for (const float pixel : {1.0f, 0.5f}) {
    const TextLineStroke s = place_text_line(lines(NV_TEXT_DECORATION_UNDERLINE, kThick | kOffset, 0.0f, 4.0f,
                                                   NV_TEXT_DECORATION_STYLE_DOUBLE),
                                             NV_TEXT_DECORATION_UNDERLINE, -16.0f, pixel);
    CHECK(near(s.thickness, pixel) && (s.pitch - s.thickness) >= 0.99f);
  }

  // VisualIntervals sorts out-of-order BiDi glyph spans and merges adjacent pieces while keeping gaps.
  VisualIntervals iv;
  iv.add(50.0f, 58.0f);
  iv.add(0.0f, 18.0f);
  iv.add(18.2f, 38.0f);
  iv.add(58.0f, 50.0f);  // reversed RTL span
  iv.add(10.0f, 10.0f);  // empty ignored
  iv.sort_and_merge();
  CHECK(iv.items.size() == 2u);
  CHECK(near(iv.items[0].x0, 0.0f) && near(iv.items[0].x1, 38.0f));
  CHECK(near(iv.items[1].x0, 50.0f) && near(iv.items[1].x1, 58.0f));
}

void test_places() {
  const uint8_t under = NV_TEXT_DECORATION_UNDERLINE;
  const auto top = [](const TextLineStroke& s) { return s.center - s.thickness * 0.5f; };
  const auto bottom = [](const TextLineStroke& s) { return s.center + s.thickness * 0.5f; };
  const TextLineStroke a = place_text_line(lines(under, kThick | kOffset, 2.0f, 4.0f), under, -16.0f, 0.5f);
  CHECK(near(a.thickness, 2.0f) && near(top(a), 4.0f));  // the offset is the upper edge
  CHECK(near(top(place_text_line(lines(under, kThick | kOffset, 2.0f, -4.0f), under, -16.0f, 0.5f)), -4.0f));
  CHECK(near(place_text_line(lines(under, kThick, 0.0f, 0.0f), under, -16.0f, 0.5f).thickness, 0.5f));  // one device pixel
  // A thicker underline grows down, an overline up, and a line-through both ways.
  const TextLineStroke plain = place_text_line(lines(kAll, 0u, 0.0f, 0.0f), under, -16.0f, 1.0f);
  CHECK(near(top(place_text_line(lines(kAll, kThick, 5.0f, 0.0f), under, -16.0f, 1.0f)), top(plain)));
  const uint8_t over = NV_TEXT_DECORATION_OVERLINE, through = NV_TEXT_DECORATION_LINE_THROUGH;
  CHECK(near(bottom(place_text_line(lines(kAll, kThick, 5.0f, 0.0f), over, -16.0f, 1.0f)),
             bottom(place_text_line(lines(kAll, 0u, 0.0f, 0.0f), over, -16.0f, 1.0f))));
  CHECK(near(place_text_line(lines(kAll, kThick | kOffset, 5.0f, 9.0f), through, -16.0f, 1.0f).center,
             place_text_line(lines(kAll, 0u, 0.0f, 0.0f), through, -16.0f, 1.0f).center));
  // Double line-through ignores underline offset completely.
  const TextLineStroke dbl_auto = place_text_line(lines(through, 0u, 0.0f, 0.0f, NV_TEXT_DECORATION_STYLE_DOUBLE), through, -16.0f, 1.0f);
  const TextLineStroke dbl_off = place_text_line(lines(through, kOffset, 0.0f, 3.0f, NV_TEXT_DECORATION_STYLE_DOUBLE), through, -16.0f, 1.0f);
  CHECK(near(dbl_auto.center, dbl_off.center) && near(dbl_auto.thickness, dbl_off.thickness) && near(dbl_auto.pitch, dbl_off.pitch));
}

void test_rules() {
  std::vector<float> at;
  const auto record = [&at](float y, const TextLineStroke&) { at.push_back(y); };
  for_each_text_rule(lines(NV_TEXT_DECORATION_UNDERLINE, kThick | kOffset, 2.0f, 4.0f, NV_TEXT_DECORATION_STYLE_DOUBLE), -16.0f, 1.0f, record);
  CHECK(at.size() == 2u && near(at[0], 5.0f) && near(at[1], 8.0f));  // one point between two lines
  at.clear();
  for_each_text_rule(lines(kAll, 0u, 0.0f, 0.0f), -16.0f, 1.0f, record);
  CHECK(at.size() == 3u);
  at.clear();
  for_each_text_rule(lines(0u, kThick, 4.0f, 0.0f), -16.0f, 1.0f, record);
  CHECK(at.empty());
}

void test_reach_covers_every_rule() {
  for (const uint8_t style : {uint8_t{NV_TEXT_DECORATION_STYLE_SOLID}, uint8_t{NV_TEXT_DECORATION_STYLE_DOUBLE},
                              uint8_t{NV_TEXT_DECORATION_STYLE_WAVY}}) {
    for (const float thickness : {0.0f, 1.0f, 12.0f}) {
      for (const float offset : {-20.0f, 0.0f, 30.0f}) {
        const TextLines t = lines(kAll, kThick | kOffset, thickness, offset, static_cast<uint8_t>(style));
        for_each_text_rule(t, -18.0f, 1.0f, [&](float y, const TextLineStroke& s) {
          const float half = s.thickness * 0.5f + (style == NV_TEXT_DECORATION_STYLE_WAVY ? s.wave_amplitude * 0.5f : 0.0f);
          CHECK(y + half <= t.reach() && y - half >= -t.reach() - 18.0f);
        });
      }
    }
  }
}

}  // namespace

int main() {
  test_values_of_a_run();
  test_places();
  test_rules();
  test_reach_covers_every_rule();
  return 0;
}
