// Win32 native `EDIT` / `RICHEDIT50W` selection tracking (`EN_SELCHANGE` + `EM_GETSEL`/`EM_EXGETSEL`
// + `EM_SETSEL`/`EM_EXSETSEL`) and controlled `selection_gen` sync for `WinTextInputComponent`.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/text_input/offsets.hpp>
#include <nv/text_input/selection.hpp>

#include <richedit.h>
#include <usp10.h>

#include <algorithm>
#include <cstdint>
#include <limits>
#include <string>
#include <string_view>
#include <vector>

namespace nv::text_input_windows {

/// Uses Windows-native Uniscribe (`ScriptItemize` + `ScriptBreak`) to locate the exact UTF-16
/// start offset of the final shaping/caret cluster (`SCRIPT_LOGATTR::fCharStop`) matching Win32
/// `EDIT` / `RICHEDIT50W` cursor stops across Hangul, Japanese dakuten, Indic, ZWJ, and emoji.
size_t win32_final_cluster_start(const wchar_t* text, size_t len) {
  if (text == nullptr || len == 0u) return 0u;
  constexpr size_t kMaxWindow = static_cast<size_t>(std::numeric_limits<int>::max() - 2);
  size_t base = 0u;
  if (len > kMaxWindow) {
    // Analyze a trailing window rather than silently truncating the end of `text`.
    base = len - kMaxWindow;
    while (base < len && text[base] >= 0xDC00 && text[base] <= 0xDFFF) ++base;
  }
  const wchar_t* slice = text + base;
  const int n = static_cast<int>(len - base);
  if (n <= 0) return len - 1u;
  const int max_cap = n + 2;
  int cap = std::min(max_cap, 16);
  std::vector<SCRIPT_ITEM> items(static_cast<size_t>(cap));
  int item_count = 0;
  HRESULT hr = E_OUTOFMEMORY;
  for (;;) {
    hr = ::ScriptItemize(slice, n, cap - 1, nullptr, nullptr, items.data(), &item_count);
    if (hr != E_OUTOFMEMORY || cap >= max_cap) break;
    cap += std::min(cap, max_cap - cap);  // overflow-safe doubling bounded by `max_cap <= INT_MAX`
    items.resize(static_cast<size_t>(cap));
  }
  size_t start = len - 1u;
  if (SUCCEEDED(hr) && item_count > 0) {
    const int run_start = items[static_cast<size_t>(item_count - 1)].iCharPos;
    const int run_end = items[static_cast<size_t>(item_count)].iCharPos;
    const int run_len = run_end - run_start;
    if (run_len > 0 && run_end == n) {
      std::vector<SCRIPT_LOGATTR> attrs(static_cast<size_t>(run_len));
      if (SUCCEEDED(::ScriptBreak(slice + run_start, run_len, &items[static_cast<size_t>(item_count - 1)].a,
                                  attrs.data()))) {
        start = base + static_cast<size_t>(run_start);
        for (int i = run_len - 1; i >= 0; --i) {
          if (attrs[static_cast<size_t>(i)].fCharStop) {
            start = base + static_cast<size_t>(run_start + i);
            break;
          }
        }
      } else if (start > 0u && text[start] >= 0xDC00 && text[start] <= 0xDFFF && text[start - 1u] >= 0xD800 &&
                 text[start - 1u] <= 0xDBFF) {
        --start;
      }
    }
  } else if (start > 0u && text[start] >= 0xDC00 && text[start] <= 0xDFFF && text[start - 1u] >= 0xD800 &&
             text[start - 1u] <= 0xDBFF) {
    --start;
  }
  auto is_ri_at = [&](size_t idx) -> bool {
    if (idx + 1u >= len) return false;
    const uint16_t hi = static_cast<uint16_t>(text[idx]);
    const uint16_t lo = static_cast<uint16_t>(text[idx + 1u]);
    return hi == 0xD83Cu && lo >= 0xDDE6u && lo <= 0xDDFFu;
  };
  if (start + 2u == len && is_ri_at(start)) {
    // UAX #29 GB12/13: older Uniscribe sets `fCharStop` on every Regional Indicator; pair
    // consecutive RIs from the run start so flag emoji like `🇺🇸` stay a single cluster.
    size_t prev_ris = 0u;
    size_t scan = start;
    while (scan >= 2u && is_ri_at(scan - 2u)) {
      scan -= 2u;
      ++prev_ris;
    }
    if ((prev_ris % 2u) == 1u) start -= 2u;
  }
  return start;
}

bool WinTextInputComponent::dispatch_a11y_change(uint32_t node_id, Field& f, const std::string& text,
                                                 uint32_t caret_u8) {
  // The caret travels on the `Change`, so the native notification that follows is not re-reported.
  const nv::text_input::TextSelection caret{caret_u8, caret_u8};
  f.selection.record_emitted(caret);
  return host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, node_id, NV_TEXT_INPUT_EVENT_CHANGE, text, 0u,
                                          nv::text_input::encode_selection_payload(caret));
}

