// Internal Qt 6 directional selection read/write helpers (UTF-16 `QString` <-> UTF-8 bytes)
// shared by Qt Widgets (`QLineEdit`, `QPlainTextEdit`) and Qt Quick (`NvQtQuickTextInputItem`).
#pragma once

#include <nv/text_input/offsets.hpp>
#include <nv/text_input/selection.hpp>

#include <QKeyEvent>
#include <QKeySequence>
#include <QLineEdit>
#include <QPlainTextEdit>
#include <QTextCursor>

#include <algorithm>
#include <cstdint>
#include <limits>
#include <string_view>
#include <utility>

namespace nv::text_input_qt {

/// Converts a clamped UTF-8 byte selection into UTF-16 `(anchor, focus)` code-unit indices.
[[nodiscard]] inline std::pair<int, int> utf16_selection_from_utf8(
    std::string_view utf8, nv::text_input::TextSelection clamped) noexcept {
  const size_t a16 = nv::text_input::utf8_byte_to_utf16_offset(utf8, clamped.anchor);
  const size_t f16 = nv::text_input::utf8_byte_to_utf16_offset(utf8, clamped.focus);
  return {
      static_cast<int>(std::min<size_t>(a16, static_cast<size_t>(std::numeric_limits<int>::max()))),
      static_cast<int>(std::min<size_t>(f16, static_cast<size_t>(std::numeric_limits<int>::max()))),
  };
}

/// Converts UTF-16 `(anchor, focus)` code-unit indices into UTF-8 byte `TextSelection`.
[[nodiscard]] inline nv::text_input::TextSelection utf8_selection_from_utf16(
    std::string_view utf8, int anchor_u16, int focus_u16) noexcept {
  const size_t a8 = nv::text_input::utf16_offset_to_utf8_byte(utf8, static_cast<size_t>(std::max(0, anchor_u16)));
  const size_t f8 = nv::text_input::utf16_offset_to_utf8_byte(utf8, static_cast<size_t>(std::max(0, focus_u16)));
  return nv::text_input::TextSelection{static_cast<uint32_t>(a8), static_cast<uint32_t>(f8)};
}

/// Reads directional `(anchor, focus)` UTF-8 byte offsets from a `QLineEdit`.
[[nodiscard]] inline nv::text_input::TextSelection read_line_edit_selection(
    const QLineEdit& edit, std::string_view displayed_utf8) noexcept {
  const int cursor = edit.cursorPosition();
  if (!edit.hasSelectedText()) {
    return utf8_selection_from_utf16(displayed_utf8, cursor, cursor);
  }
  const int start = edit.selectionStart();
  const int end = start + edit.selectionLength();
  const int anchor = (cursor == start) ? end : start;
  return utf8_selection_from_utf16(displayed_utf8, anchor, cursor);
}

/// Writes directional `(anchor, focus)` UTF-8 byte offsets onto a `QLineEdit` (negative length
/// selects backwards with cursor at `focus` and anchor at `anchor`).
inline void write_line_edit_selection(QLineEdit& edit, std::string_view displayed_utf8,
                                      nv::text_input::TextSelection clamped) {
  const auto [anchor_u16, focus_u16] = utf16_selection_from_utf8(displayed_utf8, clamped);
  if (anchor_u16 == focus_u16) {
    edit.setCursorPosition(focus_u16);
  } else {
    edit.setSelection(anchor_u16, focus_u16 - anchor_u16);
  }
}

/// Reads directional `(anchor, focus)` UTF-8 byte offsets from a `QPlainTextEdit`.
[[nodiscard]] inline nv::text_input::TextSelection read_plain_edit_selection(
    const QPlainTextEdit& edit, std::string_view displayed_utf8) {
  const QTextCursor cur = edit.textCursor();
  return utf8_selection_from_utf16(displayed_utf8, cur.anchor(), cur.position());
}

/// Writes directional `(anchor, focus)` UTF-8 byte offsets onto a `QPlainTextEdit`.
inline void write_plain_edit_selection(QPlainTextEdit& edit, std::string_view displayed_utf8,
                                       nv::text_input::TextSelection clamped) {
  const auto [anchor_u16, focus_u16] = utf16_selection_from_utf8(displayed_utf8, clamped);
  QTextCursor cur = edit.textCursor();
  cur.setPosition(anchor_u16, QTextCursor::MoveAnchor);
  cur.setPosition(focus_u16, QTextCursor::KeepAnchor);
  edit.setTextCursor(cur);
}

/// Steps one Unicode scalar left in UTF-16 `text` (skipping surrogate pairs cleanly).
[[nodiscard]] inline int step_utf16_left(const QString& text, int pos) noexcept {
  if (pos <= 0) return 0;
  int next = pos - 1;
  if (next > 0 && text[next].isLowSurrogate() && text[next - 1].isHighSurrogate()) --next;
  return next;
}

/// Steps one Unicode scalar right in UTF-16 `text` (skipping surrogate pairs cleanly).
[[nodiscard]] inline int step_utf16_right(const QString& text, int pos) noexcept {
  const int len = static_cast<int>(text.size());
  if (pos >= len) return len;
  int next = pos + 1;
  if (next < len && text[next - 1].isHighSurrogate() && text[next].isLowSurrogate()) ++next;
  return next;
}

/// Resolves a selection/caret navigation key (`Left`, `Right`, `Home`, `End`, `SelectAll`) on a
/// UTF-16 `text` buffer; returns `true` and writes `(out_anchor, out_caret)` when handled.
[[nodiscard]] inline bool resolve_quick_nav_key(const QKeyEvent& event, const QString& text, int anchor, int caret,
                                                int& out_anchor, int& out_caret) noexcept {
  const int len = static_cast<int>(text.size());
  const int sel_lo = std::min(anchor, caret);
  const int sel_hi = std::max(anchor, caret);
  const bool shift = (event.modifiers() & Qt::ShiftModifier) != 0;
  if (event.matches(QKeySequence::SelectAll)) {
    out_anchor = 0;
    out_caret = len;
    return true;
  }
  switch (event.key()) {
    case Qt::Key_Left: {
      const int next = (!shift && sel_lo != sel_hi) ? sel_lo : step_utf16_left(text, caret);
      out_anchor = shift ? anchor : next;
      out_caret = next;
      return true;
    }
    case Qt::Key_Right: {
      const int next = (!shift && sel_lo != sel_hi) ? sel_hi : step_utf16_right(text, caret);
      out_anchor = shift ? anchor : next;
      out_caret = next;
      return true;
    }
    case Qt::Key_Home:
      out_anchor = shift ? anchor : 0;
      out_caret = 0;
      return true;
    case Qt::Key_End:
      out_anchor = shift ? anchor : len;
      out_caret = len;
      return true;
    default: return false;
  }
}

}  // namespace nv::text_input_qt
