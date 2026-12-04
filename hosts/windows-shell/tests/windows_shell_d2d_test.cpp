// Windows-only suite: DirectWrite measurement, Direct2D pixels (flat draw lists, rounded clips,
// borders, shadows, text), the per-target paint cache (WIC images: data / file / bytes; UNC and
// remote hosts refused), headless BMP screenshots, and a live (hidden) host window: native EDIT
// overlays (controlled echo, rejecting app, submit, removal), queued wakes, window manager HWNDs.
#include "windows_d2d_offscreen.hpp"

#include "NveWinShellHooks.hpp"
#include "NveWinWindowManager.hpp"
#include "nve_host_modules.generated.h"

#include <nve/canvas/draw_list_encoder.hpp>
#include <nve/host/core_resources.hpp>
#include <nve/host/demo_counter_app.hpp>

#include <wincodec.h>
#include <wincrypt.h>

#include <cmath>
#include <filesystem>
#include <limits>
#include <fstream>
#include <iterator>
#include <vector>

namespace {

using namespace nve::win;
using namespace nve::win::test;
using namespace nve::canvas;
namespace h = nve::host;

constexpr std::string_view kPng1x1 =
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X2dIAAAAASUVORK5CYII=";

void pump_messages() {
  MSG msg{};
  for (int i = 0; i < 200 && ::PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
}

struct DwMeasureSpec {
  std::string_view font_family{};
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  uint8_t font_style = NVE_FONT_STYLE_NORMAL;
  float letter_spacing = 0.0f;
  float line_height = 0.0f;
  uint8_t line_height_unit = NVE_LINE_HEIGHT_AUTO;
  uint8_t white_space = NVE_WHITE_SPACE_NORMAL;
  uint8_t word_break = NVE_WORD_BREAK_NORMAL;
  uint8_t overflow_wrap = NVE_OVERFLOW_WRAP_NORMAL;
  uint32_t max_lines = 0u;
};

NveIntrinsicSize dw_measure(const DirectWriteTextMeasurer& m, std::string_view sv, const DwMeasureSpec& spec, float max_w) {
  NveTextRun run = nve::host::make_text_run(0u, static_cast<uint32_t>(sv.size()), spec.font_size, spec.font_weight);
  run.font_style = spec.font_style;
  run.letter_spacing = spec.letter_spacing;
  run.line_height = spec.line_height;
  run.line_height_unit = spec.line_height_unit;
  run.font_family_len = static_cast<uint32_t>(spec.font_family.size());
  NveTextParagraphView pv = nve::host::make_single_run_paragraph(sv, &run, spec.font_family);
  pv.white_space = spec.white_space;
  pv.word_break = spec.word_break;
  pv.overflow_wrap = spec.overflow_wrap;
  pv.max_lines = spec.max_lines;
  return m.measure_paragraph(pv, max_w);
}

void test_directwrite_measurer() {
  constexpr float kInf = std::numeric_limits<float>::infinity();
  DirectWriteTextMeasurer m;
  NVE_CHECK(m.valid());
  const DwMeasureSpec base{};
  DwMeasureSpec s32 = base;
  s32.font_size = 32.0f;
  DwMeasureSpec sbold = base;
  sbold.font_weight = 800u;
  DwMeasureSpec shuge = base;
  shuge.font_size = 1.0e30f;
  const NveIntrinsicSize regular = dw_measure(m, "Hello NVE", base, kInf);
  const NveIntrinsicSize big = dw_measure(m, "Hello NVE", s32, kInf);
  const NveIntrinsicSize bold = dw_measure(m, "Hello NVE", sbold, kInf);
  const NveIntrinsicSize wrapped = dw_measure(m, "Hello NVE wrapping text", base, 40.0f);
  NVE_CHECK(regular.width > 0.0f && regular.height > 0.0f);
  NVE_CHECK(big.width > regular.width * 1.5f && big.height > regular.height);
  NVE_CHECK(bold.width >= regular.width);
  NVE_CHECK(wrapped.width <= 40.0f && wrapped.height > regular.height * 1.5f);
  NVE_CHECK(dw_measure(m, "", base, kInf).width == 0.0f);
  NVE_CHECK(dw_measure(m, "x", shuge, 1.0e30f).width > 0.0f);  // huge sizes clamp, never overflow
  float w = 0.0f, ht = 0.0f;
  const std::string_view text = "\xC3\xA9t\xC3\xA9";  // UTF-8 through the C trampoline
  NveTextRun tr = nve::host::make_text_run(0u, static_cast<uint32_t>(text.size()), 16.0f, 400u);
  NveTextParagraphView tpv = nve::host::make_single_run_paragraph(text, &tr);
  DirectWriteTextMeasurer::measure_trampoline(&m, &tpv, kInf, &w, &ht);
  NVE_CHECK(w > 0.0f && ht > 0.0f);

  // The node's typography reaches DirectWrite exactly as the painter applies it.
  constexpr std::string_view kNarrow = "iiiiiiiiiiiiiiii";
  DwMeasureSpec mono = base;
  mono.font_family = "NoSuchFontNve, monospace";  // first installed: Consolas
  NVE_CHECK(dw_measure(m, kNarrow, mono, kInf).width > dw_measure(m, kNarrow, base, kInf).width * 1.5f);
  DwMeasureSpec spaced = base;
  spaced.letter_spacing = 3.0f;
  NVE_CHECK(dw_measure(m, kNarrow, spaced, kInf).width > dw_measure(m, kNarrow, base, kInf).width + 30.0f);
  const std::string_view sentence = "Hello wrapping text that is long";
  const NveIntrinsicSize one_line = dw_measure(m, sentence, base, kInf);
  DwMeasureSpec nowrap = base;
  nowrap.white_space = NVE_WHITE_SPACE_NO_WRAP;
  NVE_CHECK(dw_measure(m, sentence, nowrap, 60.0f).height == one_line.height);
  const NveIntrinsicSize min_content = dw_measure(m, sentence, base, 0.0f);
  NVE_CHECK(min_content.width > 0.0f && min_content.width < one_line.width && min_content.height > one_line.height);
  constexpr std::string_view kPhrase = "considerably long";
  const float full_w = dw_measure(m, kPhrase, base, kInf).width;
  const float word_w = dw_measure(m, "considerably", base, kInf).width;
  const float word_h = dw_measure(m, "considerably", base, kInf).height;
  const NveIntrinsicSize mc_word = dw_measure(m, kPhrase, base, 0.0f);
  DwMeasureSpec break_word = base;
  break_word.overflow_wrap = NVE_OVERFLOW_WRAP_BREAK_WORD;
  const NveIntrinsicSize mc_break_word = dw_measure(m, kPhrase, break_word, 0.0f);
  DwMeasureSpec word_break_word = base;
  word_break_word.word_break = NVE_WORD_BREAK_BREAK_WORD;
  const NveIntrinsicSize mc_wb_word = dw_measure(m, kPhrase, word_break_word, 0.0f);
  DwMeasureSpec anywhere = base;
  anywhere.overflow_wrap = NVE_OVERFLOW_WRAP_ANYWHERE;
  const NveIntrinsicSize mc_anywhere = dw_measure(m, kPhrase, anywhere, 0.0f);
  DwMeasureSpec break_all = base;
  break_all.word_break = NVE_WORD_BREAK_BREAK_ALL;
  const NveIntrinsicSize mc_break_all = dw_measure(m, kPhrase, break_all, 0.0f);
  DwMeasureSpec pre = base;
  pre.white_space = NVE_WHITE_SPACE_PRE;
  NVE_CHECK(std::fabs(mc_word.width - word_w) <= 1.0f);
  NVE_CHECK(std::fabs(mc_break_word.width - word_w) <= 1.0f);
  const NveIntrinsicSize narrow_normal = dw_measure(m, "considerably", base, 30.0f);
  const NveIntrinsicSize narrow_break_word = dw_measure(m, "considerably", break_word, 30.0f);
  NVE_CHECK(narrow_normal.height <= word_h + 1.0f);
  NVE_CHECK(narrow_break_word.width <= 30.0f && narrow_break_word.height > word_h * 1.5f);
  NVE_CHECK(mc_wb_word.width > 0.0f && mc_wb_word.width < word_w);
  NVE_CHECK(mc_anywhere.width > 0.0f && mc_anywhere.width < word_w);
  NVE_CHECK(mc_break_all.width > 0.0f && mc_break_all.width < word_w);
  NVE_CHECK(std::fabs(dw_measure(m, kPhrase, nowrap, 0.0f).width - full_w) <= 1.0f);
  NVE_CHECK(std::fabs(dw_measure(m, kPhrase, pre, 0.0f).width - full_w) <= 1.0f);
  DwMeasureSpec tall = base;
  tall.line_height = 250.0f;
  tall.line_height_unit = NVE_LINE_HEIGHT_PERCENT;  // 40pt lines
  NVE_CHECK(std::fabs(dw_measure(m, "a\nb", tall, kInf).height - 80.0f) <= 1.0f);
  tall.max_lines = 1u;
  NVE_CHECK(std::fabs(dw_measure(m, sentence, tall, 60.0f).height - 40.0f) <= 1.0f);
  TextPaint clamped;
  clamped.max_lines = 1u;
  IDWriteTextLayout* layout = m.create_layout("one two three four five six", clamped, 40.0f, 0.0f);
  NVE_CHECK(layout != nullptr && layout->GetMaxHeight() < regular.height * 1.5f);
  layout->Release();
}

#if NVE_MOD_CANVAS
void test_draw_list_pixels() {
  using nve::canvas_windows::render_draw_list_to_d2d;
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
  NVE_CHECK(render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), truncated).error ==
            DrawListError::Truncated);
  std::vector<uint8_t> unaligned = bytes;
  unaligned.pop_back();
  NVE_CHECK(render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), unaligned).error ==
            DrawListError::Unaligned);
  DrawListEncoder unbalanced;
  unbalanced.clip_rect(0.0f, 0.0f, 1.0f, 1.0f);
  NVE_CHECK(render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), unbalanced.finish()).ok());
  NVE_CHECK(SUCCEEDED(s.rt->EndDraw()));  // a leaked clip would fail EndDraw
  NVE_CHECK(res.ok() && res.ops_decoded == 7u);
  NVE_CHECK(s.pixel(5, 5) == 0xFFFF0000u);    // red rect
  NVE_CHECK(s.pixel(17, 5) == 0xFFFFFFFFu);   // blue clipped away
  NVE_CHECK(s.pixel(25, 5) == 0xFF0000FFu);   // blue inside the clip
  NVE_CHECK(s.pixel(35, 5) == 0xFF00FF00u);   // circle centre
  NVE_CHECK(s.pixel(20, 18) == 0xFF000000u);  // polyline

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
  NVE_CHECK(render_draw_list_to_d2d(s.rt, s.brush, s.factory, D2D1::RectF(0, 0, 40, 20), deep.finish()).ok());
  NVE_CHECK(SUCCEEDED(s.rt->EndDraw()));
  NVE_CHECK(s.pixel(5, 5) == 0xFFFF0000u);
  NVE_CHECK(s.pixel(35, 5) == 0xFF000000u);
  NVE_CHECK(s.pixel(25, 10) == 0xFF0000FFu);
}
#endif

