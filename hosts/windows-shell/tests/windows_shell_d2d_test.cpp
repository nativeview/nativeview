// Windows-only suite: DirectWrite measurement, Direct2D pixels (flat draw lists, canvas &
// foreground paint components, rounded clips, borders, shadows, text), the per-target paint cache
// (WIC images: data / file / bytes; UNC and remote hosts refused), and headless BMP screenshots.
#include "windows_d2d_offscreen.hpp"

#include "nv_host_modules.generated.h"

#include <nv/canvas/canvas.hpp>
#include <nv/canvas/draw_list_encoder.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/host/demo_counter_app.hpp>
#include <nv/image/image_source.hpp>
#if NV_MOD_IMAGE
#include <nv/assets/nv_asset_file.hpp>
#endif

#if NV_MOD_IMAGE
#include <wincodec.h>
#include <wincrypt.h>
#include <wrl/client.h>
#endif

#include <cmath>
#include <filesystem>
#include <limits>
#include <fstream>
#include <iterator>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
using namespace nv::canvas;
namespace h = nv::host;

constexpr std::string_view kPng1x1 =
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X2dIAAAAASUVORK5CYII=";

struct DwMeasureSpec {
  std::string_view font_family{};
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  uint8_t font_style = NV_FONT_STYLE_NORMAL;
  float letter_spacing = 0.0f;
  float line_height = 0.0f;
  uint8_t line_height_unit = NV_LINE_HEIGHT_AUTO;
  uint8_t white_space = NV_WHITE_SPACE_NORMAL;
  uint8_t word_break = NV_WORD_BREAK_NORMAL;
  uint8_t overflow_wrap = NV_OVERFLOW_WRAP_NORMAL;
  uint32_t max_lines = 0u;
};

NvIntrinsicSize dw_measure(const DirectWriteTextMeasurer& m, std::string_view sv, const DwMeasureSpec& spec, float max_w) {
  NvTextRun run = nv::host::make_text_run(0u, static_cast<uint32_t>(sv.size()), spec.font_size, spec.font_weight);
  run.font_style = spec.font_style;
  run.letter_spacing = spec.letter_spacing;
  run.line_height = spec.line_height;
  run.line_height_unit = spec.line_height_unit;
  run.font_family_len = static_cast<uint32_t>(spec.font_family.size());
  NvTextParagraphView pv = nv::host::make_single_run_paragraph(sv, &run, spec.font_family);
  pv.white_space = spec.white_space;
  pv.word_break = spec.word_break;
  pv.overflow_wrap = spec.overflow_wrap;
  pv.max_lines = spec.max_lines;
  return m.measure_paragraph(pv, max_w);
}