bool WinTextInputComponent::handle_a11y_action(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                                               const nv::win::WinNativeA11yAction& action) {
  host_ = ctx.host;
  if (host_ == nullptr) return false;
  const auto it = fields_.find(node_id);
  if (it == fields_.end()) return false;
  const auto comp_alive = alive_;
  const auto host_alive = host_->alive_token();
  const nv::text_input::TextInputSnapshot& s = it->second.snap;
  const bool multiline = s.effective_multiline();
  switch (action.kind) {
    case nv::win::WinA11yActionKind::SetValue: {
      if (s.read_only) return true;
      const std::string val =
          multiline ? std::string(action.text) : nv::text_input::sanitize_single_line(action.text);
      (void)dispatch_a11y_change(node_id, it->second, val, static_cast<uint32_t>(val.size()));
      return true;
    }
    case nv::win::WinA11yActionKind::SetNumericValue:
      if (const std::string formatted = nv::text_input::format_numeric_value(action.numeric_value);
          !formatted.empty()) {
        (void)dispatch_a11y_change(node_id, it->second, formatted, static_cast<uint32_t>(formatted.size()));
      }
      return true;
    case nv::win::WinA11yActionKind::ReplaceSelectedText: {
      if (s.read_only) return true;
      const std::string replacement =
          multiline ? std::string(action.text) : nv::text_input::sanitize_single_line(action.text);
      // Replace within what the control shows, at its selection (`EM_EXGETSEL` on RichEdit, CRLF
      // mapped on plain multiline `EDIT`); without a live control, append to the app's value.
      const bool live = it->second.hwnd != nullptr && ::IsWindow(it->second.hwnd);
      const std::string shown = live ? read_control_text_win32(it->second.hwnd) : s.value;
      const auto end_u8 = static_cast<uint32_t>(shown.size());
      const auto sel = live ? read_control_selection(it->second, shown).ordered()
                            : nv::text_input::TextSelection{end_u8, end_u8};
      std::string next = shown.substr(0u, sel.anchor);
      next += replacement;
      next.append(shown, sel.focus, std::string::npos);
      const auto caret_u8 = static_cast<uint32_t>(sel.anchor + replacement.size());
      if (ctx.on_focus != nullptr) {
        if (!ctx.on_focus(ctx.window_user, node_id) || !comp_alive->load(std::memory_order_acquire) ||
            !host_alive->load(std::memory_order_acquire) || host_ == nullptr) {
          return true;
        }
      }
      if (const auto cur = fields_.find(node_id); cur != fields_.end()) {
        (void)dispatch_a11y_change(node_id, cur->second, next, caret_u8);
      }
      return true;
    }
    case nv::win::WinA11yActionKind::SetTextSelection: {
      const auto a_u8 = static_cast<uint32_t>(nv::text_input::char_index_to_utf8_byte(s.value, action.anchor_char));
      const auto f_u8 = static_cast<uint32_t>(nv::text_input::char_index_to_utf8_byte(s.value, action.focus_char));
      if (ctx.on_focus != nullptr) {
        if (!ctx.on_focus(ctx.window_user, node_id) || !comp_alive->load(std::memory_order_acquire) ||
            !host_alive->load(std::memory_order_acquire) || host_ == nullptr) {
          return true;
        }
      }
      if (const auto cur = fields_.find(node_id);
          cur != fields_.end() && cur->second.hwnd != nullptr && ::IsWindow(cur->second.hwnd)) {
        const std::string displayed = read_control_text_win32(cur->second.hwnd);
        apply_control_selection(cur->second, displayed, nv::text_input::clamp_text_selection(displayed, {a_u8, f_u8}));
        if (cur->second.snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE)) {
          const auto actual = read_control_selection(cur->second, displayed);
          if (cur->second.selection.on_host_selection(actual)) {
            (void)host_->dispatch_table_event(NV_TABLE_TEXT_INPUT_KEY, node_id, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE,
                                              nv::text_input::encode_selection_payload(actual));
          }
        }
      }
      return true;
    }
    default: return false;
  }
}