void place(h::Nve2Writer& w, uint32_t id, float x, float y, float width, float height) {
  w.create(id);
  w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_POSITION, NVE_POSITION_ABSOLUTE);
  w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  sized(w, id, width, height);
}

/// Scene pixels through the real painter: rounded background clip, border, hard shadow, text.
void test_scene_pixels() {
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.set(1u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, 2u, 10.0f, 10.0f, 40.0f, 40.0f);  // red disc (radius = half the size)
  w.set(2u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  w.set_f32(2u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_RADIUS, 20.0f);
  place(w, 3u, 60.0f, 10.0f, 40.0f, 40.0f);  // 4pt blue border, no fill
  w.set_f32(3u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_WIDTH, 4.0f);
  w.set(3u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_COLOR, h::rgba(0, 0, 255));
  place(w, 4u, 110.0f, 10.0f, 30.0f, 30.0f);  // green box with a hard black shadow 10pt below
  w.set(4u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(0, 255, 0));
  const h::BoxShadow shadow{0.0f, 10.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), false};
  w.define_resource(50u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&shadow, 1u)));
  w.set(4u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BOX_SHADOWS, 50u);
  place(w, 5u, 10.0f, 60.0f, 120.0f, 30.0f);  // text
  (void)w.set_str(5u, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, "Hello NVE");
  const uint32_t kids[] = {2u, 3u, 4u, 5u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 100.0f});
  NveWinHost& host = *host_owner;
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(200u, 100u);
  NVE_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NVE_CHECK(s.pixel(30, 30) == 0xFFFF0000u && s.pixel(12, 12) == 0xFFFFFFFFu);  // rounded: corner stays white
  NVE_CHECK(s.pixel(61, 30) == 0xFF0000FFu && s.pixel(80, 30) == 0xFFFFFFFFu);  // border only
  NVE_CHECK(s.pixel(125, 25) == 0xFF00FF00u && s.pixel(125, 45) == 0xFF000000u && s.pixel(125, 55) == 0xFFFFFFFFu);
  int ink = 0;  // DirectWrite drew the label
  for (UINT y = 60u; y < 90u; ++y) {
    for (UINT x = 10u; x < 130u; ++x) ink += (s.pixel(x, y) & 0xFFu) < 0x80u ? 1 : 0;
  }
  NVE_CHECK(ink > 40);
  // A dirty-rect repaint leaves everything outside it untouched.
  const Rect dirty{0.0f, 0.0f, 55.0f, 55.0f};
  NVE_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache, &dirty)));
  NVE_CHECK(s.pixel(30, 30) == 0xFFFF0000u && s.pixel(61, 30) == 0xFF0000FFu);
}