void test_directwrite_measurer() {
  constexpr float kInf = std::numeric_limits<float>::infinity();
  DirectWriteTextMeasurer m;
  NV_CHECK(m.valid());
  const DwMeasureSpec base{};
  DwMeasureSpec s32 = base;
  s32.font_size = 32.0f;
  DwMeasureSpec sbold = base;
  sbold.font_weight = 800u;
  DwMeasureSpec shuge = base;
  shuge.font_size = 1.0e30f;
  const NvIntrinsicSize regular = dw_measure(m, "Hello NV", base, kInf);
  const NvIntrinsicSize big = dw_measure(m, "Hello NV", s32, kInf);
  const NvIntrinsicSize bold = dw_measure(m, "Hello NV", sbold, kInf);
  const NvIntrinsicSize wrapped = dw_measure(m, "Hello NV wrapping text", base, 40.0f);
  NV_CHECK(regular.width > 0.0f && regular.height > 0.0f);
  NV_CHECK(big.width > regular.width * 1.5f && big.height > regular.height);
  NV_CHECK(bold.width >= regular.width);
  NV_CHECK(wrapped.width <= 40.0f && wrapped.height > regular.height * 1.5f);
  NV_CHECK(dw_measure(m, "", base, kInf).width == 0.0f);
  NV_CHECK(dw_measure(m, "x", shuge, 1.0e30f).width > 0.0f);  // huge sizes clamp, never overflow
  float w = 0.0f, ht = 0.0f;
  const std::string_view text = "\xC3\xA9t\xC3\xA9";  // UTF-8 through the C trampoline
  NvTextRun tr = nv::host::make_text_run(0u, static_cast<uint32_t>(text.size()), 16.0f, 400u);
  NvTextParagraphView tpv = nv::host::make_single_run_paragraph(text, &tr);
  DirectWriteTextMeasurer::measure_trampoline(&m, &tpv, kInf, &w, &ht);
  NV_CHECK(w > 0.0f && ht > 0.0f);

  // The node's typography reaches DirectWrite exactly as the painter applies it.
  constexpr std::string_view kNarrow = "iiiiiiiiiiiiiiii";
  DwMeasureSpec mono = base;
  mono.font_family = "NoSuchFontNv, monospace";  // first installed: Consolas
  NV_CHECK(dw_measure(m, kNarrow, mono, kInf).width > dw_measure(m, kNarrow, base, kInf).width * 1.5f);
  DwMeasureSpec spaced = base;
  spaced.letter_spacing = 3.0f;
  NV_CHECK(dw_measure(m, kNarrow, spaced, kInf).width > dw_measure(m, kNarrow, base, kInf).width + 30.0f);
  const std::string_view sentence = "Hello wrapping text that is long";
  const NvIntrinsicSize one_line = dw_measure(m, sentence, base, kInf);
  DwMeasureSpec nowrap = base;
  nowrap.white_space = NV_WHITE_SPACE_NO_WRAP;
  NV_CHECK(dw_measure(m, sentence, nowrap, 60.0f).height == one_line.height);
  const NvIntrinsicSize min_content = dw_measure(m, sentence, base, 0.0f);
  NV_CHECK(min_content.width > 0.0f && min_content.width < one_line.width && min_content.height > one_line.height);
  constexpr std::string_view kPhrase = "considerably long";
  const float full_w = dw_measure(m, kPhrase, base, kInf).width;
  const float word_w = dw_measure(m, "considerably", base, kInf).width;
  const float word_h = dw_measure(m, "considerably", base, kInf).height;
  const NvIntrinsicSize mc_word = dw_measure(m, kPhrase, base, 0.0f);
  DwMeasureSpec break_word = base;
  break_word.overflow_wrap = NV_OVERFLOW_WRAP_BREAK_WORD;
  const NvIntrinsicSize mc_break_word = dw_measure(m, kPhrase, break_word, 0.0f);
  DwMeasureSpec word_break_word = base;
  word_break_word.word_break = NV_WORD_BREAK_BREAK_WORD;
  const NvIntrinsicSize mc_wb_word = dw_measure(m, kPhrase, word_break_word, 0.0f);
  DwMeasureSpec anywhere = base;
  anywhere.overflow_wrap = NV_OVERFLOW_WRAP_ANYWHERE;
  const NvIntrinsicSize mc_anywhere = dw_measure(m, kPhrase, anywhere, 0.0f);
  DwMeasureSpec break_all = base;
  break_all.word_break = NV_WORD_BREAK_BREAK_ALL;
  const NvIntrinsicSize mc_break_all = dw_measure(m, kPhrase, break_all, 0.0f);
  DwMeasureSpec pre = base;
  pre.white_space = NV_WHITE_SPACE_PRE;
  NV_CHECK(std::fabs(mc_word.width - word_w) <= 1.0f);
  NV_CHECK(std::fabs(mc_break_word.width - word_w) <= 1.0f);
  const NvIntrinsicSize narrow_normal = dw_measure(m, "considerably", base, 30.0f);
  const NvIntrinsicSize narrow_break_word = dw_measure(m, "considerably", break_word, 30.0f);
  NV_CHECK(narrow_normal.height <= word_h + 1.0f);
  NV_CHECK(narrow_break_word.width <= 30.0f && narrow_break_word.height > word_h * 1.5f);
  NV_CHECK(mc_wb_word.width > 0.0f && mc_wb_word.width < word_w);
  NV_CHECK(mc_anywhere.width > 0.0f && mc_anywhere.width < word_w);
  NV_CHECK(mc_break_all.width > 0.0f && mc_break_all.width < word_w);
  NV_CHECK(std::fabs(dw_measure(m, kPhrase, nowrap, 0.0f).width - full_w) <= 1.0f);
  NV_CHECK(std::fabs(dw_measure(m, kPhrase, pre, 0.0f).width - full_w) <= 1.0f);
  DwMeasureSpec tall = base;
  tall.line_height = 250.0f;
  tall.line_height_unit = NV_LINE_HEIGHT_PERCENT;  // 40pt lines
  NV_CHECK(std::fabs(dw_measure(m, "a\nb", tall, kInf).height - 80.0f) <= 1.0f);
  tall.max_lines = 1u;
  NV_CHECK(std::fabs(dw_measure(m, sentence, tall, 60.0f).height - 40.0f) <= 1.0f);
  TextPaint clamped;
  clamped.max_lines = 1u;
  IDWriteTextLayout* layout = m.create_layout("one two three four five six", clamped, 40.0f, 0.0f);
  NV_CHECK(layout != nullptr && layout->GetMaxHeight() < regular.height * 1.5f);
  layout->Release();
}