std::string WinTextInputComponent::SelectionIo::text() const {
  return f.hwnd != nullptr ? read_control_text_win32(f.hwnd) : std::string{};
}

nv::text_input::TextSelection WinTextInputComponent::SelectionIo::read(std::string_view displayed_lf) const {
  return self.read_control_selection(f, displayed_lf);
}

void WinTextInputComponent::SelectionIo::write(std::string_view displayed_lf,
                                               nv::text_input::TextSelection clamped) const {
  self.apply_control_selection(f, displayed_lf, clamped);
}

nv::text_input::TextSelection WinTextInputComponent::read_control_selection(
    const Field& f, std::string_view displayed_lf) const noexcept {
  if (f.hwnd == nullptr || !::IsWindow(f.hwnd)) return {};
  size_t raw_anchor = 0u;
  size_t raw_focus = 0u;
  if (f.is_rich) {
    CHARRANGE cr{0, 0};
    ::SendMessageW(f.hwnd, EM_EXGETSEL, 0, reinterpret_cast<LPARAM>(&cr));
    raw_anchor = static_cast<size_t>(std::max<LONG>(0, cr.cpMin));
    raw_focus = static_cast<size_t>(std::max<LONG>(0, cr.cpMax));
  } else {
    DWORD s0 = 0u, s1 = 0u;
    ::SendMessageW(f.hwnd, EM_GETSEL, reinterpret_cast<WPARAM>(&s0), reinterpret_cast<LPARAM>(&s1));
    raw_anchor = static_cast<size_t>(s0);
    raw_focus = static_cast<size_t>(s1);
  }
  const bool crlf = f.multiline && !f.is_rich;
  const size_t anchor_u8 = nv::text_input::win32_utf16_to_utf8_byte(displayed_lf, raw_anchor, crlf);
  const size_t focus_u8 = nv::text_input::win32_utf16_to_utf8_byte(displayed_lf, raw_focus, crlf);
  return nv::text_input::TextSelection{static_cast<uint32_t>(anchor_u8), static_cast<uint32_t>(focus_u8)};
}

void WinTextInputComponent::apply_control_selection(Field& f, std::string_view displayed_lf,
                                                    nv::text_input::TextSelection clamped) noexcept {
  if (f.hwnd == nullptr || !::IsWindow(f.hwnd)) return;
  const bool crlf = f.multiline && !f.is_rich;
  const size_t a16 = nv::text_input::utf8_byte_to_win32_utf16(displayed_lf, clamped.anchor, crlf);
  const size_t f16 = nv::text_input::utf8_byte_to_win32_utf16(displayed_lf, clamped.focus, crlf);
  const auto write = f.control.host_write();
  if (f.is_rich) {
    const LONG lo = static_cast<LONG>(std::min<size_t>(std::min(a16, f16), static_cast<size_t>(std::numeric_limits<LONG>::max())));
    const LONG hi = static_cast<LONG>(std::min<size_t>(std::max(a16, f16), static_cast<size_t>(std::numeric_limits<LONG>::max())));
    CHARRANGE cr{lo, hi};
    ::SendMessageW(f.hwnd, EM_EXSETSEL, 0, reinterpret_cast<LPARAM>(&cr));
  } else {
    ::SendMessageW(f.hwnd, EM_SETSEL, static_cast<WPARAM>(a16), static_cast<LPARAM>(f16));
  }
}

void WinTextInputComponent::composition_cancelled(Field& f) {
  nv::text_input::replay_pending_selection(f.selection, selection_io(f));
}

