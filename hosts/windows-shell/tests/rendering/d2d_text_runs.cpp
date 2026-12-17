// Windows-only DirectWrite / Direct2D text runs: runs painted off their baseline
// (`NvTextRun::baseline_shift`, superscript / subscript) move only their own glyphs, and run
// OpenType features keep the font's default features (kerning, ligatures) like CSS.
#include "../d2d_offscreen.hpp"

#include <nv/windows/text_measurer.hpp>

#include <dwrite.h>

#include <cmath>

namespace {

using namespace nv::win;
using namespace nv::win::test;

/// Topmost row in columns [x0, x1) whose pixel is not white (`h` when none).
UINT top_ink(const Offscreen& s, UINT x0, UINT x1) {
  for (UINT y = 0u; y < s.h; ++y) {
    for (UINT x = x0; x < x1; ++x) {
      if ((s.pixel(x, y) & 0xFFu) < 0x80u) return y;
    }
  }
  return s.h;
}

/// "HH": the second H raised 12 DIPs in red, then lowered 6 DIPs; the first H stays put and black.
void test_baseline_shift_moves_one_range() {
  IDWriteFactory* dw = nullptr;
  NV_CHECK(SUCCEEDED(::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                           reinterpret_cast<IUnknown**>(&dw))));
  IDWriteTextFormat* format = nullptr;
  NV_CHECK(SUCCEEDED(dw->CreateTextFormat(L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL,
                                          DWRITE_FONT_STRETCH_NORMAL, 40.0f, L"en-us", &format)));
  IDWriteTextLayout* layout = nullptr;
  NV_CHECK(SUCCEEDED(dw->CreateTextLayout(L"HH", 2u, format, 200.0f, 80.0f, &layout)));
  DWRITE_CLUSTER_METRICS clusters[2]{};
  UINT32 count = 0u;
  NV_CHECK(SUCCEEDED(layout->GetClusterMetrics(clusters, 2u, &count)) && count == 2u);
  const UINT split = static_cast<UINT>(clusters[0].width) + 10u;  // first H: [10, split)
  const UINT end = static_cast<UINT>(clusters[0].width + clusters[1].width) + 10u;

  Offscreen s(220u, 100u);
  ID2D1SolidColorBrush* red = nullptr;
  ID2D1SolidColorBrush* clear = nullptr;
  NV_CHECK(SUCCEEDED(s.rt->CreateSolidColorBrush(D2D1::ColorF(1.0f, 0.0f, 0.0f), &red)));
  NV_CHECK(SUCCEEDED(s.rt->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f), &clear)));
  const auto paint = [&](float shift) {
    (void)layout->SetDrawingEffect(nullptr, DWRITE_TEXT_RANGE{0u, 2u});  // callers re-set effects each paint
    const d2d_internal::ShiftedRange range{1u, 1u, shift, red};
    s.rt->BeginDraw();
    s.rt->Clear(D2D1::ColorF(1.0f, 1.0f, 1.0f));
    d2d_internal::draw_text_layout(s.rt, layout, D2D1::Point2F(10.0f, 10.0f), s.brush, D2D1_DRAW_TEXT_OPTIONS_NONE,
                                   shift == 0.0f ? std::span<const d2d_internal::ShiftedRange>{}
                                                 : std::span<const d2d_internal::ShiftedRange>(&range, 1u),
                                   clear);
    NV_CHECK(SUCCEEDED(s.rt->EndDraw()));
  };
  paint(0.0f);
  const UINT first = top_ink(s, 10u, split - 2u);
  const UINT second = top_ink(s, split + 2u, end);
  NV_CHECK(first < s.h && first == second);  // one baseline
  paint(12.0f);
  NV_CHECK(top_ink(s, 10u, split - 2u) == first);
  const UINT raised = top_ink(s, split + 2u, end);
  NV_CHECK(raised + 12u == second || raised + 11u == second || raised + 13u == second);
  NV_CHECK(((s.pixel(split + (end - split) / 2u, raised + 4u) >> 16u) & 0xFFu) > 0xC0u);  // red, not black
  paint(-6.0f);
  NV_CHECK(top_ink(s, 10u, split - 2u) == first);
  const UINT lowered = top_ink(s, split + 2u, end);
  NV_CHECK(lowered >= second + 5u && lowered <= second + 7u);
  for (IUnknown* u : {static_cast<IUnknown*>(red), static_cast<IUnknown*>(clear), static_cast<IUnknown*>(layout),
                      static_cast<IUnknown*>(format), static_cast<IUnknown*>(dw)}) {
    u->Release();
  }
}