#if NV_MOD_CANVAS
void test_draw_list_pixels() {
  using nv::canvas_windows::render_draw_list_to_d2d;
  const DrawPoint line[] = {{0.0f, 18.0f}, {39.0f, 18.0f}};
  DrawListEncoder e;
  e.clear(DrawColorRgba::rgb(255, 255, 255))
      .fill_rect(0.0f, 0.0f, 10.0f, 10.0f, DrawColorRgba::rgb(255, 0, 0))
      .clip_rect(20.0f, 0.0f, 10.0f, 10.0f)
      .fill_rect(15.0f, 0.0f, 20.0f, 10.0f, DrawColorRgba::rgb(0, 0, 255))
      .restore_clip()
      .fill_circle(35.0f, 5.0f, 3.0f, DrawColorRgba::rgb(0, 255, 0))
      .stroke_polyline(line, 2.0f, DrawColorRgba::rgb(0, 0, 0));
  const std::vector<uint8_t> bytes = e.finish();
  Offscreen s(40u, 20u);
  s.rt->BeginDraw();
  s.rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
  const DrawListDecodeResult res = render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), bytes);
  std::vector<uint8_t> truncated = bytes;
  truncated.resize(truncated.size() - 4u);
  NV_CHECK(render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), truncated).error ==
            DrawListError::Truncated);
  std::vector<uint8_t> unaligned = bytes;
  unaligned.pop_back();
  NV_CHECK(render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), unaligned).error ==
            DrawListError::Unaligned);
  DrawListEncoder unbalanced;
  unbalanced.clip_rect(0.0f, 0.0f, 1.0f, 1.0f);
  NV_CHECK(render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), unbalanced.finish()).ok());
  NV_CHECK(SUCCEEDED(s.rt->EndDraw()));  // a leaked clip would fail EndDraw
  NV_CHECK(res.ok() && res.ops_decoded == 7u);
  NV_CHECK(s.pixel(5, 5) == 0xFFFF0000u);    // red rect
  NV_CHECK(s.pixel(17, 5) == 0xFFFFFFFFu);   // blue clipped away
  NV_CHECK(s.pixel(25, 5) == 0xFF0000FFu);   // blue inside the clip
  NV_CHECK(s.pixel(35, 5) == 0xFF00FF00u);   // circle centre
  NV_CHECK(s.pixel(20, 18) == 0xFF000000u);  // polyline

  // 66 nested clips + 2 restores: overflow absorbs clips #65/#66 so clip #64 stays active.
  DrawListEncoder deep;
  deep.clear(DrawColorRgba::rgb(0, 0, 0));
  for (uint32_t i = 0u; i < kMaxClipDepth - 1u; ++i) deep.clip_rect(0.0f, 0.0f, 40.0f, 20.0f);
  deep.clip_rect(0.0f, 0.0f, 10.0f, 10.0f)
      .clip_rect(0.0f, 0.0f, 2.0f, 2.0f)
      .clip_rect(0.0f, 0.0f, 1.0f, 1.0f)
      .restore_clip()
      .restore_clip()
      .fill_rect(0.0f, 0.0f, 40.0f, 20.0f, DrawColorRgba::rgb(255, 0, 0))
      .restore_clip()
      .fill_rect(20.0f, 5.0f, 10.0f, 10.0f, DrawColorRgba::rgb(0, 0, 255));
  s.rt->BeginDraw();
  NV_CHECK(render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), deep.finish()).ok());
  NV_CHECK(SUCCEEDED(s.rt->EndDraw()));
  NV_CHECK(s.pixel(5, 5) == 0xFFFF0000u);
  NV_CHECK(s.pixel(35, 5) == 0xFF000000u);
  NV_CHECK(s.pixel(25, 10) == 0xFF0000FFu);
}
#endif

void place(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height) {
  w.create(id);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  sized(w, id, width, height);
}

/// Scene pixels through the real painter: rounded background clip, border, hard shadow, text.
void test_scene_pixels() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, 2u, 10.0f, 10.0f, 40.0f, 40.0f);  // red disc (radius = half the size)
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  w.set_f32(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f);
  place(w, 3u, 60.0f, 10.0f, 40.0f, 40.0f);  // 4pt blue border, no fill
  w.set_f32(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 4.0f);
  w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(0, 0, 255));
  place(w, 4u, 110.0f, 10.0f, 30.0f, 30.0f);  // green box with a hard black shadow 10pt below
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 255, 0));
  const h::BoxShadow shadow{0.0f, 10.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), false};
  w.define_resource(50u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&shadow, 1u)));
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 50u);
  place(w, 5u, 10.0f, 60.0f, 120.0f, 30.0f);  // text
  (void)w.set_str(5u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Hello NV");
  const uint32_t kids[] = {2u, 3u, 4u, 5u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 100.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(200u, 100u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(s.pixel(30, 30) == 0xFFFF0000u && s.pixel(12, 12) == 0xFFFFFFFFu);  // rounded: corner stays white
  NV_CHECK(s.pixel(61, 30) == 0xFF0000FFu && s.pixel(80, 30) == 0xFFFFFFFFu);  // border only
  NV_CHECK(s.pixel(125, 25) == 0xFF00FF00u && s.pixel(125, 45) == 0xFF000000u && s.pixel(125, 55) == 0xFFFFFFFFu);
  int ink = 0;  // DirectWrite drew the label
  for (UINT y = 60u; y < 90u; ++y) {
    for (UINT x = 10u; x < 130u; ++x) ink += (s.pixel(x, y) & 0xFFu) < 0x80u ? 1 : 0;
  }
  NV_CHECK(ink > 40);
  // A dirty-rect repaint leaves everything outside it untouched.
  const Rect dirty{0.0f, 0.0f, 55.0f, 55.0f};
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache, &dirty)));
  NV_CHECK(s.pixel(30, 30) == 0xFFFF0000u && s.pixel(61, 30) == 0xFF0000FFu);
}