/// Blurred shadows through the Direct2D effect graphs match the CSS Gaussian (sigma = blur / 2):
/// the coverage of the blurred box is the product of two erf ramps per axis. Outer shadows never
/// paint under their (transparent) box; inset shadows never paint outside theirs. A repaint from
/// the cached graphs is pixel-identical.
void test_shadow_effect_pixels() {
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.set(1u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, 2u, 30.0f, 30.0f, 60.0f, 40.0f);  // transparent box, outer blur 20
  const h::BoxShadow outer{0.0f, 0.0f, 20.0f, 0.0f, h::rgba(0, 0, 0), false};
  w.define_resource(50u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&outer, 1u)));
  w.set(2u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BOX_SHADOWS, 50u);
  place(w, 3u, 130.0f, 30.0f, 60.0f, 60.0f);  // inset blur 20 (beyond the outer shadow's 3 sigma)
  const h::BoxShadow inset{0.0f, 0.0f, 20.0f, 0.0f, h::rgba(0, 0, 0), true};
  w.define_resource(51u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&inset, 1u)));
  w.set(3u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BOX_SHADOWS, 51u);
  // A translucent colored hard inset shadow inside a 4pt border: 50% red over white in the
  // padding box only (Flood's color must arrive premultiplied).
  place(w, 4u, 10.0f, 90.0f, 40.0f, 24.0f);
  w.set_f32(4u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_WIDTH, 4.0f);
  w.set(4u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_COLOR, h::rgba(0, 0, 255));
  const h::BoxShadow tint{0.0f, 0.0f, 0.0f, 100.0f, h::rgba(255, 0, 0, 128), true};
  w.define_resource(52u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&tint, 1u)));
  w.set(4u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BOX_SHADOWS, 52u);
  const uint32_t kids[] = {2u, 3u, 4u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 220.0f, .height = 120.0f});
  NveWinHost& host = *host_owner;
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(220u, 120u);
  NVE_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  constexpr double kSigma = 10.0;
  const auto cover = [](double p, double lo, double hi) {  // a blurred [lo, hi] span at pixel center p
    const auto phi = [](double z) { return 0.5 * std::erfc(-z / (kSigma * std::sqrt(2.0))); };
    return phi(p - lo) - phi(p - hi);
  };
  const auto expect = [&](UINT x, UINT y, double alpha) {  // black shadow over white: 255 * (1 - alpha)
    const double want = 255.0 * (1.0 - alpha), got = static_cast<double>(s.pixel(x, y) & 0xFFu);
    NVE_CHECK(std::abs(got - want) <= 12.0);
  };
  for (const UINT x : {2u, 10u, 20u, 25u, 29u}) {
    expect(x, 50u, cover(x + 0.5, 30.0, 90.0) * cover(50.5, 30.0, 70.0));
  }
  expect(60u, 22u, cover(60.5, 30.0, 90.0) * cover(22.5, 30.0, 70.0));  // above the box
  NVE_CHECK(s.pixel(31, 31) == 0xFFFFFFFFu && s.pixel(60, 50) == 0xFFFFFFFFu);  // never under the box
  for (const UINT x : {130u, 135u, 140u, 150u, 160u}) {
    expect(x, 60u, 1.0 - cover(x + 0.5, 130.0, 190.0) * cover(60.5, 30.0, 90.0));
  }
  NVE_CHECK(s.pixel(127, 60) == 0xFFFFFFFFu && s.pixel(160, 92) == 0xFFFFFFFFu);  // never outside the box
  const auto close_to = [](uint32_t px, uint32_t want) {  // per channel, +-3
    for (uint32_t shift = 0u; shift < 32u; shift += 8u) {
      if (std::abs(static_cast<int>((px >> shift) & 0xFFu) - static_cast<int>((want >> shift) & 0xFFu)) > 3) return false;
    }
    return true;
  };
  NVE_CHECK(close_to(s.pixel(30, 102), 0xFFFF7F7Fu));  // 50% red over white, inside the padding box
  NVE_CHECK(s.pixel(11, 102) == 0xFF0000FFu);       // the border is not shadowed
  const uint32_t edge = s.pixel(29, 50), ring = s.pixel(132, 60);
  NVE_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NVE_CHECK(s.pixel(29, 50) == edge && s.pixel(132, 60) == ring);  // cached graphs repaint identically
}