/// Width of `text` laid out unbounded at 40 DIPs, with `runs` applied when given.
float run_width(const DirectWriteTextMeasurer& m, std::string_view text, const WinTextRun* run) {
  TextPaint style;
  style.font_size = 40.0f;
  IDWriteTextLayout* layout = m.create_layout(text, style, 0.0f, 0.0f);
  NV_CHECK(layout != nullptr);
  if (run != nullptr) m.apply_owned_runs(layout, text, std::span(run, 1u));
  DWRITE_TEXT_METRICS tm{};
  NV_CHECK(SUCCEEDED(layout->GetMetrics(&tm)));
  layout->Release();
  return tm.width;
}

/// A run without features lays out exactly like the plain node text (before, applying any run
/// set an empty `IDWriteTypography`, which turned kerning off and wrapped clamped text with a cut
/// mark onto an extra line); a run with features keeps kerning; `kern` 0 turns it off.
void test_run_features_keep_defaults() {
  DirectWriteTextMeasurer m;
  NV_CHECK(m.valid());
  constexpr std::string_view kText = "AVATAR To WAVE Yo";
  WinTextRun run;
  run.text_len = static_cast<uint32_t>(kText.size());
  run.font_size = 40.0f;
  const float plain = run_width(m, kText, nullptr);
  NV_CHECK(std::abs(run_width(m, kText, &run) - plain) < 0.01f);
  const auto tag = [](const char (&c)[5]) {
    return (uint32_t{static_cast<uint8_t>(c[0])} << 24u) | (uint32_t{static_cast<uint8_t>(c[1])} << 16u) |
           (uint32_t{static_cast<uint8_t>(c[2])} << 8u) | uint32_t{static_cast<uint8_t>(c[3])};
  };
  run.font_features = {nv::host::FontSetting{tag("ss01"), 1.0f}};
  NV_CHECK(std::abs(run_width(m, kText, &run) - plain) < 0.01f);  // Segoe UI ss01 changes no Latin caps
  run.font_features = {nv::host::FontSetting{tag("kern"), 0.0f}};
  NV_CHECK(run_width(m, kText, &run) > plain + 5.0f);  // unkerned AV / To / WA / Yo pairs
}

/// Emoji paint with their color glyphs (`ENABLE_COLOR_FONT`), not as monochrome outlines in the
/// text color.
void test_color_emoji() {
  namespace h = nv::host;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.create(2u);
  sized(w, 2u, 80.0f, 60.0f);
  (void)w.set_str(2u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "\xF0\x9F\x98\x80");  // U+1F600 grinning face
  w.set_f32(2u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 40.0f);
  const uint32_t kids[] = {2u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 100.0f, .height = 80.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(100u, 80u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  int yellow = 0;  // the face's fill: red and green high, blue low
  for (UINT y = 0u; y < 80u; ++y) {
    for (UINT x = 0u; x < 100u; ++x) {
      const uint32_t px = s.pixel(x, y);
      yellow += ((px >> 16u) & 0xFFu) > 200u && ((px >> 8u) & 0xFFu) > 140u && (px & 0xFFu) < 100u ? 1 : 0;
    }
  }
  NV_CHECK(yellow > 100);
}

}  // namespace

void nv_test_win_direct2d_text_runs() {
  test_color_emoji();
  test_baseline_shift_moves_one_range();
  test_run_features_keep_defaults();
}