/// Overlay scrollbar thumbs paint over the scroll content (shared slate colour) and follow the
/// offset; a container without overflow paints none.
void test_scrollbar_thumb_pixels() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  for (const uint32_t id : {2u, 4u}) {  // 2 overflows (400pt content), 4 does not
    w.create(id);
    w.attach(id, NV_TABLE_SCROLL_DESC);
    sized(w, id, 100.0f, 100.0f);
    w.create(id + 1u);
    sized(w, id + 1u, 100.0f, id == 2u ? 400.0f : 100.0f);
    w.set(id + 1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
    const uint32_t content[] = {id + 1u};
    w.set_children(id, content);
  }
  const uint32_t kids[] = {2u, 4u};
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW);
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 100.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  // Thumb at x 91..97, y 3..26.5 (track 94, thumb 23.5): slate over white keeps blue > red.
  const auto thumb = [](uint32_t p) { return p != 0xFFFFFFFFu && (p & 0xFFu) > ((p >> 16u) & 0xFFu); };
  Offscreen s(200u, 100u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(thumb(s.pixel(94, 12)) && s.pixel(94, 60) == 0xFFFFFFFFu && s.pixel(50, 12) == 0xFFFFFFFFu);
  NV_CHECK(s.pixel(194, 12) == 0xFFFFFFFFu);  // no overflow, no thumb
  NV_CHECK(host.dispatch_scroll(2u, 0.0f, 300.0f));  // thumb now at y 73.5..97
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(thumb(s.pixel(94, 85)) && s.pixel(94, 12) == 0xFFFFFFFFu);
}