void test_paint_cache_images() {
  Offscreen s(4u, 4u);
  WinImageSource url;
  url.url = url.key = std::string(kPng1x1);
  ID2D1Bitmap* bmp = s.cache.bitmap(s.rt, url);
  NVE_CHECK(bmp != nullptr && bmp->GetSize().width == 1.0f && s.cache.bitmap(s.rt, url) == bmp);  // cached
  WinImageSource broken;
  broken.url = broken.key = "data:image/png;base64,AAAA";
  NVE_CHECK(s.cache.bitmap(s.rt, broken) == nullptr);
  // Remote, UNC and remote-host file URLs are never opened (no fetch, no NTLM handshake).
  for (const char* refused : {"https://example.com/a.png", "\\\\localhost\\c$\\a.png", "//localhost/c$/a.png",
                              "file://server/share/a.png", "file:////server/share/a.png"}) {
    WinImageSource r;
    r.url = r.key = refused;
    NVE_CHECK(s.cache.bitmap(s.rt, r) == nullptr);
  }
  // The same PNG as a local file URL (percent-encoded) and as inline bytes.
  const std::string b64(kPng1x1.substr(kPng1x1.find(',') + 1u));
  DWORD len = 0u;
  NVE_CHECK(::CryptStringToBinaryA(b64.c_str(), 0, CRYPT_STRING_BASE64, nullptr, &len, nullptr, nullptr));
  std::vector<uint8_t> png(len);
  NVE_CHECK(::CryptStringToBinaryA(b64.c_str(), 0, CRYPT_STRING_BASE64, png.data(), &len, nullptr, nullptr));
  const ScratchDir scratch("nve_win_d2d_images");
  const std::string path = scratch.file("test image.png");
  std::ofstream(path, std::ios::binary).write(reinterpret_cast<const char*>(png.data()), static_cast<std::streamsize>(png.size()));
  WinImageSource file;
  file.url = "file:///" + std::filesystem::path(path).generic_string();
  for (size_t at = file.url.find(' '); at != std::string::npos; at = file.url.find(' ')) file.url.replace(at, 1u, "%20");
  file.key = file.url;
  NVE_CHECK(s.cache.bitmap(s.rt, file) != nullptr);
  NVE_CHECK(s.cache.bitmap(s.rt, WinImageSource::from(h::ImageSource::from_encoded(png))) != nullptr);
  s.cache.release();
  NVE_CHECK(s.cache.bitmap(s.rt, url) != nullptr);  // re-decoded after a release
}

