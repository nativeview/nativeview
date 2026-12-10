// Portable + Win32 (`RICHEDIT50W` `CHARFORMAT2W`) + Direct2D/DirectWrite (`IDWriteTextLayout`)
// styled-span formatting implementation for `packages/modules/text-input/windows`.
#include <nv/text_input/windows/spans.hpp>

#if defined(_WIN32)
#include <nv/windows/text_measurer.hpp>
#include <d2d1.h>
#include <richedit.h>
#include <tom.h>
#endif

#include <algorithm>
#include <cstring>

namespace nv::text_input_windows {

namespace {

template <typename CharT>
void normalize_newlines_impl(std::basic_string<CharT>& text) {
  size_t out = 0u;
  const size_t n = text.size();
  for (size_t i = 0u; i < n; ++i) {
    if (text[i] == static_cast<CharT>('\r')) {
      if (i + 1u < n && text[i + 1u] == static_cast<CharT>('\n')) ++i;
      text[out++] = static_cast<CharT>('\n');
    } else {
      text[out++] = text[i];
    }
  }
  text.resize(out);
}

#if defined(_WIN32)
using nv::text_input::span_rgba_a;
using nv::text_input::span_rgba_b;
using nv::text_input::span_rgba_g;
using nv::text_input::span_rgba_r;

[[nodiscard]] COLORREF span_colorref(uint32_t rgba) noexcept {
  return RGB(span_rgba_r(rgba), span_rgba_g(rgba), span_rgba_b(rgba));
}

[[nodiscard]] D2D1_COLOR_F span_d2d_color(uint32_t rgba, float alpha_scale) noexcept {
  return D2D1::ColorF(static_cast<float>(span_rgba_r(rgba)) / 255.0f,
                      static_cast<float>(span_rgba_g(rgba)) / 255.0f,
                      static_cast<float>(span_rgba_b(rgba)) / 255.0f,
                      (static_cast<float>(span_rgba_a(rgba)) / 255.0f) * alpha_scale);
}

void copy_face_name(wchar_t (&dst)[LF_FACESIZE], std::wstring_view src) noexcept {
  const size_t copy_len = std::min<size_t>(src.size(), static_cast<size_t>(LF_FACESIZE - 1));
  if (copy_len > 0u) std::memcpy(dst, src.data(), copy_len * sizeof(wchar_t));
  dst[copy_len] = L'\0';
}
#endif

}  // namespace

void normalize_win32_newlines_to_lf(std::u16string& text) { normalize_newlines_impl(text); }

#if defined(_WIN32)
void normalize_win32_newlines_to_lf(std::wstring& text) { normalize_newlines_impl(text); }
#endif

bool sync_win_spans(bool secure, uint32_t spans_res, const nv::text_input::DecodedTextInputSpans* decoded,
                    std::string_view displayed_text_utf8, AppliedWinSpans& state, bool crlf_normalized) {
  if (secure || spans_res == 0u || decoded == nullptr || decoded->spans.empty() || displayed_text_utf8.empty()) {
    const bool had = state.active || !state.ranges.empty();
    state.clear();
    return had;
  }
  if (state.synced && state.spans_res == spans_res && state.content_hash == decoded->content_hash &&
      state.crlf_normalized == crlf_normalized && state.applied_text == displayed_text_utf8) {
    return false;
  }
  std::vector<nv::text_input::Utf16SpanRange> next =
      nv::text_input::map_spans_to_utf16(displayed_text_utf8, decoded->spans, crlf_normalized);
  const bool next_active = !next.empty();
  const bool changed = (state.active != next_active) || (next_active && state.ranges != next);
  state.spans_res = spans_res;
  state.content_hash = decoded->content_hash;
  state.applied_text.assign(displayed_text_utf8);
  state.crlf_normalized = crlf_normalized;
  state.synced = true;
  state.active = next_active;
  state.ranges = std::move(next);
  return changed;
}

#if defined(_WIN32)

bool ensure_richedit_loaded() noexcept {
  static const HMODULE mod = ::LoadLibraryW(L"Msftedit.dll");
  return mod != nullptr;
}

void configure_richedit_hwnd(HWND hwnd, COLORREF bg) noexcept {
  if (hwnd == nullptr) return;
  ::SendMessageW(hwnd, EM_SETEVENTMASK, 0, ENM_CHANGE | ENM_SELCHANGE);
  ::SendMessageW(hwnd, EM_SETTEXTMODE, TM_RICHTEXT | TM_MULTILEVELUNDO | TM_MULTICODEPAGE, 0);
  ::SendMessageW(hwnd, EM_SETBKGNDCOLOR, 0, static_cast<LPARAM>(bg));
}

void apply_richedit_spans(HWND hwnd, COLORREF default_fg, std::wstring_view base_family, uint16_t base_weight,
                          uint8_t base_style, uint8_t base_decoration,
                          std::span<const nv::text_input::Utf16SpanRange> ranges) {
  if (hwnd == nullptr) return;

  // Acquire TOM `ITextDocument` to suspend undo recording and freeze layout/repaint while
  // re-formatting runs, preventing undo-stack pollution and scroll jumps on every span update.
  static constexpr IID kIidITextDocument = {
      0x8CC497C0u, 0xA1DFu, 0x11CEu, {0x80u, 0x98u, 0x00u, 0xAAu, 0x00u, 0x47u, 0xBEu, 0x5Du}};
  IUnknown* ole = nullptr;
  ITextDocument* doc = nullptr;
  bool undo_suspended = false;
  bool frozen = false;
  if (::SendMessageW(hwnd, EM_GETOLEINTERFACE, 0, reinterpret_cast<LPARAM>(&ole)) != 0 && ole != nullptr) {
    void* raw_doc = nullptr;
    if (SUCCEEDED(ole->QueryInterface(kIidITextDocument, &raw_doc)) && raw_doc != nullptr) {
      doc = static_cast<ITextDocument*>(raw_doc);
      frozen = SUCCEEDED(doc->Freeze(nullptr));
      undo_suspended = SUCCEEDED(doc->Undo(tomSuspend, nullptr));
    }
  }

  ::SendMessageW(hwnd, WM_SETREDRAW, FALSE, 0);
  ::SendMessageW(hwnd, EM_HIDESELECTION, TRUE, 0);

  POINT saved_scroll{0, 0};
  ::SendMessageW(hwnd, EM_GETSCROLLPOS, 0, reinterpret_cast<LPARAM>(&saved_scroll));
  CHARRANGE saved_sel{0, 0};
  ::SendMessageW(hwnd, EM_EXGETSEL, 0, reinterpret_cast<LPARAM>(&saved_sel));

  CHARFORMAT2W base{};
  base.cbSize = sizeof(CHARFORMAT2W);
  base.dwMask =
      CFM_COLOR | CFM_BACKCOLOR | CFM_WEIGHT | CFM_BOLD | CFM_ITALIC | CFM_UNDERLINE | CFM_STRIKEOUT | CFM_FACE;
  base.crTextColor = default_fg;
  base.dwEffects = CFE_AUTOBACKCOLOR;
  if (base_weight >= 600u) base.dwEffects |= CFE_BOLD;
  if (base_style != NV_FONT_STYLE_NORMAL) base.dwEffects |= CFE_ITALIC;
  if ((base_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u) base.dwEffects |= CFE_UNDERLINE;
  if ((base_decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) base.dwEffects |= CFE_STRIKEOUT;
  base.wWeight = static_cast<WORD>(std::clamp<int>(base_weight, 1, 1000));
  copy_face_name(base.szFaceName, base_family.empty() ? std::wstring_view(L"Segoe UI") : base_family);
  ::SendMessageW(hwnd, EM_SETCHARFORMAT, SCF_ALL, reinterpret_cast<LPARAM>(&base));

  for (const nv::text_input::Utf16SpanRange& r : ranges) {
    const nv::text_input::TextInputSpan& s = r.style;
    if (!s.has_style() || r.start_u16 >= r.end_u16) continue;
    CHARRANGE cr{static_cast<LONG>(r.start_u16), static_cast<LONG>(r.end_u16)};
    ::SendMessageW(hwnd, EM_EXSETSEL, 0, reinterpret_cast<LPARAM>(&cr));

    CHARFORMAT2W cf{};
    cf.cbSize = sizeof(CHARFORMAT2W);
    if (s.has_color()) {
      cf.dwMask |= CFM_COLOR;
      cf.crTextColor = span_colorref(s.color_rgba);
    }
    if (s.has_background()) {
      cf.dwMask |= CFM_BACKCOLOR;
      cf.crBackColor = span_colorref(s.background_rgba);
    }
    if (s.font_weight != 0u) {
      cf.dwMask |= CFM_WEIGHT | CFM_BOLD;
      cf.wWeight = static_cast<WORD>(std::clamp<int>(s.font_weight, 1, 1000));
      if (s.font_weight >= 600u) cf.dwEffects |= CFE_BOLD;
    }
    if (s.italic()) {
      cf.dwMask |= CFM_ITALIC;
      cf.dwEffects |= CFE_ITALIC;
    }
    if (s.underline()) {
      cf.dwMask |= CFM_UNDERLINE;
      cf.dwEffects |= CFE_UNDERLINE;
    }
    if (s.strikethrough()) {
      cf.dwMask |= CFM_STRIKEOUT;
      cf.dwEffects |= CFE_STRIKEOUT;
    }
    if (s.monospace()) {
      cf.dwMask |= CFM_FACE;
      copy_face_name(cf.szFaceName, L"Consolas");
    }
    ::SendMessageW(hwnd, EM_SETCHARFORMAT, SCF_SELECTION, reinterpret_cast<LPARAM>(&cf));
  }

  ::SendMessageW(hwnd, EM_EXSETSEL, 0, reinterpret_cast<LPARAM>(&saved_sel));
  ::SendMessageW(hwnd, EM_SETSCROLLPOS, 0, reinterpret_cast<LPARAM>(&saved_scroll));
  ::SendMessageW(hwnd, EM_HIDESELECTION, FALSE, 0);

  if (doc != nullptr) {
    if (undo_suspended) (void)doc->Undo(tomResume, nullptr);
    if (frozen) (void)doc->Unfreeze(nullptr);
    doc->Release();
  }
  if (ole != nullptr) ole->Release();

  ::SendMessageW(hwnd, WM_SETREDRAW, TRUE, 0);
  ::InvalidateRect(hwnd, nullptr, FALSE);
}

void paint_text_input_with_spans(const nv::win::WinPaintContext& ctx, IDWriteTextLayout* layout,
                                 const nv::win::TextPaint& style, const NvLayoutRect& content_rect, float alpha,
                                 std::span<const nv::text_input::Utf16SpanRange> ranges) {
  std::wstring mono_family;
  std::vector<ID2D1SolidColorBrush*> span_brushes;
  span_brushes.reserve(ranges.size());

  bool any_background = false;
  for (const nv::text_input::Utf16SpanRange& r : ranges) {
    const nv::text_input::TextInputSpan& s = r.style;
    if (!s.has_style() || r.start_u16 >= r.end_u16) continue;
    const DWRITE_TEXT_RANGE dw_range{r.start_u16, r.end_u16 - r.start_u16};
    if (s.font_weight != 0u) {
      (void)layout->SetFontWeight(static_cast<DWRITE_FONT_WEIGHT>(std::clamp<int>(s.font_weight, 1, 999)), dw_range);
    }
    if (s.italic()) (void)layout->SetFontStyle(DWRITE_FONT_STYLE_ITALIC, dw_range);
    if (s.underline()) (void)layout->SetUnderline(TRUE, dw_range);
    if (s.strikethrough()) (void)layout->SetStrikethrough(TRUE, dw_range);
    if (s.monospace()) {
      if (mono_family.empty()) mono_family = ctx.text->resolve_family("monospace");
      (void)layout->SetFontFamilyName(mono_family.c_str(), dw_range);
    }
    if (s.has_color()) {
      ID2D1SolidColorBrush* fg = nullptr;
      if (SUCCEEDED(ctx.rt->CreateSolidColorBrush(span_d2d_color(s.color_rgba, alpha), &fg)) && fg != nullptr) {
        (void)layout->SetDrawingEffect(fg, dw_range);
        span_brushes.push_back(fg);
      }
    }
    if (s.has_background()) any_background = true;
  }

  if (any_background) {
    ctx.rt->PushAxisAlignedClip(
        D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                    content_rect.y + content_rect.height),
        D2D1_ANTIALIAS_MODE_ALIASED);
    for (const nv::text_input::Utf16SpanRange& r : ranges) {
      if (!r.style.has_background() || r.start_u16 >= r.end_u16) continue;
      UINT32 actual = 0u;
      (void)layout->HitTestTextRange(r.start_u16, r.end_u16 - r.start_u16, content_rect.x, content_rect.y, nullptr, 0u,
                                     &actual);
      if (actual == 0u) continue;
      std::vector<DWRITE_HIT_TEST_METRICS> metrics(actual);
      if (SUCCEEDED(layout->HitTestTextRange(r.start_u16, r.end_u16 - r.start_u16, content_rect.x, content_rect.y,
                                             metrics.data(), actual, &actual))) {
        ctx.brush->SetColor(span_d2d_color(r.style.background_rgba, alpha));
        for (UINT32 i = 0u; i < actual; ++i) {
          const DWRITE_HIT_TEST_METRICS& m = metrics[i];
          if (m.width > 0.0f && m.height > 0.0f) {
            ctx.rt->FillRectangle(D2D1::RectF(m.left, m.top, m.left + m.width, m.top + m.height), ctx.brush);
          }
        }
      }
    }
    ctx.rt->PopAxisAlignedClip();
  }

  ctx.brush->SetColor(span_d2d_color(style.color, alpha));
  ctx.rt->DrawTextLayout(D2D1::Point2F(content_rect.x, content_rect.y), layout, ctx.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);

  for (ID2D1SolidColorBrush* br : span_brushes) br->Release();
}

#endif  // defined(_WIN32)

}  // namespace nv::text_input_windows