/// Blurred shadows through the Direct2D effect graphs match the CSS Gaussian (sigma = blur / 2):
/// the coverage of the blurred box is the product of two erf ramps per axis. Outer shadows never
/// paint under their (transparent) box; inset shadows never paint outside theirs. A repaint from
/// the cached graphs is pixel-identical.
void test_shadow_effect_pixels() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, 2u, 30.0f, 30.0f, 60.0f, 40.0f);  // transparent box, outer blur 20
  const h::BoxShadow outer{0.0f, 0.0f, 20.0f, 0.0f, h::rgba(0, 0, 0), false};
  w.define_resource(50u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&outer, 1u)));
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 50u);
  place(w, 3u, 130.0f, 30.0f, 60.0f, 60.0f);  // inset blur 20 (beyond the outer shadow's 3 sigma)
  const h::BoxShadow inset{0.0f, 0.0f, 20.0f, 0.0f, h::rgba(0, 0, 0), true};
  w.define_resource(51u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&inset, 1u)));
  w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 51u);
  // A translucent colored hard inset shadow inside a 4pt border: 50% red over white in the
  // padding box only (Flood's color must arrive premultiplied).
  place(w, 4u, 10.0f, 90.0f, 40.0f, 24.0f);
  w.set_f32(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 4.0f);
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(0, 0, 255));
  const h::BoxShadow tint{0.0f, 0.0f, 0.0f, 100.0f, h::rgba(255, 0, 0, 128), true};
  w.define_resource(52u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&tint, 1u)));
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 52u);
  const uint32_t kids[] = {2u, 3u, 4u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 220.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(220u, 120u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  constexpr double kSigma = 10.0;
  const auto cover = [](double p, double lo, double hi) {  // a blurred [lo, hi] span at pixel center p
    const auto phi = [](double z) { return 0.5 * std::erfc(-z / (kSigma * std::sqrt(2.0))); };
    return phi(p - lo) - phi(p - hi);
  };
  const auto expect = [&](UINT x, UINT y, double alpha) {  // black shadow over white: 255 * (1 - alpha)
    const double want = 255.0 * (1.0 - alpha), got = static_cast<double>(s.pixel(x, y) & 0xFFu);
    NV_CHECK(std::abs(got - want) <= 12.0);
  };
  for (const UINT x : {2u, 10u, 20u, 25u, 29u}) {
    expect(x, 50u, cover(x + 0.5, 30.0, 90.0) * cover(50.5, 30.0, 70.0));
  }
  expect(60u, 22u, cover(60.5, 30.0, 90.0) * cover(22.5, 30.0, 70.0));  // above the box
  NV_CHECK(s.pixel(31, 31) == 0xFFFFFFFFu && s.pixel(60, 50) == 0xFFFFFFFFu);  // never under the box
  for (const UINT x : {130u, 135u, 140u, 150u, 160u}) {
    expect(x, 60u, 1.0 - cover(x + 0.5, 130.0, 190.0) * cover(60.5, 30.0, 90.0));
  }
  NV_CHECK(s.pixel(127, 60) == 0xFFFFFFFFu && s.pixel(160, 92) == 0xFFFFFFFFu);  // never outside the box
  const auto close_to = [](uint32_t px, uint32_t want) {  // per channel, +-3
    for (uint32_t shift = 0u; shift < 32u; shift += 8u) {
      if (std::abs(static_cast<int>((px >> shift) & 0xFFu) - static_cast<int>((want >> shift) & 0xFFu)) > 3) return false;
    }
    return true;
  };
  NV_CHECK(close_to(s.pixel(30, 102), 0xFFFF7F7Fu));  // 50% red over white, inside the padding box
  NV_CHECK(s.pixel(11, 102) == 0xFF0000FFu);       // the border is not shadowed
  const uint32_t edge = s.pixel(29, 50), ring = s.pixel(132, 60);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(s.pixel(29, 50) == edge && s.pixel(132, 60) == ring);  // cached graphs repaint identically
}

#if NV_MOD_IMAGE
void test_paint_cache_images() {
  Offscreen s(4u, 4u);
  nv::image_windows::D2DImageCache img_cache;
  const auto url = nv::image::ImageSource::from_url(kPng1x1);
  ID2D1Bitmap* bmp = img_cache.bitmap(s.rt, url);
  NV_CHECK(bmp != nullptr && bmp->GetSize().width == 1.0f && img_cache.bitmap(s.rt, url) == bmp);  // cached
  const auto broken = nv::image::ImageSource::from_url("data:image/png;base64,AAAA");
  NV_CHECK(img_cache.bitmap(s.rt, broken) == nullptr);
  // Remote, UNC and remote-host file URLs are never opened (no fetch, no NTLM handshake).
  for (const char* refused : {"https://example.com/a.png", "\\\\localhost\\c$\\a.png", "//localhost/c$/a.png",
                              "file://server/share/a.png", "file:////server/share/a.png"}) {
    NV_CHECK(img_cache.bitmap(s.rt, nv::image::ImageSource::from_url(refused)) == nullptr);
  }
  // The same PNG as a local file URL (percent-encoded) and as inline bytes.
  const std::string b64(kPng1x1.substr(kPng1x1.find(',') + 1u));
  DWORD len = 0u;
  NV_CHECK(::CryptStringToBinaryA(b64.c_str(), 0, CRYPT_STRING_BASE64, nullptr, &len, nullptr, nullptr));
  std::vector<uint8_t> png(len);
  NV_CHECK(::CryptStringToBinaryA(b64.c_str(), 0, CRYPT_STRING_BASE64, png.data(), &len, nullptr, nullptr));
  const ScratchDir scratch("nv_win_d2d_images");
  const std::string path = scratch.file("test image.png");
  std::ofstream(path, std::ios::binary).write(reinterpret_cast<const char*>(png.data()), static_cast<std::streamsize>(png.size()));
  std::string file_url = "file:///" + std::filesystem::path(path).generic_string();
  for (size_t at = file_url.find(' '); at != std::string::npos; at = file_url.find(' ')) file_url.replace(at, 1u, "%20");
  NV_CHECK(img_cache.bitmap(s.rt, nv::image::ImageSource::from_url(file_url)) != nullptr);
  NV_CHECK(img_cache.bitmap(s.rt, nv::image::ImageSource::from_encoded(png)) != nullptr);
  img_cache.release();
  NV_CHECK(img_cache.bitmap(s.rt, url) != nullptr);  // re-decoded after a release
  // `asset://` resolves `<exe dir>\assets` under the shared nativeview-assets path policy.
  const std::filesystem::path icons = nv::assets::default_root() / "icons";
  std::filesystem::create_directories(icons);
  std::filesystem::copy_file(path, icons / "nv win asset.png", std::filesystem::copy_options::overwrite_existing);
  NV_CHECK(img_cache.bitmap(s.rt, nv::image::ImageSource::from_url(" ASSET://icons/nv%20win%20asset.png")) != nullptr);
  for (const char* refused : {"asset://../nv%20win%20asset.png", "asset://%2e%2e/icons/nv%20win%20asset.png",
                              "asset:///C:/Windows/win.ini", "asset://C:/Windows/win.ini", "asset://icons",
                              "asset://icons/missing.png", "asset://icons%00/nv%20win%20asset.png",
                              "asset://icons\\nv%20win%20asset.png"}) {
    NV_CHECK(img_cache.bitmap(s.rt, nv::image::ImageSource::from_url(refused)) == nullptr);
  }
  img_cache.release();
  std::error_code ec;
  std::filesystem::remove(icons / "nv win asset.png", ec);
  std::filesystem::remove(icons, ec);
  std::filesystem::remove(icons.parent_path(), ec);
}

std::vector<uint8_t> encode_bgra_png(IWICImagingFactory* wic, UINT w, UINT h,
                                     const uint32_t* bgra) {
  using Microsoft::WRL::ComPtr;
  ComPtr<IStream> stream;
  NV_CHECK(SUCCEEDED(::CreateStreamOnHGlobal(nullptr, TRUE, &stream)));
  ComPtr<IWICBitmapEncoder> encoder;
  NV_CHECK(SUCCEEDED(wic->CreateEncoder(GUID_ContainerFormatPng, nullptr, &encoder)));
  NV_CHECK(SUCCEEDED(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache)));
  ComPtr<IWICBitmapFrameEncode> frame;
  NV_CHECK(SUCCEEDED(encoder->CreateNewFrame(&frame, nullptr)));
  NV_CHECK(SUCCEEDED(frame->Initialize(nullptr)));
  NV_CHECK(SUCCEEDED(frame->SetSize(w, h)));
  WICPixelFormatGUID fmt = GUID_WICPixelFormat32bppBGRA;
  NV_CHECK(SUCCEEDED(frame->SetPixelFormat(&fmt)));
  NV_CHECK(SUCCEEDED(frame->WritePixels(h, w * 4u, w * h * 4u,
                                         const_cast<BYTE*>(reinterpret_cast<const BYTE*>(bgra)))));
  NV_CHECK(SUCCEEDED(frame->Commit()));
  NV_CHECK(SUCCEEDED(encoder->Commit()));
  HGLOBAL hmem = nullptr;
  NV_CHECK(SUCCEEDED(::GetHGlobalFromStream(stream.Get(), &hmem)));
  const SIZE_T sz = ::GlobalSize(hmem);
  const void* ptr = ::GlobalLock(hmem);
  NV_CHECK(ptr != nullptr && sz > 0u);
  std::vector<uint8_t> out(static_cast<const uint8_t*>(ptr), static_cast<const uint8_t*>(ptr) + sz);
  ::GlobalUnlock(hmem);
  return out;
}