void test_screenshot_bmp() {
  const auto host_owner = make_host(WinHostConfig{.width = 320.0f, .height = 200.0f});
  NveWinHost& host = *host_owner;
  NVE_CHECK(host.attach_interface(&h::demo::CounterApp::get_interface));
  const ScratchDir scratch("nve_win_bmp");
  const std::string out = scratch.file("counter.bmp");
  std::string error;
  NVE_CHECK(render_visual_tree_to_bmp(host.visual_tree(), host.text_measurer(), 640u, 400u, 2.0f, out, &error));
  std::ifstream in(out, std::ios::binary);
  const std::vector<uint8_t> file{std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>()};
  NVE_CHECK(file.size() == 54u + 640u * 400u * 4u && file[0] == 'B' && file[1] == 'M');
  const uint8_t* px = file.data() + 54u + 4u * 639u;  // bottom-up rows: bottom-right pixel
  NVE_CHECK(px[0] == 252u && px[1] == 250u && px[2] == 248u);  // column background rgb(248, 250, 252)
  NVE_CHECK(!render_visual_tree_to_bmp(host.visual_tree(), host.text_measurer(), 0u, 10u, 1.0f, out, &error));
}

void test_window_inputs_and_wakes() {
  constexpr uint32_t kInput = 2u, kNumber = 3u;
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(kInput);
  (void)app.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "hi");
  events(app.w, kInput, {NVE_TEXT_INPUT_EVENT_CHANGE, NVE_TEXT_INPUT_EVENT_SUBMIT});
  events(app.w, kInput, {NVE_INTERACTION_EVENT_FOCUS, NVE_INTERACTION_EVENT_BLUR});
  sized(app.w, kInput, 160.0f, 24.0f);
  app.w.create(kNumber);  // keeps digits only: rejects other edits without republishing
  (void)app.w.set_str(kNumber, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "1");
  events(app.w, kNumber, {NVE_TEXT_INPUT_EVENT_CHANGE});
  sized(app.w, kNumber, 160.0f, 24.0f);
  const uint32_t kids[] = {kInput, kNumber};
  app.w.set_children(1u, kids);
  std::string number = "1";
  app.on_event = [&number](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (!h::is_text_input_event(e.ev, NVE_TEXT_INPUT_EVENT_CHANGE)) return;
    if (e.ev.node == kInput) {
      std::string upper = e.text;
      for (char& c : upper) c = static_cast<char>(c >= 'a' && c <= 'z' ? c - 32 : c);
      (void)a.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, upper);
      return;
    }
    std::string digits;
    for (const char c : e.text) {
      if (c >= '0' && c <= '9') digits.push_back(c);
    }
    if (digits == number) return;  // rejected
    number = digits;
    (void)a.w.set_str(kNumber, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, number);
  };

  NveWinHostWindow window(WinHostWindowOptions{.title = "test", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NVE_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  NVE_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();
  HWND edit = window.text_inputs().control_for_node(kInput);
  HWND digits = window.text_inputs().control_for_node(kNumber);
  NVE_CHECK(edit != nullptr && WinTextInputs::control_text(edit) == "hi" && WinTextInputs::control_text(digits) == "1");
  ::SetWindowTextW(edit, L"typed");  // EN_CHANGE -> TextChange -> app echo
  pump_messages();
  NVE_CHECK(app.last(NVE_TEXT_INPUT_EVENT_CHANGE)->text == "typed" &&
            app.count(NVE_TEXT_INPUT_EVENT_CHANGE, kInput) == 1u);
  NVE_CHECK(WinTextInputs::control_text(edit) == "TYPED" && node(window.host(), kInput).input.value == "TYPED");
  ::SendMessageW(edit, WM_KEYDOWN, VK_RETURN, 0);
  NVE_CHECK(app.last(NVE_TEXT_INPUT_EVENT_SUBMIT)->text == "TYPED");
  // A rejected edit reverts at once; an accepted one stays; write-backs never echo upstream.
  ::SetWindowTextW(digits, L"1a");
  NVE_CHECK(WinTextInputs::control_text(digits) == "1" && app.count(NVE_TEXT_INPUT_EVENT_CHANGE, kNumber) == 1u);
  ::SetWindowTextW(digits, L"12");
  pump_messages();
  NVE_CHECK(WinTextInputs::control_text(digits) == "12" && number == "12" &&
            app.count(NVE_TEXT_INPUT_EVENT_CHANGE, kNumber) == 2u);
  // An app-side change arrives through a queued wake.
  (void)app.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "from app");
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  pump_messages();
  NVE_CHECK(WinTextInputs::control_text(edit) == "from app");
  // Removing the node destroys its control (its EN_KILLFOCUS is not user input).
  ::SetFocus(edit);
  const size_t blurs = app.count(NVE_INTERACTION_EVENT_BLUR, kInput);
  app.w.remove(kInput);
  const uint32_t rest[] = {kNumber};
  app.w.set_children(1u, rest);
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  (void)window.host().pump();
  pump_messages();
  NVE_CHECK(window.text_inputs().size() == 1u && !::IsWindow(edit) &&
            app.count(NVE_INTERACTION_EVENT_BLUR, kInput) == blurs);
  window.close();
  pump_messages();
}

