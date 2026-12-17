// Windows-only Direct2D text runs painted off their baseline (`NvTextRun::baseline_shift`,
// superscript / subscript): `draw_text_layout` moves only the shifted range's glyphs, in its own
// brush, and leaves the rest of the line where DirectWrite laid it out.
#include "../d2d_offscreen.hpp"

#include <dwrite.h>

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

}  // namespace

void nv_test_win_direct2d_text_shift() { test_baseline_shift_moves_one_range(); }