/// End-to-end `WinImagePaintComponent` D2D pixel test: fit modes, NEAREST vs LINEAR sampling,
/// premultiplied CPU tinting, rounded clip, opacity, and `render_visual_tree_to_bmp` + resume.
void test_image_scene_component_pixels() {
  Offscreen s(220u, 110u);
  const uint32_t split_px[2] = {0xFFFF0000u, 0xFF0000FFu};  // left red, right blue (BGRA)
  const uint32_t green_px[8] = {0xFF00FF00u, 0xFF00FF00u, 0xFF00FF00u, 0xFF00FF00u,
                                0xFF00FF00u, 0xFF00FF00u, 0xFF00FF00u, 0xFF00FF00u};
  const uint32_t white_px[4] = {0xFFFFFFFFu, 0xFFFFFFFFu, 0xFFFFFFFFu, 0xFFFFFFFFu};
  const auto split_png = encode_bgra_png(s.wic, 2u, 1u, split_px);
  const auto green4x2 = encode_bgra_png(s.wic, 4u, 2u, green_px);
  const auto white2x2 = encode_bgra_png(s.wic, 2u, 2u, white_px);

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.define_resource(80u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(split_png));
  w.define_resource(81u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(green4x2));
  w.define_resource(82u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(white2x2));

  auto add_img = [&](uint32_t id, float x, float y, float bw, float bh, uint32_t res, uint32_t fit,
                     uint32_t sampling) {
    place(w, id, x, y, bw, bh);
    w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, res);
    w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_FIT, fit);
    w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SAMPLING, sampling);
  };
  // Row 1: NEAREST vs LINEAR sampling on 2x1 red|blue, CONTAIN vs NONE vs FILL on 4x2 green.
  add_img(2u, 10.0f, 10.0f, 20.0f, 10.0f, 80u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  add_img(3u, 40.0f, 10.0f, 20.0f, 10.0f, 80u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_LINEAR);
  add_img(4u, 70.0f, 10.0f, 20.0f, 20.0f, 81u, NV_IMAGE_FIT_CONTAIN, NV_IMAGE_SAMPLING_NEAREST);
  add_img(5u, 100.0f, 10.0f, 20.0f, 20.0f, 81u, NV_IMAGE_FIT_NONE, NV_IMAGE_SAMPLING_NEAREST);
  add_img(6u, 130.0f, 10.0f, 20.0f, 20.0f, 81u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  add_img(7u, 160.0f, 10.0f, 20.0f, 20.0f, 81u, NV_IMAGE_FIT_SCALE_DOWN, NV_IMAGE_SAMPLING_NEAREST);
  // Row 2: CPU tint (premultiplied blue & 50% green), rounded clip, 50% opacity.
  add_img(8u, 10.0f, 50.0f, 20.0f, 20.0f, 82u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  w.set(8u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT, h::rgba(0, 0, 255, 255));
  add_img(9u, 40.0f, 50.0f, 20.0f, 20.0f, 81u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  w.set_f32(9u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 10.0f);
  add_img(10u, 70.0f, 50.0f, 20.0f, 20.0f, 82u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  w.set(10u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT, h::rgba(255, 0, 0, 255));
  w.set_f32(10u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.5f);
  add_img(11u, 100.0f, 50.0f, 20.0f, 20.0f, 82u, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  w.set(11u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT, h::rgba(0, 255, 0, 128));

  const uint32_t kids[] = {2u, 3u, 4u, 5u, 6u, 7u, 8u, 9u, 10u, 11u};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 220.0f, .height = 110.0f});
  nv::host_modules::register_component_plugins(*host_owner);
  NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host_owner->visual_tree(),
                                            host_owner->text_measurer(), s.cache)));

  // NEAREST: crisp red|blue boundary at x=19/x=20; LINEAR: blended purple across x=49/x=50.
  NV_CHECK(s.pixel(19, 15) == 0xFFFF0000u && s.pixel(20, 15) == 0xFF0000FFu);
  const uint32_t lin_l = s.pixel(49, 15), lin_r = s.pixel(50, 15);
  NV_CHECK((((lin_l >> 16u) & 0xFFu) > 20u && (lin_l & 0xFFu) > 20u) ||
            (((lin_r >> 16u) & 0xFFu) > 20u && (lin_r & 0xFFu) > 20u));
  // CONTAIN (4x2 -> 20x10 centered): top letterbox white, middle green.
  NV_CHECK(s.pixel(80, 11) == 0xFFFFFFFFu && s.pixel(80, 20) == 0xFF00FF00u);
  // NONE & SCALE_DOWN (4x2 inside 20x20): corner white, center green.
  NV_CHECK(s.pixel(101, 11) == 0xFFFFFFFFu && s.pixel(110, 20) == 0xFF00FF00u);
  NV_CHECK(s.pixel(161, 11) == 0xFFFFFFFFu && s.pixel(170, 20) == 0xFF00FF00u);
  // FILL: corners and center green.
  NV_CHECK(s.pixel(131, 11) == 0xFF00FF00u && s.pixel(140, 20) == 0xFF00FF00u);
  // Premultiplied CPU tint: solid blue, and 50% alpha green over white -> ~(127, 255, 127).
  NV_CHECK(s.pixel(20, 60) == 0xFF0000FFu);
  const uint32_t half_tint = s.pixel(110, 60);
  NV_CHECK(((half_tint >> 8u) & 0xFFu) > 240u && ((half_tint >> 16u) & 0xFFu) >= 115u &&
            ((half_tint >> 16u) & 0xFFu) <= 140u);
  // Rounded clip: corner stays white, center is green.
  NV_CHECK(s.pixel(41, 51) == 0xFFFFFFFFu && s.pixel(50, 60) == 0xFF00FF00u);
  // Opacity 0.5: red over white -> ~(255, 127, 127).
  const uint32_t op_px = s.pixel(80, 60);
  NV_CHECK(((op_px >> 16u) & 0xFFu) > 240u && ((op_px >> 8u) & 0xFFu) >= 115u &&
            ((op_px >> 8u) & 0xFFu) <= 140u);

  // `render_visual_tree_to_bmp` renders image nodes and keeps WIC reusable for later painting.
  const ScratchDir scratch("nv_win_img_bmp");
  const std::string out_bmp = scratch.file("images.bmp");
  std::string err;
  NV_CHECK(render_visual_tree_to_bmp(host_owner->visual_tree(), host_owner->text_measurer(), 220u,
                                      110u, 1.0f, out_bmp, &err));
  std::ifstream in(out_bmp, std::ios::binary);
  const std::vector<uint8_t> bmp{std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>()};
  NV_CHECK(bmp.size() == 54u + 220u * 110u * 4u && bmp[0] == 'B' && bmp[1] == 'M');
  // Bottom-up BMP: (x=20, y=60) is row (109 - 60) = 49 -> solid blue tinted node #8 (BGRA: 255,0,0).
  const uint8_t* p8 = bmp.data() + 54u + (49u * 220u + 20u) * 4u;
  NV_CHECK(p8[0] == 255u && p8[1] == 0u && p8[2] == 0u);
  // Repaint to the offscreen target after BMP export succeeds (WIC survived `prune_resources()`).
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host_owner->visual_tree(),
                                            host_owner->text_measurer(), s.cache)));
  NV_CHECK(s.pixel(20, 60) == 0xFF0000FFu);
}
#endif