void test_window_manager_windows() {
  NveWinWindowManager mgr;
  NveWinHostWindow* a = mgr.open_window(::GetModuleHandleW(nullptr), {.surface_id = 1u, .title = "A"}, false);
  NveWinHostWindow* b = mgr.open_window(::GetModuleHandleW(nullptr), {.surface_id = 2u, .title = "B", .parent_surface_id = 1u, .modal = true}, false);
  NVE_CHECK(a != nullptr && b != nullptr && mgr.window_for_surface(2u) == b && &a->host() == mgr.host_for_surface(1u));
  NVE_CHECK(a->host().attach_interface(&h::demo::CounterApp::get_interface));
  // set_bounds takes the client size in DIPs: the client area matches it at any DPI.
  a->set_bounds(10, 10, 300, 200);
  RECT client{};
  NVE_CHECK(::GetClientRect(a->hwnd(), &client));
  NVE_CHECK(std::abs(static_cast<float>(client.right) / a->dpi_scale() - 300.0f) <= 1.0f);
  ::SendMessageW(b->hwnd(), WM_CLOSE, 0, 0);  // user close: the window manager drops it from WM_DESTROY
  pump_messages();
  NVE_CHECK(mgr.window_count() == 1u && mgr.window_for_surface(2u) == nullptr);
  NVE_CHECK(mgr.request_close(1u) && mgr.window_count() == 0u && mgr.quit_posted());
  MSG quit{};
  (void)::PeekMessageW(&quit, nullptr, WM_QUIT, WM_QUIT, PM_REMOVE);  // swallow the manager's WM_QUIT
}

/// Minimal C ABI app with one text input (node 2) that emits an outbound custom event on
/// `NVE_TEXT_INPUT_EVENT_CHANGE`, so the host's event sink can destroy the `NveWinHostWindow` mid-`EN_CHANGE`.
struct CloseOnEditApp {
  static constexpr uint32_t kInput = 2u;
  h::Nve2Writer w;
  h::OwnedEvents queued;
  h::OwnedEvents drained;
  uint32_t surface_id = 1u;

  static NveAppHandle create(uint32_t sid) {
    auto* app = new CloseOnEditApp();
    app->surface_id = sid;
    app->w.create(1u);
    app->w.create(kInput);
    (void)app->w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "open");
    events(app->w, kInput, {NVE_TEXT_INPUT_EVENT_CHANGE});
    sized(app->w, kInput, 160.0f, 24.0f);
    const uint32_t kids[] = {kInput};
    app->w.set_children(1u, kids);
    return app;
  }
  static void destroy(NveAppHandle handle) { delete static_cast<CloseOnEditApp*>(handle); }
  static NveBufferSlice render(NveAppHandle handle, uint64_t frame_id) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    if (!app->w.pending()) return NveBufferSlice{nullptr, 0u};
    const std::span<const uint8_t> frame = app->w.finish(frame_id);
    return NveBufferSlice{frame.data(), frame.size()};
  }
  static uint32_t dispatch_events(NveAppHandle handle, NveEventBatch batch) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    for (const NveEvent& e : h::batch_events(batch)) {
      if (e.table == NVE_TABLE_TEXT_INPUT_KEY && e.event == NVE_TEXT_INPUT_EVENT_CHANGE && e.node == kInput) {
        (void)app->queued.push_custom(app->surface_id, kInput, 0u, "close", {});
      }
    }
    return 0u;
  }
  static uint32_t set_props(NveAppHandle, const NveMapEntry*, uint32_t) { return 0u; }
  static NveEventBatch drain_emitted_events(NveAppHandle handle) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    app->drained = std::move(app->queued);
    app->queued.clear();
    return app->drained.batch();
  }
  static const void* get_interface(uint32_t iface) {
    static const NveSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events};
    static const NveComponentApi kComp{&set_props, &drain_emitted_events};
    if (iface == NVE_IFACE_SURFACE) return &kSurface;
    if (iface == NVE_IFACE_COMPONENT) return &kComp;
    return nullptr;
  }
};

