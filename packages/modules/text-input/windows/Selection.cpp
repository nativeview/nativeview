// Win32 native `EDIT` / `RICHEDIT50W` selection tracking (`EN_SELCHANGE` + `EM_GETSEL`/`EM_EXGETSEL`
// + `EM_SETSEL`/`EM_EXSETSEL`) and controlled `selection_gen` sync for `WinTextInputComponent`.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/host/utf16.hpp>
#include <nv/text_input/offsets.hpp>
#include <nv/text_input/selection.hpp>

#include <richedit.h>

#include <algorithm>
#include <cstdint>
#include <limits>
#include <string>
#include <string_view>

namespace nv::text_input_windows {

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
      const auto end_u8 = static_cast<uint32_t>(val.size());
      (void)host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, node_id, NV_TEXT_INPUT_EVENT_CHANGE, val, 0u,
                                             nv::text_input::make_selection_payload(end_u8, end_u8));
      return true;
    }
    case nv::win::WinA11yActionKind::SetNumericValue:
      if (const std::string formatted = nv::text_input::format_numeric_value(action.numeric_value);
          !formatted.empty()) {
        const auto end_u8 = static_cast<uint32_t>(formatted.size());
        (void)host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, node_id, NV_TEXT_INPUT_EVENT_CHANGE,
                                               formatted, 0u,
                                               nv::text_input::make_selection_payload(end_u8, end_u8));
      }
      return true;
    case nv::win::WinA11yActionKind::ReplaceSelectedText: {
      if (s.read_only) return true;
      const std::string replacement =
          multiline ? std::string(action.text) : nv::text_input::sanitize_single_line(action.text);
      const std::wstring wcur = host::utf8_to_wstring_lossy(s.value);
      size_t lo = wcur.size(), hi = wcur.size();
      const bool crlf = multiline && !it->second.is_rich;
      if (HWND edit = it->second.hwnd; edit != nullptr && ::IsWindow(edit)) {
        DWORD s0 = 0u, s1 = 0u;
        ::SendMessageW(edit, EM_GETSEL, reinterpret_cast<WPARAM>(&s0), reinterpret_cast<LPARAM>(&s1));
        const size_t raw_lo = std::min(s0, s1), raw_hi = std::max(s0, s1);
        lo = std::min(crlf ? nv::text_input::lf_utf16_offset_from_crlf(s.value, raw_lo) : raw_lo, wcur.size());
        hi = std::min(crlf ? nv::text_input::lf_utf16_offset_from_crlf(s.value, raw_hi) : raw_hi, wcur.size());
      }
      const std::wstring wrepl = host::utf8_to_wstring_lossy(replacement);
      std::wstring wnext;
      wnext.append(wcur.data(), lo);
      wnext.append(wrepl);
      wnext.append(wcur.data() + hi, wcur.size() - hi);
      const std::string next_utf8 = host::wstring_to_utf8_or_empty(wnext);
      const auto caret_u8 =
          static_cast<uint32_t>(nv::text_input::utf16_offset_to_utf8_byte(next_utf8, lo + wrepl.size()));
      if (ctx.on_focus != nullptr) {
        if (!ctx.on_focus(ctx.window_user, node_id) || !comp_alive->load(std::memory_order_acquire) ||
            !host_alive->load(std::memory_order_acquire) || host_ == nullptr ||
            fields_.find(node_id) == fields_.end()) {
          return true;
        }
      }
      (void)host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, node_id, NV_TEXT_INPUT_EVENT_CHANGE, next_utf8,
                                             0u, nv::text_input::make_selection_payload(caret_u8, caret_u8));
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
        const auto clamped = nv::text_input::clamp_selection({a_u8, f_u8}, displayed);
        apply_control_selection(cur->second, displayed, clamped);
        if (cur->second.snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE)) {
          const auto actual = read_control_selection(cur->second, displayed);
          if (cur->second.selection.on_host_selection(actual)) {
            (void)host_->dispatch_table_event(NV_TABLE_TEXT_INPUT_KEY, node_id, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE,
                                              nv::text_input::make_selection_payload(actual));
          }
        }
      }
      return true;
    }
    default: return false;
  }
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

void WinTextInputComponent::sync_controlled_selection(Field& f) {
  if (f.hwnd == nullptr || f.composing) return;
  if (!f.selection.should_apply(f.snap.selection_gen)) return;
  const std::string displayed = read_control_text_win32(f.hwnd);
  const auto clamped = nv::text_input::clamp_selection({f.snap.selection_start, f.snap.selection_end}, displayed);
  apply_control_selection(f, displayed, clamped);
  f.selection.record_applied(f.snap.selection_gen, read_control_selection(f, displayed));
}

void WinTextInputComponent::maybe_emit_selection_change(uint32_t id, HWND control) {
  if (busy_ || host_ == nullptr || control == nullptr || !::IsWindow(control)) return;
  const auto it = fields_.find(id);
  if (it == fields_.end() || it->second.control.writing() || it->second.composing ||
      !it->second.snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE)) {
    return;
  }
  const std::string displayed = read_control_text_win32(control);
  const auto sel = read_control_selection(it->second, displayed);
  if (!it->second.selection.on_host_selection(sel)) return;
  (void)host_->dispatch_table_event(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE,
                                    nv::text_input::make_selection_payload(sel));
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