void WinTextInputComponent::maybe_emit_selection_rect(uint32_t id, HWND control, uint32_t qstart, uint32_t qend,
                                                      uint32_t qgen) {
  if (host_ == nullptr || control == nullptr || parent_ == nullptr || !::IsWindow(control)) return;
  const auto it = fields_.find(id);
  if (it == fields_.end()) return;
  Field& f = it->second;
  if (qgen == 0u ? !f.listens_selection_rect
                 : (qgen != f.snap.rect_query_gen || !f.selection_rect.has_pending_query(qgen))) {
    return;
  }
  const std::string displayed = read_control_text_win32(control);
  const auto live_sel = read_control_selection(f, displayed);
  const auto q = nv::text_input::resolve_rect_query(displayed, qstart, qend, qgen, live_sel);
  const bool crlf = f.multiline && !f.is_rich;
  const size_t lo16 = nv::text_input::utf8_byte_to_win32_utf16(displayed, q.lo, crlf);
  const size_t hi16 = nv::text_input::utf8_byte_to_win32_utf16(displayed, q.hi, crlf);
  const size_t total_len = static_cast<size_t>(std::max(0, ::GetWindowTextLengthW(control)));

  RECT crc{}, format_rc{};
  ::GetClientRect(control, &crc);
  ::SendMessageW(control, EM_GETRECT, 0, reinterpret_cast<LPARAM>(&format_rc));
  if (format_rc.right <= format_rc.left || format_rc.bottom <= format_rc.top) format_rc = crc;
  POINT origin{crc.left, crc.top};
  ::MapWindowPoints(control, parent_, &origin, 1);

  float line_h_px = 16.0f;
  const auto measure_glyph_advance = [&](wchar_t const* chars, int count) -> LONG {
    LONG adv = 0;
    if (HDC dc = ::GetDC(control); dc != nullptr) {
      HGDIOBJ prev = f.font != nullptr ? ::SelectObject(dc, f.font) : nullptr;
      SIZE sz{};
      if (count > 0 && ::GetTextExtentPoint32W(dc, chars, count, &sz)) adv = sz.cx;
      if (prev != nullptr) ::SelectObject(dc, prev);
      ::ReleaseDC(control, dc);
    }
    return adv;
  };
  if (HDC dc = ::GetDC(control); dc != nullptr) {
    HGDIOBJ prev = f.font != nullptr ? ::SelectObject(dc, f.font) : nullptr;
    TEXTMETRICW tm{};
    if (::GetTextMetricsW(dc, &tm)) line_h_px = std::max(1.0f, static_cast<float>(tm.tmHeight));
    if (prev != nullptr) ::SelectObject(dc, prev);
    ::ReleaseDC(control, dc);
  }
  const std::wstring wide_text =
      f.secure ? std::wstring{} : (f.is_rich ? host::utf8_to_wstring_lossy(displayed) : to_control_text(displayed));
  const auto pos_of = [&](size_t ch) -> POINT {
    if (total_len == 0u) return POINT{format_rc.left, format_rc.top};
    const auto query_raw = [&](size_t idx, POINT& out) -> bool {
      if (f.is_rich) {
        POINTL ptl{0, 0};
        ::SendMessageW(control, EM_POSFROMCHAR, reinterpret_cast<WPARAM>(&ptl), static_cast<LPARAM>(idx));
        out = POINT{ptl.x, ptl.y};
        return true;
      }
      const LRESULT packed = ::SendMessageW(control, EM_POSFROMCHAR, static_cast<WPARAM>(idx), 0);
      if (packed == -1) return false;
      out = POINT{static_cast<SHORT>(LOWORD(packed)), static_cast<SHORT>(HIWORD(packed))};
      return true;
    };
    POINT pt{format_rc.left, format_rc.top};
    if (ch < total_len && query_raw(ch, pt)) return pt;
    // End-of-text or trailing newline fallback (plain `EDIT` and unfocused `RICHEDIT50W`): walk
    // back across the full final grapheme cluster (combining marks, variation selectors, ZWJ
    // emoji, skin-tone modifiers, surrogate pairs) before querying `EM_POSFROMCHAR` + advance.
    if (total_len > 0u) {
      const bool trailing_nl = !displayed.empty() && displayed.back() == '\n';
      if (trailing_nl && ch >= total_len) {
        if (query_raw(total_len - 1u, pt)) {
          return POINT{format_rc.left, pt.y + static_cast<LONG>(std::lround(line_h_px))};
        }
      } else {
        size_t last_start = total_len - 1u;
        size_t last_end = total_len;
        if (!f.secure && !wide_text.empty()) {
          last_end = std::min(total_len, wide_text.size());
          last_start = win32_final_cluster_start(wide_text.data(), last_end);
        }
        const int glyph_len = static_cast<int>(last_end > last_start ? (last_end - last_start) : 1u);
        if (query_raw(last_start, pt)) {
          LONG adv = 0;
          if (f.secure) {
            const wchar_t pw = static_cast<wchar_t>(::SendMessageW(control, EM_GETPASSWORDCHAR, 0, 0));
            const wchar_t glyph = pw != 0 ? pw : L'\u2022';
            adv = measure_glyph_advance(&glyph, 1);
          } else if (last_start + static_cast<size_t>(glyph_len) <= wide_text.size()) {
            adv = measure_glyph_advance(wide_text.data() + last_start, glyph_len);
          }
          return POINT{pt.x + adv, pt.y};
        }
      }
    }
    return pt;
  };

  const float inv_s = 1.0f / std::max(0.25f, f.last_scale);
  const float fx = static_cast<float>(origin.x) * inv_s;
  const float fy = static_cast<float>(origin.y) * inv_s;
  const float fw = static_cast<float>(std::max<LONG>(0, crc.right - crc.left)) * inv_s;
  const float fh = static_cast<float>(std::max<LONG>(0, crc.bottom - crc.top)) * inv_s;
  const bool is_range = q.lo < q.hi;
  POINT p0 = pos_of(lo16);
  if (q.is_live && !is_range && ::GetFocus() == control) {
    POINT caret_pt{};
    if (::GetCaretPos(&caret_pt)) p0 = caret_pt;
  }
  float rx0 = fx + static_cast<float>(p0.x) * inv_s;
  float ry0 = fy + static_cast<float>(p0.y) * inv_s;
  float rx1 = rx0 + 2.0f;
  float ry1 = ry0 + line_h_px * inv_s;
  if (is_range) {
    // Union strictly half-open per-line visual selection fragments across `line_lo .. line_hi`,
    // sampling runs within each line for mixed-BiDi accuracy.
    const LRESULT l0 = ::SendMessageW(control, EM_LINEFROMCHAR, static_cast<WPARAM>(lo16), 0);
    const LRESULT l1 = ::SendMessageW(control, EM_LINEFROMCHAR, static_cast<WPARAM>(hi16), 0);
    float min_x = std::numeric_limits<float>::infinity(), min_y = std::numeric_limits<float>::infinity();
    float max_x = -std::numeric_limits<float>::infinity(), max_y = -std::numeric_limits<float>::infinity();
    const LRESULT end_line = std::min(l1, l0 + 1024);
    int sample_budget = 256;
    for (LRESULT ln = l0; ln <= end_line; ++ln) {
      const LRESULT ls_raw = ::SendMessageW(control, EM_LINEINDEX, static_cast<WPARAM>(ln), 0);
      if (ls_raw < 0) continue;
      const size_t ls = static_cast<size_t>(ls_raw);
      const size_t llen = static_cast<size_t>(std::max<LRESULT>(0, ::SendMessageW(control, EM_LINELENGTH, static_cast<WPARAM>(ls), 0)));
      const size_t seg_s = std::max(lo16, ls);
      const size_t seg_e = std::min(hi16, ls + llen);
      if (seg_s >= seg_e) continue;  // strictly half-open `[ls, ls + llen)` intersection
      const POINT pa = pos_of(seg_s);
      POINT pb = pos_of(seg_e);
      if (seg_e == ls + llen || pb.y != pa.y) {
        size_t last_start = seg_e - 1u;
        if (!f.secure) {
          if (seg_e <= wide_text.size() && seg_s < seg_e) {
            last_start = seg_s + win32_final_cluster_start(wide_text.data() + seg_s, seg_e - seg_s);
          }
        }
        const POINT plast = pos_of(last_start);
        LONG adv = 0;
        if (f.secure) {
          const wchar_t pw = static_cast<wchar_t>(::SendMessageW(control, EM_GETPASSWORDCHAR, 0, 0));
          const wchar_t glyph = pw != 0 ? pw : L'\u2022';
          adv = measure_glyph_advance(&glyph, 1);
        } else if (last_start < seg_e && seg_e <= wide_text.size()) {
          adv = measure_glyph_advance(wide_text.data() + last_start, static_cast<int>(seg_e - last_start));
        }
        pb = POINT{plast.x + adv, plast.y};
      }
      const float ly = fy + static_cast<float>(pa.y) * inv_s;
      min_y = std::min(min_y, ly);
      max_y = std::max(max_y, ly + line_h_px * inv_s);
      min_x = std::min({min_x, fx + static_cast<float>(pa.x) * inv_s, fx + static_cast<float>(pb.x) * inv_s});
      max_x = std::max({max_x, fx + static_cast<float>(pa.x) * inv_s, fx + static_cast<float>(pb.x) * inv_s});
      for (size_t ch = seg_s + 1u; ch < seg_e && sample_budget > 0; ++ch, --sample_budget) {
        const POINT pc = pos_of(ch);
        const float cx = fx + static_cast<float>(pc.x) * inv_s;
        min_x = std::min(min_x, cx);
        max_x = std::max(max_x, cx);
      }
    }
    if (std::isfinite(min_x)) {
      rx0 = min_x; ry0 = min_y; rx1 = max_x; ry1 = max_y;
    } else {
      const POINT p1 = pos_of(hi16);
      const float ex = fx + static_cast<float>(p1.x) * inv_s;
      rx0 = std::min(rx0, ex); rx1 = std::max(rx1, ex);
      ry1 = std::max(ry1, fy + static_cast<float>(p1.y) * inv_s + line_h_px * inv_s);
    }
  }
  const bool rtl = (::GetWindowLongPtrW(control, GWL_EXSTYLE) & WS_EX_RTLREADING) != 0;
  const auto rect = nv::text_input::finalize_selection_rect(rx0, ry0, rx1 - rx0, ry1 - ry0, fx, fy, fw, fh, is_range,
                                                            rtl, f.composing, qgen);
  if (!f.selection_rect.should_emit(rect)) return;
  const uint32_t prev_gen = f.selection_rect.last_query_gen();
  if (qgen != 0u) f.selection_rect.ack_query(qgen);
  const auto comp_alive = alive_;
  const auto host_alive = host_->alive_token();
  const bool ok = host_->dispatch_table_event_ok(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SELECTION_RECT,
                                                 nv::text_input::encode_selection_rect_payload(rect));
  if (!comp_alive->load(std::memory_order_acquire) || !host_alive->load(std::memory_order_acquire)) return;
  if (!ok) {
    if (const auto cur = fields_.find(id); cur != fields_.end()) {
      if (qgen != 0u && cur->second.selection_rect.last_query_gen() == qgen) {
        cur->second.selection_rect.restore_query_gen(prev_gen);
      } else if (qgen == 0u) {
        cur->second.selection_rect.on_unsubscribed();
      }
    }
  }
}