void test_screenshot_bmp() {
  const auto host_owner = make_host(WinHostConfig{.width = 320.0f, .height = 200.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&h::demo::CounterApp::get_interface));
  const ScratchDir scratch("nv_win_bmp");
  const std::string out = scratch.file("counter.bmp");
  std::string error;
  NV_CHECK(render_visual_tree_to_bmp(host.visual_tree(), host.text_measurer(), 640u, 400u, 2.0f, out, &error));
  std::ifstream in(out, std::ios::binary);
  const std::vector<uint8_t> file{std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>()};
  NV_CHECK(file.size() == 54u + 640u * 400u * 4u && file[0] == 'B' && file[1] == 'M');
  const uint8_t* px = file.data() + 54u + 4u * 639u;  // bottom-up rows: bottom-right pixel
  NV_CHECK(px[0] == 252u && px[1] == 250u && px[2] == 248u);  // column background rgb(248, 250, 252)
  NV_CHECK(!render_visual_tree_to_bmp(host.visual_tree(), host.text_measurer(), 0u, 10u, 1.0f, out, &error));
}

#if NV_MOD_CANVAS
/// End-to-end `paint_visual_tree_d2d` test with `WinCanvasPaintComponent`: verifies node-local
/// `content_rect` translation under padding, `has_realizing_paint` core text suppression, and
/// `PaintLayer::Foreground` drawing in local content coordinates above children.
void test_canvas_scene_component_pixels() {
  constexpr uint32_t kCanvas = 2u, kFgParent = 3u, kFgChild = 4u;
  static constexpr uint32_t kFgDefaults[1] = {0u};
  static constexpr uint8_t kFgEffects[1] = {0x02u};
  static constexpr char kFgName[] = "nv.test.d2d_fg";
  static constexpr NvTableDesc kFgDesc = {
      h::xxh64(kFgName), h::xxh64("schema:nv.test.d2d_fg:v1"), kFgName,
      static_cast<uint32_t>(sizeof(kFgName) - 1u), 1u, 1u << 1u, 1u, 0u, 0u, 0u,
      kFgDefaults, kFgEffects,
  };
  static constexpr h::FieldSpec kFgFlag = h::field(0u, 0u, 32u, NV_FIELD_U32);
  struct GreenFgComp final : WinPaintComponent {
    uint64_t table_key() const noexcept override { return kFgDesc.key; }
    h::PaintLayer paint_layer() const noexcept override { return h::PaintLayer::Foreground; }
    bool is_modifier() const noexcept override { return true; }
    void prepare_batch(const h::SceneReader&, const h::SceneTables&, const h::TableReader&,
                       std::span<const uint32_t> dirty, std::span<const uint32_t>, std::span<const uint32_t>,
                       h::ResourceBinder&, h::ResourceLookup, h::PaintInvalidator inv, bool) override {
      for (uint32_t nid : dirty) inv.invalidate(nid);
    }
    bool paint(WinPaintContext& ctx, uint32_t, const NvLayoutRect& r) override {
      if (ctx.rt == nullptr || ctx.brush == nullptr) return false;
      NV_CHECK(r.x == 0.0f && r.y == 0.0f);  // local content coordinates
      ctx.brush->SetColor(D2D1::ColorF(0.0f, 1.0f, 0.0f, 1.0f));
      ctx.rt->FillRectangle(D2D1::RectF(0.0f, 0.0f, r.width, r.height), ctx.brush);
      return true;
    }
  };

  DrawListEncoder e;
  e.clear(DrawColorRgba::rgb(0, 0, 255));
  const std::vector<uint8_t> dl = e.finish();

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  // Padded canvas node at (10, 10) size 60x40 with 10px padding -> content box at (20, 20) size 40x20.
  // Also attach nv.text to verify realizing paint suppresses core text painting.
  place(w, kCanvas, 10.0f, 10.0f, 60.0f, 40.0f);
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_LEFT, h::length_points(10.0f));
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(10.0f));
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_RIGHT, h::length_points(10.0f));
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_BOTTOM, h::length_points(10.0f));
  w.set(kCanvas, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  (void)w.set_str(kCanvas, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "MUST_NOT_PAINT");
  w.define_resource(77u, nv::canvas::kDrawListKind, dl);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 77u);
  // Foreground overlay parent at (100, 10) size 60x40 with 10px padding and a red child covering it.
  place(w, kFgParent, 100.0f, 10.0f, 60.0f, 40.0f);
  w.set(kFgParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_LEFT, h::length_points(10.0f));
  w.set(kFgParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(10.0f));
  w.set(kFgParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_RIGHT, h::length_points(10.0f));
  w.set(kFgParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_BOTTOM, h::length_points(10.0f));
  w.set(kFgParent, kFgDesc, kFgFlag, 1u);
  place(w, kFgChild, 0.0f, 0.0f, 60.0f, 40.0f);
  w.set(kFgChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  const uint32_t fg_kids[] = {kFgChild};
  w.set_children(kFgParent, fg_kids);
  const uint32_t kids[] = {kCanvas, kFgParent};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 80.0f});
  nv::host_modules::register_component_plugins(*host_owner);
  NV_CHECK(host_owner->register_paint_component(std::make_unique<GreenFgComp>()));
  NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));

  Offscreen s(200u, 80u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host_owner->visual_tree(),
                                            host_owner->text_measurer(), s.cache)));
  // Canvas padding stays white; every pixel inside content box (20..60, 20..40) is solid blue (text suppressed).
  NV_CHECK(s.pixel(15, 15) == 0xFFFFFFFFu && s.pixel(65, 45) == 0xFFFFFFFFu);
  for (UINT y = 22u; y < 38u; y += 3u) {
    for (UINT x = 22u; x < 58u; x += 3u) NV_CHECK(s.pixel(x, y) == 0xFF0000FFu);
  }
  // Foreground overlay paints green in content box (110..150, 20..40) ABOVE the red child, leaving padding red.
  NV_CHECK(s.pixel(105, 15) == 0xFFFF0000u);
  NV_CHECK(s.pixel(125, 25) == 0xFF00FF00u);
}
#endif

}  // namespace

void nv_test_win_direct2d() {
  test_directwrite_measurer();
#if NV_MOD_CANVAS
  test_draw_list_pixels();
  test_canvas_scene_component_pixels();
#endif
  test_scene_pixels();
  test_scrollbar_thumb_pixels();
  test_shadow_effect_pixels();
#if NV_MOD_IMAGE
  test_paint_cache_images();
  test_image_scene_component_pixels();
#endif
  test_screenshot_bmp();
}