/// Destroying the owning `NveWinHostWindow` (and its `WinTextInputs`) synchronously inside an
/// `EN_CHANGE` dispatch must not use-after-free `WinTextInputs` when `dispatch_controlled_edit`
/// queries the post-dispatch answer.
void test_destroy_window_during_en_change_dispatch() {
  auto window = std::make_unique<NveWinHostWindow>(
      WinHostWindowOptions{.title = "uaf-guard", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NVE_CHECK(window->create(::GetModuleHandleW(nullptr), &error));
  bool destroyed_in_callback = false;
  window->host().set_event_callback([&](NveEventBatch batch) {
    if (!h::batch_events(batch).empty() && window != nullptr) {
      destroyed_in_callback = true;
      window.reset();
    }
  });
  NVE_CHECK(window->host().attach_interface(&CloseOnEditApp::get_interface));
  pump_messages();
  HWND edit = window->text_inputs().control_for_node(CloseOnEditApp::kInput);
  NVE_CHECK(edit != nullptr && ::IsWindow(edit));
  // Raises EN_CHANGE synchronously -> event sink destroys `window` mid-dispatch.
  ::SetWindowTextW(edit, L"close");
  pump_messages();
  NVE_CHECK(destroyed_in_callback && window == nullptr && !::IsWindow(edit));
}

/// Exercises `WM_GETOBJECT` (UIA root + `OBJID_CLIENT` + `OBJID_SYSMENU`) and `WM_IME_*` message
/// handling on a live Win32 `NveWinHostWindow` (including async UIA action draining).
void test_window_uia_and_ime_messages() {
  constexpr uint32_t kInput = 2u;
  constexpr uint32_t kBtn = 3u;
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(kInput);
  (void)app.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "init");
  events(app.w, kInput,
         {NVE_TEXT_INPUT_EVENT_CHANGE, NVE_TEXT_INPUT_EVENT_COMPOSITION_START,
          NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, NVE_TEXT_INPUT_EVENT_COMPOSITION_END});
  sized(app.w, kInput, 160.0f, 24.0f);
  app.w.create(kBtn);
  sized(app.w, kBtn, 100.0f, 28.0f);
  events(app.w, kBtn, {NVE_INTERACTION_EVENT_PRESS, NVE_INTERACTION_EVENT_FOCUS, NVE_INTERACTION_EVENT_KEY_DOWN});
  const uint32_t kids[] = {kInput, kBtn};
  app.w.set_children(1u, kids);

  NveWinHostWindow window(WinHostWindowOptions{.title = "uia-ime", .width = 320, .height = 200, .quit_on_destroy = false},
                          make_win_shell_window_hooks());
  std::string error;
  NVE_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  NVE_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();

  // `WM_GETOBJECT` with UiaRootObjectId (-25) activates the UIA provider; OBJID_SYSMENU (-1) falls through.
  const LRESULT uia_res = ::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-25));
  NVE_CHECK(uia_res != 0);
  (void)::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-4));
  (void)::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-1));

  // Child EDIT focus keeps top-level window focus intact; IME messages emit Start/End cleanly.
  HWND edit = window.text_inputs().control_for_node(kInput);
  NVE_CHECK(edit != nullptr);
  ::SendMessageW(edit, WM_IME_STARTCOMPOSITION, 0, 0);
  ::SendMessageW(edit, WM_IME_ENDCOMPOSITION, 0, 0);
  pump_messages();
  NVE_CHECK(app.count(NVE_TEXT_INPUT_EVENT_COMPOSITION_START, kInput) == 1u);
  NVE_CHECK(app.count(NVE_TEXT_INPUT_EVENT_COMPOSITION_END, kInput) == 1u);

  window.close();
  pump_messages();
}

WNDPROC g_dpi_orig_proc = nullptr;
NveWinHostWindow* g_dpi_window = nullptr;
std::vector<float> g_nested_size_widths;  // host logical width right after each nested WM_SIZE

LRESULT CALLBACK dpi_probe_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  const LRESULT r = ::CallWindowProcW(g_dpi_orig_proc, hwnd, msg, wparam, lparam);
  if (msg == WM_SIZE && g_dpi_window != nullptr) g_nested_size_widths.push_back(g_dpi_window->host().config().width);
  return r;
}

int edit_font_height(HWND edit) {
  LOGFONTW lf{};
  const auto font = reinterpret_cast<HFONT>(::SendMessageW(edit, WM_GETFONT, 0, 0));
  return font != nullptr && ::GetObjectW(font, sizeof(lf), &lf) == sizeof(lf) ? std::abs(lf.lfHeight) : 0;
}

