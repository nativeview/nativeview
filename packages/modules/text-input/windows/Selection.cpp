// Win32 native `EDIT` / `RICHEDIT50W` selection tracking (`EN_SELCHANGE` + `EM_GETSEL`/`EM_EXGETSEL`
// + `EM_SETSEL`/`EM_EXSETSEL`) and controlled `selection_gen` sync for `WinTextInputComponent`.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/text_input/offsets.hpp>
#include <nv/text_input/selection.hpp>

#include <richedit.h>

#include <algorithm>
#include <cstdint>
#include <limits>
#include <string>
#include <string_view>

namespace nv::text_input_windows {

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
                                    nv::text_input::encode_selection_payload(sel));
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