void WinTextInputComponent::maybe_emit_selection_change(uint32_t id, HWND control) {
  if (busy_ || host_ == nullptr || control == nullptr || !::IsWindow(control)) return;
  const auto it = fields_.find(id);
  if (it == fields_.end() || it->second.control.writing() || it->second.composing) return;
  const auto comp_alive = alive_;
  const auto host_alive = host_->alive_token();
  if (it->second.snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE)) {
    const std::string displayed = read_control_text_win32(control);
    const auto sel = read_control_selection(it->second, displayed);
    if (it->second.selection.on_host_selection(sel)) {
      (void)host_->dispatch_table_event(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE,
                                        nv::text_input::encode_selection_payload(sel));
      if (!comp_alive->load(std::memory_order_acquire) || !host_alive->load(std::memory_order_acquire)) return;
    }
  }
  emit_live_selection_rect(id, control);
}

void WinTextInputComponent::emit_live_selection_rect(uint32_t id, HWND control) {
  if (const auto cur = fields_.find(id);
      cur != fields_.end() && cur->second.listens_selection_rect && cur->second.hwnd == control && ::IsWindow(control)) {
    maybe_emit_selection_rect(id, control, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
  }
}

bool WinTextInputComponent::on_notify(LPARAM lparam) {
  const auto* hdr = reinterpret_cast<const NMHDR*>(lparam);
  if (hdr == nullptr || hdr->code != EN_SELCHANGE) return false;
  const uint32_t id = hdr->hwndFrom != nullptr ? node_of(hdr->hwndFrom) : 0u;
  if (id == 0u || host_ == nullptr) return false;
  if (busy_) return true;
  maybe_emit_selection_change(id, hdr->hwndFrom);
  return true;
}

}  // namespace nv::text_input_windows

#endif  // defined(_WIN32)