/// Synthetic `WM_DPICHANGED` (DPI and suggested rect doubled; the real `GetDpiForWindow` stays
/// unchanged): the nested `WM_SIZE` from `SetWindowPos` must not lay out at the stale DPI, the
/// surface and EDIT fonts follow the message's DPI once, inline, and no redundant
/// `WM_APP_SYNC_INPUTS` (which would resync at the stale DPI) is left queued.
void test_wm_dpichanged_syncs_once_at_the_new_scale() {
  constexpr uint32_t kInput = 2u;
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(kInput);
  (void)app.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "dpi");
  sized(app.w, kInput, 160.0f, 24.0f);
  const uint32_t kids[] = {kInput};
  app.w.set_children(1u, kids);
  NveWinHostWindow window(WinHostWindowOptions{.title = "dpi", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NVE_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  NVE_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();
  HWND edit = window.text_inputs().control_for_node(kInput);
  const float s0 = window.host().config().scale_factor;
  const float w0 = window.host().config().width;
  const int font0 = edit_font_height(edit);
  NVE_CHECK(edit != nullptr && font0 > 0);

  RECT rc{};
  NVE_CHECK(::GetWindowRect(window.hwnd(), &rc));
  const RECT suggested{rc.left, rc.top, rc.left + 2 * (rc.right - rc.left), rc.top + 2 * (rc.bottom - rc.top)};
  const auto dpi2 = static_cast<UINT>(std::lround(192.0f * s0));
  uint32_t reported_dpi = 0u;
  window.set_on_dpi_changed([&reported_dpi](uint32_t dpi) { reported_dpi = dpi; });
  g_dpi_window = &window;
  g_nested_size_widths.clear();
  g_dpi_orig_proc = reinterpret_cast<WNDPROC>(
      ::SetWindowLongPtrW(window.hwnd(), GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(&dpi_probe_proc)));
  ::SendMessageW(window.hwnd(), WM_DPICHANGED, MAKEWPARAM(dpi2, dpi2), reinterpret_cast<LPARAM>(&suggested));
  (void)::SetWindowLongPtrW(window.hwnd(), GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(g_dpi_orig_proc));
  g_dpi_window = nullptr;

  // Nested WM_SIZE arrived but was suppressed: an unsuppressed sync would lay the doubled pixel
  // extent out at the stale scale (logical width ~2x).
  NVE_CHECK(!g_nested_size_widths.empty());
  for (const float w : g_nested_size_widths) NVE_CHECK(w < w0 * 1.5f);
  RECT client{};
  NVE_CHECK(::GetClientRect(window.hwnd(), &client));
  const WinHostConfig& c = window.host().config();
  NVE_CHECK(std::fabs(c.scale_factor - 2.0f * s0) < 1e-3f && reported_dpi == dpi2);
  NVE_CHECK(std::fabs(c.width - static_cast<float>(client.right) / c.scale_factor) < 1.0f);
  NVE_CHECK(std::abs(edit_font_height(edit) - 2 * font0) <= 2);  // rescaled inline at the new DPI
  MSG queued{};
  NVE_CHECK(!::PeekMessageW(&queued, window.hwnd(), WM_APP_SYNC_INPUTS, WM_APP_SYNC_INPUTS, PM_NOREMOVE));
  window.close();
  pump_messages();
}

/// Exercises `attach_win_desktop_menu` (pre-create + re-attach + WM_COMMAND + teardown) and
/// `make_win_menu_translator` on a live hidden Win32 window.
void test_desktop_menu_hooks_and_translator() {
  nve::desktop_menu::WinDesktopMenuHost menu_a;
  nve::desktop_menu::WinDesktopMenuHost menu_b;
  auto window = std::make_unique<NveWinHostWindow>(
      WinHostWindowOptions{.title = "menu-hooks", .width = 240, .height = 160, .surface_id = 41u, .quit_on_destroy = false});
  // Safe pre-create attach: binds automatically when `create()` builds the HWND.
  attach_win_desktop_menu(*window, menu_a);
  std::string error;
  NVE_CHECK(window->create(::GetModuleHandleW(nullptr), &error));
  // Safe re-attach: unbinds `menu_a` cleanly before binding `menu_b`.
  attach_win_desktop_menu(*window, menu_b);
  // Pre-dispatch accelerator translator handles null and unbound HWNDs cleanly.
  auto translator = make_win_menu_translator(menu_b);
  MSG msg{};
  NVE_CHECK(!translator(msg));
  msg.hwnd = window->hwnd();
  msg.message = WM_KEYDOWN;
  msg.wParam = 'A';
  NVE_CHECK(!translator(msg));
  // Unhandled WM_COMMAND and custom >= WM_USER messages fall through cleanly; WM_COMMAND destroying
  // the window synchronously must not UAF `this`.
  ::SendMessageW(window->hwnd(), WM_COMMAND, MAKEWPARAM(9999, 0), 0);
  ::SendMessageW(window->hwnd(), WM_APP + 77u, 0, 0);
  bool destroyed = false;
  window->set_message_hook([&](uint32_t, HWND, UINT m, WPARAM, LPARAM, LRESULT*) -> bool {
    if (m == WM_COMMAND) {
      destroyed = true;
      window.reset();
    }
    return false;
  });
  ::SendMessageW(msg.hwnd, WM_COMMAND, MAKEWPARAM(1234, 0), 0);
  NVE_CHECK(destroyed && window == nullptr);
  pump_messages();
  menu_a.shutdown();
  menu_b.shutdown();
}

}  // namespace

void nve_test_win_direct2d() {
  test_directwrite_measurer();
#if NVE_MOD_CANVAS
  test_draw_list_pixels();
#endif
  test_scene_pixels();
  test_shadow_effect_pixels();
  test_paint_cache_images();
  test_screenshot_bmp();
  test_window_inputs_and_wakes();
  test_destroy_window_during_en_change_dispatch();
  test_window_uia_and_ime_messages();
  test_wm_dpichanged_syncs_once_at_the_new_scale();
  test_window_manager_windows();
  test_desktop_menu_hooks_and_translator();
}
