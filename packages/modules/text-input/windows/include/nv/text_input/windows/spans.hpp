// Portable + Win32/Direct2D/DirectWrite `nv.res.text_input_spans` helpers for `text-input/windows`.
#pragma once

#include <nv/text_input/spans.hpp>

#if defined(_WIN32)
#include <nv/windows/component.hpp>
#include <nv/windows/visual_tree.hpp>
#include <dwrite.h>
#include <windows.h>
#endif

#include <cstdint>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::text_input_windows {

/// Cached applied span state for both Win32 native controls and Direct2D paint entries.
struct AppliedWinSpans {
  uint32_t spans_res = 0u;
  uint64_t content_hash = 0u;
  std::string applied_text;
  bool crlf_normalized = false;
  bool synced = false;
  bool active = false;
  std::vector<nv::text_input::Utf16SpanRange> ranges;

  void clear() noexcept {
    spans_res = 0u;
    content_hash = 0u;
    applied_text.clear();
    crlf_normalized = false;
    synced = false;
    active = false;
    ranges.clear();
  }
};

/// Normalizes both `\r\n` (Win32 `EDIT`) and lone `\r` (`RICHEDIT50W`) line endings to `\n` in-place.
void normalize_win32_newlines_to_lf(std::u16string& text);
#if defined(_WIN32)
void normalize_win32_newlines_to_lf(std::wstring& text);
#endif

/// Updates `state` from `(secure, spans_res, decoded, source_text_utf8, crlf_normalized)`.
/// Returns `true` when `state.ranges` or active state changed.
[[nodiscard]] bool sync_win_spans(bool secure, uint32_t spans_res,
                                  const nv::text_input::DecodedTextInputSpans* decoded,
                                  std::string_view displayed_text_utf8, AppliedWinSpans& state,
                                  bool crlf_normalized = false);

#if defined(_WIN32)
/// Ensures `Msftedit.dll` (`RICHEDIT50W`) is loaded once per process.
[[nodiscard]] bool ensure_richedit_loaded() noexcept;

/// Configures a newly created `RICHEDIT50W` child HWND (`ENM_CHANGE`, `TM_RICHTEXT`, background).
void configure_richedit_hwnd(HWND hwnd, COLORREF bg) noexcept;

/// Applies styled UTF-16 span ranges onto a `RICHEDIT50W` HWND via `EM_SETCHARFORMAT` (`CHARFORMAT2W`),
/// preserving selection (`EM_EXGETSEL`/`EM_EXSETSEL`) and bracketing with `WM_SETREDRAW`.
void apply_richedit_spans(HWND hwnd, COLORREF default_fg, std::wstring_view base_family, uint16_t base_weight,
                          uint8_t base_style, uint8_t base_decoration,
                          std::span<const nv::text_input::Utf16SpanRange> ranges);

/// Applies DirectWrite formatting + foreground drawing effects + background highlight rects onto
/// `layout` and draws it into `ctx.rt` clipped to `content_rect`.
void paint_text_input_with_spans(const nv::win::WinPaintContext& ctx, IDWriteTextLayout* layout,
                                 const nv::win::TextPaint& style, const NvLayoutRect& content_rect, float alpha,
                                 std::span<const nv::text_input::Utf16SpanRange> ranges);
#endif

}  // namespace nv::text_input_windows
